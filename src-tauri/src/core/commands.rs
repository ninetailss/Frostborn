use serde::Serialize;
use tauri::State;

use crate::core::backups::{self, RestoreReportDto, WorldBackupDto, WorldDto};
use crate::core::config::{self, ConfigPatch, ConfigView};
use crate::core::habits::{self, CaptureHabitsInput, HabitApplyReport, HabitSnapshotDto};
use crate::core::import::{self, ImportPreviewDto};
use crate::core::instances::{
    self, CreateInstanceInput, InstanceDetailDto, InstanceListDto, InstancePatch,
};
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoDto {
    pub name: String,
    pub version: String,
    pub os: String,
    pub arch: String,
    pub data_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelTaskResult {
    pub task_id: String,
    pub cancelled: bool,
}

#[tauri::command]
pub async fn get_app_info(state: State<'_, AppState>) -> Result<AppInfoDto, AppError> {
    Ok(AppInfoDto {
        name: "Frostborn".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        data_dir: state.paths.root.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<ConfigView, AppError> {
    Ok(config::get_config(&state).await)
}

#[tauri::command]
pub async fn update_config(
    patch: ConfigPatch,
    state: State<'_, AppState>,
) -> Result<ConfigView, AppError> {
    config::update_config(&state, patch).await
}

#[tauri::command]
pub async fn list_instances(state: State<'_, AppState>) -> Result<InstanceListDto, AppError> {
    instances::list_instances(&state).await
}

#[tauri::command]
pub async fn get_instance(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    instances::get_instance(&state, &instance_id).await
}

#[tauri::command]
pub async fn create_instance(
    input: CreateInstanceInput,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    instances::create_instance(&state, input).await
}

#[tauri::command]
pub async fn update_instance(
    instance_id: String,
    patch: InstancePatch,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    instances::update_instance(&state, &instance_id, patch).await
}

#[tauri::command]
pub async fn delete_instance(instance_id: String, state: State<'_, AppState>) -> Result<(), AppError> {
    instances::delete_instance(&state, &instance_id).await
}

#[tauri::command]
pub fn cancel_task(task_id: String, state: State<'_, AppState>) -> Result<CancelTaskResult, AppError> {
    state.cancel_task(&task_id)?;
    Ok(CancelTaskResult {
        task_id,
        cancelled: true,
    })
}

#[tauri::command]
pub async fn preview_import(path: String) -> Result<ImportPreviewDto, AppError> {
    import::preview_import(path).await
}

#[tauri::command]
pub async fn import_instance(
    path: String,
    name_override: Option<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<InstanceDetailDto, AppError> {
    import::import_instance(&state, path, name_override, task_id).await
}

#[tauri::command]
pub fn get_habits(state: State<'_, AppState>) -> Result<Option<HabitSnapshotDto>, AppError> {
    habits::get_habits(&state)
}

#[tauri::command]
pub async fn capture_habits(
    instance_id: String,
    items: CaptureHabitsInput,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<HabitSnapshotDto, AppError> {
    habits::capture_habits(&state, &instance_id, items, task_id).await
}

#[tauri::command]
pub async fn clear_habits(state: State<'_, AppState>) -> Result<(), AppError> {
    habits::clear_habits(&state).await
}

#[tauri::command]
pub async fn apply_habits(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<HabitApplyReport, AppError> {
    habits::apply_habits_manual(&state, &instance_id).await
}

#[tauri::command]
pub async fn list_worlds(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<WorldDto>, AppError> {
    backups::list_worlds(&state, &instance_id).await
}

#[tauri::command]
pub async fn list_world_backups(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<WorldBackupDto>, AppError> {
    backups::list_world_backups(&state, &instance_id).await
}

#[tauri::command]
pub async fn create_world_backup(
    instance_id: String,
    world_name: Option<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<WorldBackupDto>, AppError> {
    backups::create_world_backup(&state, &instance_id, world_name, task_id).await
}

#[tauri::command]
pub async fn restore_world_backup(
    instance_id: String,
    backup_id: String,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<RestoreReportDto, AppError> {
    backups::restore_world_backup(&state, &instance_id, &backup_id, task_id).await
}

#[tauri::command]
pub async fn delete_world_backup(
    instance_id: String,
    backup_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    backups::delete_world_backup(&state, &instance_id, &backup_id).await
}
