use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::config::HabitsConfig;
use crate::core::instances;
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

pub const HABITS_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HabitItems {
    pub options_txt: bool,
    pub servers_dat: bool,
    pub resourcepacks: bool,
}

impl Default for HabitItems {
    fn default() -> Self {
        Self {
            options_txt: true,
            servers_dat: true,
            resourcepacks: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HabitCounts {
    pub options_txt: u32,
    pub servers_dat: u32,
    pub resourcepacks: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitFile {
    pub schema_version: u32,
    pub items: HabitItems,
    pub captured_at: String,
    pub source_instance_id: String,
    pub source_instance_name: String,
    pub counts: HabitCounts,
    #[serde(default)]
    pub size_bytes: u64,
}

/// DTO снимка для UI (camelCase).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HabitSnapshotDto {
    pub captured_at: String,
    pub source_instance_id: String,
    pub source_instance_name: String,
    pub options_txt: bool,
    pub servers_dat: bool,
    pub resourcepack_count: u32,
    pub size_bytes: u64,
}

impl HabitSnapshotDto {
    fn from_file(file: &HabitFile) -> Self {
        Self {
            captured_at: file.captured_at.clone(),
            source_instance_id: file.source_instance_id.clone(),
            source_instance_name: file.source_instance_name.clone(),
            options_txt: file.items.options_txt && file.counts.options_txt > 0,
            servers_dat: file.items.servers_dat && file.counts.servers_dat > 0,
            resourcepack_count: if file.items.resourcepacks {
                file.counts.resourcepacks
            } else {
                0
            },
            size_bytes: file.size_bytes,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptureHabitsInput {
    pub options_txt: bool,
    pub servers_dat: bool,
    pub resourcepacks: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HabitApplyReport {
    pub options_txt: bool,
    pub servers_dat: bool,
    pub resourcepacks: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HabitTrigger {
    Create,
    Import,
}

fn habit_meta_path(habits_dir: &Path) -> PathBuf {
    habits_dir.join("habit.json")
}

fn read_habit_file(habits_dir: &Path) -> Result<Option<HabitFile>, AppError> {
    let path = habit_meta_path(habits_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let file: HabitFile = storage::read_json(&path).map_err(|err| {
        AppError::coded_details(
            "HABIT_INVALID",
            "Файл снимка «Мои привычки» повреждён.",
            err.to_string(),
        )
    })?;
    if file.schema_version != HABITS_SCHEMA_VERSION {
        return Err(AppError::coded_details(
            "HABIT_INVALID",
            "Неподдерживаемая версия снимка «Мои привычки».",
            format!("schema_version = {}", file.schema_version),
        ));
    }
    Ok(Some(file))
}

pub fn get_habits(state: &AppState) -> Result<Option<HabitSnapshotDto>, AppError> {
    Ok(read_habit_file(&state.paths.habits_dir)?.map(|file| HabitSnapshotDto::from_file(&file)))
}

fn copy_tree_contents(src: &Path, dst: &Path, stats: &mut (u64, u64)) -> Result<(), AppError> {
    let entries = fs::read_dir(src).map_err(|err| {
        AppError::storage_io(
            "Не удалось прочитать каталог ресурспаков.",
            Some(format!("{}: {err}", src.display())),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            AppError::storage_io("Ошибка чтения каталога ресурспаков.", Some(err.to_string()))
        })?;
        let file_type = entry.file_type().map_err(|err| {
            AppError::storage_io("Ошибка чтения типа файла ресурспака.", Some(err.to_string()))
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            fs::create_dir_all(&target).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог ресурспака.", Some(err.to_string()))
            })?;
            copy_tree_contents(&entry.path(), &target, stats)?;
        } else if file_type.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|err| {
                    AppError::storage_io("Не удалось создать каталог ресурспака.", Some(err.to_string()))
                })?;
            }
            fs::copy(entry.path(), &target).map_err(|err| {
                AppError::storage_io(
                    "Не удалось скопировать файл ресурспака.",
                    Some(format!("{}: {err}", entry.path().display())),
                )
            })?;
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            stats.0 += 1;
            stats.1 += size;
        }
    }
    Ok(())
}

fn count_top_level_entries(dir: &Path) -> u32 {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_type().map(|t| !t.is_symlink()).unwrap_or(false))
                .count() as u32
        })
        .unwrap_or(0)
}

/// Создаёт снимок в staging-каталоге и атомарно заменяет им `shared/habits/`.
fn capture_sync(
    game_dir: &Path,
    habits_dir: &Path,
    items: HabitItems,
    source_instance_id: String,
    source_instance_name: String,
) -> Result<HabitFile, AppError> {
    if !items.options_txt && !items.servers_dat && !items.resourcepacks {
        return Err(AppError::coded(
            "HABIT_EMPTY",
            "Выберите хотя бы один элемент для сохранения в «Мои привычки».",
        ));
    }
    let shared_dir = habits_dir.parent().ok_or_else(|| {
        AppError::storage_io("Некорректный путь каталога привычек.", None)
    })?;
    fs::create_dir_all(shared_dir).map_err(|err| {
        AppError::storage_io("Не удалось создать каталог shared.", Some(err.to_string()))
    })?;
    let staging = shared_dir.join(format!(".habits-staging-{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&staging).map_err(|err| {
        AppError::storage_io("Не удалось создать временный каталог привычек.", Some(err.to_string()))
    })?;

    let build_result: Result<HabitFile, AppError> = (|| {
        let mut counts = HabitCounts::default();
        let mut size_bytes = 0u64;
        let mut resourcepack_stats = (0u64, 0u64);

        if items.options_txt {
            let source = game_dir.join("options.txt");
            if source.is_file() {
                let target = staging.join("options.txt");
                fs::copy(&source, &target).map_err(|err| {
                    AppError::storage_io("Не удалось скопировать options.txt.", Some(err.to_string()))
                })?;
                counts.options_txt = 1;
                size_bytes += fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            }
        }
        if items.servers_dat {
            let source = game_dir.join("servers.dat");
            if source.is_file() {
                let target = staging.join("servers.dat");
                fs::copy(&source, &target).map_err(|err| {
                    AppError::storage_io("Не удалось скопировать servers.dat.", Some(err.to_string()))
                })?;
                counts.servers_dat = 1;
                size_bytes += fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            }
        }
        if items.resourcepacks {
            let source = game_dir.join("resourcepacks");
            if source.is_dir() {
                let top_level = count_top_level_entries(&source);
                if top_level > 0 {
                    let target = staging.join("resourcepacks");
                    fs::create_dir_all(&target).map_err(|err| {
                        AppError::storage_io(
                            "Не удалось создать каталог ресурспаков снимка.",
                            Some(err.to_string()),
                        )
                    })?;
                    copy_tree_contents(&source, &target, &mut resourcepack_stats)?;
                    counts.resourcepacks = top_level;
                    size_bytes += resourcepack_stats.1;
                }
            }
        }

        if counts.options_txt == 0 && counts.servers_dat == 0 && counts.resourcepacks == 0 {
            return Err(AppError::coded(
                "HABIT_EMPTY",
                "В выбранных элементах сборки нет данных: добавьте options.txt, servers.dat или ресурспаки и повторите сохранение.",
            ));
        }

        let file = HabitFile {
            schema_version: HABITS_SCHEMA_VERSION,
            items,
            captured_at: now_rfc3339(),
            source_instance_id,
            source_instance_name,
            counts,
            size_bytes,
        };
        storage::write_json(&habit_meta_path(&staging), &file, false).map_err(|err| {
            AppError::storage_io("Не удалось сохранить habit.json.", Some(err.to_string()))
        })?;
        Ok(file)
    })();

    let file = match build_result {
        Ok(file) => file,
        Err(err) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }
    };

    // Атомарная замена: старая версия временно переименовывается, затем удаляется.
    let backup = shared_dir.join(format!(".habits-old-{}", Uuid::new_v4().simple()));
    let had_old = habits_dir.exists();
    if had_old {
        if let Err(err) = fs::rename(habits_dir, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(AppError::storage_io(
                "Не удалось заменить предыдущий снимок привычек.",
                Some(err.to_string()),
            ));
        }
    }
    if let Err(err) = fs::rename(&staging, habits_dir) {
        if had_old {
            let _ = fs::rename(&backup, habits_dir);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(AppError::storage_io(
            "Не удалось сохранить снимок привычек.",
            Some(err.to_string()),
        ));
    }
    if had_old {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(file)
}

pub async fn capture_habits(
    state: &AppState,
    instance_id: &str,
    input: CaptureHabitsInput,
    task_id: Option<String>,
) -> Result<HabitSnapshotDto, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let _habits_guard = state.habits_lock.lock().await;
    let instance = instances::load_instance(state, instance_id).await?;
    let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
    let habits_dir = state.paths.habits_dir.clone();
    let items = HabitItems {
        options_txt: input.options_txt,
        servers_dat: input.servers_dat,
        resourcepacks: input.resourcepacks,
    };
    let source_name = instance.name.clone();
    let source_id = instance.id.clone();

    let _ = task_id; // снимок небольшой; операция выполняется без отдельной задачи отмены
    let file = tokio::task::spawn_blocking(move || {
        capture_sync(&game_dir, &habits_dir, items, source_id, source_name)
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка сохранения привычек: {err}")))??;
    state.data_changed(entities::HABITS, None);
    Ok(HabitSnapshotDto::from_file(&file))
}

pub async fn clear_habits(state: &AppState) -> Result<(), AppError> {
    let _habits_guard = state.habits_lock.lock().await;
    let habits_dir = state.paths.habits_dir.clone();
    tokio::task::spawn_blocking(move || {
        if habits_dir.exists() {
            fs::remove_dir_all(&habits_dir).map_err(|err| {
                AppError::storage_io("Не удалось удалить снимок привычек.", Some(err.to_string()))
            })?;
        }
        Ok::<(), AppError>(())
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка удаления привычек: {err}")))??;
    state.data_changed(entities::HABITS, None);
    Ok(())
}

fn apply_sync(habits_dir: &Path, game_dir: &Path, config: &HabitsConfig) -> Result<HabitApplyReport, AppError> {
    let Some(file) = read_habit_file(habits_dir)? else {
        return Err(AppError::coded(
            "HABIT_EMPTY",
            "Снимок «Мои привычки» ещё не сохранён. Сохраните его из сборки на вкладке «Обзор».",
        ));
    };
    let mut report = HabitApplyReport::default();
    let use_options = config.apply_options && file.items.options_txt;
    let use_servers = config.apply_servers && file.items.servers_dat;
    let use_resourcepacks = config.apply_resourcepacks && file.items.resourcepacks;

    if use_options {
        let source = habits_dir.join("options.txt");
        if source.is_file() {
            fs::copy(&source, game_dir.join("options.txt")).map_err(|err| {
                AppError::storage_io("Не удалось применить options.txt из привычек.", Some(err.to_string()))
            })?;
            report.options_txt = true;
            report.bytes += fs::metadata(game_dir.join("options.txt")).map(|m| m.len()).unwrap_or(0);
        }
    }
    if use_servers {
        let source = habits_dir.join("servers.dat");
        if source.is_file() {
            fs::copy(&source, game_dir.join("servers.dat")).map_err(|err| {
                AppError::storage_io("Не удалось применить servers.dat из привычек.", Some(err.to_string()))
            })?;
            report.servers_dat = true;
            report.bytes += fs::metadata(game_dir.join("servers.dat")).map(|m| m.len()).unwrap_or(0);
        }
    }
    if use_resourcepacks {
        let source_root = habits_dir.join("resourcepacks");
        if source_root.is_dir() {
            let target_root = game_dir.join("resourcepacks");
            fs::create_dir_all(&target_root).map_err(|err| {
                AppError::storage_io("Не удалось создать каталог resourcepacks.", Some(err.to_string()))
            })?;
            let entries = fs::read_dir(&source_root).map_err(|err| {
                AppError::storage_io("Не удалось прочитать ресурспаки снимка.", Some(err.to_string()))
            })?;
            let mut stats = (0u64, 0u64);
            for entry in entries {
                let entry = entry.map_err(|err| {
                    AppError::storage_io("Ошибка чтения ресурспака снимка.", Some(err.to_string()))
                })?;
                let file_type = entry.file_type().map_err(|err| {
                    AppError::storage_io("Ошибка чтения типа ресурспака.", Some(err.to_string()))
                })?;
                if file_type.is_symlink() {
                    continue;
                }
                let target = target_root.join(entry.file_name());
                if file_type.is_dir() {
                    if target.exists() && !target.is_dir() {
                        let _ = fs::remove_file(&target);
                    }
                    fs::create_dir_all(&target).map_err(|err| {
                        AppError::storage_io("Не удалось создать каталог ресурспака.", Some(err.to_string()))
                    })?;
                    copy_tree_contents(&entry.path(), &target, &mut stats)?;
                    report.resourcepacks += 1;
                } else if file_type.is_file() {
                    if target.is_dir() {
                        let _ = fs::remove_dir_all(&target);
                    }
                    fs::copy(entry.path(), &target).map_err(|err| {
                        AppError::storage_io("Не удалось применить ресурспак из привычек.", Some(err.to_string()))
                    })?;
                    stats.0 += 1;
                    stats.1 += entry.metadata().map(|m| m.len()).unwrap_or(0);
                    report.resourcepacks += 1;
                }
            }
            report.bytes += stats.1;
        }
    }
    Ok(report)
}

fn enabled_flags(config: &HabitsConfig) -> Option<HabitsConfig> {
    if !config.enabled {
        return None;
    }
    Some(config.clone())
}

/// Автоматически применяет привычки к новой сборке (создание/импорт/модпак/P2P) до её публикации.
/// Если снимка нет или автоприменение выключено — ничего не делает.
pub async fn apply_for_new_game_dir(
    state: &AppState,
    game_dir: &Path,
    trigger: HabitTrigger,
) -> Result<Option<HabitApplyReport>, AppError> {
    // Полноценный async-read: try_read при занятом локале молча пропускал автоприменение.
    let config = state.config.read().await.habits.clone();
    let Some(flags) = enabled_flags(&config) else {
        return Ok(None);
    };
    match trigger {
        HabitTrigger::Create if !flags.apply_on_create => return Ok(None),
        HabitTrigger::Import if !flags.apply_on_import => return Ok(None),
        _ => {}
    }
    let _habits_guard = state.habits_lock.lock().await;
    if read_habit_file(&state.paths.habits_dir)?.is_none() {
        return Ok(None);
    }
    let habits_dir = state.paths.habits_dir.clone();
    let game_dir_owned = game_dir.to_path_buf();
    let report = tokio::task::spawn_blocking(move || apply_sync(&habits_dir, &game_dir_owned, &flags))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка применения привычек: {err}")))??;
    Ok(Some(report))
}

/// Ручное применение привычек к существующей сборке (запрещено при запущенной игре).
pub async fn apply_habits_manual(state: &AppState, instance_id: &str) -> Result<HabitApplyReport, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let _habits_guard = state.habits_lock.lock().await;
    let game_dir = game_dir_for_instance(&state.paths, instance_id)?;
    let config = state.config.read().await.habits.clone();
    let habits_dir = state.paths.habits_dir.clone();
    let report = tokio::task::spawn_blocking(move || apply_sync(&habits_dir, &game_dir, &config))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка применения привычек: {err}")))??;
    state.data_changed(entities::INSTANCES, Some(instance_id));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    fn write(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, content).expect("write");
    }

    #[tokio::test]
    async fn capture_apply_merge_resourcepacks_and_empty_error() {
        let env = TestEnv::new();
        let created = instances::create_instance(
            &env.state,
            instances::CreateInstanceInput {
                name: "Source".to_string(),
                minecraft_version: "1.21.1".to_string(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .expect("create");
        let source_game = game_dir_for_instance(&env.state.paths, &created.instance.id).expect("game dir");
        write(&source_game.join("options.txt"), b"lang:ru_ru\n");
        write(&source_game.join("servers.dat"), b"SERVER-DATA");
        write(&source_game.join("resourcepacks/pack.zip"), b"zip-pack");
        write(&source_game.join("resourcepacks/folder/pack.mcmeta"), b"meta");

        // Пустой выбор → HABIT_EMPTY.
        let empty = capture_habits(
            &env.state,
            &created.instance.id,
            CaptureHabitsInput::default(),
            None,
        )
        .await
        .expect_err("empty");
        assert_eq!(empty.code(), "HABIT_EMPTY");

        let snapshot = capture_habits(
            &env.state,
            &created.instance.id,
            CaptureHabitsInput {
                options_txt: true,
                servers_dat: true,
                resourcepacks: true,
            },
            None,
        )
        .await
        .expect("capture");
        assert_eq!(snapshot.resourcepack_count, 2);
        assert!(snapshot.options_txt && snapshot.servers_dat);
        assert!(snapshot.size_bytes > 0);
        assert!(env.state.paths.habits_dir.join("habit.json").is_file());
        assert!(env.state.paths.habits_dir.join("resourcepacks/folder/pack.mcmeta").is_file());

        // Целевая сборка: существующий ресурспак сохраняется, одноимённый перезаписывается, options.txt заменяется.
        let target = instances::create_instance(
            &env.state,
            instances::CreateInstanceInput {
                name: "Target".to_string(),
                minecraft_version: "1.21.1".to_string(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .expect("target");
        let target_game = game_dir_for_instance(&env.state.paths, &target.instance.id).expect("target dir");
        write(&target_game.join("options.txt"), b"old-options");
        write(&target_game.join("resourcepacks/other.zip"), b"other");
        write(&target_game.join("resourcepacks/pack.zip"), b"old-pack");

        let report = apply_habits_manual(&env.state, &target.instance.id).await.expect("apply");
        assert!(report.options_txt && report.servers_dat);
        assert_eq!(report.resourcepacks, 2);
        assert_eq!(fs::read(target_game.join("options.txt")).expect("options"), b"lang:ru_ru\n");
        assert_eq!(fs::read(target_game.join("servers.dat")).expect("servers"), b"SERVER-DATA");
        assert_eq!(fs::read(target_game.join("resourcepacks/pack.zip")).expect("pack"), b"zip-pack");
        assert_eq!(fs::read(target_game.join("resourcepacks/other.zip")).expect("other"), b"other");
        assert!(target_game.join("resourcepacks/folder/pack.mcmeta").is_file());

        // Отключённые флаги не применяются.
        let mut config = env.state.config.read().await.clone();
        config.habits.apply_servers = false;
        config.habits.apply_resourcepacks = false;
        fs::write(env.state.paths.config_file.clone(), serde_json::to_vec(&config).expect("json")).expect("write cfg");
        *env.state.config.write().await = config;
        write(&target_game.join("servers.dat"), b"NEW-SERVER");
        let report2 = apply_habits_manual(&env.state, &target.instance.id).await.expect("apply2");
        assert!(report2.options_txt);
        assert!(!report2.servers_dat);
        assert_eq!(report2.resourcepacks, 0);
        assert_eq!(fs::read(target_game.join("servers.dat")).expect("servers"), b"NEW-SERVER");

        clear_habits(&env.state).await.expect("clear");
        assert!(get_habits(&env.state).expect("get").is_none());
        let missing = apply_habits_manual(&env.state, &target.instance.id).await.expect_err("no habits");
        assert_eq!(missing.code(), "HABIT_EMPTY");
    }
}
