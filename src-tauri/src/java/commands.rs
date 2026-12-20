use serde::Serialize;
use tauri::State;

use crate::core::instances;
use crate::error::AppError;
use crate::java::{self, detect, JavaRuntime};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaRequirementDto {
    pub required_major: u32,
}

#[tauri::command]
pub async fn detect_java_runtimes(state: State<'_, AppState>) -> Result<Vec<JavaRuntime>, AppError> {
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || detect::detect_all(&paths))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка поиска Java: {err}")))
}

#[tauri::command]
pub fn get_java_requirement(minecraft_version: String) -> JavaRequirementDto {
    JavaRequirementDto {
        required_major: java::required_java_major(&minecraft_version),
    }
}

#[tauri::command]
pub async fn install_java_runtime(
    major: u32,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<JavaRuntime, AppError> {
    java::adoptium::install_temurin(&state, major, task_id).await
}

#[tauri::command]
pub async fn ensure_java(
    instance_id: String,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<JavaRuntime, AppError> {
    let instance = instances::load_instance(&state, &instance_id).await?;
    java::ensure_runtime_for_instance(&state, &instance, task_id).await
}
