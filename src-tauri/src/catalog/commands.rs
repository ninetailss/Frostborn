use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::State;

use crate::catalog::curseforge;
use crate::catalog::install;
use crate::catalog::installed::{self, InstalledFileDto};
use crate::catalog::modpack;
use crate::catalog::modrinth;
use crate::catalog::updates::{self, ModUpdateApplyResult, ModUpdatesResult};
use crate::catalog::{
    CatalogProjectDetails, CatalogSearchResult, CatalogSource, CatalogSourceStatus, CatalogVersion,
    ContentType,
};
use crate::core::instances::{self, InstanceDetailDto, LoaderKind};
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogSearchQuery {
    pub content_type: Option<ContentType>,
    pub query: Option<String>,
    pub instance_id: Option<String>,
    pub source_filter: Option<String>,
    pub offset: Option<u32>,
    pub limit: Option<u32>,
}

fn icon_host_allowed(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    matches!(
        parsed.host_str().unwrap_or_default().to_ascii_lowercase().as_str(),
        "cdn.modrinth.com" | "cdn-raw.modrinth.com" | "media.forgecdn.net" | "media.forgecdn.com"
    )
}

async fn cached_icon(state: &AppState, url: &str) -> Option<String> {
    if !icon_host_allowed(url) {
        return None;
    }
    let digest = Sha256::digest(url.as_bytes());
    let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let cache_path = state.paths.icons_cache_dir.join(format!("{hash}.dataurl"));
    if let Ok(cached) = tokio::fs::read_to_string(&cache_path).await {
        if cached.starts_with("data:image/") {
            return Some(cached);
        }
    }
    let response = state
        .http
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !content_type.starts_with("image/") {
        return None;
    }
    let mut bytes: Vec<u8> = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else {
            return None;
        };
        if bytes.len() + chunk.len() > 512 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return None;
    }
    let data_url = format!("data:{content_type};base64,{}", STANDARD.encode(&bytes));
    if let Some(parent) = cache_path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    // Атомарная запись: параллельное чтение кэша не увидит частичный data URL.
    let cache_path_clone = cache_path.clone();
    let payload = data_url.clone().into_bytes();
    let _ = tokio::task::spawn_blocking(move || {
        crate::core::storage::write_atomic(&cache_path_clone, &payload, false)
    })
    .await;
    Some(data_url)
}

async fn sources_status(state: &AppState) -> Vec<CatalogSourceStatus> {
    let api_key = state.config.read().await.effective_curseforge_api_key();
    let cf = curseforge::check_status(&state.http, &api_key).await;
    vec![
        CatalogSourceStatus {
            source: CatalogSource::Modrinth,
            enabled: true,
            reason: None,
            message: None,
        },
        cf,
    ]
}

#[tauri::command]
pub async fn catalog_sources_status(state: State<'_, AppState>) -> Result<Vec<CatalogSourceStatus>, AppError> {
    Ok(sources_status(&state).await)
}

