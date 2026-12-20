use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use uuid::Uuid;

use crate::error::AppError;

/// Каталоги игрового окружения внутри `instances/<id>/.minecraft`.
pub const GAME_SUBDIRS: &[&str] = &[
    "mods",
    "config",
    "resourcepacks",
    "shaderpacks",
    "saves",
    "versions",
    "libraries",
    "assets",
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
    /// `<DATA_DIR>` через `directories::ProjectDirs`.
    pub fn resolve() -> Result<Self, AppError> {
        let dirs = ProjectDirs::from("com", "Frostborn", "Frostborn").ok_or_else(|| {
            AppError::internal("Не удалось определить системный каталог данных приложения.")
        })?;
        Ok(Self::from_root(dirs.data_dir().to_path_buf()))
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
        let dirs = [
            &self.root,
            &self.instances_dir,
            &self.shared_dir,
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

    pub fn instance_dir(&self, id: &str) -> Result<PathBuf, AppError> {
        let uuid = parse_instance_id(id)?;
        Ok(self.instances_dir.join(uuid.to_string()))
    }

    pub fn backups_dir_for(&self, id: &str) -> Result<PathBuf, AppError> {
        let uuid = parse_instance_id(id)?;
        Ok(self.backups_dir.join(uuid.to_string()))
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
}
