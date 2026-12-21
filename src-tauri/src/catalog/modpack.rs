use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use uuid::Uuid;

use crate::catalog::curseforge;
use crate::catalog::install::staging_dir_for;
use crate::catalog::modrinth;
use crate::catalog::{
    sanitize_download_filename, validate_game_relative_path, CatalogSource, CatalogVersion,
    MODPACK_MAX_ENTRIES, MODPACK_MAX_TOTAL_BYTES,
};
use crate::core::habits::{self, HabitTrigger};
use crate::core::instances::{
    self, CreateInstanceInput, Instance, InstanceSource, LoaderInfo, LoaderKind, SourceKind,
};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::download::{download_jobs, DownloadJob};
use crate::minecraft::loaders;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

const INDEX_MAX_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModpackFormat {
    Mrpack,
    Curseforge,
}

impl ModpackFormat {
    fn as_str(self) -> &'static str {
        match self {
            ModpackFormat::Mrpack => "mrpack",
            ModpackFormat::Curseforge => "curseforge",
        }
    }
}

#[derive(Debug, Clone)]
struct PackFilePlan {
    dest_rel: PathBuf,
    url: String,
    sha1: Option<String>,
    sha512: Option<String>,
    size: Option<u64>,
}

#[derive(Debug, Clone)]
struct OverrideEntryPlan {
    zip_index: usize,
    dest_rel: PathBuf,
    is_dir: bool,
}

#[derive(Debug, Clone)]
struct PackPlan {
    format: ModpackFormat,
    name: String,
    version_id: Option<String>,
    mc_version: String,
    loader_kind: LoaderKind,
    loader_version: Option<String>,
    files: Vec<PackFilePlan>,
    cf_required_files: Vec<(u64, u64)>,
    overrides: Vec<OverrideEntryPlan>,
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::coded("MODPACK_INVALID", message)
}

#[derive(Debug, Deserialize)]
struct MrpackIndex {
    #[serde(rename = "formatVersion")]
    format_version: u32,
    #[serde(default)]
    game: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "versionId", default)]
    version_id: Option<String>,
    #[serde(default)]
    files: Vec<MrpackFile>,
    #[serde(default)]
    dependencies: std::collections::HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct MrpackFile {
    path: String,
    #[serde(default)]
    hashes: MrpackHashes,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(rename = "fileSize", default)]
    file_size: Option<u64>,
    #[serde(default)]
    env: Option<MrpackEnv>,
}

#[derive(Debug, Default, Deserialize)]
struct MrpackHashes {
    #[serde(default)]
    sha1: Option<String>,
    #[serde(default)]
    sha512: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MrpackEnv {
    #[serde(default)]
    client: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    server: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfManifest {
    #[serde(rename = "manifestType", default)]
    manifest_type: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    minecraft: CfMinecraft,
    #[serde(default)]
    files: Vec<CfManifestFile>,
    #[serde(default)]
    overrides: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfMinecraft {
    version: String,
    #[serde(rename = "modLoaders", default)]
    mod_loaders: Vec<CfModLoader>,
}

#[derive(Debug, Deserialize)]
struct CfModLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
struct CfManifestFile {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "default_true")]
    required: bool,
}

fn default_true() -> bool {
    true
}

fn read_limited_string<R: Read>(reader: &mut R, limit: u64, label: &str) -> Result<String, AppError> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| invalid(format!("Не удалось прочитать {label} из архива: {err}")))?;
    if bytes.len() as u64 > limit {
        return Err(invalid(format!("Файл {label} в архиве слишком большой.")));
    }
    String::from_utf8(bytes).map_err(|err| invalid(format!("Файл {label} не является корректным UTF-8: {err}")))
}