#[tauri::command]
pub async fn catalog_search(
    query: CatalogSearchQuery,
    state: State<'_, AppState>,
) -> Result<CatalogSearchResult, AppError> {
    let content_type = query.content_type.unwrap_or(ContentType::Mod);
    let text = query.query.unwrap_or_default().trim().to_string();
    let offset = query.offset.unwrap_or(0).min(10_000);
    let limit = query.limit.unwrap_or(20).clamp(1, 50);
    let filter = query
        .source_filter
        .unwrap_or_else(|| "all".to_string())
        .trim()
        .to_ascii_lowercase();

    let (mc_version, loader) = match query.instance_id.as_deref().filter(|id| !id.trim().is_empty()) {
        Some(instance_id) => {
            let instance = instances::load_instance(&state, instance_id).await?;
            let loader = if matches!(content_type, ContentType::Resourcepack | ContentType::Shader) {
                None
            } else {
                Some(instance.loader.kind)
            };
            (Some(instance.minecraft_version), loader)
        }
        None => (None, None),
    };

    let api_key = state.config.read().await.effective_curseforge_api_key();
    let mut statuses = sources_status(&state).await;
    let cf_enabled = statuses
        .iter()
        .find(|status| status.source == CatalogSource::Curseforge)
        .map(|status| status.enabled)
        .unwrap_or(false);
    let want_modrinth = filter != "curseforge";
    let want_cf = filter != "modrinth" && cf_enabled;

    let modrinth_future = async {
        if !want_modrinth {
            return Ok::<Option<(Vec<_>, u64)>, AppError>(None);
        }
        let (items, total) = modrinth::search_projects(
            &state.http,
            content_type,
            &text,
            mc_version.as_deref(),
            loader,
            offset,
            limit,
        )
        .await?;
        Ok(Some((items, total)))
    };
    let cf_future = async {
        if !want_cf {
            return Ok::<Option<(Vec<_>, u64)>, AppError>(None);
        }
        let (items, total) = curseforge::search_projects(
            &state.http,
            &api_key,
            content_type,
            &text,
            mc_version.as_deref(),
            loader,
            offset,
            limit,
        )
        .await?;
        Ok(Some((items, total)))
    };

    let (modrinth_result, cf_result) = tokio::join!(modrinth_future, cf_future);
    let mut items = Vec::new();
    let mut total = 0u64;
    let mut modrinth_failed = false;
    let mut modrinth_network = false;
    let mut cf_failed = false;
    let mut cf_network = false;

    if let Some(status) = statuses.iter_mut().find(|status| status.source == CatalogSource::Modrinth) {
        match modrinth_result {
            Ok(Some((list, count))) => {
                items.extend(list);
                total = total.saturating_add(count);
            }
            Ok(None) => {}
            Err(err) => {
                if filter != "curseforge" {
                    modrinth_failed = true;
                    modrinth_network = err.code() == "NETWORK_ERROR";
                    status.message = Some("Modrinth временно недоступен.".to_string());
                    tracing::warn!(code = err.code(), error = %err, "Ошибка поиска Modrinth");
                }
            }
        }
    }
    if let Some(status) = statuses.iter_mut().find(|status| status.source == CatalogSource::Curseforge) {
        match cf_result {
            Ok(Some((list, count))) => {
                items.extend(list);
                total = total.saturating_add(count);
            }
            Ok(None) => {}
            Err(err) => {
                cf_failed = true;
                cf_network = err.code() == "NETWORK_ERROR";
                status.enabled = false;
                status.reason = Some(err.code().to_string());
                status.message = Some(if cf_network {
                    "CurseForge временно недоступен.".to_string()
                } else {
                    err.to_string()
                });
                tracing::warn!(code = err.code(), error = %err, "Ошибка поиска CurseForge");
            }
        }
    }

    // Если все запрошенные источники упали и ничего не найдено — честная ошибка сети/каталога,
    // а не пустое состояние «Ничего не найдено».
    let modrinth_requested = filter != "curseforge";
    let cf_requested = filter != "modrinth" && cf_enabled;
    let any_requested_failed = (modrinth_requested && modrinth_failed) || (cf_requested && cf_failed);
    if items.is_empty() && total == 0 && any_requested_failed {
        let is_network = (modrinth_requested && modrinth_network) || (cf_requested && cf_network);
        let (code, message) = if is_network {
            (
                "NETWORK_ERROR",
                "Нет подключения к интернету. Проверьте соединение и попробуйте снова.",
            )
        } else {
            (
                "CATALOG_UNAVAILABLE",
                "Не удалось загрузить каталог. Попробуйте ещё раз чуть позже.",
            )
        };
        return Err(AppError::coded(code, message));
    }

    items.sort_by(|a, b| b.downloads.cmp(&a.downloads).then_with(|| a.title.cmp(&b.title)));
    Ok(CatalogSearchResult {
        items,
        total,
        offset,
        limit,
        statuses,
    })
}

