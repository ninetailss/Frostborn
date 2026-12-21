use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use uuid::Uuid;

use crate::catalog::{load_content_index, save_content_index};
use crate::core::backups::{self, BackupTrigger};
use crate::core::habits::{self, HabitTrigger};
use crate::core::instances::{self, CreateInstanceInput, Instance, LoaderKind, SourceKind};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::download::{download_jobs, sha1_file_hex, DownloadJob};
use crate::minecraft::loaders;
use crate::minecraft::version::game_dir_for_instance;
use crate::p2p::code::{self, ShareTarget};
use crate::p2p::host::{emit_p2p_status, validate_manifest, P2pFileEntry, P2pManifest, MANAGED_DIRS};
use crate::paths::parse_instance_id;
use crate::state::AppState;

const MANIFEST_MAX_BYTES: u64 = 5 * 1024 * 1024;
const MANIFEST_FETCH_TIMEOUT_SECONDS: u64 = 15;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pProfileDto {
    pub name: String,
    pub minecraft_version: String,
    pub loader_kind: LoaderKind,
    pub loader_version: Option<String>,
    pub suggested_java_major: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pDiffFileDto {
    pub path: String,
    pub size: u64,
    pub sha1: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pPreviewDto {
    pub profile: P2pProfileDto,
    pub share_url: String,
    pub files_total: u32,
    pub files_bytes: u64,
    pub target_instance_id: Option<String>,
    pub target_instance_name: Option<String>,
    pub will_create_new: bool,
    pub missing: Vec<P2pDiffFileDto>,
    pub changed: Vec<P2pDiffFileDto>,
    pub extra: Vec<String>,
    pub download_files: u32,
    pub download_bytes: u64,
    pub skipped_files: u32,
    pub empty_warning: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pJoinResultDto {
    pub instance_id: String,
    pub instance_name: String,
    pub created_new: bool,
    pub downloaded: u32,
    pub removed: u32,
    pub skipped: u32,
    pub bytes_downloaded: u64,
    pub files_total: u32,
}

fn profile_dto(manifest: &P2pManifest) -> P2pProfileDto {
    P2pProfileDto {
        name: manifest.profile.name.clone(),
        minecraft_version: manifest.profile.minecraft_version.clone(),
        loader_kind: manifest.profile.loader.kind,
        loader_version: manifest.profile.loader.version.clone(),
        suggested_java_major: manifest.profile.suggested_java_major,
    }
}

async fn fetch_manifest(state: &AppState, target: &ShareTarget) -> Result<P2pManifest, AppError> {
    let response = state
        .http
        .get(&target.manifest_url)
        .timeout(Duration::from_secs(MANIFEST_FETCH_TIMEOUT_SECONDS))
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "P2P_UNREACHABLE",
                "Не удалось подключиться. Проверьте, что друг ещё раздаёт сборку, и доступность интернета.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "P2P_UNREACHABLE",
            format!(
                "Не удалось получить данные раздачи (ошибка {}). Возможно, раздача остановлена или ссылка устарела.",
                status.as_u16()
            ),
            format!("HTTP {}", status.as_u16()),
        ));
    }
    if let Some(length) = response.content_length() {
        if length > MANIFEST_MAX_BYTES {
            return Err(AppError::coded(
                "P2P_INVALID_MANIFEST",
                "Манифест P2P превышает допустимый размер 5 МиБ.",
            ));
        }
    }
    let mut bytes: Vec<u8> = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|err| {
            AppError::coded_details(
                "P2P_UNREACHABLE",
                "Обрыв соединения при загрузке манифеста P2P.",
                err.to_string(),
            )
        })?;
        if bytes.len() as u64 + chunk.len() as u64 > MANIFEST_MAX_BYTES {
            return Err(AppError::coded(
                "P2P_INVALID_MANIFEST",
                "Манифест P2P превышает допустимый размер 5 МиБ.",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    let manifest: P2pManifest = serde_json::from_slice(&bytes).map_err(|err| {
        AppError::coded_details(
            "P2P_INVALID_MANIFEST",
            "Хост вернул некорректный JSON манифеста P2P.",
            err.to_string(),
        )
    })?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

#[derive(Debug, Clone)]
enum LocalEntry {
    File { size: u64, sha1: String },
    Symlink,
}

fn collect_local_entries_sync(game_dir: &Path) -> Result<Vec<(String, PathBuf, Option<PathBuf>)>, AppError> {
    let mut out = Vec::new();
    fn walk(
        game_dir: &Path,
        current: &Path,
        out: &mut Vec<(String, PathBuf, Option<PathBuf>)>,
    ) {
        let Ok(entries) = fs::read_dir(current) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // symlink_metadata + проверка reparse point: junction Windows не считается symlink в file_type().
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let Ok(relative) = path.strip_prefix(game_dir) else {
                continue;
            };
            let rel_string = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if storage::is_symlink_or_reparse(&meta) {
                out.push((rel_string, path, None));
            } else if meta.is_dir() {
                walk(game_dir, &path, out);
            } else if meta.is_file() {
                out.push((rel_string, path.clone(), Some(path)));
            }
        }
    }
    for dir_name in MANAGED_DIRS {
        let dir_path = game_dir.join(dir_name);
        let Ok(meta) = fs::symlink_metadata(&dir_path) else {
            continue;
        };
        // Корневые управляемые каталоги не могут быть ссылками/junction — не следуем по ним.
        if storage::is_symlink_or_reparse(&meta) || !meta.is_dir() {
            continue;
        }
        walk(game_dir, &dir_path, &mut out);
    }
    Ok(out)
}

async fn scan_local_managed(
    game_dir: &Path,
    reporter: Option<&TaskReporter>,
) -> Result<HashMap<String, LocalEntry>, AppError> {
    let game_dir_owned = game_dir.to_path_buf();
    let raw = tokio::task::spawn_blocking(move || collect_local_entries_sync(&game_dir_owned))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка сканирования файлов сборки: {err}")))??;
    let mut map = HashMap::new();
    for (rel, _path, file_path) in raw {
        if let Some(file_path) = file_path {
            if let Some(rep) = reporter {
                rep.check_cancelled()?;
            }
            let sha1 = sha1_file_hex(&file_path).await?;
            let size = fs::metadata(&file_path).map(|meta| meta.len()).unwrap_or(0);
            map.insert(
                rel,
                LocalEntry::File {
                    size,
                    sha1: sha1.to_ascii_lowercase(),
                },
            );
        } else {
            if let Some(rep) = reporter {
                rep.check_cancelled()?;
            }
            map.insert(rel, LocalEntry::Symlink);
        }
    }
    Ok(map)
}

struct DiffResult {
    missing: Vec<P2pFileEntry>,
    changed: Vec<P2pFileEntry>,
    extra: Vec<String>,
    skipped: u32,
}

fn compute_diff(manifest: &P2pManifest, local: &HashMap<String, LocalEntry>) -> DiffResult {
    let manifest_paths: HashSet<&str> = manifest.files.iter().map(|file| file.path.as_str()).collect();
    let mut missing = Vec::new();
    let mut changed = Vec::new();
    let mut skipped = 0u32;
    for file in &manifest.files {
        match local.get(&file.path) {
            Some(LocalEntry::File { size, sha1 }) if *size == file.size && *sha1 == file.sha1 => {
                skipped += 1;
            }
            Some(LocalEntry::File { .. }) | Some(LocalEntry::Symlink) => changed.push(file.clone()),
            None => missing.push(file.clone()),
        }
    }
    let mut extra: Vec<String> = local
        .keys()
        .filter(|path| !manifest_paths.contains(path.as_str()))
        .cloned()
        .collect();
    extra.sort();
    DiffResult {
        missing,
        changed,
        extra,
        skipped,
    }
}

fn compatibility_error(instance: &Instance, manifest: &P2pManifest) -> Option<String> {
    if instance.minecraft_version != manifest.profile.minecraft_version
        || instance.loader.kind != manifest.profile.loader.kind
    {
        let expected_loader = serde_json::to_value(manifest.profile.loader.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        let actual_loader = serde_json::to_value(instance.loader.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        return Some(format!(
            "Целевая сборка «{}» несовместима с раздачей: требуется Minecraft {} ({expected_loader}), а сборка использует Minecraft {} ({actual_loader}). Создайте новую сборку для этой раздачи.",
            instance.name, manifest.profile.minecraft_version, instance.minecraft_version
        ));
    }
    None
}

fn sanitize_manifest_instance_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    let mut truncated: String = trimmed.chars().take(48).collect();
    while truncated.ends_with('.') || truncated.ends_with(' ') {
        truncated.pop();
    }
    if truncated.is_empty() || truncated == "." || truncated == ".." {
        "P2P Сборка".to_string()
    } else {
        truncated
    }
}

pub async fn p2p_preview_join(
    state: &AppState,
    code: String,
    target_instance_id: Option<String>,
) -> Result<P2pPreviewDto, AppError> {
    let target = code::parse_share_input(&code)?;
    let manifest = fetch_manifest(state, &target).await?;
    let files_total = manifest.files.len() as u32;
    let files_bytes: u64 = manifest.files.iter().map(|file| file.size).sum();
    let empty_warning = manifest.files.is_empty();

    let target_id = target_instance_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let (missing, changed, extra, skipped, target_name, will_create_new) = match target_id {
        Some(id) => {
            let _ = parse_instance_id(id)?;
            let instance = instances::load_instance(state, id).await?;
            if let Some(message) = compatibility_error(&instance, &manifest) {
                return Err(AppError::invalid_input(message));
            }
            let game_dir = game_dir_for_instance(&state.paths, id)?;
            let local = scan_local_managed(&game_dir, None).await?;
            let diff = compute_diff(&manifest, &local);
            let missing_dto = diff.missing.iter().cloned().map(dto_from_file).collect();
            let changed_dto = diff.changed.iter().cloned().map(dto_from_file).collect();
            (
                missing_dto,
                changed_dto,
                diff.extra,
                diff.skipped,
                Some(instance.name),
                false,
            )
        }
        None => {
            let all: Vec<P2pDiffFileDto> = manifest.files.iter().cloned().map(dto_from_file).collect();
            (all, Vec::new(), Vec::new(), 0, None, true)
        }
    };
    let download_files = (missing.len() + changed.len()) as u32;
    let download_bytes = missing
        .iter()
        .chain(changed.iter())
        .map(|file| file.size)
        .sum::<u64>();
    let dto = P2pPreviewDto {
        profile: profile_dto(&manifest),
        share_url: target.share_url.clone(),
        files_total,
        files_bytes,
        target_instance_id: target_id.map(str::to_string),
        target_instance_name: target_name,
        will_create_new,
        missing,
        changed,
        extra,
        download_files,
        download_bytes,
        skipped_files: skipped,
        empty_warning,
    };
    let status = state.p2p_hub.set_client_status(
        "preview",
        Some(&format!(
            "Манифест получен: файлов {}, к загрузке {}",
            dto.files_total, dto.download_files
        )),
        None,
    );
    emit_p2p_status(
        &state.events,
        "client",
        "preview",
        None,
        Some(&target.share_url),
        None,
        None,
        None,
        status.message.as_deref(),
    );
    Ok(dto)
}

fn dto_from_file(file: P2pFileEntry) -> P2pDiffFileDto {
    P2pDiffFileDto {
        path: file.path,
        size: file.size,
        sha1: file.sha1,
    }
}

fn p2p_staging_dir(game_dir: &Path, task_id: &str) -> PathBuf {
    let cleaned: String = task_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(40)
        .collect();
    let suffix = if cleaned.is_empty() {
        Uuid::new_v4().simple().to_string()
    } else {
        format!("{cleaned}-{}", &Uuid::new_v4().simple().to_string()[..8])
    };
    game_dir
        .join(".frostborn")
        .join(format!("p2p-staging-{suffix}"))
}

/// Чистит опустевшие подкаталоги только внутри управляемых каталогов (сами корни сохраняются).
fn cleanup_managed_empty_dirs(game_dir: &Path) {
    for dir_name in MANAGED_DIRS {
        cleanup_empty_dirs_sync(&game_dir.join(dir_name), true);
    }
}

fn cleanup_empty_dirs_sync(dir: &Path, keep_root: bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }
        let child = entry.path();
        cleanup_empty_dirs_sync(&child, false);
        if !keep_root {
            if let Ok(mut remaining) = fs::read_dir(&child) {
                if remaining.next().is_none() {
                    let _ = fs::remove_dir(&child);
                }
            }
        }
    }
    if !keep_root {
        if let Ok(mut remaining) = fs::read_dir(dir) {
            if remaining.next().is_none() {
                let _ = fs::remove_dir(dir);
            }
        }
    }
}

async fn persist_p2p_source(
    state: &AppState,
    instance_id: &str,
    manifest: &P2pManifest,
) -> Result<(), AppError> {
    let instance_path = state.paths.instance_dir(instance_id)?.join("instance.json");
    let bytes = tokio::fs::read(&instance_path).await.map_err(|err| {
        AppError::storage_io("Не удалось прочитать instance.json P2P-сборки.", Some(err.to_string()))
    })?;
    let mut instance: Instance = serde_json::from_slice(&bytes).map_err(|err| {
        AppError::storage_io("instance.json P2P-сборки повреждён.", Some(err.to_string()))
    })?;
    instance.source = crate::core::instances::InstanceSource {
        kind: SourceKind::P2p,
        details: Some(serde_json::json!({
            "profile": {
                "name": manifest.profile.name,
                "minecraft_version": manifest.profile.minecraft_version,
                "loader_kind": manifest.profile.loader.kind,
                "loader_version": manifest.profile.loader.version,
            },
            "joinedAt": now_rfc3339(),
            "files": manifest.files.len(),
        })),
    };
    instance.updated_at = now_rfc3339();
    storage::write_json(&instance_path, &instance, false).map_err(|err| {
        AppError::storage_io("Не удалось сохранить метаданные P2P-сборки.", Some(err.to_string()))
    })
}

fn join_error(message: impl Into<String>, code: &'static str, details: impl Into<String>) -> AppError {
    AppError::coded_details("P2P_SYNC_FAILED", message, format!("{code}: {}", details.into()))
}

pub async fn p2p_join(
    state: &AppState,
    code: String,
    target_instance_id: Option<String>,
    task_id: Option<String>,
) -> Result<P2pJoinResultDto, AppError> {
    let (task_id, reporter) = begin_task(state, task_id, "p2p", "P2P-синхронизация")?;
    let result = async {
        reporter.set_stage("preview", Some("Получение манифеста хоста…"));
        let target = code::parse_share_input(&code)?;
        let manifest = fetch_manifest(state, &target).await?;
        reporter.check_cancelled()?;

        let target_id = target_instance_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);

        let mut created_new = false;
        let (instance_id, instance_name) = if let Some(existing_id) = target_id {
            let _ = parse_instance_id(&existing_id)?;
            let existing = instances::load_instance(state, &existing_id).await?;
            if let Some(message) = compatibility_error(&existing, &manifest) {
                return Err(AppError::invalid_input(message));
            }
            (existing.id, existing.name)
        } else {
            let name = instances::validate_instance_name(&sanitize_manifest_instance_name(
                &manifest.profile.name,
            ))?;
            let mut loader_version = manifest.profile.loader.version.clone();
            if manifest.profile.loader.kind != LoaderKind::Vanilla && loader_version.is_none() {
                let list = loaders::list_loader_versions(
                    state,
                    manifest.profile.loader.kind,
                    &manifest.profile.minecraft_version,
                )
                .await?;
                loader_version = list.versions.first().map(|item| item.version.clone());
                if loader_version.is_none() {
                    return Err(AppError::coded(
                        "LOADER_NOT_FOUND",
                        format!(
                            "Не найдено доступных версий загрузчика для Minecraft {}.",
                            manifest.profile.minecraft_version
                        ),
                    ));
                }
            }
            reporter.set_stage("loader", Some("Создание новой P2P-сборки и установка загрузчика…"));
            let created = instances::create_instance(
                state,
                CreateInstanceInput {
                    name,
                    minecraft_version: manifest.profile.minecraft_version.clone(),
                    loader_kind: Some(manifest.profile.loader.kind),
                    loader_version,
                    task_id: None,
                },
            )
            .await?;
            created_new = true;
            (created.instance.id, created.instance.name)
        };
        let uuid = parse_instance_id(&instance_id)?;

        let sync_result: Result<P2pJoinResultDto, AppError> = async {
            let _guard = state.try_lock_instance(&uuid)?;
            let mut instance = instances::load_instance(state, &instance_id).await?;
            // Загрузчик обновляем под той же блокировкой сборки и в рамках общей задачи синхронизации.
            if manifest.profile.loader.kind != LoaderKind::Vanilla {
                if let Some(required_version) = &manifest.profile.loader.version {
                    let needs_update = instance.loader.kind != manifest.profile.loader.kind
                        || instance.loader.version.as_deref() != Some(required_version.as_str())
                        || instance.loader.resolved_version_id.is_none();
                    if needs_update {
                        reporter.set_stage("loader", Some("Обновление версии загрузчика…"));
                        instance = loaders::install_loader_into_instance(
                            state,
                            &instance,
                            manifest.profile.loader.kind,
                            required_version,
                            &reporter,
                        )
                        .await?;
                    }
                }
            }
            let game_dir = game_dir_for_instance(&state.paths, &instance_id)?;
            reporter.check_cancelled()?;

            reporter.set_stage("backup", Some("Резервное копирование миров перед синхронизацией…"));
            backups::auto_backup_for_operation(
                state,
                &instance,
                BackupTrigger::BeforeSync,
                Some(reporter.as_ref()),
            )
            .await?;

            reporter.set_stage("diff", Some("Сравнение файлов сборки (SHA-1)…"));
            let local = scan_local_managed(&game_dir, Some(reporter.as_ref())).await?;
            let diff = compute_diff(&manifest, &local);
            let downloads: Vec<P2pFileEntry> = diff
                .missing
                .iter()
                .chain(diff.changed.iter())
                .cloned()
                .collect();
            let bytes_downloaded: u64 = downloads.iter().map(|file| file.size).sum();

            let staging_dir = p2p_staging_dir(&game_dir, &task_id);
            let mut staging_ready = false;
            if !downloads.is_empty() {
                reporter.set_stage("downloading", Some("Скачивание файлов сборки…"));
                let mut jobs = Vec::with_capacity(downloads.len());
                for file in &downloads {
                    let relative_path = crate::catalog::validate_game_relative_path(
                        &file.path,
                        "P2P_INVALID_MANIFEST",
                    )?;
                    jobs.push(DownloadJob {
                        url: code::file_url(&target, &file.path),
                        destination: staging_dir.join(&relative_path),
                        sha1: Some(file.sha1.clone()),
                        sha256: None,
                        sha512: None,
                        size: Some(file.size),
                        label: Some(file.path.clone()),
                        api_key: None,
                    });
                }
                if let Err(err) = download_jobs(&state.http, &reporter, jobs, 4).await {
                    let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                    if err.code() == "TASK_CANCELLED" {
                        return Err(err);
                    }
                    let details = err
                        .details()
                        .map(|d| format!("{}: {d}", err.code()))
                        .unwrap_or_else(|| err.code().to_string());
                    return Err(join_error(
                        format!("Не удалось скачать файлы сборки: {err}"),
                        err.code(),
                        details,
                    ));
                }
                staging_ready = true;
            }
            if let Err(err) = reporter.check_cancelled() {
                if staging_ready {
                    let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                }
                return Err(err);
            }

            reporter.set_stage("applying", Some("Применение синхронизированных файлов…"));
            // Фаза применения неделима (как восстановление мира): отмена проверяется только до неё,
            // чтобы не оставить сборку в частично синхронизированном состоянии.
            for dir_name in MANAGED_DIRS {
                let dir_path = game_dir.join(dir_name);
                if let Ok(meta) = fs::symlink_metadata(&dir_path) {
                    if storage::is_symlink_or_reparse(&meta) || !meta.is_dir() {
                        let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                        return Err(join_error(
                            format!(
                                "Каталог {dir_name} является ссылкой или файлом — синхронизация остановлена."
                            ),
                            "P2P_SYNC_FAILED",
                            dir_name.to_string(),
                        ));
                    }
                }
            }
            let apply_result: Result<u32, AppError> = async {
                // 1. Удаляем лишние файлы и символические ссылки в управляемых каталогах.
                let mut removed_count = 0u32;
                for extra_path in &diff.extra {
                    let mut relative = PathBuf::new();
                    for part in extra_path.split('/') {
                        if part.is_empty() || part == "." || part == ".." {
                            return Err(join_error(
                                "Обнаружен недопустимый путь лишнего файла при синхронизации.",
                                "P2P_SYNC_FAILED",
                                extra_path.clone(),
                            ));
                        }
                        relative.push(part);
                    }
                    let path = game_dir.join(&relative);
                    if !path.starts_with(&game_dir) || path == game_dir {
                        return Err(join_error(
                            "Обнаружен недопустимый путь лишнего файла при синхронизации.",
                            "P2P_SYNC_FAILED",
                            extra_path.clone(),
                        ));
                    }
                    match fs::symlink_metadata(&path) {
                        Ok(meta) => {
                            let is_link = storage::is_symlink_or_reparse(&meta);
                            let is_dir = meta.is_dir();
                            if is_dir && !is_link {
                                // Реальный каталог не должен попадать в список extra (там только файлы и ссылки).
                                continue;
                            }
                            let removal = if is_dir {
                                fs::remove_dir(&path)
                            } else {
                                fs::remove_file(&path)
                            };
                            removal.map_err(|err| {
                                join_error(
                                    format!("Не удалось удалить лишний файл {extra_path}: {err}"),
                                    "P2P_SYNC_FAILED",
                                    extra_path.clone(),
                                )
                            })?;
                            removed_count += 1;
                        }
                        Err(_) => continue,
                    }
                }
                cleanup_managed_empty_dirs(&game_dir);

                // 2. Переносим проверенные staging-файлы в целевые пути.
                for file in &downloads {
                    let relative_path = crate::catalog::validate_game_relative_path(
                        &file.path,
                        "P2P_INVALID_MANIFEST",
                    )?;
                    let source = staging_dir.join(&relative_path);
                    let dest = game_dir.join(&relative_path);
                    if let Some(parent) = dest.parent() {
                        tokio::fs::create_dir_all(parent).await.map_err(|err| {
                            join_error(
                                format!("Не удалось создать каталог для {}: {err}", file.path),
                                "P2P_SYNC_FAILED",
                                file.path.clone(),
                            )
                        })?;
                    }
                    match tokio::fs::symlink_metadata(&dest).await {
                        // Ссылка/junction удаляется как ссылка, не затрагивая цель.
                        Ok(meta) if storage::is_symlink_or_reparse(&meta) => {
                            if meta.is_dir() {
                                let _ = tokio::fs::remove_dir(&dest).await;
                            } else {
                                let _ = tokio::fs::remove_file(&dest).await;
                            }
                        }
                        Ok(meta) if meta.is_dir() => {
                            tokio::fs::remove_dir_all(&dest).await.map_err(|err| {
                                join_error(
                                    format!("Не удалось подготовить путь {}: {err}", file.path),
                                    "P2P_SYNC_FAILED",
                                    file.path.clone(),
                                )
                            })?;
                        }
                        Ok(_) => {
                            let _ = tokio::fs::remove_file(&dest).await;
                        }
                        Err(_) => {}
                    }
                    tokio::fs::rename(&source, &dest).await.map_err(|err| {
                        join_error(
                            format!("Не удалось применить файл {}: {err}", file.path),
                            "P2P_SYNC_FAILED",
                            file.path.clone(),
                        )
                    })?;
                }
                cleanup_managed_empty_dirs(&game_dir);
                Ok(removed_count)
            }
            .await;
            // Staging удаляется при любом исходе фазы применения.
            let _ = tokio::fs::remove_dir_all(&staging_dir).await;
            let removed_count = apply_result?;

            // 3. Обновляем content-index.json: удаляем записи вне манифеста и устаревшие для скачанных файлов.
            let manifest_paths: HashSet<String> = manifest.files.iter().map(|file| file.path.clone()).collect();
            let downloaded_paths: HashSet<String> = downloads.iter().map(|file| file.path.clone()).collect();
            let mut index = load_content_index(&game_dir);
            let before_len = index.len();
            index.retain(|entry| {
                let full = format!("{}/{}", entry.relative_dir, entry.file_name);
                manifest_paths.contains(&full) && !downloaded_paths.contains(&full)
            });
            if index.len() != before_len || !downloads.is_empty() || !diff.extra.is_empty() {
                save_content_index(&game_dir, &index)?;
            }

            if created_new {
                persist_p2p_source(state, &instance_id, &manifest).await?;
                reporter.set_stage("habits", Some("Применение «Моих привычек»…"));
                habits::apply_for_new_game_dir(state, &game_dir, HabitTrigger::Create).await?;
            }

            state.data_changed(entities::MODS, Some(&instance_id));
            state.data_changed(entities::INSTANCES, Some(&instance_id));
            let summary = P2pJoinResultDto {
                instance_id: instance_id.clone(),
                instance_name: instance_name.clone(),
                created_new,
                downloaded: downloads.len() as u32,
                removed: removed_count,
                skipped: diff.skipped,
                bytes_downloaded,
                files_total: manifest.files.len() as u32,
            };
            let message = format!(
                "Синхронизировано: скачано {}, удалено {}, пропущено {}.",
                summary.downloaded, summary.removed, summary.skipped
            );
            let status = state
                .p2p_hub
                .set_client_status("done", Some(&message), None);
            emit_p2p_status(
                &state.events,
                "client",
                "done",
                None,
                Some(&target.share_url),
                None,
                None,
                None,
                status.message.as_deref(),
            );
            Ok(summary)
        }
        .await;

        if let Err(err) = &sync_result {
            if created_new {
                let _ = instances::delete_instance(state, &instance_id).await;
                state.data_changed(entities::INSTANCES, None);
            }
            let _ = err;
        }
        sync_result
    }
    .await;

    match &result {
        Ok(summary) => reporter.finish_ok(Some(&format!(
            "Синхронизация завершена: файлов {}, скачано {}.",
            summary.files_total, summary.downloaded
        ))),
        Err(err) => {
            if err.code() == "TASK_CANCELLED" {
                reporter.finish_cancelled();
                let status = state.p2p_hub.set_client_status(
                    "cancelled",
                    Some("Синхронизация отменена."),
                    None,
                );
                emit_p2p_status(
                    &state.events,
                    "client",
                    "cancelled",
                    None,
                    None,
                    None,
                    None,
                    None,
                    status.message.as_deref(),
                );
            } else {
                reporter.finish_error(&err.to_string());
                let status = state
                    .p2p_hub
                    .set_client_status("error", None, Some(&err.to_string()));
                emit_p2p_status(
                    &state.events,
                    "client",
                    "error",
                    None,
                    None,
                    None,
                    None,
                    Some(&err.to_string()),
                    status.message.as_deref(),
                );
            }
        }
    }
    state.finish_task(&task_id);
    result
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
