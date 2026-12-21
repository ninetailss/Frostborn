//! Каталог контента: Modrinth API v2, CurseForge API, модпаки, обновления, установка и локальный менеджер.

pub mod commands;
pub mod curseforge;
pub mod install;
pub mod installed;
pub mod modpack;
pub mod modrinth;
pub mod updates;

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::instances::LoaderKind;
use crate::core::storage;
use crate::error::AppError;

pub const CONTENT_INDEX_REL: &str = ".frostborn/content-index.json";
pub const MODPACK_MAX_ENTRIES: usize = 50_000;
pub const MODPACK_MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentType {
    Mod,
    Modpack,
    Resourcepack,
    Shader,
}

impl ContentType {
    pub fn as_str(self) -> &'static str {
        match self {
            ContentType::Mod => "mod",
            ContentType::Modpack => "modpack",
            ContentType::Resourcepack => "resourcepack",
            ContentType::Shader => "shader",
        }
    }

    /// Каталог установки внутри `.minecraft` (кроме модпаков).
    pub fn target_dir(self) -> Option<&'static str> {
        match self {
            ContentType::Mod => Some("mods"),
            ContentType::Resourcepack => Some("resourcepacks"),
            ContentType::Shader => Some("shaderpacks"),
            ContentType::Modpack => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentType::Mod => "Мод",
            ContentType::Modpack => "Модпак",
            ContentType::Resourcepack => "Ресурспак",
            ContentType::Shader => "Шейдер",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogSource {
    Modrinth,
    Curseforge,
}

impl CatalogSource {
    pub fn as_str(self) -> &'static str {
        match self {
            CatalogSource::Modrinth => "modrinth",
            CatalogSource::Curseforge => "curseforge",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSourceStatus {
    pub source: CatalogSource,
    pub enabled: bool,
    pub reason: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogProjectSummary {
    pub source: CatalogSource,
    pub id: String,
    pub slug: Option<String>,
    pub title: String,
    pub description: String,
    pub author: Option<String>,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    pub project_type: ContentType,
    pub date_updated: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogProjectDetails {
    #[serde(flatten)]
    pub summary: CatalogProjectSummary,
    pub body: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDependency {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    /// `required` | `optional` | `incompatible` | `embedded`.
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogVersionFile {
    pub url: String,
    pub filename: String,
    pub sha1: Option<String>,
    pub sha512: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogVersion {
    pub source: CatalogSource,
    pub project_id: String,
    pub id: String,
    pub name: String,
    pub version_number: String,
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub date_published: Option<String>,
    pub downloads: u64,
    pub file: CatalogVersionFile,
    pub dependencies: Vec<CatalogDependency>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSearchResult {
    pub items: Vec<CatalogProjectSummary>,
    pub total: u64,
    pub offset: u32,
    pub limit: u32,
    pub statuses: Vec<CatalogSourceStatus>,
}

/// Запись `.frostborn/content-index.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContentIndexEntry {
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "relativeDir")]
    pub relative_dir: String,
    pub source: CatalogSource,
    #[serde(rename = "projectId")]
    pub project_id: String,
    #[serde(rename = "versionId")]
    pub version_id: String,
    #[serde(rename = "versionNumber")]
    pub version_number: String,
    pub sha1: String,
    #[serde(rename = "installedAt")]
    pub installed_at: String,
}

pub fn content_index_path(game_dir: &Path) -> PathBuf {
    game_dir.join(CONTENT_INDEX_REL)
}

/// Читает индекс контента; повреждённый файл не приводит к ошибке (индекс восстанавливается сканированием).
pub fn load_content_index(game_dir: &Path) -> Vec<ContentIndexEntry> {
    let path = content_index_path(game_dir);
    match storage::read_json::<Vec<ContentIndexEntry>>(&path) {
        Ok(entries) => entries,
        Err(_) => Vec::new(),
    }
}

pub fn save_content_index(game_dir: &Path, entries: &[ContentIndexEntry]) -> Result<(), AppError> {
    let path = content_index_path(game_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            AppError::storage_io(
                "Не удалось создать каталог .frostborn для индекса контента.",
                Some(err.to_string()),
            )
        })?;
    }
    storage::write_json(&path, &entries, false).map_err(|err| {
        AppError::storage_io(
            "Не удалось сохранить индекс установленного контента.",
            Some(err.to_string()),
        )
    })
}

pub fn find_index_entry<'a>(
    entries: &'a [ContentIndexEntry],
    relative_dir: &str,
    file_name: &str,
) -> Option<&'a ContentIndexEntry> {
    entries
        .iter()
        .find(|entry| entry.relative_dir == relative_dir && entry.file_name == file_name)
}

pub fn upsert_index_entry(entries: &mut Vec<ContentIndexEntry>, entry: ContentIndexEntry) {
    entries.retain(|item| {
        !(item.relative_dir == entry.relative_dir && item.file_name == entry.file_name)
    });
    entries.push(entry);
}

pub fn remove_index_entry(
    entries: &mut Vec<ContentIndexEntry>,
    relative_dir: &str,
    file_name: &str,
) -> Option<ContentIndexEntry> {
    let position = entries
        .iter()
        .position(|item| item.relative_dir == relative_dir && item.file_name == file_name)?;
    Some(entries.remove(position))
}

pub fn loader_slug(kind: LoaderKind) -> Option<&'static str> {
    match kind {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("fabric"),
        LoaderKind::Quilt => Some("quilt"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::Neoforge => Some("neoforge"),
    }
}

/// Проверяет, что имя является одним безопасным компонентом пути (без разделителей и `..`).
pub fn is_safe_component(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 255 || trimmed != name || name == "." || name == ".." {
        return false;
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).trim().to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    !reserved
}

/// Санитизирует имя скачанного файла: убирает путь и недопустимые символы.
pub fn sanitize_download_filename(raw: &str) -> Result<String, AppError> {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim();
    if base.is_empty() {
        return Err(AppError::coded(
            "DOWNLOAD_FAILED",
            "Сервер вернул пустое имя файла для установки.",
        ));
    }
    let mut cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    while cleaned.ends_with('.') || cleaned.ends_with(' ') {
        cleaned.pop();
    }
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        cleaned = "content.bin".to_string();
    }
    if !is_safe_component(&cleaned) {
        cleaned = format!("_{cleaned}");
    }
    if cleaned.chars().count() > 200 {
        let ext = Path::new(&cleaned)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let keep = 200usize.saturating_sub(ext.chars().count());
        let stem: String = cleaned.chars().take(keep).collect();
        let stem = stem.trim_end_matches([' ', '.']).to_string();
        let stem = if stem.is_empty() { "content".to_string() } else { stem };
        cleaned = format!("{stem}{ext}");
    }
    if !is_safe_component(&cleaned) {
        return Err(AppError::coded(
            "DOWNLOAD_FAILED",
            "Не удалось получить безопасное имя файла для установки.",
        ));
    }
    Ok(cleaned)
}

/// Проверяет относительный путь внутри игрового каталога (для файлов модпаков и оверрайдов).
/// Возвращает нормализованный `PathBuf` из компонентов `Normal`.
pub fn validate_game_relative_path(raw: &str, code: &'static str) -> Result<PathBuf, AppError> {
    if raw.trim().is_empty() || raw.starts_with('/') || raw.contains('\\') || raw.contains(':') || raw.contains('\0') {
        return Err(AppError::coded(code, "Архив модпака содержит недопустимый путь."));
    }
    let mut out = PathBuf::new();
    let mut first = true;
    for part in raw.split('/') {
        if part.is_empty() || part == "." || part == ".." || !is_safe_component(part) {
            return Err(AppError::coded(code, "Архив модпака содержит небезопасный путь."));
        }
        if first {
            let lower = part.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "versions" | "libraries" | "assets" | "natives" | "logs" | "crash-reports" | ".frostborn"
            ) || lower == "launcher_profiles.json"
            {
                return Err(AppError::coded(
                    code,
                    "Архив модпака пытается записать файл в служебный каталог Minecraft.",
                ));
            }
            first = false;
        }
        out.push(part);
    }
    if out.components().next().is_none()
        || !out.components().all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(AppError::coded(code, "Архив модпака содержит недопустимый путь."));
    }
    Ok(out)
}

/// Итог установки контента из каталога (один клик).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogInstallResult {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub file_name: String,
    pub installed_files: Vec<String>,
    pub dependencies_installed: Vec<String>,
    pub skipped_dependencies: Vec<String>,
}
