use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::core::config::{MemoryMode, MemorySettings, MIN_MEMORY_MB};
use crate::core::habits::{self, HabitTrigger};
use crate::core::instances::{
    self, CreateInstanceInput, Instance, InstanceDetailDto, LoaderKind, SourceKind,
};
use crate::core::progress::begin_task;
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

const USER_CONTENT_DIRS: &[(&str, &str)] = &[
    ("mods", "Моды"),
    ("config", "Конфигурации"),
    ("resourcepacks", "Ресурспаки"),
    ("shaderpacks", "Шейдеры"),
    ("saves", "Миры"),
    ("kubejs", "KubeJS"),
    ("scripts", "Скрипты"),
    ("defaultconfigs", "Конфигурации по умолчанию"),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCategorySummary {
    pub key: String,
    pub label: String,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportContentSummary {
    pub categories: Vec<ImportCategorySummary>,
    pub options_txt: bool,
    pub servers_dat: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewDto {
    pub source: String,
    pub source_label: String,
    pub path: String,
    pub name: String,
    pub minecraft_version: String,
    pub loader_kind: LoaderKind,
    pub loader_version: Option<String>,
    pub content_summary: ImportContentSummary,
    pub warnings: Vec<String>,
    pub memory_max_mb: Option<u32>,
    pub jvm_args: Vec<String>,
    pub supported: bool,
}

#[derive(Debug)]
struct DetectedImport {
    source: String,
    source_label: String,
    path: PathBuf,
    name: String,
    minecraft_version: String,
    loader_kind: LoaderKind,
    loader_version: Option<String>,
    content_root: PathBuf,
    warnings: Vec<String>,
    memory_max_mb: Option<u32>,
    jvm_args: Vec<String>,
}

fn unsupported(message: impl Into<String>) -> AppError {
    AppError::coded("IMPORT_UNSUPPORTED", message)
}

fn parse_ini(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with('[') {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            map.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    map
}

fn parse_loader_kind(raw: &str) -> LoaderKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fabric" | "fabric-loader" | "net.fabricmc.fabric-loader" => LoaderKind::Fabric,
        "quilt" | "quilt-loader" | "org.quiltmc.quilt-loader" => LoaderKind::Quilt,
        "forge" | "minecraftforge" | "net.minecraftforge" => LoaderKind::Forge,
        "neoforge" | "net.neoforged" | "net.neoforged.neoforge" => LoaderKind::Neoforge,
        _ => LoaderKind::Vanilla,
    }
}

fn clean_loader_version(raw: &str, kind: LoaderKind) -> String {
    let trimmed = raw.trim();
    let prefix = match kind {
        LoaderKind::Fabric => "fabric-",
        LoaderKind::Quilt => "quilt-",
        LoaderKind::Forge => "forge-",
        LoaderKind::Neoforge => "neoforge-",
        LoaderKind::Vanilla => return String::new(),
    };
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with(prefix) {
        trimmed[prefix.len()..].to_string()
    } else {
        trimmed.to_string()
    }
}

fn read_json_file(path: &Path, label: &str) -> Result<serde_json::Value, AppError> {
    let text = fs::read_to_string(path).map_err(|err| {
        unsupported(format!("Не удалось прочитать {label}: {err}"))
    })?;
    serde_json::from_str(&text).map_err(|err| {
        unsupported(format!("Файл {label} содержит некорректный JSON: {err}"))
    })
}

fn parse_mmc_pack(root: &Path) -> Result<(String, LoaderKind, Option<String>, Vec<String>), AppError> {
    let value = read_json_file(&root.join("mmc-pack.json"), "mmc-pack.json")?;
    let components = value
        .get("components")
        .and_then(|v| v.as_array())
        .ok_or_else(|| unsupported("mmc-pack.json не содержит списка components."))?;
    let mut mc_version: Option<String> = None;
    let mut loader_kind = LoaderKind::Vanilla;
    let mut loader_version: Option<String> = None;
    let mut warnings = Vec::new();
    for component in components {
        let Some(uid) = component.get("uid").and_then(|v| v.as_str()) else {
            continue;
        };
        let version = component
            .get("version")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        match uid {
            "net.minecraft" => {
                mc_version = version;
            }
            "net.fabricmc.fabric-loader" => {
                if let Some(version) = version {
                    loader_kind = LoaderKind::Fabric;
                    loader_version = Some(version);
                }
            }
            "org.quiltmc.quilt-loader" => {
                if let Some(version) = version {
                    loader_kind = LoaderKind::Quilt;
                    loader_version = Some(version);
                }
            }
            "net.minecraftforge" => {
                if let Some(version) = version {
                    loader_kind = LoaderKind::Forge;
                    loader_version = Some(version);
                }
            }
            other if other == "net.neoforged" || other.starts_with("net.neoforged.") => {
                if let Some(version) = version {
                    loader_kind = LoaderKind::Neoforge;
                    loader_version = Some(version);
                }
            }
            _ => {}
        }
    }
    let mc_version = mc_version.ok_or_else(|| {
        unsupported("В mmc-pack.json не найден компонент net.minecraft (версия Minecraft).")
    })?;
    if loader_kind != LoaderKind::Vanilla && loader_version.is_none() {
        warnings.push("У компонента загрузчика не указана версия — будет установлена последняя доступная.".to_string());
    }
    Ok((mc_version, loader_kind, loader_version, warnings))
}

fn detect_prism_or_multimc(root: &Path, path: &Path) -> Result<DetectedImport, AppError> {
    let cfg_text = fs::read_to_string(root.join("instance.cfg")).map_err(|err| {
        unsupported(format!("Не удалось прочитать instance.cfg: {err}"))
    })?;
    let cfg = parse_ini(&cfg_text);
    let (mc_version, loader_kind, loader_version, mut warnings) = parse_mmc_pack(root)?;
    let fallback_name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Imported Instance".to_string());
    let name = cfg
        .get("name")
        .map(|value| value.trim().trim_matches('"').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback_name);

    let content_root = if root.join(".minecraft").is_dir() {
        root.join(".minecraft")
    } else if root.join("minecraft").is_dir() {
        root.join("minecraft")
    } else {
        warnings.push("В папке сборки не найден каталог .minecraft/minecraft — будет импортирована только структура.".to_string());
        root.to_path_buf()
    };

    let memory_max_mb = cfg.get("OverrideMemory").and_then(|value| {
        let enabled = value.eq_ignore_ascii_case("true") || value == "1";
        if !enabled {
            return None;
        }
        cfg.get("MaxMemAlloc").and_then(|raw| raw.trim().parse::<u32>().ok())
    });
    let memory_max_mb = memory_max_mb.map(|mb| mb.clamp(MIN_MEMORY_MB, 1_048_576));

    let jvm_args: Vec<String> = cfg
        .get("JvmArgs")
        .map(|raw| crate::minecraft::args::split_legacy_arguments(raw))
        .unwrap_or_default()
        .into_iter()
        .filter(|arg| !arg.trim().is_empty() && !arg.contains('\n') && !arg.contains('\r'))
        .take(64)
        .map(|arg| arg.chars().take(1024).collect::<String>())
        .collect();

    let folder_name = root
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let cfg_lower = cfg_text.to_ascii_lowercase();
    let is_prism = folder_name.contains("prism") || cfg_lower.contains("prism");
    let (source, source_label) = if is_prism {
        ("prism".to_string(), "Prism Launcher".to_string())
    } else {
        ("multimc".to_string(), "MultiMC".to_string())
    };

    Ok(DetectedImport {
        source,
        source_label,
        path: path.to_path_buf(),
        name,
        minecraft_version: mc_version,
        loader_kind,
        loader_version,
        content_root,
        warnings,
        memory_max_mb,
        jvm_args,
    })
}

fn detect_modrinth(root: &Path, path: &Path) -> Result<DetectedImport, AppError> {
    let value = read_json_file(&root.join("profile.json"), "profile.json")?;
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Modrinth Instance".to_string())
        });
    let mc_version = value
        .get("game_version")
        .or_else(|| value.get("gameVersion"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| unsupported("profile.json Modrinth не содержит game_version."))?
        .to_string();
    let loader_kind = parse_loader_kind(
        value
            .get("loader")
            .and_then(|v| v.as_str())
            .unwrap_or("vanilla"),
    );
    let loader_version = value
        .get("loader_version")
        .or_else(|| value.get("loaderVersion"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let mut warnings = Vec::new();
    if loader_kind != LoaderKind::Vanilla && loader_version.is_none() {
        warnings.push("В profile.json не указана версия загрузчика — при импорте будет установлена последняя доступная.".to_string());
    }
    let content_root = if root.join("minecraft").is_dir() {
        root.join("minecraft")
    } else {
        root.to_path_buf()
    };
    Ok(DetectedImport {
        source: "modrinth".to_string(),
        source_label: "Modrinth App".to_string(),
        path: path.to_path_buf(),
        name,
        minecraft_version: mc_version,
        loader_kind,
        loader_version,
        content_root,
        warnings,
        memory_max_mb: None,
        jvm_args: Vec::new(),
    })
}

fn detect_curseforge_modern(root: &Path, path: &Path) -> Result<DetectedImport, AppError> {
    let value = read_json_file(&root.join("minecraftinstance.json"), "minecraftinstance.json")?;
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "CurseForge Instance".to_string())
        });
    let base = value.get("baseModLoader").cloned().unwrap_or(serde_json::Value::Null);
    let loader_name = base.get("name").and_then(|v| v.as_str()).unwrap_or("vanilla");
    let loader_kind = parse_loader_kind(loader_name);
    let mc_version = value
        .get("gameVersion")
        .and_then(|v| v.as_str())
        .or_else(|| base.get("minecraftVersion").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| unsupported("minecraftinstance.json не содержит gameVersion."))?
        .to_string();
    let loader_version = base
        .get("version")
        .and_then(|v| v.as_str())
        .map(|raw| clean_loader_version(raw, loader_kind))
        .filter(|v| !v.is_empty());
    let warnings = if loader_kind != LoaderKind::Vanilla && loader_version.is_none() {
        vec!["Не указана версия загрузчика CurseForge — будет установлена последняя доступная.".to_string()]
    } else {
        Vec::new()
    };
    Ok(DetectedImport {
        source: "curseforge".to_string(),
        source_label: "CurseForge".to_string(),
        path: path.to_path_buf(),
        name,
        minecraft_version: mc_version,
        loader_kind,
        loader_version,
        content_root: root.to_path_buf(),
        warnings,
        memory_max_mb: None,
        jvm_args: Vec::new(),
    })
}

