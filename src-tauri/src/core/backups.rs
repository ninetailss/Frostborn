use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::instances::{self, Instance};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::storage;
use crate::core::time::{format_unix_seconds, now_rfc3339};
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

const MAX_RESTORE_ENTRIES: usize = 200_000;
const MAX_RESTORE_BYTES: u64 = 16 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupTrigger {
    Manual,
    BeforeLaunch,
    BeforeSync,
    BeforeRestore,
}

impl BackupTrigger {
    pub fn is_automatic(self) -> bool {
        !matches!(self, BackupTrigger::Manual)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupMeta {
    pub id: String,
    pub world_name: String,
    pub created_at: String,
    pub trigger: BackupTrigger,
    pub file_count: u64,
    pub total_bytes: u64,
    pub instance_id: String,
    pub minecraft_version: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldDto {
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: Option<String>,
    pub backup_count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldBackupDto {
    pub id: String,
    pub world_name: String,
    pub created_at: String,
    pub trigger: BackupTrigger,
    pub file_count: u64,
    pub total_bytes: u64,
    pub instance_id: String,
    pub minecraft_version: String,
}

impl From<BackupMeta> for WorldBackupDto {
    fn from(meta: BackupMeta) -> Self {
        Self {
            id: meta.id,
            world_name: meta.world_name,
            created_at: meta.created_at,
            trigger: meta.trigger,
            file_count: meta.file_count,
            total_bytes: meta.total_bytes,
            instance_id: meta.instance_id,
            minecraft_version: meta.minecraft_version,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReportDto {
    pub world_name: String,
    pub files_restored: u64,
    pub bytes_restored: u64,
    pub pre_restore_backup_id: Option<String>,
}

fn is_safe_world_name(name: &str) -> bool {
    if name.trim().is_empty() || name.len() > 255 || name == "." || name == ".." {
        return false;
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn dir_stats(dir: &Path) -> Result<(u64, u64), AppError> {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let entries = fs::read_dir(dir).map_err(|err| {
        AppError::storage_io("Не удалось прочитать каталог мира.", Some(format!("{}: {err}", dir.display())))
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| AppError::storage_io("Ошибка чтения мира.", Some(err.to_string())))?;
        let file_type = entry.file_type().map_err(|err| {
            AppError::storage_io("Ошибка чтения типа файла мира.", Some(err.to_string()))
        })?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let (sub_files, sub_bytes) = dir_stats(&entry.path())?;
            files += sub_files;
            bytes += sub_bytes;
        } else if file_type.is_file() {
            files += 1;
            bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    Ok((files, bytes))
}

fn newest_mtime(dir: &Path) -> Option<String> {
    let mut newest: Option<std::time::SystemTime> = None;
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
            newest = Some(match newest {
                Some(current) => current.max(modified),
                None => modified,
            });
        }
        if file_type.is_dir() {
            if let Some(child) = newest_mtime(&entry.path()) {
                if let Some(child_secs) = crate::core::time::parse_rfc3339_seconds(&child) {
                    let child_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(child_secs);
                    newest = Some(match newest {
                        Some(current) => current.max(child_time),
                        None => child_time,
                    });
                }
            }
        }
    }
    newest
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| format_unix_seconds(duration.as_secs()))
}

fn list_world_names_sync(saves_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(saves_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            if !file_type.is_dir() || file_type.is_symlink() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(".restore-") || name.starts_with(".old-") {
                return None;
            }
            Some(name)
        })
        .collect();
    names.sort();
    names
}

pub fn has_worlds(saves_dir: &Path) -> bool {
    !list_world_names_sync(saves_dir).is_empty()
}

fn read_backup_metas(backups_dir: &Path) -> Vec<BackupMeta> {
    let Ok(entries) = fs::read_dir(backups_dir) else {
        return Vec::new();
    };
    let mut metas = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        // Идентификатор бэкапа — канонический UUID из имени файла, а не из содержимого JSON:
        // так подменённый `id` не сможет направить retention на чужие файлы.
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(uuid) = Uuid::parse_str(stem) else {
            continue;
        };
        let Ok(mut meta) = storage::read_json::<BackupMeta>(&path) else {
            continue;
        };
        meta.id = uuid.to_string();
        if path.with_extension("zip").is_file() {
            metas.push(meta);
        }
    }
    metas.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
    metas
}

fn read_meta_by_id(backups_dir: &Path, backup_id: &str) -> Result<BackupMeta, AppError> {
    let parsed = Uuid::parse_str(backup_id.trim()).map_err(|_| {
        AppError::coded("BACKUP_NOT_FOUND", "Резервная копия не найдена.")
    })?;
    let canonical = parsed.to_string();
    let meta_path = backups_dir.join(format!("{canonical}.json"));
    if !meta_path.is_file() || !backups_dir.join(format!("{canonical}.zip")).is_file() {
        return Err(AppError::coded("BACKUP_NOT_FOUND", "Резервная копия не найдена."));
    }
    storage::read_json(&meta_path).map_err(|err| {
        AppError::coded_details(
            "BACKUP_INVALID",
            "Метаданные резервной копии повреждены.",
            err.to_string(),
        )
    })
}

fn delete_backup_files(backups_dir: &Path, backup_id: &str) -> Result<(), AppError> {
    let meta_path = backups_dir.join(format!("{backup_id}.json"));
    let zip_path = backups_dir.join(format!("{backup_id}.zip"));
    for path in [zip_path, meta_path] {
        if path.exists() {
            fs::remove_file(&path).map_err(|err| {
                AppError::storage_io(
                    "Не удалось удалить файл резервной копии.",
                    Some(format!("{}: {err}", path.display())),
                )
            })?;
        }
    }
    Ok(())
}

fn apply_retention_sync(
    backups_dir: &Path,
    keep_per_world: u32,
    protected_id: Option<&str>,
) -> Result<(), AppError> {
    let keep = keep_per_world.max(1) as usize;
    let metas = read_backup_metas(backups_dir);
    let mut auto_by_world: std::collections::HashMap<String, Vec<BackupMeta>> = std::collections::HashMap::new();
    for meta in metas {
        if meta.trigger.is_automatic() {
            auto_by_world.entry(meta.world_name.clone()).or_default().push(meta);
        }
    }
    for (_, mut list) in auto_by_world {
        // Сортировка от старых к новым: удаляем самые старые автоматические копии,
        // но никогда не трогаем бэкап, из которого сейчас восстанавливается мир.
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        let mut excess = list.len().saturating_sub(keep);
        for meta in list {
            if excess == 0 {
                break;
            }
            if Some(meta.id.as_str()) == protected_id {
                continue;
            }
            if let Err(err) = delete_backup_files(backups_dir, &meta.id) {
                tracing::warn!(backup_id = %meta.id, error = %err, "Не удалось удалить старый бэкап по retention");
            }
            excess -= 1;
        }
    }
    Ok(())
}

fn collect_world_files(
    root: &Path,
    current: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), AppError> {
    let entries = fs::read_dir(current).map_err(|err| {
        AppError::coded_details(
            "BACKUP_INVALID",
            "Не удалось прочитать файлы мира для резервной копии.",
            format!("{}: {err}", current.display()),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Ошибка чтения файлов мира.", err.to_string())
        })?;
        let file_type = entry.file_type().map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Ошибка чтения типа файла мира.", err.to_string())
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(root).map_err(|_| {
            AppError::coded("BACKUP_INVALID", "Некорректный путь файла мира.")
        })?;
        if current == root && entry.file_name() == "session.lock" {
            continue;
        }
        if file_type.is_dir() {
            collect_world_files(root, &path, out)?;
        } else if file_type.is_file() {
            let rel_string = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel_string, path));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_backup_sync(
    game_dir: &Path,
    backups_dir: &Path,
    instance_id: &str,
    minecraft_version: &str,
    world_name: &str,
    trigger: BackupTrigger,
    keep_per_world: u32,
    protected_id: Option<&str>,
) -> Result<BackupMeta, AppError> {
    if !is_safe_world_name(world_name) {
        return Err(AppError::coded("BACKUP_INVALID", "Некорректное имя мира."));
    }
    let saves_dir = game_dir.join("saves");
    let world_dir = saves_dir.join(world_name);
    if !world_dir.is_dir() {
        return Err(AppError::coded(
            "BACKUP_INVALID",
            format!("Мир «{world_name}» не найден в папке сохранений."),
        ));
    }
    fs::create_dir_all(backups_dir).map_err(|err| {
        AppError::coded_details(
            "BACKUP_INVALID",
            "Не удалось создать каталог резервных копий.",
            err.to_string(),
        )
    })?;

    let mut files = Vec::new();
    collect_world_files(&world_dir, &world_dir, &mut files)?;
    let backup_id = Uuid::new_v4().to_string();
    let zip_final = backups_dir.join(format!("{backup_id}.zip"));
    let zip_part = backups_dir.join(format!("{backup_id}.zip.part"));
    let mut total_bytes = 0u64;

    let write_result: Result<u64, AppError> = (|| {
        let file = File::create(&zip_part).map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Не удалось создать ZIP-архив мира.", err.to_string())
        })?;
        let mut writer = zip::ZipWriter::new(BufWriter::new(file));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (relative, absolute) in &files {
            writer
                .start_file(relative.as_str(), options)
                .map_err(|err| AppError::coded_details("BACKUP_INVALID", "Ошибка записи ZIP-архива мира.", err.to_string()))?;
            let mut source = File::open(absolute).map_err(|err| {
                AppError::coded_details(
                    "BACKUP_INVALID",
                    "Не удалось открыть файл мира для резервной копии.",
                    format!("{}: {err}", absolute.display()),
                )
            })?;
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let read = source.read(&mut buffer).map_err(|err| {
                    AppError::coded_details("BACKUP_INVALID", "Ошибка чтения файла мира.", err.to_string())
                })?;
                if read == 0 {
                    break;
                }
                writer.write_all(&buffer[..read]).map_err(|err| {
                    AppError::coded_details("BACKUP_INVALID", "Ошибка записи файла мира в архив.", err.to_string())
                })?;
                total_bytes += read as u64;
            }
        }
        let mut buffered = writer.finish().map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Не удалось завершить ZIP-архив мира.", err.to_string())
        })?;
        buffered.flush().map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Не удалось сохранить ZIP-архив мира.", err.to_string())
        })?;
        drop(buffered);
        Ok(total_bytes)
    })();

    let total_bytes = match write_result {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = fs::remove_file(&zip_part);
            return Err(err);
        }
    };
    if let Err(err) = fs::rename(&zip_part, &zip_final) {
        let _ = fs::remove_file(&zip_part);
        return Err(AppError::coded_details(
            "BACKUP_INVALID",
            "Не удалось опубликовать ZIP-архив мира.",
            err.to_string(),
        ));
    }
    let meta = BackupMeta {
        id: backup_id.clone(),
        world_name: world_name.to_string(),
        created_at: now_rfc3339(),
        trigger,
        file_count: files.len() as u64,
        total_bytes,
        instance_id: instance_id.to_string(),
        minecraft_version: minecraft_version.to_string(),
    };
    if let Err(err) = storage::write_json(&backups_dir.join(format!("{backup_id}.json")), &meta, false) {
        let _ = fs::remove_file(&zip_final);
        return Err(AppError::coded_details(
            "BACKUP_INVALID",
            "Не удалось сохранить метаданные резервной копии.",
            err.to_string(),
        ));
    }
    if trigger.is_automatic() {
        apply_retention_sync(backups_dir, keep_per_world, protected_id)?;
    }
    Ok(meta)
}