fn validate_zip_raw_name(raw: &str) -> Result<String, AppError> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.contains('\0')
        || raw.chars().any(|c| c.is_control())
    {
        return Err(invalid("Архив модпака содержит недопустимый путь."));
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(invalid("Архив модпака содержит пустой путь."));
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." || !crate::catalog::is_safe_component(part) {
            return Err(invalid("Архив модпака содержит небезопасный путь."));
        }
    }
    Ok(trimmed.to_string())
}

fn is_symlink_entry(entry: &zip::read::ZipFile<'_, File>) -> bool {
    entry
        .unix_mode()
        .map(|mode| (mode & 0o170000) == 0o120000)
        .unwrap_or(false)
}

fn collect_overrides(
    archive: &mut zip::ZipArchive<File>,
    prefixes: &[&str],
) -> Result<Vec<OverrideEntryPlan>, AppError> {
    if archive.len() > MODPACK_MAX_ENTRIES {
        return Err(invalid("Архив модпака содержит слишком много файлов."));
    }
    let mut selected: BTreeMap<String, (u8, usize, PathBuf, bool, u64)> = BTreeMap::new();
    let mut total_declared = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|err| invalid(format!("Ошибка чтения ZIP-архива модпака: {err}")))?;
        let raw = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(|err| invalid(format!("Ошибка чтения имени файла в архиве: {err}")))?;
        validate_zip_raw_name(&raw)?;
        if is_symlink_entry(&entry) {
            return Err(invalid("Архив модпака содержит символическую ссылку."));
        }
        let entry_is_dir = raw.ends_with('/') || entry.is_dir();
        let mut best_rank: Option<u8> = None;
        let mut best_rest: Option<String> = None;
        for (rank, prefix) in prefixes.iter().enumerate() {
            let prefix_slash = format!("{prefix}/");
            if let Some(rest) = raw.strip_prefix(&prefix_slash) {
                let rest_trimmed = rest.trim_end_matches('/');
                if rest_trimmed.is_empty() {
                    continue;
                }
                let candidate_rank = rank as u8;
                if best_rank.map(|r| candidate_rank >= r).unwrap_or(true) {
                    best_rank = Some(candidate_rank);
                    best_rest = Some(rest_trimmed.to_string());
                }
            }
        }
        if let (Some(rank), Some(rest)) = (best_rank, best_rest) {
            let dest = validate_game_relative_path(&rest, "MODPACK_INVALID")?;
            let key = dest.to_string_lossy().replace('\\', "/");
            let declared = entry.size();
            if let Some((old_rank, _old_index, _old_dest, old_is_dir, old_size)) = selected.get(&key) {
                if *old_rank == rank && *old_is_dir != entry_is_dir {
                    return Err(invalid(format!(
                        "Архив модпака содержит конфликт файла и каталога: {key}"
                    )));
                }
                if rank < *old_rank {
                    continue;
                }
                // Перезапись более приоритетной версией (client-overrides) или последней в архиве.
                total_declared = total_declared.saturating_sub(*old_size);
            }
            total_declared = total_declared.saturating_add(declared);
            if total_declared > MODPACK_MAX_TOTAL_BYTES {
                return Err(invalid("Распакованный размер overrides превышает допустимый лимит."));
            }
            selected.insert(key, (rank, index, dest, entry_is_dir, declared));
        }
    }
    Ok(selected
        .into_values()
        .map(|(_, zip_index, dest_rel, is_dir, _)| OverrideEntryPlan {
            zip_index,
            dest_rel,
            is_dir,
        })
        .collect())
}

fn choose_loader_from_deps(deps: &std::collections::HashMap<String, String>) -> (LoaderKind, Option<String>) {
    for (key, kind) in [
        ("fabric-loader", LoaderKind::Fabric),
        ("quilt-loader", LoaderKind::Quilt),
        ("neoforge", LoaderKind::Neoforge),
        ("forge", LoaderKind::Forge),
    ] {
        if let Some(version) = deps.get(key) {
            let version = version.trim();
            return (
                kind,
                if version.is_empty() {
                    None
                } else {
                    Some(version.to_string())
                },
            );
        }
    }
    (LoaderKind::Vanilla, None)
}