fn detect_curseforge_manifest(root: &Path, path: &Path) -> Result<DetectedImport, AppError> {
    let value = read_json_file(&root.join("manifest.json"), "manifest.json")?;
    let minecraft = value
        .get("minecraft")
        .ok_or_else(|| unsupported("manifest.json не является манифестом CurseForge (нет объекта minecraft)."))?;
    let mc_version = minecraft
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| unsupported("manifest.json не содержит версии Minecraft."))?
        .to_string();
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "CurseForge Modpack".to_string())
        });
    let loaders = minecraft
        .get("modLoaders")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let primary = loaders
        .iter()
        .find(|loader| loader.get("primary").and_then(|v| v.as_bool()).unwrap_or(false))
        .or_else(|| loaders.first());
    let mut loader_kind = LoaderKind::Vanilla;
    let mut loader_version = None;
    if let Some(id) = primary.and_then(|loader| loader.get("id")).and_then(|v| v.as_str()) {
        if let Some((prefix, version)) = id.split_once('-') {
            loader_kind = parse_loader_kind(prefix);
            if !version.trim().is_empty() {
                loader_version = Some(clean_loader_version(version, loader_kind));
            }
        }
    }
    let overrides_name = value
        .get("overrides")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .unwrap_or("overrides");
    let overrides_rel = Path::new(overrides_name);
    let safe_overrides = overrides_rel
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if !safe_overrides {
        return Err(unsupported("manifest.json содержит недопустимый путь overrides."));
    }
    let overrides_root = root.join(overrides_rel);
    let mut warnings = Vec::new();
    let content_root = if overrides_root.is_dir() {
        overrides_root
    } else {
        warnings.push("Папка overrides не найдена — импортируется содержимое корня сборки.".to_string());
        root.to_path_buf()
    };
    if loader_kind != LoaderKind::Vanilla && loader_version.is_none() {
        warnings.push("В manifest.json не указана версия загрузчика — будет установлена последняя доступная.".to_string());
    }
    Ok(DetectedImport {
        source: "curseforge".to_string(),
        source_label: "CurseForge".to_string(),
        path: path.to_path_buf(),
        name,
        minecraft_version: mc_version,
        loader_kind,
        loader_version,
        content_root,
        warnings,
        memory_max_mb: None,
        jvm_args: Vec::new(),
    })
}

