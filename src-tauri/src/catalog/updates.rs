use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::catalog::curseforge;
use crate::catalog::install::{
    install_targets, precheck_conflicts, resolve_required_dependencies, staging_dir_for, ResolvedTarget,
};
use crate::catalog::modrinth;
use crate::catalog::{
    find_index_entry, load_content_index, loader_slug, sanitize_download_filename, CatalogSource,
    CatalogVersion, ContentType,
};
use crate::core::instances::{self, Instance};
use crate::core::progress::begin_task;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::download::sha1_file_hex;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdate {
    /// Текущее локальное имя файла (включая `.disabled`, если мод отключён).
    pub file_name: String,
    pub project_title: String,
    pub current_version: String,
    pub latest_version: String,
    pub source: CatalogSource,
    pub download_url: Option<String>,
    pub file_name_new: String,
    pub sha1: Option<String>,
    pub sha512: Option<String>,
    pub size: Option<u64>,
    pub version_id: String,
    pub project_id: String,
    pub version_number: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdatesResult {
    pub updates: Vec<ModUpdate>,
    pub checked: u32,
    pub unknown: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateApplyResult {
    pub file_name: String,
    pub success: bool,
    pub new_file_name: Option<String>,
    pub error: Option<String>,
}

struct UpdateCandidate {
    update: ModUpdate,
    latest: CatalogVersion,
}

fn local_mod_files_sync(mods_dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    let Ok(entries) = fs::read_dir(mods_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            if !file_type.is_file() || file_type.is_symlink() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".jar") || name.ends_with(".jar.disabled") {
                Some((name, entry.path()))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    files
}

fn is_newer_cf(candidate: &CatalogVersion, current: &CatalogVersion) -> bool {
    let cand_date = candidate.date_published.as_deref().unwrap_or("");
    let cur_date = current.date_published.as_deref().unwrap_or("");
    if cand_date != cur_date {
        return cand_date > cur_date;
    }
    let to_num = |id: &str| id.parse::<u64>().unwrap_or(0);
    to_num(&candidate.id) > to_num(&current.id)
}

async fn project_title(
    state: &AppState,
    source: CatalogSource,
    project_id: &str,
    api_key: &str,
    cache: &mut HashMap<String, String>,
    fallback: &str,
) -> String {
    let key = format!("{}:{project_id}", source.as_str());
    if let Some(title) = cache.get(&key) {
        return title.clone();
    }
    let title = match source {
        CatalogSource::Modrinth => modrinth::get_project(&state.http, project_id)
            .await
            .ok()
            .map(|project| project.summary.title),
        CatalogSource::Curseforge => {
            if api_key.trim().is_empty() {
                None
            } else {
                curseforge::get_project(&state.http, api_key, project_id, ContentType::Mod)
                    .await
                    .ok()
                    .map(|project| project.summary.title)
            }
        }
    }
    .unwrap_or_else(|| fallback.to_string());
    cache.insert(key, title.clone());
    title
}

async fn check_updates_internal(
    state: &AppState,
    instance: &Instance,
    game_dir: &Path,
    api_key: &str,
) -> Result<(Vec<UpdateCandidate>, u32, u32), AppError> {
    let mods_dir = game_dir.join("mods");
    let mods_path = mods_dir.clone();
    let local_files = tokio::task::spawn_blocking(move || local_mod_files_sync(&mods_path))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка чтения папки mods: {err}")))?;
    if local_files.is_empty() {
        return Ok((Vec::new(), 0, 0));
    }
    let mut local: Vec<(String, String, std::path::PathBuf)> = Vec::new();
    for (name, path) in local_files {
        let hash = sha1_file_hex(&path).await?;
        local.push((name, hash.to_ascii_lowercase(), path));
    }
    let checked = local.len() as u32;
    let unique_hashes: Vec<String> = local
        .iter()
        .map(|(_, hash, _)| hash.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    // Сбой Modrinth API не должен ломать проверку обновлений CurseForge-модов из content-index:
    // при ошибке просто пропускаем Modrinth-часть.
    let (current_map, update_map) = if unique_hashes.is_empty() {
        (HashMap::new(), HashMap::new())
    } else {
        let current = modrinth::version_files_current(&state.http, &unique_hashes)
            .await
            .unwrap_or_default();
        let loaders: Vec<String> = loader_slug(instance.loader.kind)
            .map(|slug| vec![slug.to_string()])
            .unwrap_or_default();
        let game_versions = vec![instance.minecraft_version.clone()];
        let update = modrinth::version_files_update(
            &state.http,
            &unique_hashes,
            &loaders,
            &game_versions,
        )
        .await
        .unwrap_or_default();
        (current, update)
    };
    let index = load_content_index(game_dir);

    let mut title_cache: HashMap<String, String> = HashMap::new();
    let mut candidates: Vec<UpdateCandidate> = Vec::new();
    let mut unknown = 0u32;

    for (file_name, hash, _path) in &local {
        let enabled = !file_name.ends_with(".jar.disabled");
        let mut modrinth_known = false;
        let mut handled = false;

        if let Some(new_version) = update_map.get(hash) {
            modrinth_known = true;
            let current_version_id = current_map.get(hash).map(|v| v.id.as_str());
            if current_version_id != Some(new_version.id.as_str()) {
                let current_version = current_map
                    .get(hash)
                    .map(|v| v.version_number.clone())
                    .or_else(|| {
                        find_index_entry(&index, "mods", file_name).map(|e| e.version_number.clone())
                    })
                    .unwrap_or_else(|| "установленная".to_string());
                let Ok(new_raw) = sanitize_download_filename(&new_version.file.filename) else {
                    continue;
                };
                let title = project_title(
                    state,
                    CatalogSource::Modrinth,
                    &new_version.project_id,
                    api_key,
                    &mut title_cache,
                    &file_name,
                )
                .await;
                let update = ModUpdate {
                    file_name: file_name.clone(),
                    project_title: title,
                    current_version,
                    latest_version: new_version.version_number.clone(),
                    source: CatalogSource::Modrinth,
                    download_url: Some(new_version.file.url.clone()),
                    file_name_new: new_raw,
                    sha1: new_version.file.sha1.clone(),
                    sha512: new_version.file.sha512.clone(),
                    size: new_version.file.size,
                    version_id: new_version.id.clone(),
                    project_id: new_version.project_id.clone(),
                    version_number: new_version.version_number.clone(),
                    enabled,
                };
                candidates.push(UpdateCandidate {
                    update,
                    latest: new_version.clone(),
                });
                handled = true;
            } else {
                handled = true;
            }
        } else if current_map.contains_key(hash) {
            modrinth_known = true;
            handled = true;
        }

        if handled {
            continue;
        }

        // Проверка обновлений CurseForge по сохранённому content-index.
        let cf_entry = find_index_entry(&index, "mods", file_name).filter(|entry| {
            entry.source == CatalogSource::Curseforge && !entry.project_id.trim().is_empty()
        });
        if let Some(entry) = cf_entry {
            if api_key.trim().is_empty() {
                continue;
            }
            let current_file = match curseforge::get_file(
                &state.http,
                api_key,
                &entry.project_id,
                &entry.version_id,
            )
            .await
            {
                Ok(file) => file,
                Err(_) => continue,
            };
            let files = match curseforge::list_files(
                &state.http,
                api_key,
                &entry.project_id,
                Some(&instance.minecraft_version),
                Some(instance.loader.kind),
            )
            .await
            {
                Ok(files) => files,
                Err(_) => continue,
            };
            let mut newer: Vec<CatalogVersion> = files
                .into_iter()
                .filter(|file| is_newer_cf(file, &current_file))
                .collect();
            newer.sort_by(|a, b| {
                b.date_published
                    .cmp(&a.date_published)
                    .then_with(|| {
                        b.id.parse::<u64>()
                            .unwrap_or(0)
                            .cmp(&a.id.parse::<u64>().unwrap_or(0))
                    })
            });
            if let Some(latest) = newer.into_iter().next() {
                let Ok(new_raw) = sanitize_download_filename(&latest.file.filename) else {
                    continue;
                };
                let title = project_title(
                    state,
                    CatalogSource::Curseforge,
                    &entry.project_id,
                    api_key,
                    &mut title_cache,
                    file_name,
                )
                .await;
                let update = ModUpdate {
                    file_name: file_name.clone(),
                    project_title: title,
                    current_version: entry.version_number.clone(),
                    latest_version: latest.version_number.clone(),
                    source: CatalogSource::Curseforge,
                    download_url: Some(latest.file.url.clone()),
                    file_name_new: new_raw,
                    sha1: latest.file.sha1.clone(),
                    sha512: latest.file.sha512.clone(),
                    size: latest.file.size,
                    version_id: latest.id.clone(),
                    project_id: entry.project_id.clone(),
                    version_number: latest.version_number.clone(),
                    enabled,
                };
                candidates.push(UpdateCandidate {
                    update,
                    latest,
                });
            }
            continue;
        }

        if !modrinth_known {
            unknown += 1;
        }
    }

    candidates.sort_by(|a, b| {
        a.update
            .file_name
            .to_lowercase()
            .cmp(&b.update.file_name.to_lowercase())
    });
    Ok((candidates, checked, unknown))
}

pub async fn catalog_check_mod_updates(
    state: &AppState,
    instance_id: &str,
) -> Result<ModUpdatesResult, AppError> {
    let instance = instances::load_instance(state, instance_id).await?;
    let game_dir = game_dir_for_instance(&state.paths, instance_id)?;
    let api_key = state.config.read().await.effective_curseforge_api_key();
    let (candidates, checked, unknown) =
        check_updates_internal(state, &instance, &game_dir, &api_key).await?;
    Ok(ModUpdatesResult {
        updates: candidates.into_iter().map(|candidate| candidate.update).collect(),
        checked,
        unknown,
    })
}

pub async fn catalog_apply_mod_updates(
    state: &AppState,
    instance_id: &str,
    file_names: Vec<String>,
    task_id: Option<String>,
) -> Result<Vec<ModUpdateApplyResult>, AppError> {
    if file_names.is_empty() {
        return Err(AppError::invalid_input("Не выбраны моды для обновления."));
    }
    let uuid = parse_instance_id(instance_id)?;
    let (task_id, reporter) = begin_task(state, task_id, "mod", "Обновление модов")?;
    let result = async {
        let _guard = state.try_lock_instance(&uuid)?;
        let instance = instances::load_instance(state, instance_id).await?;
        let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
        let api_key = state.config.read().await.effective_curseforge_api_key();
        reporter.set_stage("checking", Some("Проверка доступных обновлений…"));
        let (candidates, _, _) =
            check_updates_internal(state, &instance, &game_dir, &api_key).await?;
        let mut by_name: HashMap<String, UpdateCandidate> = candidates
            .into_iter()
            .map(|candidate| (candidate.update.file_name.clone(), candidate))
            .collect();

        reporter.set_totals(file_names.len() as u64, 0);
        let mut results = Vec::new();
        let mut any_success = false;
        for (index_in_batch, local_name) in file_names.iter().enumerate() {
            let Some(candidate) = by_name.remove(local_name) else {
                results.push(ModUpdateApplyResult {
                    file_name: local_name.clone(),
                    success: false,
                    new_file_name: None,
                    error: Some("Обновление для этого файла не найдено (возможно, уже установлено).".to_string()),
                });
                reporter.item_done();
                continue;
            };
            reporter.set_stage(
                "downloading",
                Some(&format!("Обновление: {}…", candidate.update.project_title)),
            );
            let outcome: Result<String, AppError> = async {
                let mut content_index = load_content_index(&game_dir);
                let new_file = sanitize_download_filename(&candidate.latest.file.filename)?;
                let dest_name = if candidate.update.enabled {
                    new_file
                } else {
                    format!("{new_file}.disabled")
                };
                let root = ResolvedTarget {
                    content_type: ContentType::Mod,
                    relative_dir: "mods".to_string(),
                    version: candidate.latest.clone(),
                    dest_file_name: dest_name.clone(),
                    display_title: candidate.update.project_title.clone(),
                    is_dependency: false,
                };
                reporter.set_stage("resolving", Some("Разрешение обязательных зависимостей…"));
                let (dependencies, _skipped) = resolve_required_dependencies(
                    state,
                    &instance,
                    &game_dir,
                    &content_index,
                    &api_key,
                    ContentType::Mod,
                    &candidate.latest,
                )
                .await?;
                let mut all_targets = Vec::with_capacity(1 + dependencies.len());
                all_targets.push(root);
                all_targets.extend(dependencies);
                precheck_conflicts(&game_dir, &content_index, &all_targets)?;
                let staging = staging_dir_for(&game_dir, &format!("upd-{index_in_batch}-{task_id}"));
                install_targets(
                    state,
                    &game_dir,
                    &mut content_index,
                    &all_targets,
                    &reporter,
                    &staging,
                )
                .await?;
                Ok(dest_name)
            }
            .await;
            match outcome {
                Ok(new_name) => {
                    any_success = true;
                    results.push(ModUpdateApplyResult {
                        file_name: local_name.clone(),
                        success: true,
                        new_file_name: Some(new_name),
                        error: None,
                    });
                }
                Err(err) if err.code() == "TASK_CANCELLED" => return Err(err),
                Err(err) => {
                    results.push(ModUpdateApplyResult {
                        file_name: local_name.clone(),
                        success: false,
                        new_file_name: None,
                        error: Some(
                            match err.details() {
                                Some(details) if !details.is_empty() => format!("{} ({details})", err),
                                _ => err.to_string(),
                            },
                        ),
                    });
                }
            }
            reporter.item_done();
        }
        if any_success {
            state.data_changed(entities::MODS, Some(instance_id));
        }
        Ok(results)
    }
    .await;
    match &result {
        Ok(report) => {
            let success_count = report.iter().filter(|item| item.success).count();
            let failed_count = report.len().saturating_sub(success_count);
            if failed_count == 0 {
                reporter.finish_ok(Some(&format!("Обновлено модов: {success_count}.")));
            } else if success_count > 0 {
                reporter.finish_ok(Some(&format!(
                    "Обновлено: {success_count}, с ошибкой: {failed_count}."
                )));
            } else {
                reporter.finish_error("Не удалось применить выбранные обновления.");
            }
        }
        Err(err) => {
            if err.code() == "TASK_CANCELLED" {
                reporter.finish_cancelled();
            } else {
                reporter.finish_error(&err.to_string());
            }
        }
    }
    state.finish_task(&task_id);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: &str, date: &str, filename: &str) -> CatalogVersion {
        CatalogVersion {
            source: CatalogSource::Curseforge,
            project_id: "1".into(),
            id: id.into(),
            name: id.into(),
            version_number: id.into(),
            version_type: "release".into(),
            game_versions: vec!["1.21.1".into()],
            loaders: vec!["fabric".into()],
            date_published: Some(date.into()),
            downloads: 0,
            file: crate::catalog::CatalogVersionFile {
                url: "https://example.invalid/file.jar".into(),
                filename: filename.into(),
                sha1: None,
                sha512: None,
                size: None,
            },
            dependencies: vec![],
        }
    }

    #[test]
    fn compares_cf_versions_by_date_then_id() {
        let current = version("100", "2024-01-01T00:00:00Z", "a.jar");
        assert!(is_newer_cf(&version("101", "2024-02-01T00:00:00Z", "b.jar"), &current));
        assert!(!is_newer_cf(&version("99", "2023-01-01T59:59:59Z", "c.jar"), &current));
        assert!(is_newer_cf(&version("101", "2024-01-01T00:00:00Z", "b.jar"), &current));
        assert!(!is_newer_cf(&version("99", "2024-01-01T00:00:00Z", "b.jar"), &current));
    }

    #[test]
    fn local_mod_scan_accepts_only_jars_and_disabled() {
        let root = std::env::temp_dir().join(format!("frostborn-modscan-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.jar"), b"a").unwrap();
        fs::write(root.join("b.jar.disabled"), b"b").unwrap();
        fs::write(root.join("c.txt"), b"c").unwrap();
        fs::create_dir_all(root.join("dir.jar")).unwrap();
        let files = local_mod_files_sync(&root);
        let names: Vec<String> = files.into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, vec!["a.jar".to_string(), "b.jar.disabled".to_string()]);
        let _ = fs::remove_dir_all(root);
    }
}
