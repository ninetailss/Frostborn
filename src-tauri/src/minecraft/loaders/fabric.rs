use serde_json::Value;

use crate::error::AppError;
use crate::minecraft::loaders::LoaderVersionDto;
use crate::minecraft::version::VersionJson;
use crate::state::AppState;

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";

pub async fn list_loaders(state: &AppState, mc_version: &str) -> Result<Vec<LoaderVersionDto>, AppError> {
    let url = format!("{FABRIC_META}/versions/loader/{mc_version}");
    let response = state.http.get(&url).send().await.map_err(|err| {
        AppError::coded_details("NETWORK_ERROR", "Не удалось получить список версий Fabric.", err.to_string())
    })?;
    if response.status().as_u16() == 400 || response.status().as_u16() == 404 {
        return Ok(Vec::new());
    }
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            format!("Fabric Meta вернул ошибку {status}."),
            url,
        ));
    }
    let payload: Value = response.json().await.map_err(|err| {
        AppError::coded_details("NETWORK_ERROR", "Некорректный ответ Fabric Meta.", err.to_string())
    })?;
    let mut versions = Vec::new();
    if let Some(items) = payload.as_array() {
        for item in items {
            let Some(version) = item["loader"]["version"].as_str() else {
                continue;
            };
            let stable = item["loader"]["stable"].as_bool().unwrap_or(false);
            versions.push(LoaderVersionDto {
                version: version.to_string(),
                stable,
            });
        }
    }
    Ok(versions)
}

pub async fn fetch_profile(
    state: &AppState,
    mc_version: &str,
    loader_version: &str,
) -> Result<VersionJson, AppError> {
    let url = format!("{FABRIC_META}/versions/loader/{mc_version}/{loader_version}/profile/json");
    let response = state.http.get(&url).send().await.map_err(|err| {
        AppError::coded_details("LOADER_INSTALL_FAILED", "Не удалось загрузить профиль Fabric.", err.to_string())
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "LOADER_INSTALL_FAILED",
            format!("Fabric Meta вернул ошибку {status} для версии {loader_version}."),
            url,
        ));
    }
    let profile: VersionJson = response.json().await.map_err(|err| {
        AppError::coded_details("LOADER_INSTALL_FAILED", "Некорректный профиль Fabric.", err.to_string())
    })?;
    if profile.main_class.is_none() {
        return Err(AppError::coded(
            "LOADER_INSTALL_FAILED",
            "Профиль Fabric не содержит mainClass.",
        ));
    }
    Ok(profile)
}
