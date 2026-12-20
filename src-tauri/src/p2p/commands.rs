use tauri::State;

use crate::error::AppError;
use crate::p2p::client::{self, P2pJoinResultDto, P2pPreviewDto};
use crate::p2p::host::{self, P2pHostStatusDto, P2pStatusResponse};
use crate::state::AppState;

#[tauri::command]
pub async fn p2p_start_host(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<P2pHostStatusDto, AppError> {
    host::p2p_start_host(&state, &instance_id).await
}

#[tauri::command]
pub async fn p2p_stop_host(state: State<'_, AppState>) -> Result<P2pHostStatusDto, AppError> {
    host::p2p_stop_host(&state).await
}

#[tauri::command]
pub fn p2p_get_status(state: State<'_, AppState>) -> P2pStatusResponse {
    host::p2p_get_status(&state)
}

#[tauri::command]
pub async fn p2p_preview_join(
    code: String,
    target_instance_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<P2pPreviewDto, AppError> {
    client::p2p_preview_join(&state, code, target_instance_id).await
}

#[tauri::command]
pub async fn p2p_join(
    code: String,
    target_instance_id: Option<String>,
    task_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<P2pJoinResultDto, AppError> {
    client::p2p_join(&state, code, target_instance_id, task_id).await
}
