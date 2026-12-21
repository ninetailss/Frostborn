use std::fs;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use crate::catalog::{
    find_index_entry, load_content_index, remove_index_entry, save_content_index,
    upsert_index_entry, CatalogSource, ContentIndexEntry,
};
use crate::core::instances;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledFileDto {
    pub file_name: String,
    pub relative_dir: String,
    pub is_directory: bool,
    pub size_bytes: u64,
    pub enabled: bool,
    pub sha1: Option<String>,
    pub source: Option<CatalogSource>,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub version_number: Option<String>,
    /// Человеческое название из метаданных мода (fabric.mod.json / mods.toml и т.п.).
    pub display_name: Option<String>,
}

fn read_zip_text(archive: &mut zip::ZipArchive<fs::File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    if entry.size() > 256 * 1024 {
        return None;
    }
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

fn clean_display_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed.is_empty() || trimmed.len() > 120 || trimmed.contains("${") || trimmed.contains('\n') {
        return None;
    }
    Some(trimmed.to_string())
}

/// Достаёт человеческое название мода из его JAR (Fabric/Quilt/Forge/NeoForge).
pub fn read_mod_display_name(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    if let Some(text) = read_zip_text(&mut archive, "fabric.mod.json") {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(name) = value
                .get("name")
                .and_then(|value| value.as_str())
                .and_then(clean_display_name)
            {
                return Some(name);
            }
        }
    }
    if let Some(text) = read_zip_text(&mut archive, "quilt.mod.json") {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            let name = value
                .get("quilt_loader")
                .and_then(|loader| loader.get("metadata"))
                .and_then(|metadata| metadata.get("name"))
                .and_then(|value| value.as_str())
                .or_else(|| value.get("name").and_then(|value| value.as_str()));
            if let Some(name) = name.and_then(clean_display_name) {
                return Some(name);
            }
        }
    }
    for meta in ["META-INF/mods.toml", "META-INF/neoforge.mods.toml"] {
        if let Some(text) = read_zip_text(&mut archive, meta) {
            for line in text.lines() {
                let line = line.split('#').next().unwrap_or("").trim();
                if let Some(rest) = line.strip_prefix("displayName") {
                    if let Some((_, value)) = rest.split_once('=') {
                        if let Some(name) = clean_display_name(value) {
                            return Some(name);
                        }
                    }
                }
            }
        }
    }
    None
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            total = total.saturating_add(dir_size(&entry.path()));
        } else if file_type.is_file() {
            total = total.saturating_add(entry.metadata().map(|meta| meta.len()).unwrap_or(0));
        }
    }
    total
}

fn dto_from_file(
    relative_dir: &str,
    file_name: String,
    is_directory: bool,
    size_bytes: u64,
    enabled: bool,
    sha1: Option<String>,
    entry: Option<&ContentIndexEntry>,
    display_name: Option<String>,
) -> InstalledFileDto {
    InstalledFileDto {
        file_name,
        relative_dir: relative_dir.to_string(),
        is_directory,
        size_bytes,
        enabled,
        sha1: entry.map(|e| e.sha1.clone()).or(sha1),
        source: entry.map(|e| e.source),
        project_id: entry.map(|e| e.project_id.clone()),
        version_id: entry.map(|e| e.version_id.clone()),
        version_number: entry.map(|e| e.version_number.clone()),
        display_name,
    }
}

fn scan_installed_sync(game_dir: &Path, index: &[ContentIndexEntry]) -> Vec<InstalledFileDto> {
    let mut out = Vec::new();
    for relative_dir in ["mods", "resourcepacks", "shaderpacks"] {
        let dir = game_dir.join(relative_dir);
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let full_path = entry.path();
            if file_type.is_dir() {
                let size = dir_size(&full_path);
                let index_entry = find_index_entry(index, relative_dir, &name);
                out.push(dto_from_file(
                    relative_dir,
                    name,
                    true,
                    size,
                    true,
                    None,
                    index_entry,
                    None,
                ));
            } else if file_type.is_file() {
                if relative_dir == "mods" && !(name.ends_with(".jar") || name.ends_with(".jar.disabled")) {
                    continue;
                }
                let enabled = !name.ends_with(".jar.disabled");
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                let index_entry = find_index_entry(index, relative_dir, &name);
                let display_name = if relative_dir == "mods" {
                    read_mod_display_name(&full_path)
                } else {
                    None
                };
                out.push(dto_from_file(
                    relative_dir,
                    name,
                    false,
                    size,
                    enabled,
                    None,
                    index_entry,
                    display_name,
                ));
            }
        }
    }
    out.sort_by(|a, b| {
        let order = |dir: &str| match dir {
            "mods" => 0,
            "resourcepacks" => 1,
            "shaderpacks" => 2,
            _ => 3,
        };
        order(&a.relative_dir)
            .cmp(&order(&b.relative_dir))
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
    });
    out
}