fn detect_import_sync(path: &Path) -> Result<DetectedImport, AppError> {
    if !path.is_dir() {
        return Err(unsupported(format!(
            "Папка импорта не найдена: {}",
            path.display()
        )));
    }
    if path.join("profile.json").is_file() {
        return detect_modrinth(path, path);
    }
    if path.join("minecraftinstance.json").is_file() {
        return detect_curseforge_modern(path, path);
    }
    if path.join("manifest.json").is_file() {
        return detect_curseforge_manifest(path, path);
    }
    if path.join("instance.cfg").is_file() && path.join("mmc-pack.json").is_file() {
        return detect_prism_or_multimc(path, path);
    }
    Err(unsupported(
        "Не удалось определить формат сборки. Поддерживаются Prism Launcher, MultiMC, Modrinth App и CurseForge (instance.cfg + mmc-pack.json, profile.json, minecraftinstance.json или manifest.json).",
    ))
}

fn scan_dir(dir: &Path, root: &Path, warnings: &mut Vec<String>, files: &mut u64, bytes: &mut u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());
        if file_type.is_symlink() {
            warnings.push(format!("Пропущена символическая ссылка: {relative}"));
            continue;
        }
        if file_type.is_dir() {
            scan_dir(&path, root, warnings, files, bytes);
        } else if file_type.is_file() {
            *files += 1;
            *bytes += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        }
    }
}

