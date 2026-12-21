use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::instances::{Instance, LoaderKind};
use crate::core::storage;
use crate::error::AppError;
use crate::paths::AppPaths;
use crate::state::AppState;

pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const LIBRARIES_BASE_URL: &str = "https://libraries.minecraft.net/";
pub const RESOURCES_BASE_URL: &str = "https://resources.download.minecraft.net/";

// ---------------------------------------------------------------------------
// Манифест версий
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    #[serde(default)]
    pub latest: ManifestLatest,
    #[serde(default)]
    pub versions: Vec<ManifestVersion>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ManifestLatest {
    #[serde(default)]
    pub release: String,
    #[serde(default)]
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestVersion {
    pub id: String,
    #[serde(rename = "type", default)]
    pub version_type: String,
    pub url: String,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default)]
    pub release_time: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MinecraftVersionDto {
    pub id: String,
    pub version_type: String,
    pub release_time: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MinecraftVersionListDto {
    pub versions: Vec<MinecraftVersionDto>,
    /// `network` — свежий манифест, `cache` — локальный кэш (сеть недоступна).
    pub source: String,
}

// ---------------------------------------------------------------------------
// Version JSON
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionJson {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "type", default)]
    pub version_type: Option<String>,
    #[serde(default)]
    pub inherits_from: Option<String>,
    #[serde(default)]
    pub main_class: Option<String>,
    #[serde(default)]
    pub assets: Option<String>,
    #[serde(default)]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(default)]
    pub downloads: Option<VersionDownloads>,
    #[serde(default)]
    pub java_version: Option<JavaVersionInfo>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(default)]
    pub arguments: Option<Arguments>,
    #[serde(default)]
    pub minecraft_arguments: Option<String>,
    #[serde(default)]
    pub jar: Option<String>,
    #[serde(default)]
    pub release_time: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default)]
    pub compliance_level: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub total_size: Option<u64>,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VersionDownloads {
    #[serde(default)]
    pub client: Option<DownloadArtifact>,
    #[serde(default)]
    pub server: Option<DownloadArtifact>,
    #[serde(default)]
    pub client_mappings: Option<DownloadArtifact>,
    #[serde(default)]
    pub server_mappings: Option<DownloadArtifact>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadArtifact {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersionInfo {
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub major_version: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Library {
    pub name: String,
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    #[serde(default)]
    pub natives: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    #[serde(default)]
    pub extract: Option<ExtractRules>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryDownloads {
    #[serde(default)]
    pub artifact: Option<DownloadArtifact>,
    #[serde(default)]
    pub classifiers: Option<BTreeMap<String, DownloadArtifact>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractRules {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Option<Vec<ArgumentEntry>>,
    #[serde(default)]
    pub jvm: Option<Vec<ArgumentEntry>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentEntry {
    Plain(String),
    Conditional {
        #[serde(default)]
        rules: Vec<Rule>,
        value: ArgumentValue,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentValue {
    Plain(String),
    Many(Vec<String>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub os: Option<OsRule>,
    #[serde(default)]
    pub features: Option<BTreeMap<String, bool>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OsRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
}

// ---------------------------------------------------------------------------
// Манифест: загрузка и кэш
// ---------------------------------------------------------------------------

pub fn manifest_cache_path(paths: &AppPaths) -> PathBuf {
    paths.manifests_cache_dir.join("version_manifest_v2.json")
}

pub async fn fetch_manifest_with_source(
    state: &AppState,
) -> Result<(VersionManifest, String), AppError> {
    let cache_path = manifest_cache_path(&state.paths);
    let fetch = async {
        let response = state.http.get(VERSION_MANIFEST_URL).send().await.map_err(|err| {
            AppError::coded_details(
                "NETWORK_ERROR",
                "Не удалось подключиться к серверу манифестов Mojang.",
                err.to_string(),
            )
        })?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::coded_details(
                "NETWORK_ERROR",
                format!("Сервер манифестов Mojang вернул ошибку {status}."),
                VERSION_MANIFEST_URL,
            ));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|err| AppError::coded_details("NETWORK_ERROR", "Обрыв загрузки манифеста версий.", err.to_string()))?;
        let manifest: VersionManifest = serde_json::from_slice(&bytes).map_err(|err| {
            AppError::coded_details("NETWORK_ERROR", "Некорректный version_manifest_v2.json.", err.to_string())
        })?;
        storage::write_atomic(&cache_path, &bytes, false).map_err(|err| {
            AppError::coded_details("STORAGE_IO", "Не удалось сохранить кэш манифеста версий.", err.to_string())
        })?;
        Ok::<VersionManifest, AppError>(manifest)
    }
    .await;

    match fetch {
        Ok(manifest) => Ok((manifest, "network".to_string())),
        Err(network_error) => {
            if let Ok(bytes) = tokio::fs::read(&cache_path).await {
                if let Ok(manifest) = serde_json::from_slice::<VersionManifest>(&bytes) {
                    return Ok((manifest, "cache".to_string()));
                }
            }
            Err(network_error)
        }
    }
}

pub async fn list_versions(state: &AppState) -> Result<MinecraftVersionListDto, AppError> {
    let (manifest, source) = fetch_manifest_with_source(state).await?;
    let versions = manifest
        .versions
        .into_iter()
        .map(|version| MinecraftVersionDto {
            release_time: version.release_time.or(version.time),
            id: version.id,
            version_type: version.version_type,
        })
        .collect();
    Ok(MinecraftVersionListDto { versions, source })
}

pub async fn fetch_version_entry(
    state: &AppState,
    mc_version: &str,
) -> Result<ManifestVersion, AppError> {
    let (manifest, _) = fetch_manifest_with_source(state).await?;
    manifest
        .versions
        .into_iter()
        .find(|version| version.id == mc_version)
        .ok_or_else(|| {
            AppError::coded(
                "VERSION_NOT_FOUND",
                format!("Версия Minecraft «{mc_version}» не найдена в манифесте Mojang."),
            )
        })
}

pub async fn fetch_version_json_url(
    state: &AppState,
    url: &str,
    expected_id: &str,
) -> Result<VersionJson, AppError> {
    let response = state.http.get(url).send().await.map_err(|err| {
        AppError::coded_details(
            "NETWORK_ERROR",
            format!("Не удалось загрузить описание версии {expected_id}."),
            err.to_string(),
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            format!("Сервер Mojang вернул {status} для версии {expected_id}."),
            url,
        ));
    }
    let json: VersionJson = response.json().await.map_err(|err| {
        AppError::coded_details("NETWORK_ERROR", "Некорректный JSON версии Minecraft.", err.to_string())
    })?;
    Ok(json)
}

pub fn version_dir(game_dir: &Path, version_id: &str) -> PathBuf {
    game_dir.join("versions").join(version_id)
}

pub fn version_json_path(game_dir: &Path, version_id: &str) -> PathBuf {
    version_dir(game_dir, version_id).join(format!("{version_id}.json"))
}

pub fn read_version_json(path: &Path) -> Result<VersionJson, AppError> {
    let bytes = std::fs::read(path).map_err(|err| {
        AppError::coded_details(
            "VERSION_NOT_FOUND",
            format!("Не удалось прочитать описание версии {}.", path.display()),
            err.to_string(),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|err| {
        AppError::coded_details(
            "VERSION_NOT_FOUND",
            format!("Файл описания версии {} повреждён.", path.display()),
            err.to_string(),
        )
    })
}

/// Возвращает локальный version JSON Vanilla-версии, при отсутствии скачивает его из манифеста.
pub async fn ensure_vanilla_json_in(
    state: &AppState,
    game_dir: &Path,
    mc_version: &str,
) -> Result<VersionJson, AppError> {
    let path = version_json_path(game_dir, mc_version);
    if path.exists() {
        if let Ok(mut json) = read_version_json(&path) {
            if json.main_class.is_some() {
                json.id = mc_version.to_string();
                return Ok(json);
            }
        }
    }
    let entry = fetch_version_entry(state, mc_version).await?;
    let mut json = fetch_version_json_url(state, &entry.url, mc_version).await?;
    json.id = mc_version.to_string();
    if json.version_type.is_none() {
        json.version_type = Some(entry.version_type.clone());
    }
    if json.release_time.is_none() {
        json.release_time = entry.release_time.clone().or(entry.time.clone());
    }
    storage::write_json(&path, &json, false).map_err(|err| {
        AppError::coded_details(
            "STORAGE_IO",
            "Не удалось сохранить version JSON.",
            err.to_string(),
        )
    })?;
    Ok(json)
}

pub fn game_dir_for_instance(paths: &AppPaths, instance_id: &str) -> Result<PathBuf, AppError> {
    Ok(paths.instance_dir(instance_id)?.join(".minecraft"))
}

#[derive(Debug, Clone)]
pub struct ResolvedVersion {
    pub json: VersionJson,
    pub resolved_id: String,
}

/// Загружает разрешённый профиль запуска: Vanilla version JSON или слитый JSON загрузчика.
/// Профили версий и загрузчиков хранятся в общем кэше `shared/minecraft/versions`.
pub async fn resolve_for_instance(
    state: &AppState,
    instance: &Instance,
) -> Result<ResolvedVersion, AppError> {
    let shared_dir = state.paths.shared_minecraft_dir();
    match instance.loader.kind {
        LoaderKind::Vanilla => {
            let json = ensure_vanilla_json_in(state, &shared_dir, &instance.minecraft_version).await?;
            Ok(ResolvedVersion {
                json,
                resolved_id: instance.minecraft_version.clone(),
            })
        }
        _ => {
            let resolved_id = instance.loader.resolved_version_id.clone().ok_or_else(|| {
                AppError::coded(
                    "LOADER_NOT_FOUND",
                    "Загрузчик для этой сборки ещё не установлен. Запустите игру или установите загрузчик.",
                )
            })?;
            let path = version_json_path(&shared_dir, &resolved_id);
            let json = read_version_json(&path).map_err(|err| {
                AppError::coded_details(
                    "LOADER_NOT_FOUND",
                    "Файл установленного загрузчика не найден или повреждён. Переустановите загрузчик.",
                    err.to_string(),
                )
            })?;
            if json.main_class.is_none() {
                return Err(AppError::coded(
                    "LOADER_NOT_FOUND",
                    "Профиль загрузчика не содержит mainClass. Переустановите загрузчик.",
                ));
            }
            Ok(ResolvedVersion { json, resolved_id })
        }
    }
}

fn merge_arguments(
    parent: Option<Arguments>,
    child: Option<Arguments>,
) -> Option<Arguments> {
    match (parent, child) {
        (None, None) => None,
        (Some(parent), None) => Some(parent),
        (None, Some(child)) => Some(child),
        (Some(parent), Some(child)) => Some(Arguments {
            game: match (parent.game, child.game) {
                (Some(mut a), Some(b)) => {
                    a.extend(b);
                    Some(a)
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
            jvm: match (parent.jvm, child.jvm) {
                (Some(mut a), Some(b)) => {
                    a.extend(b);
                    Some(a)
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
        }),
    }
}

/// Ключ библиотеки без версии: `group:artifact[:classifier][@ext]` — для дедупликации при слиянии.
fn library_dedupe_key(name: &str) -> Option<String> {
    let (coords, ext) = match name.split_once('@') {
        Some((coords, ext)) if !ext.is_empty() => (coords, ext),
        _ => (name, "jar"),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    match parts.get(3) {
        Some(classifier) => Some(format!("{}:{}:{}@{}", parts[0], parts[1], classifier, ext)),
        None => Some(format!("{}:{}@{}", parts[0], parts[1], ext)),
    }
}

/// Сливает дочерний профиль (Fabric/Quilt/Forge/NeoForge) с Vanilla-родителем.
/// Библиотеки дочернего профиля переопределяют одноимённые из vanilla (приоритет у лоадера).
pub fn merge_versions(
    parent: &VersionJson,
    child: &VersionJson,
    resolved_id: &str,
    vanilla_jar_id: &str,
) -> VersionJson {
    let overridden: std::collections::HashSet<String> = child
        .libraries
        .iter()
        .filter_map(|library| library_dedupe_key(&library.name))
        .collect();
    let mut libraries: Vec<Library> = parent
        .libraries
        .iter()
        .filter(|library| {
            library_dedupe_key(&library.name)
                .map(|key| !overridden.contains(&key))
                .unwrap_or(true)
        })
        .cloned()
        .collect();
    libraries.extend(child.libraries.clone());
    let mut json = parent.clone();
    json.id = resolved_id.to_string();
    json.jar = Some(vanilla_jar_id.to_string());
    json.inherits_from = None;
    json.version_type = child
        .version_type
        .clone()
        .or_else(|| parent.version_type.clone());
    json.main_class = child
        .main_class
        .clone()
        .or_else(|| parent.main_class.clone());
    json.assets = child.assets.clone().or_else(|| parent.assets.clone());
    json.asset_index = child
        .asset_index
        .clone()
        .or_else(|| parent.asset_index.clone());
    json.downloads = child
        .downloads
        .clone()
        .or_else(|| parent.downloads.clone());
    json.java_version = child
        .java_version
        .clone()
        .or_else(|| parent.java_version.clone());
    json.libraries = libraries;
    json.arguments = merge_arguments(parent.arguments.clone(), child.arguments.clone());
    json.minecraft_arguments = child
        .minecraft_arguments
        .clone()
        .or_else(|| parent.minecraft_arguments.clone());
    json.release_time = child
        .release_time
        .clone()
        .or_else(|| parent.release_time.clone());
    json.time = child.time.clone().or_else(|| parent.time.clone());
    json.compliance_level = child.compliance_level.or(parent.compliance_level);
    json
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_parent() -> VersionJson {
        serde_json::from_value(serde_json::json!({
            "id": "1.21.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "17",
            "assetIndex": { "id": "17", "sha1": "abc", "size": 10, "url": "https://example/index.json" },
            "downloads": { "client": { "sha1": "def", "size": 20, "url": "https://example/client.jar" } },
            "libraries": [ { "name": "com.example:parent:1.0", "downloads": { "artifact": { "path": "com/example/parent/1.0/parent-1.0.jar", "url": "https://libraries.example/parent.jar", "sha1": "111", "size": 1 } } } ],
            "arguments": {
                "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"],
                "game": ["--username", "${auth_player_name}"]
            }
        }))
        .expect("parent json")
    }

    #[test]
    fn merges_child_profile_with_parent() {
        let parent = sample_parent();
        let child: VersionJson = serde_json::from_value(serde_json::json!({
            "id": "fabric-loader-0.16.5-1.21.1",
            "inheritsFrom": "1.21.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": { "game": ["--fabric"] },
            "libraries": [ { "name": "net.fabricmc:fabric-loader:0.16.5", "url": "https://maven.fabricmc.net/" } ]
        }))
        .expect("child json");
        let merged = merge_versions(&parent, &child, "fabric-1.21.1-0.16.5", "1.21.1");
        assert_eq!(merged.id, "fabric-1.21.1-0.16.5");
        assert_eq!(merged.jar.as_deref(), Some("1.21.1"));
        assert!(merged.inherits_from.is_none());
        assert_eq!(merged.main_class.as_deref(), Some("net.fabricmc.loader.impl.launch.knot.KnotClient"));
        assert_eq!(merged.libraries.len(), 2);
        assert_eq!(merged.libraries[1].name, "net.fabricmc:fabric-loader:0.16.5");
        let args = merged.arguments.expect("args");
        assert_eq!(args.jvm.expect("jvm").len(), 3);
        assert_eq!(args.game.expect("game").len(), 3);
        assert_eq!(merged.asset_index.expect("asset index").id, "17");
        assert_eq!(merged.downloads.expect("downloads").client.expect("client").size, Some(20));
    }

    #[test]
    fn merge_prefers_child_library_version() {
        let mut parent = sample_parent();
        parent.libraries.push(
            serde_json::from_value(serde_json::json!({ "name": "org.ow2.asm:asm:9.6" }))
                .expect("parent asm"),
        );
        let child: VersionJson = serde_json::from_value(serde_json::json!({
            "id": "fabric-loader-0.16.5-1.21.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [
                { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" },
                { "name": "org.ow2.asm:asm-tree:9.7.1", "url": "https://maven.fabricmc.net/" }
            ]
        }))
        .expect("child json");
        let merged = merge_versions(&parent, &child, "fabric-1.21.1-0.16.5", "1.21.1");
        let asm_versions: Vec<&str> = merged
            .libraries
            .iter()
            .filter(|library| library.name.starts_with("org.ow2.asm:asm:"))
            .map(|library| library.name.as_str())
            .collect();
        assert_eq!(asm_versions, vec!["org.ow2.asm:asm:9.7.1"]);
        assert!(merged.libraries.iter().any(|l| l.name == "com.example:parent:1.0"));
        assert!(merged.libraries.iter().any(|l| l.name == "org.ow2.asm:asm-tree:9.7.1"));
    }

    #[test]
    fn parses_fabric_style_library_without_downloads() {
        let lib: Library = serde_json::from_value(serde_json::json!({
            "name": "net.fabricmc:intermediary:1.21.1",
            "url": "https://maven.fabricmc.net/"
        }))
        .expect("library");
        assert!(lib.downloads.is_none());
        assert_eq!(lib.url.as_deref(), Some("https://maven.fabricmc.net/"));
    }
}
