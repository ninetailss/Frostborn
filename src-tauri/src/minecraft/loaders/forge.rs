use regex::Regex;
use serde_json::Value;

use crate::error::AppError;
use crate::state::AppState;

const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const FORGE_PROMOTIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

/// Извлекает `<version>...</version>` из maven-metadata.xml.
pub(crate) fn parse_maven_metadata(xml: &str) -> Vec<String> {
    let Ok(regex) = Regex::new(r"<version>\s*([^<\s]+)\s*</version>") else {
        return Vec::new();
    };
    regex
        .captures_iter(xml)
        .filter_map(|captures| captures.get(1).map(|mat| mat.as_str().to_string()))
        .collect()
}

/// Сортирует версии по убыванию числовых компонентов (1.20.1-47.2.0 и т.п.).
pub(crate) fn sort_versions_desc(versions: &mut [String]) {
    let key = |value: &str| -> Vec<u64> {
        value
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<u64>().ok())
            .collect()
    };
    versions.sort_by(|a, b| key(b).cmp(&key(a)).then_with(|| b.cmp(a)));
}

pub async fn list_loaders(state: &AppState, mc_version: &str) -> Result<Vec<String>, AppError> {
    let url = format!("{FORGE_MAVEN}/maven-metadata.xml");
    let maven_result = async {
        let response = state.http.get(&url).send().await.map_err(|err| {
            AppError::coded_details("NETWORK_ERROR", "Не удалось получить список версий Forge.", err.to_string())
        })?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::coded_details(
                "NETWORK_ERROR",
                format!("Maven Forge вернул ошибку {status}."),
                url.clone(),
            ));
        }
        let xml = response.text().await.map_err(|err| {
            AppError::coded_details("NETWORK_ERROR", "Не удалось прочитать maven-metadata.xml Forge.", err.to_string())
        })?;
        Ok::<Vec<String>, AppError>(parse_maven_metadata(&xml))
    }
    .await;

    let prefix = format!("{mc_version}-");
    let mut versions: Vec<String> = match maven_result {
        Ok(all) => all
            .into_iter()
            .filter_map(|item| item.strip_prefix(&prefix).map(str::to_string))
            .filter(|item| !item.is_empty())
            .collect(),
        Err(maven_error) => {
            // Резервный источник — promotions_slim.json.
            let response = state
                .http
                .get(FORGE_PROMOTIONS)
                .send()
                .await
                .map_err(|_| maven_error)?;
            let payload: Value = response.json().await.map_err(|err| {
                AppError::coded_details("NETWORK_ERROR", "Не удалось получить список версий Forge.", err.to_string())
            })?;
            let mut fallback = Vec::new();
            if let Some(promos) = payload["promos"].as_object() {
                for (key, value) in promos {
                    if key.starts_with(&format!("{mc_version}-")) {
                        if let Some(version) = value.as_str() {
                            if !fallback.contains(&version.to_string()) {
                                fallback.push(version.to_string());
                            }
                        }
                    }
                }
            }
            fallback
        }
    };
    sort_versions_desc(&mut versions);
    versions.dedup();
    Ok(versions)
}

pub fn installer_url(mc_version: &str, forge_version: &str) -> String {
    let full = format!("{mc_version}-{forge_version}");
    format!("{FORGE_MAVEN}/{full}/forge-{full}-installer.jar")
}