fn build_content_summary(root: &Path, warnings: &mut Vec<String>) -> ImportContentSummary {
    let mut categories = Vec::new();
    for (key, label) in USER_CONTENT_DIRS {
        let path = root.join(key);
        if path.is_dir() {
            let mut files = 0u64;
            let mut bytes = 0u64;
            scan_dir(&path, root, warnings, &mut files, &mut bytes);
            if files > 0 {
                categories.push(ImportCategorySummary {
                    key: key.to_string(),
                    label: label.to_string(),
                    files,
                    bytes,
                });
            }
        }
    }
    ImportContentSummary {
        categories,
        options_txt: root.join("options.txt").is_file(),
        servers_dat: root.join("servers.dat").is_file(),
    }
}

fn preview_from_detected(detected: DetectedImport) -> ImportPreviewDto {
    let mut warnings = detected.warnings;
    let summary = build_content_summary(&detected.content_root, &mut warnings);
    ImportPreviewDto {
        source: detected.source,
        source_label: detected.source_label,
        path: detected.path.to_string_lossy().into_owned(),
        name: detected.name,
        minecraft_version: detected.minecraft_version,
        loader_kind: detected.loader_kind,
        loader_version: detected.loader_version,
        content_summary: summary,
        warnings: dedupe_warnings(warnings),
        memory_max_mb: detected.memory_max_mb,
        jvm_args: detected.jvm_args,
        supported: true,
    }
}

fn dedupe_warnings(warnings: Vec<String>) -> Vec<String> {
    let mut unique = Vec::new();
    for warning in warnings {
        if !unique.contains(&warning) {
            unique.push(warning);
        }
    }
    unique.retain(|w| !w.is_empty());
    unique
}

