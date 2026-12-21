use tauri::State;

use crate::core::instances::{self, InstanceDetailDto, LoaderKind};
use crate::core::progress::begin_task;
use crate::error::AppError;
use crate::minecraft::files::{self, IntegrityReport};
use crate::minecraft::launch::{self, LaunchStartedDto};
use crate::minecraft::loaders::{self, LoaderVersionListDto};
use crate::minecraft::version::{self, MinecraftVersionListDto};
use crate::paths::parse_instance_id;
use crate::state::AppState;

#[tauri::command]
pub async fn list_minecraft_versions(
    state: State<'_, AppState>,
) -> Result<MinecraftVersionListDto, AppError> {
    version::list_versions(&state).await
}

#[tauri::command]
pub async fn list_loader_versions(
    loader_kind: LoaderKind,
    minecraft_version: String,
    state: State<'_, AppState>,
) -> Result<LoaderVersionListDto, AppError> {
    loaders::list_loader_versions(&state, loader_kind, &minecraft_version).await
}

#[tauri::command]
pub async fn install_loader(
    instance_id: String,
    loader_kind: LoaderKind,
    loader_version: String,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    loaders::install_loader(&state, &instance_id, loader_kind, loader_version, task_id).await
}

#[tauri::command]
pub async fn ensure_instance_files(
    instance_id: String,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<IntegrityReport, AppError> {
    // Операционная блокировка сборки: исключает параллельные проверки/починку/запуск.
    let uuid = parse_instance_id(&instance_id)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let instance = instances::load_instance(&state, &instance_id).await?;
    let (task_id, reporter) = begin_task(&state, task_id, "minecraft", "Подготовка файлов игры")?;
    let result = files::ensure_files(&state, &instance, &reporter).await;
    match &result {
        Ok(report) => reporter.finish_ok(Some(&format!("Файлы готовы: {}", report.checked))),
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

#[tauri::command]
pub async fn verify_instance_files(
    instance_id: String,
    repair: bool,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<IntegrityReport, AppError> {
    // Во время игры natives/библиотеки заняты процессом JVM — проверка и починка запрещены.
    let uuid = parse_instance_id(&instance_id)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let instance = instances::load_instance(&state, &instance_id).await?;
    let label = if repair {
        "Проверка и починка файлов"
    } else {
        "Проверка файлов"
    };
    let (task_id, reporter) = begin_task(&state, task_id, "minecraft", label)?;
    let result = files::verify_files(&state, &instance, repair, &reporter).await;
    match &result {
        Ok(report) => reporter.finish_ok(Some(&format!("Проверено файлов: {}", report.checked))),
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

#[tauri::command]
pub async fn launch_instance(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<LaunchStartedDto, AppError> {
    launch::launch_instance(&state, &instance_id).await
}

#[tauri::command]
pub async fn stop_instance(instance_id: String, state: State<'_, AppState>) -> Result<(), AppError> {
    launch::stop_instance(&state, &instance_id).await
}