#[tauri::command]
pub async fn catalog_get_project(
    source: CatalogSource,
    project_id: String,
    content_type: Option<ContentType>,
    state: State<'_, AppState>,
) -> Result<CatalogProjectDetails, AppError> {
    let project_id = project_id.trim();
    if project_id.is_empty() {
        return Err(AppError::invalid_input("Не указан идентификатор проекта."));
    }
    match source {
        CatalogSource::Modrinth => modrinth::get_project(&state.http, project_id).await,
        CatalogSource::Curseforge => {
            let api_key = state.config.read().await.effective_curseforge_api_key();
            curseforge::get_project(
                &state.http,
                &api_key,
                project_id,
                content_type.unwrap_or(ContentType::Mod),
            )
            .await
        }
    }
}

#[tauri::command]
pub async fn catalog_list_versions(
    source: CatalogSource,
    project_id: String,
    instance_id: Option<String>,
    content_type: Option<ContentType>,
    game_version: Option<String>,
    loader_kind: Option<LoaderKind>,
    state: State<'_, AppState>,
) -> Result<Vec<CatalogVersion>, AppError> {
    let project_id = project_id.trim();
    if project_id.is_empty() {
        return Err(AppError::invalid_input("Не указан идентификатор проекта."));
    }
    let (mc_version, loader) = match instance_id.as_deref().filter(|id| !id.trim().is_empty()) {
        Some(instance_id) => {
            let instance = instances::load_instance(&state, instance_id).await?;
            let loader = if matches!(content_type, Some(ContentType::Resourcepack) | Some(ContentType::Shader)) {
                None
            } else {
                Some(instance.loader.kind)
            };
            (Some(instance.minecraft_version), loader)
        }
        None => {
            let loader = if matches!(content_type, Some(ContentType::Resourcepack) | Some(ContentType::Shader)) {
                None
            } else {
                loader_kind
            };
            (game_version, loader)
        }
    };
    match source {
        CatalogSource::Modrinth => {
            modrinth::list_versions(&state.http, project_id, mc_version.as_deref(), loader).await
        }
        CatalogSource::Curseforge => {
            let api_key = state.config.read().await.effective_curseforge_api_key();
            curseforge::list_files(&state.http, &api_key, project_id, mc_version.as_deref(), loader).await
        }
    }
}

#[tauri::command]
pub async fn catalog_get_icon(
    url: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, AppError> {
    Ok(cached_icon(&state, url.trim()).await)
}

#[tauri::command]
pub async fn catalog_install(
    instance_id: String,
    source: CatalogSource,
    content_type: ContentType,
    project_id: String,
    version_id: Option<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<crate::catalog::CatalogInstallResult, AppError> {
    install::catalog_install(
        &state,
        &instance_id,
        source,
        content_type,
        &project_id,
        version_id,
        task_id,
    )
    .await
}

#[tauri::command]
pub async fn catalog_import_modpack(
    file_path: String,
    name_override: Option<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    modpack::catalog_import_modpack(&state, &file_path, name_override, task_id).await
}

#[tauri::command]
pub async fn catalog_install_modpack(
    source: CatalogSource,
    project_id: String,
    version_id: String,
    name_override: Option<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    modpack::catalog_install_modpack(
        &state,
        source,
        &project_id,
        &version_id,
        name_override,
        task_id,
    )
    .await
}

#[tauri::command]
pub async fn catalog_list_installed(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<InstalledFileDto>, AppError> {
    installed::catalog_list_installed(&state, &instance_id).await
}

#[tauri::command]
pub async fn catalog_set_file_enabled(
    instance_id: String,
    relative_dir: String,
    file_name: String,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<InstalledFileDto, AppError> {
    installed::catalog_set_file_enabled(&state, &instance_id, &relative_dir, &file_name, enabled).await
}

#[tauri::command]
pub async fn catalog_delete_file(
    instance_id: String,
    relative_dir: String,
    file_name: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    installed::catalog_delete_file(&state, &instance_id, &relative_dir, &file_name).await
}

#[tauri::command]
pub async fn catalog_check_mod_updates(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<ModUpdatesResult, AppError> {
    updates::catalog_check_mod_updates(&state, &instance_id).await
}

#[tauri::command]
pub async fn catalog_apply_mod_updates(
    instance_id: String,
    file_names: Vec<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<ModUpdateApplyResult>, AppError> {
    updates::catalog_apply_mod_updates(&state, &instance_id, file_names, task_id).await
}