/// Загрузки из манифестов модпаков — только https. Loopback по http разрешён лишь в unit-тестах
/// (локальный HTTP-сервер фикстуры), в продакшене такие URL отклоняются.
fn is_allowed_download_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    #[cfg(test)]
    {
        if url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:") {
            return true;
        }
    }
    false
}

fn build_mrpack_plan(archive: &mut zip::ZipArchive<File>, index_text: &str) -> Result<PackPlan, AppError> {
    let index: MrpackIndex = serde_json::from_str(index_text)
        .map_err(|err| invalid(format!("modrinth.index.json содержит некорректный JSON: {err}")))?;
    if index.format_version != 1 {
        return Err(invalid(format!(
            "Неподдерживаемая версия .mrpack: formatVersion = {}.",
            index.format_version
        )));
    }
    if let Some(game) = &index.game {
        if !game.eq_ignore_ascii_case("minecraft") {
            return Err(invalid("modrinth.index.json описывает не Minecraft."));
        }
    }
    let mc_version = index
        .dependencies
        .get("minecraft")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid("В modrinth.index.json не указана версия Minecraft (dependencies.minecraft)."))?;
    let (loader_kind, loader_version) = choose_loader_from_deps(&index.dependencies);

    let mut files = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut total_size = 0u64;
    for file in index.files {
        if let Some(env) = &file.env {
            if env.client.as_deref() == Some("unsupported") {
                continue;
            }
        }
        let dest_rel = validate_game_relative_path(&file.path, "MODPACK_INVALID")?;
        let key = dest_rel.to_string_lossy().replace('\\', "/");
        if !seen_paths.insert(key.clone()) {
            return Err(invalid(format!("modrinth.index.json содержит повторяющийся путь: {key}")));
        }
        let url = file
            .downloads
            .iter()
            .find(|url| is_allowed_download_url(url))
            .cloned()
            .ok_or_else(|| invalid(format!("Для файла {key} не указан URL загрузки.")))?;
        let sha1 = file
            .hashes
            .sha1
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| value.len() == 40);
        let sha512 = file
            .hashes
            .sha512
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| value.len() == 128);
        if sha1.is_none() && sha512.is_none() {
            return Err(invalid(format!("Для файла {key} отсутствуют хеши SHA-1/SHA-512.")));
        }
        if let Some(size) = file.file_size {
            total_size = total_size.saturating_add(size);
        }
        files.push(PackFilePlan {
            dest_rel,
            url,
            sha1,
            sha512,
            size: file.file_size,
        });
    }
    if total_size > MODPACK_MAX_TOTAL_BYTES {
        return Err(invalid("Суммарный размер файлов модпака превышает допустимый лимит."));
    }
    let overrides = collect_overrides(archive, &["overrides", "client-overrides"])?;
    Ok(PackPlan {
        format: ModpackFormat::Mrpack,
        name: index
            .name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Modrinth Modpack".to_string()),
        version_id: index.version_id,
        mc_version,
        loader_kind,
        loader_version,
        files,
        cf_required_files: Vec::new(),
        overrides,
    })
}

fn validate_override_prefix(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok("overrides".to_string());
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." || !crate::catalog::is_safe_component(part) {
            return Err(invalid("manifest.json содержит недопустимый путь overrides."));
        }
    }
    Ok(trimmed.to_string())
}

