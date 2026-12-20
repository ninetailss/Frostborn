use crate::error::AppError;
use crate::java::parse_release_version;
use crate::minecraft::loaders::forge::{parse_maven_metadata, sort_versions_desc};
use crate::state::AppState;

const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged";
const NEOFORGE_LEGACY_MC: &str = "1.20.1";

pub fn is_legacy(mc_version: &str) -> bool {
    mc_version == NEOFORGE_LEGACY_MC
}

/// Префикс версии NeoForge для MC >= 1.20.2: 1.21.1 → `21.1.`, 1.20.4 → `20.4.`.
pub fn version_prefix(mc_version: &str) -> Option<String> {
    let (major, minor, patch) = parse_release_version(mc_version)?;
    if major != 1 {
        return None;
    }
    Some(format!("{minor}.{patch}."))
}

pub async fn list_loaders(state: &AppState, mc_version: &str) -> Result<Vec<String>, AppError> {
    if is_legacy(mc_version) {
        let url = format!("{NEOFORGE_MAVEN}/forge/maven-metadata.xml");
        let xml = fetch_text(state, &url, "NeoForge (Forge 1.20.1)").await?;
        let prefix = format!("{NEOFORGE_LEGACY_MC}-");
        let mut versions: Vec<String> = parse_maven_metadata(&xml)
            .into_iter()
            .filter_map(|item| item.strip_prefix(&prefix).map(str::to_string))
            .collect();
        sort_versions_desc(&mut versions);
        versions.dedup();
        return Ok(versions);
    }
    let Some(prefix) = version_prefix(mc_version) else {
        return Ok(Vec::new());
    };
    let url = format!("{NEOFORGE_MAVEN}/neoforge/maven-metadata.xml");
    let xml = fetch_text(state, &url, "NeoForge").await?;
    let mut versions: Vec<String> = parse_maven_metadata(&xml)
        .into_iter()
        .filter(|item| item.starts_with(&prefix))
        .collect();
    sort_versions_desc(&mut versions);
    versions.dedup();
    Ok(versions)
}

async fn fetch_text(state: &AppState, url: &str, label: &str) -> Result<String, AppError> {
    let response = state.http.get(url).send().await.map_err(|err| {
        AppError::coded_details(
            "NETWORK_ERROR",
            format!("Не удалось получить список версий {label}."),
            err.to_string(),
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            format!("Maven {label} вернул ошибку {status}."),
            url.to_string(),
        ));
    }
    response.text().await.map_err(|err| {
        AppError::coded_details(
            "NETWORK_ERROR",
            format!("Не удалось прочитать maven-metadata.xml {label}."),
            err.to_string(),
        )
    })
}

pub fn installer_url(mc_version: &str, neoforge_version: &str) -> String {
    if is_legacy(mc_version) {
        format!(
            "{NEOFORGE_MAVEN}/forge/{mc_version}-{neoforge_version}/forge-{mc_version}-{neoforge_version}-installer.jar"
        )
    } else {
        format!(
            "{NEOFORGE_MAVEN}/neoforge/{neoforge_version}/neoforge-{neoforge_version}-installer.jar"
        )
    }
}