pub async fn preview_import(path: String) -> Result<ImportPreviewDto, AppError> {
    let trimmed = path.trim().to_string();
    if trimmed.is_empty() {
        return Err(unsupported("Не указана папка сборки для импорта."));
    }
    let detected = tokio::task::spawn_blocking(move || {
        let path = PathBuf::from(trimmed);
        let detected = detect_import_sync(&path)?;
        Ok::<ImportPreviewDto, AppError>(preview_from_detected(detected))
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка предпросмотра импорта: {err}")))??;
    Ok(detected)
}

fn copy_allowed_sync(
    source_root: &Path,
    target_game_dir: &Path,
    token: &tokio_util::sync::CancellationToken,
) -> Result<(u64, u64, Vec<String>), AppError> {
    fs::create_dir_all(target_game_dir).map_err(|err| {
        AppError::storage_io("Не удалось создать каталог новой сборки.", Some(err.to_string()))
    })?;
    let mut files_copied = 0u64;
    let mut bytes_copied = 0u64;
    let mut warnings = Vec::new();
    for (key, _) in USER_CONTENT_DIRS {
        if token.is_cancelled() {
            return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
        }
        let source = source_root.join(key);
        if !source.is_dir() {
            continue;
        }
        let target = target_game_dir.join(key);
        copy_dir_recursive(&source, &target, source_root, &mut files_copied, &mut bytes_copied, &mut warnings, token)?;
    }
    for file_name in ["options.txt", "servers.dat"] {
        let source = source_root.join(file_name);
        if source.is_file() {
            let metadata = fs::symlink_metadata(&source).map_err(|err| {
                AppError::storage_io("Не удалось прочитать файл импортируемой сборки.", Some(err.to_string()))
            })?;
            if metadata.file_type().is_symlink() {
                warnings.push(format!("Пропущена символическая ссылка: {file_name}"));
                continue;
            }
            fs::copy(&source, target_game_dir.join(file_name)).map_err(|err| {
                AppError::storage_io(
                    "Не удалось скопировать файл импортируемой сборки.",
                    Some(format!("{file_name}: {err}")),
                )
            })?;
            files_copied += 1;
            bytes_copied += metadata.len();
        }
    }
    Ok((files_copied, bytes_copied, dedupe_warnings(warnings)))
}

#[allow(clippy::too_many_arguments)]
fn copy_dir_recursive(
    source_dir: &Path,
    target_dir: &Path,
    source_root: &Path,
    files_copied: &mut u64,
    bytes_copied: &mut u64,
    warnings: &mut Vec<String>,
    token: &tokio_util::sync::CancellationToken,
) -> Result<(), AppError> {
    fs::create_dir_all(target_dir).map_err(|err| {
        AppError::storage_io("Не удалось создать каталог импортируемой сборки.", Some(err.to_string()))
    })?;
    let entries = fs::read_dir(source_dir).map_err(|err| {
        AppError::storage_io(
            "Не удалось прочитать каталог импортируемой сборки.",
            Some(format!("{}: {err}", source_dir.display())),
        )
    })?;
    for entry in entries {
        if token.is_cancelled() {
            return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
        }
        let entry = entry.map_err(|err| {
            AppError::storage_io("Ошибка чтения каталога импортируемой сборки.", Some(err.to_string()))
        })?;
        let file_type = entry.file_type().map_err(|err| {
            AppError::storage_io("Ошибка чтения типа файла импортируемой сборки.", Some(err.to_string()))
        })?;
        let source_path = entry.path();
        if file_type.is_symlink() {
            let relative = source_path
                .strip_prefix(source_root)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| source_path.to_string_lossy().into_owned());
            warnings.push(format!("Пропущена символическая ссылка: {relative}"));
            continue;
        }
        let target_path = target_dir.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(
                &source_path,
                &target_path,
                source_root,
                files_copied,
                bytes_copied,
                warnings,
                token,
            )?;
        } else if file_type.is_file() {
            fs::copy(&source_path, &target_path).map_err(|err| {
                AppError::storage_io(
                    "Не удалось скопировать файл импортируемой сборки.",
                    Some(format!("{}: {err}", source_path.display())),
                )
            })?;
            *files_copied += 1;
            *bytes_copied += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        }
    }
    Ok(())
}

