use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::offline;
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::paths::AppPaths;
use crate::state::AppState;

pub const ACCOUNTS_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountType {
    Microsoft,
    Elyby,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicrosoftTokens {
    pub refresh_token: String,
    pub minecraft_access_token: String,
    pub minecraft_token_expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xuid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElybyTokens {
    pub refresh_token: String,
    pub minecraft_access_token: String,
    pub client_token: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    #[serde(rename = "type")]
    pub account_type: AccountType,
    pub username: String,
    pub uuid: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub skin_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microsoft: Option<MicrosoftTokens>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elyby: Option<ElybyTokens>,
    #[serde(default)]
    pub needs_reauth: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountsFile {
    pub schema_version: u32,
    pub active_account_id: Option<String>,
    pub accounts: Vec<Account>,
}

impl Default for AccountsFile {
    fn default() -> Self {
        Self {
            schema_version: ACCOUNTS_SCHEMA_VERSION,
            active_account_id: None,
            accounts: Vec::new(),
        }
    }
}

/// Безопасное представление аккаунта для frontend: без токенов и внутренних данных.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub id: String,
    #[serde(rename = "type")]
    pub account_type: AccountType,
    pub username: String,
    pub uuid: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub skin_url: Option<String>,
    pub active: bool,
    pub needs_reauth: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsView {
    pub active_account_id: Option<String>,
    pub accounts: Vec<AccountSummary>,
}

impl AccountsView {
    pub fn from_file(file: &AccountsFile) -> Self {
        let accounts = file
            .accounts
            .iter()
            .map(|account| AccountSummary {
                id: account.id.clone(),
                account_type: account.account_type,
                username: account.username.clone(),
                uuid: account.uuid.clone(),
                created_at: account.created_at.clone(),
                last_used_at: account.last_used_at.clone(),
                skin_url: account.skin_url.clone(),
                active: file.active_account_id.as_deref() == Some(account.id.as_str()),
                needs_reauth: account.needs_reauth,
            })
            .collect();
        Self {
            active_account_id: file.active_account_id.clone(),
            accounts,
        }
    }
}

pub fn load_or_create(paths: &AppPaths) -> Result<AccountsFile, AppError> {
    if !paths.accounts_file.exists() {
        let file = AccountsFile::default();
        save_accounts(&paths.accounts_file, &file)?;
        return Ok(file);
    }

    let mut file: AccountsFile = storage::read_json(&paths.accounts_file).map_err(|err| {
        AppError::storage_io(
            "Не удалось прочитать accounts.json. Исправьте или удалите повреждённый файл.",
            Some(err.to_string()),
        )
    })?;

    if file.schema_version == 0 {
        file.schema_version = ACCOUNTS_SCHEMA_VERSION;
    }
    if file.schema_version > ACCOUNTS_SCHEMA_VERSION {
        return Err(AppError::storage_io(
            format!(
                "accounts.json создан более новой версией Frostborn (schema_version = {}).",
                file.schema_version
            ),
            None,
        ));
    }
    validate_accounts_file(&file)?;

    // Если активный аккаунт был удалён вручную, выбираем первый доступный.
    let active_is_valid = file
        .active_account_id
        .as_deref()
        .map(|id| file.accounts.iter().any(|account| account.id == id))
        .unwrap_or(true);
    if !active_is_valid {
        file.active_account_id = file.accounts.first().map(|account| account.id.clone());
    }
    Ok(file)
}

pub fn save_accounts(path: &Path, file: &AccountsFile) -> Result<(), AppError> {
    validate_accounts_file(file)?;
    // Файл содержит данные аккаунтов, поэтому на Unix запись закрыта правами 0600.
    storage::write_json(path, file, true)
        .map_err(|err| AppError::storage_io("Не удалось сохранить accounts.json.", Some(err.to_string())))
}

fn validate_accounts_file(file: &AccountsFile) -> Result<(), AppError> {
    if file.schema_version != ACCOUNTS_SCHEMA_VERSION {
        return Err(AppError::storage_io(
            format!("Неподдерживаемая версия схемы accounts.json: {}.", file.schema_version),
            None,
        ));
    }
    let mut ids = std::collections::HashSet::new();
    for account in &file.accounts {
        if account.id.trim().is_empty() || account.username.trim().is_empty() || account.uuid.trim().is_empty() {
            return Err(AppError::storage_io(
                "accounts.json содержит аккаунт с пустыми обязательными полями.",
                None,
            ));
        }
        if !ids.insert(account.id.as_str()) {
            return Err(AppError::storage_io(
                "accounts.json содержит повторяющийся идентификатор аккаунта.",
                None,
            ));
        }
        if Uuid::parse_str(&account.id).is_err() || Uuid::parse_str(&account.uuid).is_err() {
            return Err(AppError::storage_io(
                "accounts.json содержит некорректный UUID аккаунта.",
                None,
            ));
        }
        match account.account_type {
            AccountType::Microsoft if account.microsoft.is_none() => {
                return Err(AppError::storage_io(
                    "accounts.json: Microsoft-аккаунт не содержит токенов.",
                    None,
                ));
            }
            AccountType::Elyby if account.elyby.is_none() => {
                return Err(AppError::storage_io(
                    "accounts.json: Ely.by-аккаунт не содержит токенов.",
                    None,
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Данные аккаунта, необходимые ядру запуска (ник, UUID, токен, тип, authlib-injector).
#[derive(Debug, Clone)]
pub struct LaunchAccount {
    #[allow(dead_code)] // используется при обновлении привязки аккаунта в следующих этапах
    pub account_id: String,
    pub username: String,
    pub uuid_hex: String,
    pub access_token: String,
    pub user_type: String,
    /// XUID Xbox Live для `${auth_xuid}` (пустая строка для оффлайн/Ely.by).
    pub xuid: String,
    pub authlib_agent: Option<std::path::PathBuf>,
}

/// Выбирает аккаунт для запуска: сохранённый за сборкой → глобальный активный → первый.
pub async fn resolve_launch_account(
    state: &AppState,
    preferred_account_id: Option<&str>,
) -> Result<LaunchAccount, AppError> {
    let file = state.accounts.read().await.clone();
    let account = preferred_account_id
        .and_then(|id| file.accounts.iter().find(|account| account.id == id))
        .or_else(|| {
            file.active_account_id
                .as_deref()
                .and_then(|id| file.accounts.iter().find(|account| account.id == id))
        })
        .or_else(|| file.accounts.first())
        .cloned()
        .ok_or_else(|| {
            AppError::coded(
                "ACCOUNT_NOT_FOUND",
                "Нет активного аккаунта. Добавьте аккаунт во вкладке «Аккаунты».",
            )
        })?;
    match account.account_type {
        AccountType::Offline => Ok(LaunchAccount {
            account_id: account.id.clone(),
            username: account.username.clone(),
            uuid_hex: account.uuid.replace('-', ""),
            access_token: "0".to_string(),
            user_type: "legacy".to_string(),
            xuid: String::new(),
            authlib_agent: None,
        }),
        AccountType::Microsoft => {
            let account = crate::auth::microsoft::ensure_valid_account(state, account).await?;
            let tokens = account.microsoft.clone().ok_or_else(|| {
                AppError::coded("AUTH_REAUTH_REQUIRED", "Требуется повторный вход в аккаунт Microsoft.")
            })?;
            let _ = mark_account_used(state, &account.id).await;
            Ok(LaunchAccount {
                account_id: account.id.clone(),
                username: account.username.clone(),
                uuid_hex: account.uuid.replace('-', ""),
                access_token: tokens.minecraft_access_token,
                user_type: "msa".to_string(),
                xuid: tokens.xuid.clone().unwrap_or_default(),
                authlib_agent: None,
            })
        }
        AccountType::Elyby => {
            let account = crate::auth::elyby::ensure_valid_account(state, account).await?;
            let tokens = account.elyby.clone().ok_or_else(|| {
                AppError::coded("AUTH_REAUTH_REQUIRED", "Требуется повторный вход в аккаунт Ely.by.")
            })?;
            let jar = crate::auth::authlib::ensure_injector(state).await?;
            let _ = mark_account_used(state, &account.id).await;
            Ok(LaunchAccount {
                account_id: account.id.clone(),
                username: account.username.clone(),
                uuid_hex: account.uuid.replace('-', ""),
                access_token: tokens.minecraft_access_token,
                user_type: "mojang".to_string(),
                xuid: String::new(),
                authlib_agent: Some(jar),
            })
        }
    }
}

/// Сохраняет OAuth-аккаунт после входа: обновляет существующий с тем же типом и UUID или добавляет новый.
pub async fn save_oauth_account(
    state: &AppState,
    account_type: AccountType,
    username: String,
    uuid_canonical: String,
    skin_url: Option<String>,
    microsoft: Option<MicrosoftTokens>,
    elyby: Option<ElybyTokens>,
) -> Result<AccountsView, AppError> {
    let canonical_uuid = Uuid::parse_str(uuid_canonical.trim())
        .map_err(|_| AppError::coded("AUTH_INVALID_RESPONSE", "Сервер вернул некорректный UUID профиля."))?
        .hyphenated()
        .to_string();
    if username.trim().is_empty() {
        return Err(AppError::coded("AUTH_INVALID_RESPONSE", "Сервер вернул пустое имя профиля."));
    }
    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    let now = now_rfc3339();
    let existing_index = next
        .accounts
        .iter()
        .position(|account| account.account_type == account_type && account.uuid == canonical_uuid);
    let account_id = if let Some(index) = existing_index {
        let existing = &mut next.accounts[index];
        existing.username = username;
        existing.uuid = canonical_uuid;
        existing.skin_url = skin_url;
        existing.last_used_at = Some(now);
        existing.needs_reauth = false;
        existing.microsoft = microsoft;
        existing.elyby = elyby;
        existing.id.clone()
    } else {
        let id = Uuid::new_v4().to_string();
        next.accounts.push(Account {
            id: id.clone(),
            account_type,
            username,
            uuid: canonical_uuid,
            created_at: now.clone(),
            last_used_at: Some(now),
            skin_url,
            microsoft,
            elyby,
            needs_reauth: false,
        });
        id
    };
    next.active_account_id = Some(account_id);
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next.clone();
    state.data_changed(entities::ACCOUNTS, None);
    Ok(AccountsView::from_file(&next))
}

/// Заменяет запись аккаунта после обновления токенов/профиля.
pub async fn update_account(state: &AppState, updated: Account) -> Result<(), AppError> {
    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    let Some(existing) = next.accounts.iter_mut().find(|account| account.id == updated.id) else {
        return Err(AppError::account_not_found());
    };
    *existing = updated;
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next;
    state.data_changed(entities::ACCOUNTS, None);
    Ok(())
}

pub async fn load_account(state: &AppState, account_id: &str) -> Result<Account, AppError> {
    let parsed_id = Uuid::parse_str(account_id.trim()).map_err(|_| AppError::account_not_found())?;
    let canonical = parsed_id.to_string();
    let file = state.accounts.read().await;
    file.accounts
        .iter()
        .find(|account| account.id == canonical)
        .cloned()
        .ok_or_else(AppError::account_not_found)
}

/// Помечает аккаунт как требующий повторного входа (просроченный refresh_token).
pub async fn mark_reauth_required(state: &AppState, account_id: &str) -> Result<(), AppError> {
    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    let Some(account) = next.accounts.iter_mut().find(|account| account.id == account_id) else {
        return Ok(());
    };
    if account.needs_reauth {
        return Ok(());
    }
    account.needs_reauth = true;
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next;
    state.data_changed(entities::ACCOUNTS, None);
    Ok(())
}

/// Отмечает время последнего использования аккаунта без лишнего события для UI.
pub async fn mark_account_used(state: &AppState, account_id: &str) -> Result<(), AppError> {
    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    let Some(account) = next.accounts.iter_mut().find(|account| account.id == account_id) else {
        return Ok(());
    };
    account.last_used_at = Some(now_rfc3339());
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next;
    Ok(())
}

pub async fn list_accounts(state: &AppState) -> AccountsView {
    let file = state.accounts.read().await;
    AccountsView::from_file(&file)
}

pub async fn add_offline_account(state: &AppState, nick: &str) -> Result<AccountsView, AppError> {
    let username = offline::normalize_nickname(nick)?;
    let uuid = offline::offline_uuid(&username).to_string();

    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    if next
        .accounts
        .iter()
        .any(|account| account.account_type == AccountType::Offline && account.uuid == uuid)
    {
        return Err(AppError::invalid_input(
            "Оффлайн-аккаунт с таким ником уже добавлен.",
        ));
    }

    let id = Uuid::new_v4().to_string();
    let now = now_rfc3339();
    next.accounts.push(Account {
        id: id.clone(),
        account_type: AccountType::Offline,
        username,
        uuid,
        created_at: now,
        last_used_at: None,
        skin_url: None,
        microsoft: None,
        elyby: None,
        needs_reauth: false,
    });
    next.active_account_id = Some(id);
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next.clone();
    state.data_changed(entities::ACCOUNTS, None);
    Ok(AccountsView::from_file(&next))
}

pub async fn set_active_account(state: &AppState, account_id: &str) -> Result<AccountsView, AppError> {
    let parsed_id = Uuid::parse_str(account_id.trim()).map_err(|_| AppError::account_not_found())?;
    let canonical_id = parsed_id.to_string();

    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    if !next.accounts.iter().any(|account| account.id == canonical_id) {
        return Err(AppError::account_not_found());
    }
    next.active_account_id = Some(canonical_id);
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next.clone();
    state.data_changed(entities::ACCOUNTS, None);
    Ok(AccountsView::from_file(&next))
}

pub async fn remove_account(state: &AppState, account_id: &str) -> Result<AccountsView, AppError> {
    let parsed_id = Uuid::parse_str(account_id.trim()).map_err(|_| AppError::account_not_found())?;
    let canonical_id = parsed_id.to_string();

    let _guard = state.accounts_lock.lock().await;
    let mut next = state.accounts.read().await.clone();
    let position = next
        .accounts
        .iter()
        .position(|account| account.id == canonical_id)
        .ok_or_else(AppError::account_not_found)?;
    next.accounts.remove(position);
    if next.active_account_id.as_deref() == Some(canonical_id.as_str()) {
        next.active_account_id = next.accounts.first().map(|account| account.id.clone());
    }
    save_accounts(&state.paths.accounts_file, &next)?;
    *state.accounts.write().await = next.clone();
    state.data_changed(entities::ACCOUNTS, None);
    Ok(AccountsView::from_file(&next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    #[tokio::test]
    async fn add_offline_account_persists_and_becomes_active() {
        let env = TestEnv::new();
        let view = add_offline_account(&env.state, " Steve ").await.expect("add account");
        assert_eq!(view.accounts.len(), 1);
        let account = &view.accounts[0];
        assert_eq!(account.username, "Steve");
        assert_eq!(account.uuid, "5627dd98-e6be-3c21-b8a8-e92344183641");
        assert!(account.active);
        assert_eq!(view.active_account_id.as_deref(), Some(account.id.as_str()));
        assert_eq!(env.events(), vec![("accounts".to_string(), None)]);

        let raw = std::fs::read_to_string(&env.state.paths.accounts_file).expect("accounts.json");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["accounts"][0]["type"], "offline");
        assert_eq!(value["accounts"][0]["uuid"], "5627dd98-e6be-3c21-b8a8-e92344183641");

        // IPC-представление не содержит лишних секретных полей и использует camelCase.
        let ipc = serde_json::to_value(&view).expect("serialize view");
        assert!(ipc["accounts"][0].get("createdAt").is_some());
        assert!(ipc["accounts"][0].get("created_at").is_none());
        assert_eq!(ipc["accounts"][0]["type"], "offline");
    }

    #[tokio::test]
    async fn duplicate_offline_account_is_rejected() {
        let env = TestEnv::new();
        add_offline_account(&env.state, "Alex").await.expect("first");
        env.clear_events();
        let error = add_offline_account(&env.state, "Alex").await.expect_err("duplicate");
        assert_eq!(error.code(), "INVALID_INPUT");
        assert_eq!(env.state.accounts.read().await.accounts.len(), 1);
        assert!(env.events().is_empty());
    }

    #[tokio::test]
    async fn switch_and_remove_accounts_updates_active() {
        let env = TestEnv::new();
        let first = add_offline_account(&env.state, "Steve").await.expect("first");
        let first_id = first.accounts[0].id.clone();
        let second = add_offline_account(&env.state, "Alex").await.expect("second");
        let second_id = second.accounts[1].id.clone();
        assert_eq!(second.active_account_id.as_deref(), Some(second_id.as_str()));

        let switched = set_active_account(&env.state, &first_id).await.expect("switch");
        assert_eq!(switched.active_account_id.as_deref(), Some(first_id.as_str()));
        assert!(switched.accounts[0].active);
        assert!(!switched.accounts[1].active);

        let after_remove = remove_account(&env.state, &first_id).await.expect("remove");
        assert_eq!(after_remove.accounts.len(), 1);
        assert_eq!(after_remove.active_account_id.as_deref(), Some(second_id.as_str()));
        assert!(after_remove.accounts[0].active);

        let after_last = remove_account(&env.state, &second_id).await.expect("remove last");
        assert!(after_last.accounts.is_empty());
        assert!(after_last.active_account_id.is_none());

        let missing = remove_account(&env.state, &second_id).await.expect_err("missing");
        assert_eq!(missing.code(), "ACCOUNT_NOT_FOUND");
    }

    #[tokio::test]
    async fn invalid_nickname_does_not_change_accounts() {
        let env = TestEnv::new();
        let error = add_offline_account(&env.state, "x").await.expect_err("too short");
        assert_eq!(error.code(), "INVALID_INPUT");
        assert!(env.state.accounts.read().await.accounts.is_empty());
    }
}