fn build_cf_plan(archive: &mut zip::ZipArchive<File>, manifest_text: &str) -> Result<PackPlan, AppError> {
    let manifest: CfManifest = serde_json::from_str(manifest_text)
        .map_err(|err| invalid(format!("manifest.json не является манифестом CurseForge: {err}")))?;
    if let Some(kind) = &manifest.manifest_type {
        if kind != "minecraftModpack" {
            return Err(invalid(format!("Неподдерживаемый manifestType: {kind}.")));
        }
    }
    let mc_version = manifest.minecraft.version.trim().to_string();
    if mc_version.is_empty() {
        return Err(invalid("manifest.json не содержит версию Minecraft."));
    }
    let loader = manifest
        .minecraft
        .mod_loaders
        .iter()
        .find(|loader| loader.primary)
        .or_else(|| manifest.minecraft.mod_loaders.first());
    let (loader_kind, loader_version) = match loader {
        Some(loader) => {
            if let Some((prefix, version)) = loader.id.split_once('-') {
                let kind = curseforge::parse_loader_name(prefix);
                let version = version.trim();
                (
                    kind,
                    if kind == LoaderKind::Vanilla || version.is_empty() {
                        None
                    } else {
                        Some(version.to_string())
                    },
                )
            } else {
                (curseforge::parse_loader_name(&loader.id), None)
            }
        }
        None => (LoaderKind::Vanilla, None),
    };
    let cf_required_files: Vec<(u64, u64)> = manifest
        .files
        .into_iter()
        .filter(|file| file.required)
        .map(|file| (file.project_id, file.file_id))
        .collect();
    for (project_id, file_id) in &cf_required_files {
        if *file_id == 0 {
            return Err(invalid(format!("Некорректный fileID для проекта {project_id}.")));
        }
    }
    let prefix = validate_override_prefix(manifest.overrides.as_deref().unwrap_or("overrides"))?;
    let overrides = collect_overrides(archive, &[prefix.as_str()])?;
    Ok(PackPlan {
        format: ModpackFormat::Curseforge,
        name: manifest
            .name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "CurseForge Modpack".to_string()),
        version_id: manifest.version,
        mc_version,
        loader_kind,
        loader_version,
        files: Vec::new(),
        cf_required_files,
        overrides,
    })
}

fn build_pack_plan(zip_path: &Path) -> Result<PackPlan, AppError> {
    let file = File::open(zip_path).map_err(|err| invalid(format!("Не удалось открыть файл модпака: {err}")))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| invalid(format!("Файл не является корректным ZIP-архивом модпака: {err}")))?;
    let mrpack_text = match archive.by_name("modrinth.index.json") {
        Ok(mut entry) => Some(read_limited_string(&mut entry, INDEX_MAX_BYTES, "modrinth.index.json")?),
        Err(_) => None,
    };
    if let Some(text) = mrpack_text {
        return build_mrpack_plan(&mut archive, &text);
    }
    let manifest_text = match archive.by_name("manifest.json") {
        Ok(mut entry) => Some(read_limited_string(&mut entry, INDEX_MAX_BYTES, "manifest.json")?),
        Err(_) => None,
    };
    match manifest_text {
        Some(text) => build_cf_plan(&mut archive, &text),
        None => Err(invalid(
            "В архиве не найден ни modrinth.index.json (.mrpack), ни manifest.json (CurseForge).",
        )),
    }
}

fn sanitize_pack_instance_name(raw: &str) -> String {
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
        "Modpack".to_string()
    } else {
        truncated
    }
}