pub async fn catalog_list_installed(
    state: &AppState,
    instance_id: &str,
) -> Result<Vec<InstalledFileDto>, AppError> {
    let _ = instances::load_instance(state, instance_id).await?;
    let game_dir = game_dir_for_instance(&state.paths, instance_id)?;
    tokio::task::spawn_blocking(move || {
        let index = load_content_index(&game_dir);
        Ok::<Vec<InstalledFileDto>, AppError>(scan_installed_sync(&game_dir, &index))
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка чтения установленного контента: {err}")))?
}

fn validate_relative_dir(relative_dir: &str) -> Result<(), AppError> {
    if matches!(relative_dir, "mods" | "resourcepacks" | "shaderpacks") {
        Ok(())
    } else {
        Err(AppError::invalid_input("Недопустимый каталог контента."))
    }
}

/// Переключает мод `.jar` ↔ `.jar.disabled`. Запрещено при запущенной игре (блокировка сборки).
pub async fn catalog_set_file_enabled(
    state: &AppState,
    instance_id: &str,
    relative_dir: &str,
    file_name: &str,
    enabled: bool,
) -> Result<InstalledFileDto, AppError> {
    if relative_dir != "mods" {
        return Err(AppError::invalid_input(
            "Переключать можно только моды (.jar ↔ .jar.disabled).",
        ));
    }
    let uuid = parse_instance_id(instance_id)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let _ = instances::load_instance(state, instance_id).await?;
    let game_dir = game_dir_for_instance(&state.paths, instance_id)?;
    if !crate::catalog::is_safe_component(file_name) {
        return Err(AppError::invalid_input("Некорректное имя файла мода."));
    }
    let mods_dir = game_dir.join("mods");
    let source_path = mods_dir.join(file_name);
    let metadata = fs::symlink_metadata(&source_path).map_err(|_| {
        AppError::coded("FILE_NOT_FOUND", "Файл мода не найден.")
    })?;
    if !metadata.file_type().is_file() {
        return Err(AppError::invalid_input("Переключать можно только файлы модов."));
    }

    let new_name = if enabled {
        if file_name.ends_with(".jar.disabled") {
            file_name.trim_end_matches(".disabled").to_string()
        } else if file_name.ends_with(".jar") {
            file_name.to_string()
        } else {
            return Err(AppError::invalid_input(
                "Включить можно только мод с расширением .jar.disabled.",
            ));
        }
    } else if file_name.ends_with(".jar") {
        format!("{file_name}.disabled")
    } else if file_name.ends_with(".jar.disabled") {
        file_name.to_string()
    } else {
        return Err(AppError::invalid_input(
            "Отключить можно только мод с расширением .jar.",
        ));
    };
    if !crate::catalog::is_safe_component(&new_name) {
        return Err(AppError::invalid_input("Некорректное имя файла мода."));
    }
    let target_path = mods_dir.join(&new_name);
    if new_name != file_name {
        if target_path.exists() {
            return Err(AppError::invalid_input(format!(
                "Файл «{new_name}» уже существует в папке mods — переименование невозможно."
            )));
        }
        fs::rename(&source_path, &target_path).map_err(|err| {
            AppError::storage_io("Не удалось переименовать файл мода.", Some(err.to_string()))
        })?;
        let mut index = load_content_index(&game_dir);
        if let Some(mut entry) = remove_index_entry(&mut index, "mods", file_name) {
            entry.file_name = new_name.clone();
            upsert_index_entry(&mut index, entry);
            save_content_index(&game_dir, &index)?;
        }
    }

    let size = fs::metadata(&target_path).map(|meta| meta.len()).unwrap_or(0);
    let index = load_content_index(&game_dir);
    let entry = find_index_entry(&index, "mods", &new_name);
    let is_enabled = !new_name.ends_with(".jar.disabled");
    state.data_changed(entities::MODS, Some(instance_id));
    let display_name = read_mod_display_name(&target_path);
    Ok(dto_from_file(
        "mods",
        new_name,
        false,
        size,
        is_enabled,
        None,
        entry,
        display_name,
    ))
}

/// Удаляет файл или каталог контента внутри mods/resourcepacks/shaderpacks сборки.
pub async fn catalog_delete_file(
    state: &AppState,
    instance_id: &str,
    relative_dir: &str,
    file_name: &str,
) -> Result<(), AppError> {
    validate_relative_dir(relative_dir)?;
    if !crate::catalog::is_safe_component(file_name) {
        return Err(AppError::invalid_input("Некорректное имя файла контента."));
    }
    let uuid = parse_instance_id(instance_id)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let _ = instances::load_instance(state, instance_id).await?;
    let game_dir = game_dir_for_instance(&state.paths, instance_id)?;
    let path = game_dir.join(relative_dir).join(file_name);
    let metadata = fs::symlink_metadata(&path).map_err(|_| {
        AppError::coded("FILE_NOT_FOUND", "Файл контента не найден.")
    })?;
    if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(&path).map_err(|err| {
            AppError::storage_io("Не удалось удалить каталог контента.", Some(err.to_string()))
        })?;
    } else {
        fs::remove_file(&path).map_err(|err| {
            AppError::storage_io("Не удалось удалить файл контента.", Some(err.to_string()))
        })?;
    }
    let mut index = load_content_index(&game_dir);
    if remove_index_entry(&mut index, relative_dir, file_name).is_some() {
        save_content_index(&game_dir, &index)?;
    }
    state.data_changed(entities::MODS, Some(instance_id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::instances::CreateInstanceInput;
    use crate::test_support::TestEnv;

    #[tokio::test]
    async fn toggles_mods_and_deletes_content_safely() {
        let env = TestEnv::new();
        let created = instances::create_instance(
            &env.state,
            CreateInstanceInput {
                name: "Mods Test".into(),
                minecraft_version: "1.21.1".into(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .unwrap();
        let id = created.instance.id.clone();
        let game_dir = game_dir_for_instance(&env.state.paths, &id).unwrap();
        {
            use std::io::Write;
            let file = fs::File::create(game_dir.join("mods/sodium.jar")).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer
                .write_all(br#"{"schemaVersion":1,"id":"sodium","name":"Sodium"}"#)
                .unwrap();
            writer.finish().unwrap();
        }
        fs::write(game_dir.join("resourcepacks/pack.zip"), b"rp").unwrap();
        fs::create_dir_all(game_dir.join("shaderpacks/shader")).unwrap();
        fs::write(game_dir.join("shaderpacks/shader/a.fsh"), b"shader").unwrap();
        let mut index = Vec::new();
        upsert_index_entry(
            &mut index,
            ContentIndexEntry {
                file_name: "sodium.jar".into(),
                relative_dir: "mods".into(),
                source: CatalogSource::Modrinth,
                project_id: "AANobbMI".into(),
                version_id: "ver1".into(),
                version_number: "0.5".into(),
                sha1: "a".repeat(40),
                installed_at: "2024-01-01T00:00:00Z".into(),
            },
        );
        save_content_index(&game_dir, &index).unwrap();

        let listed = catalog_list_installed(&env.state, &id).await.unwrap();
        let sodium = listed.iter().find(|item| item.file_name == "sodium.jar").unwrap();
        assert!(sodium.enabled);
        assert_eq!(sodium.version_number.as_deref(), Some("0.5"));
        assert_eq!(sodium.display_name.as_deref(), Some("Sodium"));
        assert!(listed.iter().any(|item| item.relative_dir == "shaderpacks" && item.is_directory));

        let disabled = catalog_set_file_enabled(&env.state, &id, "mods", "sodium.jar", false)
            .await
            .unwrap();
        assert_eq!(disabled.file_name, "sodium.jar.disabled");
        assert!(!disabled.enabled);
        assert!(!game_dir.join("mods/sodium.jar").exists());
        assert!(game_dir.join("mods/sodium.jar.disabled").is_file());
        let index = load_content_index(&game_dir);
        assert_eq!(index[0].file_name, "sodium.jar.disabled");

        // Конфликт имён при включении.
        fs::write(game_dir.join("mods/sodium.jar"), b"other").unwrap();
        let conflict = catalog_set_file_enabled(&env.state, &id, "mods", "sodium.jar.disabled", true)
            .await
            .unwrap_err();
        assert_eq!(conflict.code(), "INVALID_INPUT");
        fs::remove_file(game_dir.join("mods/sodium.jar")).unwrap();
        let enabled = catalog_set_file_enabled(&env.state, &id, "mods", "sodium.jar.disabled", true)
            .await
            .unwrap();
        assert_eq!(enabled.file_name, "sodium.jar");
        assert!(enabled.enabled);

        catalog_delete_file(&env.state, &id, "shaderpacks", "shader").await.unwrap();
        assert!(!game_dir.join("shaderpacks/shader").exists());
        let traversal = catalog_delete_file(&env.state, &id, "mods", "../instance.json")
            .await
            .unwrap_err();
        assert_eq!(traversal.code(), "INVALID_INPUT");
        let bad_dir = catalog_delete_file(&env.state, &id, "config", "x").await.unwrap_err();
        assert_eq!(bad_dir.code(), "INVALID_INPUT");
    }
}
