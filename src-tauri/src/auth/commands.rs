use tauri::State;

use crate::auth::accounts::{self, AccountType, AccountsView};
use crate::auth::elyby::{self, ElybyFlowDto};
use crate::auth::microsoft::{self, MicrosoftFlowDto, MicrosoftPollDto};
use crate::auth::offline::{self, OfflinePreview};
use crate::error::AppError;
use crate::state::AppState;

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> Result<AccountsView, AppError> {
    Ok(accounts::list_accounts(&state).await)
}

#[tauri::command]
pub fn preview_offline_uuid(nick: String) -> Result<OfflinePreview, AppError> {
    offline::preview_offline_account(&nick)
}

#[tauri::command]
pub async fn add_offline_account(nick: String, state: State<'_, AppState>) -> Result<AccountsView, AppError> {
    accounts::add_offline_account(&state, &nick).await
}

#[tauri::command]
pub async fn set_active_account(
    account_id: String,
    state: State<'_, AppState>,
) -> Result<AccountsView, AppError> {
    accounts::set_active_account(&state, &account_id).await
}

#[tauri::command]
pub async fn remove_account(
    account_id: String,
    state: State<'_, AppState>,
) -> Result<AccountsView, AppError> {
    accounts::remove_account(&state, &account_id).await
}

#[tauri::command]
pub async fn begin_microsoft_login(state: State<'_, AppState>) -> Result<MicrosoftFlowDto, AppError> {
    microsoft::begin_microsoft_login(&state).await
}

#[tauri::command]
pub async fn poll_microsoft_login(
    flow_id: String,
    state: State<'_, AppState>,
) -> Result<MicrosoftPollDto, AppError> {
    microsoft::poll_microsoft_login(&state, &flow_id).await
}

#[tauri::command]
pub async fn cancel_microsoft_login(
    flow_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    microsoft::cancel_microsoft_login(&state, &flow_id).await
}

#[tauri::command]
pub async fn begin_elyby_login(state: State<'_, AppState>) -> Result<ElybyFlowDto, AppError> {
    elyby::begin_elyby_login(&state).await
}

#[tauri::command]
pub async fn complete_elyby_login(
    flow_id: String,
    state: State<'_, AppState>,
) -> Result<AccountsView, AppError> {
    elyby::complete_elyby_login(&state, &flow_id).await
}

#[tauri::command]
pub async fn cancel_elyby_login(
    flow_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    elyby::cancel_elyby_login(&state, &flow_id).await
}

#[tauri::command]
pub async fn refresh_account(
    account_id: String,
    state: State<'_, AppState>,
) -> Result<AccountsView, AppError> {
    let account = accounts::load_account(&state, &account_id).await?;
    match account.account_type {
        AccountType::Offline => {
            // Оффлайн-аккаунт не имеет сетевой сессии: пересчитываем UUID из ника для проверки целостности.
            let nickname = offline::normalize_nickname(&account.username)?;
            let uuid = offline::offline_uuid(&nickname).hyphenated().to_string();
            if uuid != account.uuid {
                let mut updated = account.clone();
                updated.uuid = uuid;
                accounts::update_account(&state, updated).await?;
            }
        }
        AccountType::Microsoft => {
            microsoft::force_refresh_account(&state, account).await?;
        }
        AccountType::Elyby => {
            elyby::force_refresh_account(&state, account).await?;
        }
    }
    Ok(accounts::list_accounts(&state).await)
}