async fn resolve_cf_files(
    state: &AppState,
    api_key: &str,
    refs: &[(u64, u64)],
) -> Result<Vec<PackFilePlan>, AppError> {
    if api_key.trim().is_empty() {
        return Err(AppError::coded(
            "CURSEFORGE_KEY_MISSING",
            "Импорт CurseForge-модпака требует API key CurseForge. Укажите ключ в «Общих настройках».",
        ));
    }
    let mut files = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut total_size = 0u64;
    for (project_id, file_id) in refs {
        let file = curseforge::get_file(
            &state.http,
            api_key,
            &project_id.to_string(),
            &file_id.to_string(),
        )
        .await
        .map_err(|err| {
            if err.code() == "CURSEFORGE_KEY_MISSING" || err.code() == "CURSEFORGE_KEY_INVALID" {
                err
            } else {
                AppError::coded_details(
                    "MODPACK_INVALID",
                    format!("Не удалось получить файл модпака (проект {project_id}, файл {file_id}): {err}"),
                    err.code(),
                )
            }
        })?;
        let safe_name = sanitize_download_filename(&file.file.filename)?;
        if !seen.insert(safe_name.clone()) {
            return Err(invalid(format!(
                "Два файла CurseForge-модпака имеют одинаковое имя: {safe_name}"
            )));
        }
        if let Some(size) = file.file.size {
            total_size = total_size.saturating_add(size);
        }
        files.push(PackFilePlan {
            dest_rel: PathBuf::from("mods").join(safe_name),
            url: file.file.url,
            sha1: file.file.sha1,
            sha512: file.file.sha512,
            size: file.file.size,
        });
    }
    if total_size > MODPACK_MAX_TOTAL_BYTES {
        return Err(invalid("Суммарный размер файлов модпака превышает допустимый лимит."));
    }
    Ok(files)
}

async fn persist_modpack_metadata(
    state: &AppState,
    instance_id: &str,
    plan: &PackPlan,
    source_path: &Path,
    files_downloaded: usize,
    overrides_extracted: usize,
) -> Result<(), AppError> {
    let path = state.paths.instance_dir(instance_id)?.join("instance.json");
    let bytes = tokio::fs::read(&path).await.map_err(|err| {
        AppError::storage_io("Не удалось прочитать instance.json модпака.", Some(err.to_string()))
    })?;
    let mut instance: Instance = serde_json::from_slice(&bytes).map_err(|err| {
        AppError::storage_io("instance.json модпака повреждён.", Some(err.to_string()))
    })?;
    instance.source = InstanceSource {
        kind: SourceKind::Modpack,
        details: Some(serde_json::json!({
            "format": plan.format.as_str(),
            "packName": plan.name,
            "versionId": plan.version_id,
            "filePath": source_path.to_string_lossy(),
            "importedAt": now_rfc3339(),
            "filesDownloaded": files_downloaded,
            "overridesExtracted": overrides_extracted,
        })),
    };
    instance.loader = LoaderInfo {
        kind: instance.loader.kind,
        version: instance.loader.version.clone(),
        resolved_version_id: instance.loader.resolved_version_id.clone(),
    };
    instance.updated_at = now_rfc3339();
    storage::write_json(&path, &instance, false).map_err(|err| {
        AppError::storage_io("Не удалось сохранить метаданные модпака.", Some(err.to_string()))
    })
}

fn extract_overrides_sync(
    zip_path: &Path,
    game_dir: &Path,
    entries: &[OverrideEntryPlan],
    token: &tokio_util::sync::CancellationToken,
) -> Result<usize, AppError> {
    if entries.is_empty() {
        return Ok(0);
    }
    let file = File::open(zip_path).map_err(|err| invalid(format!("Не удалось открыть архив модпака: {err}")))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| invalid(format!("Архив модпака повреждён: {err}")))?;
    let mut count = 0usize;
    let mut total_written: u64 = 0;
    for plan in entries {
        if token.is_cancelled() {
            return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
        }
        let mut entry = archive
            .by_index(plan.zip_index)
            .map_err(|err| invalid(format!("Не удалось прочитать запись архива overrides: {err}")))?;
        // Повторная проверка записи перед распаковкой (защита от подмены индекса).
        let raw = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(|err| invalid(format!("Ошибка имени записи архива: {err}")))?;
        let _ = validate_zip_raw_name(&raw)?;
        if is_symlink_entry(&entry) {
            return Err(invalid("Архив модпака содержит символическую ссылку."));
        }
        let target = game_dir.join(&plan.dest_rel);
        if plan.is_dir {
            fs::create_dir_all(&target).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог overrides.", Some(err.to_string()))
            })?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог overrides.", Some(err.to_string()))
            })?;
        }
        let mut out = File::create(&target).map_err(|err| {
            AppError::storage_io(
                "Не удалось извлечь файл overrides.",
                Some(format!("{}: {err}", target.display())),
            )
        })?;
        // Считаем фактически записанные байты, а не доверяем размеру из заголовка ZIP.
        let remaining = MODPACK_MAX_TOTAL_BYTES.saturating_sub(total_written);
        let mut limited = (&mut entry).take(remaining + 1);
        let copied = io::copy(&mut limited, &mut out).map_err(|err| {
            AppError::storage_io("Ошибка распаковки overrides.", Some(err.to_string()))
        })?;
        total_written = total_written.saturating_add(copied);
        if total_written > MODPACK_MAX_TOTAL_BYTES {
            return Err(invalid(
                "Распакованный размер overrides превысил допустимый лимит.",
            ));
        }
        count += 1;
    }
    Ok(count)
}