pub async fn list_worlds(state: &AppState, instance_id: &str) -> Result<Vec<WorldDto>, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let game_dir = game_dir_for_instance(&state.paths, instance_id)?;
    let backups_dir = state.paths.backups_dir_for(&uuid.to_string())?;
    let _ = instances::load_instance(state, instance_id).await?;
    tokio::task::spawn_blocking(move || {
        let _ = fs::create_dir_all(&backups_dir);
        let metas = read_backup_metas(&backups_dir);
        let saves_dir = game_dir.join("saves");
        let mut worlds = Vec::new();
        for name in list_world_names_sync(&saves_dir) {
            let world_dir = saves_dir.join(&name);
            let bytes = dir_stats(&world_dir).map(|(_, bytes)| bytes).unwrap_or(0);
            let modified_at = newest_mtime(&world_dir);
            let backup_count = metas.iter().filter(|meta| meta.world_name == name).count() as u32;
            worlds.push(WorldDto {
                name,
                size_bytes: bytes,
                modified_at,
                backup_count,
            });
        }
        worlds.sort_by(|a, b| b.modified_at.cmp(&a.modified_at).then_with(|| a.name.cmp(&b.name)));
        Ok::<Vec<WorldDto>, AppError>(worlds)
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка чтения миров: {err}")))?
}

pub async fn list_world_backups(state: &AppState, instance_id: &str) -> Result<Vec<WorldBackupDto>, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let _ = instances::load_instance(state, instance_id).await?;
    let backups_dir = state.paths.backups_dir_for(&uuid.to_string())?;
    tokio::task::spawn_blocking(move || {
        let _ = fs::create_dir_all(&backups_dir);
        read_backup_metas(&backups_dir)
            .into_iter()
            .map(WorldBackupDto::from)
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка чтения бэкапов: {err}")))
}

pub async fn create_world_backup(
    state: &AppState,
    instance_id: &str,
    world_name: Option<String>,
    task_id: Option<String>,
) -> Result<Vec<WorldBackupDto>, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let (_task_id, reporter) = begin_task(state, task_id, "backup", "Резервное копирование миров")?;
    let result = async {
        let _guard = state.try_lock_instance(&uuid)?;
        let instance = instances::load_instance(state, instance_id).await?;
        let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
        let saves_dir = game_dir.join("saves");
        let targets: Vec<String> = match world_name {
            Some(name) => {
                if !is_safe_world_name(&name) || !saves_dir.join(&name).is_dir() {
                    return Err(AppError::coded(
                        "BACKUP_INVALID",
                        format!("Мир «{name}» не найден в папке сохранений."),
                    ));
                }
                vec![name]
            }
            None => tokio::task::spawn_blocking({
                let saves = saves_dir.clone();
                move || list_world_names_sync(&saves)
            })
            .await
            .map_err(|err| AppError::internal(format!("Ошибка чтения списка миров: {err}")))?,
        };
        if targets.is_empty() {
            reporter.finish_ok(Some("Миров для резервного копирования нет."));
            return Ok(Vec::<WorldBackupDto>::new());
        }
        let keep = state.config.read().await.backups.keep_per_world;
        reporter.set_totals(targets.len() as u64, 0);
        let mut created = Vec::new();
        for world in targets {
            // Отмена задачи проверяется перед каждым следующим миром.
            reporter.check_cancelled()?;
            reporter.set_stage("backup", Some(&format!("Резервная копия мира «{world}»…")));
            let paths = state.paths.clone();
            let instance_id_owned = instance.id.clone();
            let mc_version = instance.minecraft_version.clone();
            let world_clone = world.clone();
            let meta = tokio::task::spawn_blocking(move || {
                let game_dir = game_dir_for_instance(&paths, &instance_id_owned)?;
                let backups_dir = paths.backups_dir_for(&instance_id_owned)?;
                create_backup_sync(
                    &game_dir,
                    &backups_dir,
                    &instance_id_owned,
                    &mc_version,
                    &world_clone,
                    BackupTrigger::Manual,
                    keep,
                    None,
                )
            })
            .await
            .map_err(|err| AppError::internal(format!("Ошибка создания бэкапа: {err}")))??;
            reporter.item_done();
            created.push(WorldBackupDto::from(meta));
        }
        state.data_changed(entities::BACKUPS, Some(instance_id));
        Ok(created)
    }
    .await;
    match &result {
        Ok(_) => {
            if result.as_ref().map(|items| !items.is_empty()).unwrap_or(false) {
                reporter.finish_ok(Some("Резервные копии созданы."));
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
    state.finish_task(&_task_id);
    result
}

/// Автоматический бэкап всех миров перед запуском/синхронизацией.
/// Вызывается при уже занятой блокировке сборки. Ошибка отменяет операцию.
pub async fn auto_backup_for_operation(
    state: &AppState,
    instance: &Instance,
    trigger: BackupTrigger,
    reporter: Option<&TaskReporter>,
) -> Result<u64, AppError> {
    let config = state.config.read().await.backups.clone();
    let enabled = match trigger {
        BackupTrigger::BeforeLaunch => config.before_launch,
        BackupTrigger::BeforeSync => config.before_sync,
        _ => false,
    };
    if !enabled {
        return Ok(0);
    }
    let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
    let saves_dir = game_dir.join("saves");
    let worlds = tokio::task::spawn_blocking(move || list_world_names_sync(&saves_dir))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка чтения списка миров: {err}")))?;
    if worlds.is_empty() {
        return Ok(0);
    }
    if let Some(rep) = reporter {
        rep.set_stage(
            "backup",
            Some(match trigger {
                BackupTrigger::BeforeLaunch => "Резервное копирование миров перед запуском…",
                BackupTrigger::BeforeSync => "Резервное копирование миров перед синхронизацией…",
                _ => "Резервное копирование миров…",
            }),
        );
        rep.set_totals(worlds.len() as u64, 0);
    }
    let mut created = 0u64;
    for world in worlds {
        if let Some(rep) = reporter {
            rep.check_cancelled()?;
        }
        let paths = state.paths.clone();
        let instance_id = instance.id.clone();
        let mc_version = instance.minecraft_version.clone();
        let keep = config.keep_per_world;
        let world_clone = world.clone();
        tokio::task::spawn_blocking(move || {
            let game_dir = game_dir_for_instance(&paths, &instance_id)?;
            let backups_dir = paths.backups_dir_for(&instance_id)?;
            create_backup_sync(
                &game_dir,
                &backups_dir,
                &instance_id,
                &mc_version,
                &world_clone,
                trigger,
                keep,
                None,
            )
        })
        .await
        .map_err(|err| {
            AppError::coded_details(
                "BACKUP_INVALID",
                "Не удалось создать автоматический бэкап мира. Операция отменена.",
                err.to_string(),
            )
        })?
        .map_err(|err| {
            AppError::coded_details(
                "BACKUP_INVALID",
                format!("Не удалось создать автоматический бэкап мира «{world}». Операция отменена: {err}"),
                format!("{}", err.code()),
            )
        })?;
        created += 1;
        if let Some(rep) = reporter {
            rep.item_done();
        }
    }
    state.data_changed(entities::BACKUPS, Some(&instance.id));
    Ok(created)
}

fn validate_zip_entry(entry: &mut zip::read::ZipFile<'_, File>) -> Result<(PathBuf, bool), AppError> {
    let raw_name = entry
        .name()
        .map(|name| name.into_owned())
        .map_err(|err| AppError::coded_details("BACKUP_INVALID", "Ошибка чтения имени файла в ZIP-архиве.", err.to_string()))?;
    if raw_name.contains('\\') || raw_name.contains(':') || raw_name.starts_with('/') || raw_name.contains('\0') {
        return Err(AppError::coded(
            "ARCHIVE_UNSAFE",
            "ZIP-архив бэкапа содержит недопустимый путь.",
        ));
    }
    if let Some(mode) = entry.unix_mode() {
        if (mode & 0o170000) == 0o120000 {
            return Err(AppError::coded(
                "ARCHIVE_UNSAFE",
                "ZIP-архив бэкапа содержит символическую ссылку.",
            ));
        }
    }
    let enclosed = entry.enclosed_name().ok_or_else(|| {
        AppError::coded("ARCHIVE_UNSAFE", "ZIP-архив бэкапа содержит небезопасный путь.")
    })?;
    if enclosed.as_os_str().is_empty() {
        return Err(AppError::coded("ARCHIVE_UNSAFE", "ZIP-архив бэкапа содержит пустой путь."));
    }
    for component in enclosed.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(AppError::coded(
                "ARCHIVE_UNSAFE",
                "ZIP-архив бэкапа содержит абсолютный путь или выход из каталога.",
            ));
        }
    }
    let is_dir = raw_name.ends_with('/') || entry.is_dir();
    Ok((enclosed, is_dir))
}

fn extract_backup_zip(zip_path: &Path, staging: &Path) -> Result<(u64, u64), AppError> {
    let file = File::open(zip_path).map_err(|err| {
        AppError::coded_details("BACKUP_INVALID", "Не удалось открыть ZIP-архив бэкапа.", err.to_string())
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| {
        AppError::coded_details("BACKUP_INVALID", "ZIP-архив бэкапа повреждён.", err.to_string())
    })?;
    if archive.len() > MAX_RESTORE_ENTRIES {
        return Err(AppError::coded(
            "BACKUP_INVALID",
            "ZIP-архив бэкапа содержит слишком много файлов.",
        ));
    }
    let mut declared_total = 0u64;
    let mut seen_names: HashSet<String> = HashSet::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Ошибка чтения ZIP-архива бэкапа.", err.to_string())
        })?;
        let (path, is_dir) = validate_zip_entry(&mut entry)?;
        // Регистронезависимая проверка дублей: на Windows/macOS `a.dat` и `A.DAT` — один файл.
        let key = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
        if !seen_names.insert(key) {
            return Err(AppError::coded(
                "ARCHIVE_UNSAFE",
                "ZIP-архив бэкапа содержит повторяющиеся пути.",
            ));
        }
        if !is_dir {
            declared_total = declared_total.saturating_add(entry.size());
            if declared_total > MAX_RESTORE_BYTES {
                return Err(AppError::coded(
                    "BACKUP_INVALID",
                    "Распакованный размер бэкапа превышает допустимый лимит.",
                ));
            }
        }
    }

    fs::create_dir_all(staging).map_err(|err| {
        AppError::storage_io("Не удалось создать staging-каталог восстановления.", Some(err.to_string()))
    })?;
    let mut files = 0u64;
    let mut bytes = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| {
            AppError::coded_details("BACKUP_INVALID", "Ошибка чтения ZIP-архива бэкапа.", err.to_string())
        })?;
        let (relative, is_dir) = validate_zip_entry(&mut entry)?;
        let target = staging.join(&relative);
        if is_dir {
            fs::create_dir_all(&target).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог при восстановлении мира.", Some(err.to_string()))
            })?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог при восстановлении мира.", Some(err.to_string()))
            })?;
        }
        let mut out = File::create(&target).map_err(|err| {
            AppError::storage_io("Не удалось создать файл при восстановлении мира.", Some(err.to_string()))
        })?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let read = entry.read(&mut buffer).map_err(|err| {
                AppError::coded_details("BACKUP_INVALID", "Ошибка распаковки файла бэкапа.", err.to_string())
            })?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read]).map_err(|err| {
                AppError::storage_io("Не удалось записать файл при восстановлении мира.", Some(err.to_string()))
            })?;
            bytes += read as u64;
            if bytes > MAX_RESTORE_BYTES {
                return Err(AppError::coded(
                    "BACKUP_INVALID",
                    "Распакованный размер бэкапа превышает допустимый лимит.",
                ));
            }
        }
        files += 1;
    }
    Ok((files, bytes))
}

