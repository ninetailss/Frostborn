use tauri::State;

use crate::core::instances;
use crate::diagnostics::crash::{self, CrashAnalysis};
use crate::error::AppError;
use crate::minecraft::launch::ConsoleHistoryDto;
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

#[tauri::command]
pub fn get_console_history(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<ConsoleHistoryDto, AppError> {
    let uuid = parse_instance_id(&instance_id)?;
    Ok(state.session_hub.history_for(&uuid))
}

#[tauri::command]
pub async fn analyze_last_crash(
    instance_id: String,
    state: State<'_, AppState>,
) -> Result<Option<CrashAnalysis>, AppError> {
    let uuid = parse_instance_id(&instance_id)?;
    let history = state.session_hub.history_for(&uuid);
    if let Some(analysis) = history
        .session
        .as_ref()
        .filter(|session| !session.running)
        .and_then(|session| session.crash_analysis.clone())
    {
        return Ok(Some(analysis));
    }
    let instance = instances::load_instance(&state, &instance_id).await?;
    let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
    let has_crash_files = crash::newest_crash_report(&game_dir).is_some()
        || game_dir.join("logs").join("latest.log").is_file();
    if !has_crash_files {
        return Ok(None);
    }
    let exit_code = instance
        .last_session
        .as_ref()
        .and_then(|session| session.exit_code);
    Ok(Some(crash::analyze_crash(
        &instance.minecraft_version,
        &game_dir,
        exit_code,
        &[],
    )))
}