/// Импортирует .mrpack или CurseForge .zip как новую сборку Frostborn.
pub async fn catalog_import_modpack(
    state: &AppState,
    file_path: &str,
    name_override: Option<String>,
    task_id: Option<String>,
) -> Result<instances::InstanceDetailDto, AppError> {
    let (task_id, reporter) = begin_task(state, task_id, "modpack", "Импорт модпака")?;
    let result = async {
        let source_path = PathBuf::from(file_path.trim());
        if file_path.trim().is_empty() || !source_path.is_file() {
            return Err(invalid("Файл модпака не найден."));
        }
        import_modpack_from_path(state, &source_path, name_override, &reporter).await
    }
    .await;
    match &result {
        Ok(detail) => reporter.finish_ok(Some(&format!("Модпак «{}» импортирован.", detail.instance.name))),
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

/// Скачивает модпак из каталога (Modrinth/CurseForge) и устанавливает его как новую сборку.
pub async fn catalog_install_modpack(
    state: &AppState,
    source: CatalogSource,
    project_id: &str,
    version_id: &str,
    name_override: Option<String>,
    task_id: Option<String>,
) -> Result<instances::InstanceDetailDto, AppError> {
    let (task_id, reporter) = begin_task(state, task_id, "modpack", "Установка модпака")?;
    let result = async {
        let project_id = project_id.trim();
        let version_id = version_id.trim();
        if project_id.is_empty() || version_id.is_empty() {
            return Err(AppError::invalid_input("Не указан проект или версия модпака."));
        }
        reporter.set_stage("resolving", Some("Получение данных модпака…"));
        let version = match source {
            CatalogSource::Modrinth => {
                let version = modrinth::get_version(&state.http, version_id).await?;
                if version.project_id != project_id {
                    return Err(invalid("Выбранная версия не принадлежит этому модпаку."));
                }
                version
            }
            CatalogSource::Curseforge => {
                let api_key = state.config.read().await.effective_curseforge_api_key();
                if api_key.trim().is_empty() {
                    return Err(AppError::coded(
                        "CURSEFORGE_KEY_MISSING",
                        "Для установки модпака CurseForge нужен API key в «Общих настройках».",
                    ));
                }
                let version = curseforge::get_file(&state.http, &api_key, project_id, version_id)
                    .await?;
                if version.project_id != project_id {
                    return Err(invalid("Выбранный файл не принадлежит этому модпаку."));
                }
                version
            }
        };
        reporter.check_cancelled()?;

        install_modpack_version(state, &version, name_override, &reporter).await
    }
    .await;
    match &result {
        Ok(detail) => reporter.finish_ok(Some(&format!("Модпак «{}» установлен.", detail.instance.name))),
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

async fn install_modpack_version(
    state: &AppState,
    version: &CatalogVersion,
    name_override: Option<String>,
    reporter: &Arc<TaskReporter>,
) -> Result<instances::InstanceDetailDto, AppError> {
    reporter.check_cancelled()?;
    let filename = sanitize_download_filename(&version.file.filename)?;
    let temp_dir = state.paths.cache_dir.join("modpacks");
    tokio::fs::create_dir_all(&temp_dir).await.map_err(|err| {
        AppError::storage_io(
            "Не удалось создать временный каталог для модпака.",
            Some(err.to_string()),
        )
    })?;
    let temp_path = temp_dir.join(format!("{}-{}", Uuid::new_v4().simple(), filename));
    let curseforge_api_key = state.config.read().await.effective_curseforge_api_key();
    let job = DownloadJob {
        url: version.file.url.clone(),
        destination: temp_path.clone(),
        sha1: version.file.sha1.clone(),
        sha256: None,
        sha512: version.file.sha512.clone(),
        size: version.file.size,
        label: Some(version.file.filename.clone()),
        api_key: (version.source == CatalogSource::Curseforge).then(|| curseforge_api_key.clone()),
    };
    reporter.set_stage("downloading", Some("Скачивание модпака…"));
    let download_result = download_jobs(&state.http, reporter, vec![job], 1).await;
    let install_result = match download_result {
        Ok(_) => match reporter.check_cancelled() {
            Ok(()) => import_modpack_from_path(state, &temp_path, name_override, reporter).await,
            Err(err) => Err(err),
        },
        Err(err) => Err(err),
    };
    let _ = tokio::fs::remove_file(&temp_path).await;
    install_result
}

async fn import_modpack_from_path(
    state: &AppState,
    source_path: &Path,
    name_override: Option<String>,
    reporter: &Arc<TaskReporter>,
) -> Result<instances::InstanceDetailDto, AppError> {
    if !source_path.is_file() {
        return Err(invalid("Файл модпака не найден."));
    }
    reporter.set_stage("resolving", Some("Чтение манифеста модпака…"));
    let source_for_plan = source_path.to_path_buf();
    let plan = tokio::task::spawn_blocking(move || build_pack_plan(&source_for_plan))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка чтения модпака: {err}")))??;
    reporter.check_cancelled()?;

    let api_key = state.config.read().await.effective_curseforge_api_key();
    if plan.format == ModpackFormat::Curseforge && api_key.trim().is_empty() {
        return Err(AppError::coded(
            "CURSEFORGE_KEY_MISSING",
            "Импорт CurseForge-модпака требует API key CurseForge. Укажите ключ в «Общих настройках».",
        ));
    }
    let files = if plan.format == ModpackFormat::Curseforge {
        reporter.set_stage("resolving", Some("Получение файлов модпака из CurseForge API…"));
        resolve_cf_files(state, &api_key, &plan.cf_required_files).await?
    } else {
        plan.files.clone()
    };
    reporter.check_cancelled()?;

    let raw_name = name_override
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| sanitize_pack_instance_name(&plan.name));
    let name = if name_override.as_deref().map(str::trim).filter(|v| !v.is_empty()).is_some() {
        instances::validate_instance_name(&raw_name)?
    } else {
        instances::validate_instance_name(&sanitize_pack_instance_name(&raw_name))?
    };

    let mut loader_version = plan.loader_version.clone();
    if plan.loader_kind != LoaderKind::Vanilla && loader_version.is_none() {
        let list = loaders::list_loader_versions(state, plan.loader_kind, &plan.mc_version).await?;
        loader_version = list.versions.first().map(|item| item.version.clone());
        if loader_version.is_none() {
            return Err(AppError::coded(
                "LOADER_NOT_FOUND",
                format!(
                    "Не найдено доступных версий загрузчика для Minecraft {}.",
                    plan.mc_version
                ),
            ));
        }
    }

    reporter.set_stage("loader", Some("Создание сборки и установка загрузчика…"));
    // Установка загрузчика — в рамках общей задачи импорта модпака (общая отмена и прогресс).
    let created = instances::create_instance_with_reporter(
        state,
        CreateInstanceInput {
            name,
            minecraft_version: plan.mc_version.clone(),
            loader_kind: Some(plan.loader_kind),
            loader_version,
            task_id: None,
        },
        reporter,
    )
    .await?;
    let instance_id = created.instance.id.clone();
    let uuid = parse_instance_id(&instance_id)?;

    let content_result: Result<(), AppError> = async {
        let _guard = state.try_lock_instance(&uuid)?;
        let game_dir = game_dir_for_instance(&state.paths, &instance_id)?;
        let staging_dir = staging_dir_for(&game_dir, reporter.task_id());

        if !files.is_empty() {
            reporter.set_stage("downloading", Some("Скачивание файлов модпака…"));
            let mut jobs = Vec::with_capacity(files.len());
            for file in &files {
                let staged = staging_dir.join(&file.dest_rel);
                let display = file
                    .dest_rel
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".to_string());
                jobs.push(DownloadJob {
                    url: file.url.clone(),
                    destination: staged,
                    sha1: file.sha1.clone(),
                    sha256: None,
                    sha512: file.sha512.clone(),
                    size: file.size,
                    label: Some(display),
                    api_key: (plan.format == ModpackFormat::Curseforge)
                        .then(|| api_key.clone()),
                });
            }
            let download_result = download_jobs(&state.http, reporter, jobs, 6).await;
            if let Err(err) = download_result {
                let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                return Err(err);
            }
            reporter.check_cancelled()?;
            reporter.set_stage("verifying", Some("Перенос проверенных файлов в сборку…"));
            for file in &files {
                let staged = staging_dir.join(&file.dest_rel);
                let dest = game_dir.join(&file.dest_rel);
                if let Some(parent) = dest.parent() {
                    tokio::fs::create_dir_all(parent).await.map_err(|err| {
                        AppError::storage_io(
                            "Не удалось создать каталог модпака.",
                            Some(err.to_string()),
                        )
                    })?;
                }
                if dest.exists() {
                    let _ = tokio::fs::remove_file(&dest).await;
                }
                if let Err(err) = tokio::fs::rename(&staged, &dest).await {
                    let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                    return Err(AppError::storage_io(
                        "Не удалось перенести файл модпака в сборку.",
                        Some(format!("{}: {err}", dest.display())),
                    ));
                }
            }
            let _ = tokio::fs::remove_dir_all(&staging_dir).await;
        }
        reporter.check_cancelled()?;

        reporter.set_stage("extracting", Some("Распаковка overrides…"));
        let zip_clone = source_path.to_path_buf();
        let game_clone = game_dir.clone();
        let overrides = plan.overrides.clone();
        let overrides_token = reporter.token().clone();
        let overrides_extracted = tokio::task::spawn_blocking(move || {
            extract_overrides_sync(&zip_clone, &game_clone, &overrides, &overrides_token)
        })
        .await
        .map_err(|err| AppError::internal(format!("Ошибка распаковки overrides: {err}")))??;
        reporter.check_cancelled()?;

        reporter.set_stage("habits", Some("Применение «Моих привычек»…"));
        persist_modpack_metadata(
            state,
            &instance_id,
            &plan,
            source_path,
            files.len(),
            overrides_extracted,
        )
        .await?;
        habits::apply_for_new_game_dir(state, &game_dir, HabitTrigger::Create).await?;
        Ok(())
    }
    .await;

    if let Err(err) = content_result {
        let _ = instances::delete_instance(state, &instance_id).await;
        state.data_changed(entities::INSTANCES, None);
        return Err(err);
    }
    state.data_changed(entities::INSTANCES, Some(&instance_id));
    instances::get_instance(state, &instance_id).await
}

#[cfg(test)]
#[path = "modpack_tests.rs"]
mod tests;