/// Убирает «осиротевшие» после сбоя временные каталоги восстановления в saves/.
fn cleanup_stale_save_temps(saves_dir: &Path) {
    let Ok(entries) = fs::read_dir(saves_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with(".restore-") || name.starts_with(".old-")) {
            continue;
        }
        let path = entry.path();
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.is_dir() && !crate::core::storage::is_symlink_or_reparse(&meta) {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

pub async fn restore_world_backup(
    state: &AppState,
    instance_id: &str,
    backup_id: &str,
    task_id: Option<String>,
) -> Result<RestoreReportDto, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let (task_id, reporter) = begin_task(state, task_id, "backup", "Восстановление мира")?;
    let result = async {
        let _guard = state.try_lock_instance(&uuid)?;
        let instance = instances::load_instance(state, instance_id).await?;
        let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
        let backups_dir = state.paths.backups_dir_for(&instance.id)?;
        let meta = read_meta_by_id(&backups_dir, backup_id)?;
        if meta.instance_id != instance.id {
            return Err(AppError::coded(
                "BACKUP_INVALID",
                "Резервная копия принадлежит другой сборке.",
            ));
        }
        if !is_safe_world_name(&meta.world_name) {
            return Err(AppError::coded("BACKUP_INVALID", "Бэкап содержит недопустимое имя мира."));
        }
        let zip_path = backups_dir.join(format!("{}.zip", meta.id));
        let saves_dir = game_dir.join("saves");
        cleanup_stale_save_temps(&saves_dir);
        let staging = saves_dir.join(format!(".restore-{}", Uuid::new_v4().simple()));
        reporter.set_stage("restoring", Some(&format!("Распаковка мира «{}»…", meta.world_name)));

        let staging_for_extract = staging.clone();
        let zip_for_extract = zip_path.clone();
        let extract_result = tokio::task::spawn_blocking(move || {
            extract_backup_zip(&zip_for_extract, &staging_for_extract)
        })
        .await
        .map_err(|err| AppError::internal(format!("Ошибка распаковки бэкапа: {err}")))?;
        let (files_restored, bytes_restored) = match extract_result {
            Ok(stats) => stats,
            Err(err) => {
                let _ = tokio::fs::remove_dir_all(&staging).await;
                return Err(err);
            }
        };

        // Перед заменой текущего мира обязательно создаём его pre-restore бэкап.
        let world_path = saves_dir.join(&meta.world_name);
        let mut pre_restore_backup_id = None;
        if world_path.is_dir() {
            reporter.set_stage("backup", Some("Резервная копия текущего состояния мира…"));
            let game_dir_clone = game_dir.clone();
            let backups_clone = backups_dir.clone();
            let instance_id_clone = instance.id.clone();
            let mc_version = instance.minecraft_version.clone();
            let world_name = meta.world_name.clone();
            let keep = state.config.read().await.backups.keep_per_world;
            // Восстанавливаемый бэкап защищён от retention, даже если он самый старый из авто-копий.
            let protected_backup_id = meta.id.clone();
            let backup_result = tokio::task::spawn_blocking(move || {
                create_backup_sync(
                    &game_dir_clone,
                    &backups_clone,
                    &instance_id_clone,
                    &mc_version,
                    &world_name,
                    BackupTrigger::BeforeRestore,
                    keep,
                    Some(protected_backup_id.as_str()),
                )
            })
            .await
            .map_err(|err| AppError::internal(format!("Ошибка pre-restore бэкапа: {err}")))?;
            match backup_result {
                Ok(backup) => pre_restore_backup_id = Some(backup.id),
                Err(err) => {
                    let _ = tokio::fs::remove_dir_all(&staging).await;
                    return Err(AppError::coded_details(
                        "BACKUP_INVALID",
                        "Не удалось создать резервную копию текущего мира перед восстановлением.",
                        format!("{}: {}", err.code(), err),
                    ));
                }
            }
        }

        reporter.set_stage("restoring", Some("Замена файлов мира…"));
        let saves_clone = saves_dir.clone();
        let staging_clone = staging.clone();
        let world_clone = world_path.clone();
        let swap_result = tokio::task::spawn_blocking(move || -> Result<(), AppError> {
            fs::create_dir_all(&saves_clone).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог saves.", Some(err.to_string()))
            })?;
            let old_path = saves_clone.join(format!(".old-{}", Uuid::new_v4().simple()));
            let had_old = world_clone.exists();
            if had_old {
                if !world_clone.is_dir() {
                    return Err(AppError::coded(
                        "BACKUP_INVALID",
                        "Путь мира занят файлом; восстановление невозможно.",
                    ));
                }
                fs::rename(&world_clone, &old_path).map_err(|err| {
                    AppError::storage_io(
                        "Не удалось подготовить текущий мир к замене.",
                        Some(err.to_string()),
                    )
                })?;
            }
            if let Err(err) = fs::rename(&staging_clone, &world_clone) {
                if had_old {
                    let _ = fs::rename(&old_path, &world_clone);
                }
                return Err(AppError::storage_io(
                    "Не удалось заменить мир восстановленным содержимым.",
                    Some(err.to_string()),
                ));
            }
            if had_old {
                let _ = fs::remove_dir_all(&old_path);
            }
            Ok(())
        })
        .await
        .map_err(|err| AppError::internal(format!("Ошибка замены мира: {err}")))?;
        if let Err(err) = swap_result {
            let _ = tokio::fs::remove_dir_all(&staging).await;
            return Err(err);
        }

        state.data_changed(entities::BACKUPS, Some(instance_id));
        state.data_changed(entities::INSTANCES, Some(instance_id));
        Ok(RestoreReportDto {
            world_name: meta.world_name,
            files_restored,
            bytes_restored,
            pre_restore_backup_id,
        })
    }
    .await;
    match &result {
        Ok(_) => reporter.finish_ok(Some("Мир восстановлен.")),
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

pub async fn delete_world_backup(state: &AppState, instance_id: &str, backup_id: &str) -> Result<(), AppError> {
    let uuid = parse_instance_id(instance_id)?;
    // Удаление синхронизировано с бэкапом/восстановлением/запуском той же сборки.
    let _guard = state.try_lock_instance(&uuid)?;
    let _ = instances::load_instance(state, instance_id).await?;
    let backups_dir = state.paths.backups_dir_for(&uuid.to_string())?;
    let parsed = Uuid::parse_str(backup_id.trim()).map_err(|_| {
        AppError::coded("BACKUP_NOT_FOUND", "Резервная копия не найдена.")
    })?;
    let canonical = parsed.to_string();
    let meta = read_meta_by_id(&backups_dir, &canonical)?;
    if meta.instance_id != instance_id.to_string().to_lowercase() && meta.instance_id != instance_id {
        // UUID в instance.json канонический; сравнение по каноническому значению.
        if Uuid::parse_str(&meta.instance_id).ok() != Some(uuid) {
            return Err(AppError::coded("BACKUP_NOT_FOUND", "Резервная копия не найдена."));
        }
    }
    let canonical_uuid = uuid.to_string();
    let backups_dir = state.paths.backups_dir_for(&canonical_uuid)?;
    tokio::task::spawn_blocking(move || delete_backup_files(&backups_dir, &canonical))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка удаления бэкапа: {err}")))??;
    state.data_changed(entities::BACKUPS, Some(instance_id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::instances::CreateInstanceInput;
    use crate::test_support::TestEnv;

    fn write(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, content).expect("write");
    }

    async fn create_test_instance(env: &TestEnv, name: &str) -> instances::InstanceDetailDto {
        instances::create_instance(
            &env.state,
            CreateInstanceInput {
                name: name.to_string(),
                minecraft_version: "1.21.1".to_string(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .expect("instance")
    }

    #[tokio::test]
    async fn backup_restore_and_delete_world() {
        let env = TestEnv::new();
        let instance = create_test_instance(&env, "Backup Test").await;
        let game_dir = game_dir_for_instance(&env.state.paths, &instance.instance.id).unwrap();
        write(&game_dir.join("saves/WorldOne/level.dat"), b"level-v1");
        write(&game_dir.join("saves/WorldOne/region/r.0.0.mca"), b"region-v1");
        write(&game_dir.join("saves/WorldOne/session.lock"), b"lock");
        write(&game_dir.join("saves/WorldTwo/level.dat"), b"world-two");

        let worlds = list_worlds(&env.state, &instance.instance.id).await.expect("worlds");
        assert_eq!(worlds.len(), 2);
        assert_eq!(worlds.iter().find(|w| w.name == "WorldOne").unwrap().size_bytes, 21);

        let created = create_world_backup(&env.state, &instance.instance.id, Some("WorldOne".into()), None)
            .await
            .expect("backup");
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].trigger, BackupTrigger::Manual);
        assert_eq!(created[0].file_count, 2);
        let backup_id = created[0].id.clone();
        let backups_dir = env.state.paths.backups_dir_for(&instance.instance.id).unwrap();
        let zip_path = backups_dir.join(format!("{backup_id}.zip"));
        {
            let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
            let names: Vec<String> = (0..archive.len())
                .map(|i| {
                    archive
                        .by_index(i)
                        .unwrap()
                        .name()
                        .map(|name| name.to_string())
                        .unwrap_or_default()
                })
                .collect();
            assert!(names.contains(&"level.dat".to_string()));
            assert!(names.contains(&"region/r.0.0.mca".to_string()));
            assert!(!names.iter().any(|name| name.contains("session.lock")));
        }

        // Меняем мир и восстанавливаем.
        write(&game_dir.join("saves/WorldOne/level.dat"), b"level-v2");
        write(&game_dir.join("saves/WorldOne/extra.txt"), b"extra");
        let report = restore_world_backup(&env.state, &instance.instance.id, &backup_id, None)
            .await
            .expect("restore");
        assert_eq!(report.world_name, "WorldOne");
        assert_eq!(report.files_restored, 2);
        assert!(report.pre_restore_backup_id.is_some());
        assert_eq!(fs::read(game_dir.join("saves/WorldOne/level.dat")).unwrap(), b"level-v1");
        assert_eq!(fs::read(game_dir.join("saves/WorldOne/region/r.0.0.mca")).unwrap(), b"region-v1");
        assert!(!game_dir.join("saves/WorldOne/extra.txt").exists());
        assert!(!game_dir.join("saves/WorldOne/session.lock").exists());

        let backups = list_world_backups(&env.state, &instance.instance.id).await.expect("list");
        assert!(backups.iter().any(|b| b.id == backup_id));
        assert!(backups.iter().any(|b| b.trigger == BackupTrigger::BeforeRestore));

        delete_world_backup(&env.state, &instance.instance.id, &backup_id).await.expect("delete");
        let backups = list_world_backups(&env.state, &instance.instance.id).await.expect("list2");
        assert!(!backups.iter().any(|b| b.id == backup_id));
        assert!(!zip_path.exists());
        let missing = delete_world_backup(&env.state, &instance.instance.id, &backup_id)
            .await
            .expect_err("missing");
        assert_eq!(missing.code(), "BACKUP_NOT_FOUND");
    }

    #[tokio::test]
    async fn auto_backup_respects_keep_per_world_and_manual_retention() {
        let env = TestEnv::new();
        let instance = create_test_instance(&env, "Retention").await;
        let game_dir = game_dir_for_instance(&env.state.paths, &instance.instance.id).unwrap();
        write(&game_dir.join("saves/World/level.dat"), b"data");
        {
            let mut config = env.state.config.read().await.clone();
            config.backups.keep_per_world = 2;
            fs::write(env.state.paths.config_file.clone(), serde_json::to_vec(&config).unwrap()).unwrap();
            *env.state.config.write().await = config;
        }
        let loaded = instances::load_instance(&env.state, &instance.instance.id).await.unwrap();
        // Ручной бэкап не удаляется retention.
        let manual = create_world_backup(&env.state, &instance.instance.id, None, None).await.unwrap();
        assert_eq!(manual.len(), 1);

        for _ in 0..3 {
            auto_backup_for_operation(&env.state, &loaded, BackupTrigger::BeforeLaunch, None)
                .await
                .expect("auto backup");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let backups = list_world_backups(&env.state, &instance.instance.id).await.unwrap();
        let manual_count = backups.iter().filter(|b| b.trigger == BackupTrigger::Manual).count();
        let auto_count = backups.iter().filter(|b| b.trigger == BackupTrigger::BeforeLaunch).count();
        assert_eq!(manual_count, 1);
        assert_eq!(auto_count, 2);
        assert!(backups.iter().any(|b| b.id == manual[0].id));
    }

    #[test]
    fn rejects_zip_slip_and_symlink_entries() {
        let root = std::env::temp_dir().join(format!("frostborn-backup-zip-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let staging = root.join("staging");
        let bad_zip = root.join("bad.zip");
        {
            let file = File::create(&bad_zip).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("../evil.txt", options).unwrap();
            writer.write_all(b"evil").unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(extract_backup_zip(&bad_zip, &staging).unwrap_err().code(), "ARCHIVE_UNSAFE");
        assert!(!staging.exists());

        let link_zip = root.join("link.zip");
        {
            let file = File::create(&link_zip).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let mut options = zip::write::SimpleFileOptions::default();
            options = options.unix_permissions(0o120777);
            writer.add_symlink("link", "/etc/passwd", options).unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(extract_backup_zip(&link_zip, &staging).unwrap_err().code(), "ARCHIVE_UNSAFE");

        let abs_zip = root.join("abs.zip");
        {
            let file = File::create(&abs_zip).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("C:/evil.txt", options).unwrap();
            writer.write_all(b"evil").unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(extract_backup_zip(&abs_zip, &staging).unwrap_err().code(), "ARCHIVE_UNSAFE");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_case_insensitive_duplicate_backup_entries() {
        let root = std::env::temp_dir().join(format!("frostborn-backup-case-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let staging = root.join("staging");
        let zip_path = root.join("case.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("level.dat", options).unwrap();
            writer.write_all(b"one").unwrap();
            // На Windows/macOS `LEVEL.DAT` перезаписал бы `level.dat` — архив отклоняется.
            writer.start_file("LEVEL.DAT", options).unwrap();
            writer.write_all(b"two").unwrap();
            writer.finish().unwrap();
        }
        assert_eq!(
            extract_backup_zip(&zip_path, &staging).unwrap_err().code(),
            "ARCHIVE_UNSAFE"
        );
        assert!(!staging.exists());
        let _ = fs::remove_dir_all(root);
    }
}
