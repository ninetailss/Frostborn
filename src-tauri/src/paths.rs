use std::fs;
use std::path::{Path, PathBuf};

use directories::{BaseDirs, ProjectDirs};
use uuid::Uuid;

use crate::error::AppError;

/// Каталоги игрового окружения внутри `instances/<id>/.minecraft`.
/// Общие `assets/`, `libraries/` и `versions/` живут в `<DATA_DIR>/shared/minecraft`.
pub const GAME_SUBDIRS: &[&str] = &[
    "mods",
    "config",
    "resourcepacks",
    "shaderpacks",
    "saves",
    "natives",
    "logs",
    "crash-reports",
    ".frostborn",
];

/// Все пути Frostborn внутри `<DATA_DIR>`.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub config_file: PathBuf,
    pub accounts_file: PathBuf,
    pub instances_dir: PathBuf,
    pub shared_dir: PathBuf,
    pub habits_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub runtimes_dir: PathBuf,
    pub tools_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub manifests_cache_dir: PathBuf,
    pub icons_cache_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppPaths {
    /// `<DATA_DIR>`: `%APPDATA%\Frostborn` (Windows), `~/Library/Application Support/Frostborn`
    /// (macOS), `~/.local/share/frostborn` (Linux). Старый путь `...\Frostborn\Frostborn\data`
    /// автоматически переносится.
    pub fn resolve() -> Result<Self, AppError> {
        let base = BaseDirs::new().ok_or_else(|| {
            AppError::internal("Не удалось определить системный каталог данных приложения.")
        })?;
        let app_dir = if cfg!(target_os = "linux") {
            "frostborn"
        } else {
            "Frostborn"
        };
        let root = base.data_dir().join(app_dir);
        if let Some(legacy) = ProjectDirs::from("com", "Frostborn", "Frostborn") {
            migrate_legacy_root(&root, legacy.data_dir());
        }
        let paths = Self::from_root(root);
        paths.migrate_legacy_instance_dirs();
        paths.migrate_legacy_instance_caches();
        Ok(paths)
    }

    /// Общий каталог Minecraft-кэша (`versions/`, `libraries/`, `assets/`) для всех сборок.
    pub fn shared_minecraft_dir(&self) -> PathBuf {
        self.shared_dir.join("minecraft")
    }

    pub fn from_root(root: PathBuf) -> Self {
        let instances_dir = root.join("instances");
        let shared_dir = root.join("shared");
        let cache_dir = root.join("cache");
        Self {
            config_file: root.join("config.json"),
            accounts_file: root.join("accounts.json"),
            habits_dir: shared_dir.join("habits"),
            backups_dir: root.join("backups"),
            runtimes_dir: root.join("runtimes"),
            tools_dir: root.join("tools"),
            manifests_cache_dir: cache_dir.join("manifests"),
            icons_cache_dir: cache_dir.join("icons"),
            logs_dir: root.join("logs"),
            instances_dir,
            shared_dir,
            cache_dir,
            root,
        }
    }

    pub fn ensure_dirs(&self) -> Result<(), AppError> {
        let shared_minecraft = self.shared_minecraft_dir();
        let dirs = [
            &self.root,
            &self.instances_dir,
            &self.shared_dir,
            &shared_minecraft,
            &self.habits_dir,
            &self.backups_dir,
            &self.runtimes_dir,
            &self.tools_dir,
            &self.cache_dir,
            &self.manifests_cache_dir,
            &self.icons_cache_dir,
            &self.logs_dir,
        ];
        for dir in dirs {
            fs::create_dir_all(dir).map_err(|err| {
                AppError::storage_io(
                    "Не удалось создать каталоги данных Frostborn.",
                    Some(format!("{}: {err}", dir.display())),
                )
            })?;
        }
        Ok(())
    }

    /// Каталог сборки по её UUID. Поддерживает читаемые папки `Имя (id)` и старые UUID-папки.
    pub fn instance_dir(&self, id: &str) -> Result<PathBuf, AppError> {
        let uuid = parse_instance_id(id)?;
        let canonical = uuid.to_string();
        let legacy = self.instances_dir.join(&canonical);
        if legacy.join("instance.json").is_file() {
            return Ok(legacy);
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.instances_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                }
            }
        }
        let suffix = format!("({})", &uuid.simple().to_string()[..8]);
        // Сначала проверяем каталоги с ожидаемым коротким суффиксом, затем остальные.
        let ordered = dirs
            .iter()
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(&suffix))
            })
            .chain(dirs.iter().filter(|path| {
                !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(&suffix))
            }));
        for path in ordered {
            let json_path = path.join("instance.json");
            let Ok(bytes) = fs::read(&json_path) else {
                continue;
            };
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                continue;
            };
            if value.get("id").and_then(|value| value.as_str()) == Some(canonical.as_str()) {
                return Ok(path.clone());
            }
        }
        // Каталог ещё не создан (или данные повреждены): возвращаем канонический путь,
        // чтобы вызывающий код получил обычную ошибку «сборка не найдена».
        Ok(legacy)
    }

    /// Новый читаемый каталог для создаваемой сборки: `instances/<Имя> (<8 hex id>)`.
    pub fn new_instance_dir(&self, id: &str, name: &str) -> Result<PathBuf, AppError> {
        self.target_instance_dir(id, name, None)
    }

    /// Каталог для переименованной сборки (не совпадает с текущим и не занят другой).
    pub fn renamed_instance_dir(
        &self,
        id: &str,
        name: &str,
        current: &Path,
    ) -> Result<PathBuf, AppError> {
        self.target_instance_dir(id, name, Some(current))
    }

    fn target_instance_dir(
        &self,
        id: &str,
        name: &str,
        current: Option<&Path>,
    ) -> Result<PathBuf, AppError> {
        let uuid = parse_instance_id(id)?;
        let slug = sanitize_folder_slug(name);
        let simple = uuid.simple().to_string();
        for len in [8usize, 12, 36] {
            let candidate = self
                .instances_dir
                .join(format!("{slug} ({})", &simple[..len]));
            if current.is_some_and(|path| path == candidate) || !candidate.exists() {
                return Ok(candidate);
            }
        }
        for suffix in 2..=999 {
            let candidate = self
                .instances_dir
                .join(format!("{slug} ({simple}) {suffix}"));
            if !candidate.exists() {
                return Ok(candidate);
            }
        }
        Err(AppError::storage_io(
            "Не удалось подобрать имя каталога сборки.",
            None,
        ))
    }

    /// Переименовывает старые UUID-каталоги сборок в читаемые `Имя (id)`.
    pub fn migrate_legacy_instance_dirs(&self) {
        let Ok(entries) = fs::read_dir(&self.instances_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.starts_with('.') {
                continue;
            }
            let Ok(uuid) = Uuid::parse_str(&file_name) else {
                continue;
            };
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let json_path = path.join("instance.json");
            let Ok(bytes) = fs::read(&json_path) else {
                continue;
            };
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                continue;
            };
            if value.get("id").and_then(|item| item.as_str()) != Some(file_name.as_str()) {
                continue;
            }
            let name = value
                .get("name")
                .and_then(|item| item.as_str())
                .unwrap_or("instance");
            if let Ok(target) = self.target_instance_dir(&uuid.to_string(), name, Some(&path)) {
                if target != path {
                    let _ = fs::rename(&path, &target);
                }
            }
        }
    }

    /// Переносит общие кэши (`assets/`, `libraries/`, `versions/`) из старых сборок
    /// в `<DATA_DIR>/shared/minecraft`, чтобы не скачивать их заново после обновления.
    pub fn migrate_legacy_instance_caches(&self) {
        let shared = self.shared_minecraft_dir();
        let Ok(entries) = fs::read_dir(&self.instances_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let minecraft = path.join(".minecraft");
            for subdir in ["assets", "libraries", "versions"] {
                let source = minecraft.join(subdir);
                if !source.is_dir() {
                    continue;
                }
                let target = shared.join(subdir);
                let _ = merge_move_dir(&source, &target);
                let _ = fs::remove_dir_all(&source);
            }
        }
    }

    pub fn backups_dir_for(&self, id: &str) -> Result<PathBuf, AppError> {
        let uuid = parse_instance_id(id)?;
        Ok(self.backups_dir.join(uuid.to_string()))
    }
}

