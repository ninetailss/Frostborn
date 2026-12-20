use serde_json::Value;

use crate::error::AppError;
use crate::minecraft::loaders::LoaderVersionDto;
use crate::minecraft::version::VersionJson;
use crate::state::AppState;

const QUILT_META: &str = "https://meta.quiltmc.org/v3";

pub async fn list_loaders(state: &AppState, mc_version: &str) -> Result<Vec<LoaderVersionDto>, AppError> {
    let url = format!("{QUILT_META}/versions/loader/{mc_version}");
    let response = state.http.get(&url).send().await.map_err(|err| {
        AppError::coded_details("NETWORK_ERROR", "Не удалось получить список версий Quilt.", err.to_string())
    })?;
    if response.status().as_u16() == 400 || response.status().as_u16() == 404 {
        return Ok(Vec::new());
    }
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            format!("Quilt Meta вернул ошибку {status}."),
            url,
        ));
    }
    let payload: Value = response.json().await.map_err(|err| {
        AppError::coded_details("NETWORK_ERROR", "Некорректный ответ Quilt Meta.", err.to_string())
    })?;
    let mut versions = Vec::new();
    if let Some(items) = payload.as_array() {
        for item in items {
            let version = item["loader"]["version"]
                .as_str()
                .or_else(|| item["version"].as_str());
            let Some(version) = version else {
                continue;
            };
            let stable = item["loader"]["stable"]
                .as_bool()
                .or_else(|| item["stable"].as_bool())
                .unwrap_or(true);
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
    let url = format!("{QUILT_META}/versions/loader/{mc_version}/{loader_version}/profile/json");
    let response = state.http.get(&url).send().await.map_err(|err| {
        AppError::coded_details("LOADER_INSTALL_FAILED", "Не удалось загрузить профиль Quilt.", err.to_string())
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "LOADER_INSTALL_FAILED",
            format!("Quilt Meta вернул ошибку {status} для версии {loader_version}."),
            url,
        ));
    }
    let profile: VersionJson = response.json().await.map_err(|err| {
        AppError::coded_details("LOADER_INSTALL_FAILED", "Некорректный профиль Quilt.", err.to_string())
    })?;
    if profile.main_class.is_none() {
        return Err(AppError::coded(
            "LOADER_INSTALL_FAILED",
            "Профиль Quilt не содержит mainClass.",
        ));
    }
    Ok(profile)
}