pub async fn import_instance(
    state: &AppState,
    path: String,
    name_override: Option<String>,
    task_id: Option<String>,
) -> Result<InstanceDetailDto, AppError> {
    let (task_id, reporter) = begin_task(state, task_id, "minecraft", "Импорт сборки")?;
    let result = async {
        let trimmed_path = path.trim().to_string();
        if trimmed_path.is_empty() {
            return Err(unsupported("Не указана папка сборки для импорта."));
        }
        reporter.set_stage("preview", Some("Анализ импортируемой сборки…"));
        let detected = tokio::task::spawn_blocking(move || {
            let detected = detect_import_sync(Path::new(&trimmed_path))?;
            Ok::<(DetectedImport, ImportPreviewDto), AppError>({
                let preview = preview_from_detected(DetectedImport {
                    source: detected.source.clone(),
                    source_label: detected.source_label.clone(),
                    path: detected.path.clone(),
                    name: detected.name.clone(),
                    minecraft_version: detected.minecraft_version.clone(),
                    loader_kind: detected.loader_kind,
                    loader_version: detected.loader_version.clone(),
                    content_root: detected.content_root.clone(),
                    warnings: detected.warnings.clone(),
                    memory_max_mb: detected.memory_max_mb,
                    jvm_args: detected.jvm_args.clone(),
                });
                (detected, preview)
            })
        })
        .await
        .map_err(|err| AppError::internal(format!("Ошибка анализа импорта: {err}")))??;
        let (detected, preview) = detected;
        let raw_name = name_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(&detected.name)
            .to_string();
        let name = instances::validate_instance_name(&raw_name)?;
        let mut loader_version = preview.loader_version.clone();
        if preview.loader_kind != LoaderKind::Vanilla && loader_version.is_none() {
            let list = crate::minecraft::loaders::list_loader_versions(
                state,
                preview.loader_kind,
                &preview.minecraft_version,
            )
            .await?;
            loader_version = list.versions.first().map(|item| item.version.clone());
            if loader_version.is_none() {
                return Err(AppError::coded(
                    "LOADER_NOT_FOUND",
                    format!(
                        "Не найдено доступных версий загрузчика для Minecraft {}.",
                        preview.minecraft_version
                    ),
                ));
            }
        }
        reporter.set_stage("preparing", Some("Создание сборки и установка загрузчика…"));
        // Установка загрузчика идёт в рамках общей задачи импорта: отмена и прогресс — общие.
        let created = instances::create_instance_with_reporter(
            state,
            CreateInstanceInput {
                name: name.clone(),
                minecraft_version: preview.minecraft_version.clone(),
                loader_kind: Some(preview.loader_kind),
                loader_version,
                task_id: None,
            },
            &reporter,
        )
        .await?;
        let instance_id = created.instance.id.clone();
        let uuid = parse_instance_id(&instance_id)?;

        let copy_result: Result<(), AppError> = async {
            let _guard = state.try_lock_instance(&uuid)?;
            let game_dir = game_dir_for_instance(&state.paths, &instance_id)?;
            reporter.set_stage("copying", Some("Копирование пользовательского контента…"));
            let source_root = detected.content_root.clone();
            let target_game_dir = game_dir.clone();
            let copy_token = reporter.token().clone();
            let (files_copied, bytes_copied, copy_warnings) = tokio::task::spawn_blocking(move || {
                copy_allowed_sync(&source_root, &target_game_dir, &copy_token)
            })
            .await
            .map_err(|err| AppError::internal(format!("Ошибка копирования контента: {err}")))??;
            for warning in &copy_warnings {
                let _ = warning;
            }
            let _ = files_copied;
            reporter.set_totals(1, bytes_copied);
            reporter.item_done();

            // Обновляем метаданные сборки: источник, память и JVM-аргументы из instance.cfg.
            let instance_path = state.paths.instance_dir(&instance_id)?.join("instance.json");
            let bytes = tokio::fs::read(&instance_path).await.map_err(|err| {
                AppError::storage_io("Не удалось прочитать instance.json импортируемой сборки.", Some(err.to_string()))
            })?;
            let mut instance: Instance = serde_json::from_slice(&bytes).map_err(|err| {
                AppError::storage_io("instance.json импортируемой сборки повреждён.", Some(err.to_string()))
            })?;
            instance.source = crate::core::instances::InstanceSource {
                kind: SourceKind::Imported,
                details: Some(serde_json::json!({
                    "launcher": detected.source,
                    "sourceLabel": detected.source_label,
                    "originalPath": detected.path.to_string_lossy(),
                    "importedAt": now_rfc3339(),
                    "copiedFiles": files_copied,
                })),
            };
            if let Some(max_mb) = detected.memory_max_mb {
                let max_mb = max_mb.clamp(MIN_MEMORY_MB, crate::core::config::MAX_MEMORY_MB);
                instance.memory = MemorySettings {
                    mode: MemoryMode::Manual,
                    min_mb: MIN_MEMORY_MB,
                    max_mb,
                };
            }
            if !detected.jvm_args.is_empty() {
                instance.jvm = instances::validate_jvm(crate::core::instances::JvmSettings {
                    preset: instance.jvm.preset,
                    extra_args: detected.jvm_args.clone(),
                })?;
            }
            instance.updated_at = now_rfc3339();
            storage::write_json(&instance_path, &instance, false).map_err(|err| {
                AppError::storage_io("Не удалось сохранить импортированную сборку.", Some(err.to_string()))
            })?;

            // «Мои привычки» применяются после контента, если включено apply_on_import.
            reporter.set_stage("habits", Some("Применение «Моих привычек»…"));
            habits::apply_for_new_game_dir(state, &game_dir, HabitTrigger::Import).await?;
            Ok(())
        }
        .await;

        if let Err(err) = copy_result {
            // Rollback: удаляем созданную сборку, если импорт не завершился.
            let _ = instances::delete_instance(state, &instance_id).await;
            state.data_changed(entities::INSTANCES, None);
            return Err(err);
        }
        state.data_changed(entities::INSTANCES, Some(&instance_id));
        instances::get_instance(state, &instance_id).await
    }
    .await;
    match &result {
        Ok(detail) => reporter.finish_ok(Some(&format!("Сборка «{}» импортирована.", detail.instance.name))),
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
    use crate::test_support::TestEnv;
    use uuid::Uuid;

    fn write(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, content).expect("write");
    }

    fn fixture_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("frostborn-import-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("mkdir root");
        root
    }

    #[test]
    fn detects_prism_and_multimc_instance() {
        let root = fixture_root("prism");
        write(
            &root.join("PrismLauncher/My Pack/instance.cfg"),
            b"name=My Prism Pack\nOverrideMemory=true\nMaxMemAlloc=3072\nJvmArgs=-XX:+UseG1GC -Dfoo=\"bar baz\"\n",
        );
        write(
            &root.join("PrismLauncher/My Pack/mmc-pack.json"),
            br#"{"components":[
                {"uid":"net.minecraft","version":"1.20.1"},
                {"uid":"net.fabricmc.fabric-loader","version":"0.15.11"}
            ]}"#,
        );
        write(&root.join("PrismLauncher/My Pack/.minecraft/mods/a.jar"), b"jar");
        write(&root.join("PrismLauncher/My Pack/.minecraft/options.txt"), b"lang:ru_ru");
        let preview = preview_from_detected(detect_import_sync(&root.join("PrismLauncher/My Pack")).unwrap());
        assert_eq!(preview.source, "prism");
        assert_eq!(preview.name, "My Prism Pack");
        assert_eq!(preview.minecraft_version, "1.20.1");
        assert_eq!(preview.loader_kind, LoaderKind::Fabric);
        assert_eq!(preview.loader_version.as_deref(), Some("0.15.11"));
        assert_eq!(preview.memory_max_mb, Some(3072));
        assert_eq!(preview.jvm_args, vec!["-XX:+UseG1GC", "-Dfoo=bar baz"]);
        assert!(preview.content_summary.options_txt);
        let mods = preview.content_summary.categories.iter().find(|c| c.key == "mods").unwrap();
        assert_eq!(mods.files, 1);
        assert_eq!(mods.bytes, 3);

        let mmc = root.join("MultiMC/MMC Pack");
        write(&mmc.join("instance.cfg"), b"name=MMC Pack\n");
        write(
            &mmc.join("mmc-pack.json"),
            br#"{"components":[
                {"uid":"net.minecraft","version":"1.19.2"},
                {"uid":"net.minecraftforge","version":"43.3.0"}
            ]}"#,
        );
        write(&mmc.join("minecraft/config/test.toml"), b"cfg");
        let preview = preview_from_detected(detect_import_sync(&mmc).unwrap());
        assert_eq!(preview.source, "multimc");
        assert_eq!(preview.loader_kind, LoaderKind::Forge);
        assert_eq!(preview.loader_version.as_deref(), Some("43.3.0"));
        assert!(preview.content_summary.categories.iter().any(|c| c.key == "config"));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn detects_modrinth_and_curseforge_formats() {
        let root = fixture_root("others");
        let modrinth = root.join("modrinth");
        write(
            &modrinth.join("profile.json"),
            br#"{"name":"MR Pack","game_version":"1.21.1","loader":"fabric","loader_version":"0.16.5"}"#,
        );
        write(&modrinth.join("minecraft/mods/mr.jar"), b"mr");
        let preview = preview_from_detected(detect_import_sync(&modrinth).unwrap());
        assert_eq!(preview.source, "modrinth");
        assert_eq!(preview.name, "MR Pack");
        assert_eq!(preview.loader_kind, LoaderKind::Fabric);
        assert_eq!(preview.loader_version.as_deref(), Some("0.16.5"));
        assert!(preview.content_summary.categories.iter().any(|c| c.key == "mods"));

        let cf_modern = root.join("cf-modern");
        write(
            &cf_modern.join("minecraftinstance.json"),
            br#"{"name":"CF Instance","gameVersion":"1.20.1","baseModLoader":{"name":"forge","version":"47.2.0"}}"#,
        );
        write(&cf_modern.join("mods/cf.jar"), b"cf");
        write(&cf_modern.join("resourcepacks/rp.zip"), b"rp");
        let preview = preview_from_detected(detect_import_sync(&cf_modern).unwrap());
        assert_eq!(preview.source, "curseforge");
        assert_eq!(preview.name, "CF Instance");
        assert_eq!(preview.loader_kind, LoaderKind::Forge);
        assert_eq!(preview.loader_version.as_deref(), Some("47.2.0"));
        assert!(preview.content_summary.categories.iter().any(|c| c.key == "resourcepacks"));

        let cf_manifest = root.join("cf-manifest");
        write(
            &cf_manifest.join("manifest.json"),
            br#"{"name":"CF Export","minecraft":{"version":"1.21.1","modLoaders":[{"id":"neoforge-21.1.72","primary":true}]},"overrides":"overrides"}"#,
        );
        write(&cf_manifest.join("overrides/mods/export.jar"), b"export");
        write(&cf_manifest.join("overrides/options.txt"), b"opt");
        let preview = preview_from_detected(detect_import_sync(&cf_manifest).unwrap());
        assert_eq!(preview.source, "curseforge");
        assert_eq!(preview.name, "CF Export");
        assert_eq!(preview.loader_kind, LoaderKind::Neoforge);
        assert_eq!(preview.loader_version.as_deref(), Some("21.1.72"));
        assert!(preview.content_summary.categories.iter().any(|c| c.key == "mods"));
        assert!(preview.content_summary.options_txt);

        let unknown = root.join("unknown");
        fs::create_dir_all(&unknown).unwrap();
        assert_eq!(detect_import_sync(&unknown).unwrap_err().code(), "IMPORT_UNSUPPORTED");
        assert_eq!(detect_import_sync(&root.join("does-not-exist")).unwrap_err().code(), "IMPORT_UNSUPPORTED");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn imports_content_and_skips_symlink_outside_source() {
        let env = TestEnv::new();
        let root = fixture_root("copy");
        let source = root.join("pack");
        write(
            &source.join("profile.json"),
            br#"{"name":"Import Me","game_version":"1.21.1","loader":"vanilla"}"#,
        );
        write(&source.join("mods/good.jar"), b"good");
        write(&source.join("config/settings.toml"), b"cfg");
        write(&source.join("versions/1.21.1/1.21.1.jar"), b"should-not-copy");
        write(&source.join("logs/latest.log"), b"should-not-copy");
        write(&source.join("options.txt"), b"lang:ru_ru");
        // Символическая ссылка на файл вне источника (если ОС позволяет создать).
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("outside.txt"), source.join("mods/evil.jar")).unwrap();
        }
        let detail = import_instance(&env.state, source.to_string_lossy().into_owned(), Some("Imported Pack".into()), None)
            .await
            .expect("import");
        assert_eq!(detail.instance.name, "Imported Pack");
        assert_eq!(detail.instance.source.kind, SourceKind::Imported);
        assert_eq!(detail.instance.loader.kind, LoaderKind::Vanilla);
        let game_dir = game_dir_for_instance(&env.state.paths, &detail.instance.id).unwrap();
        assert_eq!(fs::read(game_dir.join("mods/good.jar")).unwrap(), b"good");
        assert_eq!(fs::read(game_dir.join("config/settings.toml")).unwrap(), b"cfg");
        assert_eq!(fs::read(game_dir.join("options.txt")).unwrap(), b"lang:ru_ru");
        assert!(!game_dir.join("versions/1.21.1/1.21.1.jar").exists());
        assert!(!game_dir.join("logs/latest.log").exists());
        // Исходник не изменён.
        assert!(source.join("versions/1.21.1/1.21.1.jar").is_file());
        let _ = fs::remove_dir_all(root);
    }
}