/// Рекурсивно переносит файлы из `src` в `dst`; существующие в `dst` файлы не перезаписываются.
fn merge_move_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            merge_move_dir(&entry.path(), &target)?;
        } else if file_type.is_file() {
            if target.exists() {
                let _ = fs::remove_file(entry.path());
            } else if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
                if fs::rename(entry.path(), &target).is_err() {
                    fs::copy(entry.path(), &target)?;
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
    Ok(())
}

/// Безопасное имя папки из названия сборки (без запрещённых в Windows символов).
fn sanitize_folder_slug(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = collapsed.trim().trim_end_matches('.').trim();
    let mut slug = if trimmed.is_empty() {
        "instance".to_string()
    } else {
        trimmed.to_string()
    };
    let stem = slug
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let is_reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if is_reserved {
        slug.push('_');
    }
    let limited: String = slug.chars().take(48).collect();
    let limited = limited.trim_end_matches([' ', '.']).trim();
    if limited.is_empty() {
        "instance".to_string()
    } else {
        limited.to_string()
    }
}

/// Переносит данные из старого каталога `...\Frostborn\Frostborn\data` в новый.
fn migrate_legacy_root(new_root: &Path, legacy_root: &Path) {
    if new_root == legacy_root || !legacy_root.is_dir() {
        return;
    }
    let has_legacy_data = ["config.json", "accounts.json", "instances"]
        .iter()
        .any(|name| legacy_root.join(name).exists());
    if !has_legacy_data {
        return;
    }
    if new_root.join("config.json").exists() || new_root.join("instances").exists() {
        return;
    }
    if fs::create_dir_all(new_root).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(legacy_root) else {
        return;
    };
    for entry in entries.flatten() {
        let target = new_root.join(entry.file_name());
        if target.exists() {
            continue;
        }
        let _ = fs::rename(entry.path(), target);
    }
    let _ = fs::remove_dir(legacy_root);
    if let Some(parent) = legacy_root.parent() {
        if parent != new_root {
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Идентификатор сборки обязан быть UUID: это исключает path traversal в путях.
pub fn parse_instance_id(id: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(id.trim()).map_err(|_| AppError::instance_not_found())
}

pub fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_uuid_instance_id() {
        let paths = AppPaths::from_root(PathBuf::from("root"));
        assert!(paths.instance_dir("../outside").is_err());
        assert!(paths.backups_dir_for("not-a-uuid").is_err());
    }

    #[test]
    fn resolves_uuid_paths_canonically() {
        let paths = AppPaths::from_root(PathBuf::from("root"));
        let id = "5627DD98-E6BE-3C21-B8A8-E92344183641";
        let dir = paths.instance_dir(id).expect("uuid path");
        assert!(dir.starts_with(&paths.instances_dir));
        assert!(dir.ends_with("5627dd98-e6be-3c21-b8a8-e92344183641"));
    }

    #[test]
    fn sanitizes_folder_slug_for_windows() {
        assert_eq!(sanitize_folder_slug("  Моя   сборка  "), "Моя сборка");
        assert_eq!(sanitize_folder_slug("CON"), "CON_");
        assert_eq!(sanitize_folder_slug("a/b:c*?"), "a_b_c__");
        assert_eq!(sanitize_folder_slug("..."), "instance");
    }

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("frostborn-paths-{label}-{}", Uuid::new_v4()))
    }

    #[test]
    fn resolves_readable_instance_dir_and_migrates_legacy() {
        let root = temp_root("readable");
        let paths = AppPaths::from_root(root.clone());
        fs::create_dir_all(&paths.instances_dir).unwrap();
        let id = "5627DD98-E6BE-3C21-B8A8-E92344183641";
        let canonical = id.to_lowercase();
        let legacy = paths.instances_dir.join(&canonical);
        fs::create_dir_all(legacy.join(".minecraft")).unwrap();
        fs::write(
            legacy.join("instance.json"),
            format!(r#"{{"id":"{canonical}","name":"Моя сборка"}}"#),
        )
        .unwrap();

        paths.migrate_legacy_instance_dirs();
        let migrated = paths.instance_dir(id).expect("migrated dir");
        assert_eq!(
            migrated.file_name().unwrap().to_string_lossy(),
            "Моя сборка (5627dd98)"
        );
        assert!(!legacy.exists());
        assert!(paths.instance_dir(id).unwrap().join(".minecraft").is_dir());

        let renamed = paths
            .renamed_instance_dir(id, "Новое имя", &migrated)
            .expect("renamed");
        assert_eq!(
            renamed.file_name().unwrap().to_string_lossy(),
            "Новое имя (5627dd98)"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migrates_legacy_instance_caches_into_shared_minecraft() {
        let root = temp_root("caches");
        let paths = AppPaths::from_root(root.clone());
        let instance = paths.instances_dir.join("Pack (12345678)");
        let mc = instance.join(".minecraft");
        fs::create_dir_all(mc.join("assets/objects/ab")).unwrap();
        fs::write(mc.join("assets/objects/ab/hash"), b"asset").unwrap();
        fs::create_dir_all(mc.join("libraries/com/example")).unwrap();
        fs::write(mc.join("libraries/com/example/lib.jar"), b"lib").unwrap();
        fs::create_dir_all(mc.join("versions/1.21.1")).unwrap();
        fs::write(mc.join("versions/1.21.1/1.21.1.json"), b"{}").unwrap();
        fs::create_dir_all(mc.join("saves/world")).unwrap();
        // Уже существующий в shared файл не перезаписывается.
        let shared = paths.shared_minecraft_dir();
        fs::create_dir_all(shared.join("libraries/com/example")).unwrap();
        fs::write(shared.join("libraries/com/example/lib.jar"), b"shared").unwrap();

        paths.migrate_legacy_instance_caches();

        assert_eq!(
            fs::read(shared.join("assets/objects/ab/hash")).unwrap(),
            b"asset"
        );
        assert_eq!(
            fs::read(shared.join("libraries/com/example/lib.jar")).unwrap(),
            b"shared"
        );
        assert_eq!(
            fs::read(shared.join("versions/1.21.1/1.21.1.json")).unwrap(),
            b"{}"
        );
        assert!(!mc.join("assets").exists());
        assert!(!mc.join("libraries").exists());
        assert!(!mc.join("versions").exists());
        assert!(mc.join("saves/world").is_dir());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn migrates_legacy_nested_data_root() {
        let base = temp_root("nested");
        let new_root = base.join("Frostborn");
        let legacy_root = new_root.join("Frostborn").join("data");
        fs::create_dir_all(legacy_root.join("instances")).unwrap();
        fs::write(legacy_root.join("config.json"), b"{}").unwrap();

        migrate_legacy_root(&new_root, &legacy_root);
        assert!(new_root.join("config.json").is_file());
        assert!(new_root.join("instances").is_dir());
        assert!(!legacy_root.exists());
        let _ = fs::remove_dir_all(base);
    }
}
