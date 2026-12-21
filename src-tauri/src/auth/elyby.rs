use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::extract::{Query, State as AxumState};
use axum::response::Html;
use axum::routing::get;
use axum::Router;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::auth::accounts::{self, Account, AccountType, AccountsView, ElybyTokens};
use crate::core::time::{now_unix_seconds, parse_rfc3339_seconds, rfc3339_after};
use crate::error::AppError;
use crate::state::AppState;

pub const ELYBY_AUTHORIZE_URL: &str = "https://account.ely.by/oauth2/v1";
pub const ELYBY_TOKEN_URL: &str = "https://account.ely.by/api/oauth2/v1/token";
pub const ELYBY_ACCOUNT_INFO_URL: &str = "https://account.ely.by/api/account/v1/info";
pub const ELYBY_SCOPE: &str = "account_info offline_access minecraft_server_session";
const REFRESH_MARGIN_SECONDS: u64 = 300;
const LOGIN_TIMEOUT_SECONDS: u64 = 300;

#[derive(Debug, Clone)]
pub struct ElybyEndpoints {
    pub authorize: String,
    pub token: String,
    pub account_info: String,
}

impl Default for ElybyEndpoints {
    fn default() -> Self {
        Self {
            authorize: ELYBY_AUTHORIZE_URL.to_string(),
            token: ELYBY_TOKEN_URL.to_string(),
            account_info: ELYBY_ACCOUNT_INFO_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElybyCallback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElybyFlowDto {
    pub flow_id: String,
    pub auth_url: String,
    pub redirect_uri: String,
    pub expires_in: u64,
}

// Без `Debug`: структура хранит client_secret и PKCE verifier.
pub struct PendingElybyFlow {
    pub csrf_state: String,
    pub verifier: String,
    pub redirect_uri: String,
    pub client_id: String,
    pub client_secret: String,
    pub callback_rx: watch::Receiver<Option<ElybyCallback>>,
    pub cancelled: CancellationToken,
    pub shutdown: Option<oneshot::Sender<()>>,
    pub expires_at: Instant,
}

/// Состояние loopback-listener'а: ожидаемый `state` и канал первого callback.
#[derive(Clone)]
struct CallbackState {
    tx: watch::Sender<Option<ElybyCallback>>,
    expected_state: String,
}

#[derive(Debug, Clone, Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
}

fn default_expires_in() -> u64 {
    86_400
}

#[derive(Debug, Clone, Deserialize)]
pub struct ElybyProfile {
    pub uuid: String,
    pub username: String,
}

#[derive(Debug, Clone)]
struct OAuthError {
    error: String,
    #[allow(dead_code)]
    error_description: Option<String>,
}

fn parse_oauth_error(body: &str) -> Option<OAuthError> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let error = value.get("error")?.as_str()?.to_string();
    let error_description = value
        .get("error_description")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    Some(OAuthError {
        error,
        error_description,
    })
}

/// PKCE S256: base64url(SHA-256(verifier)) без padding.
pub fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub(crate) fn generate_pkce() -> (String, String) {
    // UUID v4 содержит 122 случайных бита; два UUID дают 244 бита энтропии в допустимом алфавите.
    let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let challenge = pkce_challenge(&verifier);
    (verifier, challenge)
}

pub(crate) fn build_authorize_url(
    endpoints: &ElybyEndpoints,
    client_id: &str,
    redirect_uri: &str,
    csrf_state: &str,
    code_challenge: &str,
) -> Result<String, AppError> {
    let mut url = url::Url::parse(&endpoints.authorize)
        .map_err(|err| AppError::internal(format!("Некорректный URL авторизации Ely.by: {err}")))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", ELYBY_SCOPE)
        .append_pair("state", csrf_state)
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(url.to_string())
}

fn safe_detail(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() > 200 {
        trimmed.chars().take(200).collect()
    } else {
        trimmed.to_string()
    }
}

async fn exchange_code_at(
    http: &reqwest::Client,
    endpoints: &ElybyEndpoints,
    client_id: &str,
    client_secret: &str,
    redirect_uri: &str,
    code: &str,
    verifier: &str,
) -> Result<OAuthTokenResponse, AppError> {
    let response = http
        .post(&endpoints.token)
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
        ])
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось обменять код авторизации Ely.by на токен.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if let Some(error) = parse_oauth_error(&body) {
        let code_name = if error.error == "invalid_client" {
            "AUTH_NOT_CONFIGURED"
        } else if error.error == "invalid_request" {
            "AUTH_EXPIRED"
        } else {
            "AUTH_FAILED"
        };
        let message = match code_name {
            "AUTH_NOT_CONFIGURED" => {
                "Ely.by отклонил client_id/client_secret OAuth-приложения. Проверьте настройки Ely.by."
            }
            "AUTH_EXPIRED" => "Код авторизации Ely.by недействителен или истёк. Повторите вход.",
            _ => "Ely.by отклонил обмен кода авторизации.",
        };
        return Err(AppError::coded_details(code_name, message, error.error));
    }
    if !status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_FAILED",
            "Ely.by вернул ошибку при обмене кода авторизации.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let token: OAuthTokenResponse = serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "AUTH_INVALID_RESPONSE",
            "Ely.by вернул некорректный ответ с токеном.",
            err.to_string(),
        )
    })?;
    if token.access_token.trim().is_empty() {
        return Err(AppError::coded(
            "AUTH_INVALID_RESPONSE",
            "Ely.by вернул пустой access_token.",
        ));
    }
    Ok(token)
}

async fn fetch_profile_at(
    http: &reqwest::Client,
    endpoints: &ElybyEndpoints,
    access_token: &str,
) -> Result<ElybyProfile, AppError> {
    let response = http
        .get(&endpoints.account_info)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось получить профиль аккаунта Ely.by.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_FAILED",
            "Ely.by не вернул профиль аккаунта.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let profile: ElybyProfile = serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "AUTH_INVALID_RESPONSE",
            "Ely.by вернул некорректный профиль аккаунта.",
            err.to_string(),
        )
    })?;
    if profile.username.trim().is_empty() || Uuid::parse_str(&profile.uuid).is_err() {
        return Err(AppError::coded(
            "AUTH_INVALID_RESPONSE",
            "Профиль Ely.by не содержит корректных имени или UUID.",
        ));
    }
    Ok(profile)
}

fn callback_page(title: &str, text: &str) -> Html<String> {
    Html(format!(
        "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\"><title>{title}</title></head>\
         <body style=\"font-family: sans-serif; background:#0b0f17; color:#f8fafc; display:flex; min-height:100vh; align-items:center; justify-content:center;\">\
         <div style=\"max-width:420px; padding:24px; text-align:center;\"><h1 style=\"font-size:20px;\">{title}</h1><p style=\"color:#94a3b8;\">{text}</p></div></body></html>"
    ))
}

/// Обработчик GET /callback: принимает только первый запрос с ожидаемым `state`.
/// Запросы с чужим/пустым `state` (например, с локальной веб-страницы) игнорируются
/// и не могут подменить успешный callback ошибкой.
async fn callback_handler(
    AxumState(state): AxumState<CallbackState>,
    Query(params): Query<HashMap<String, String>>,
) -> Html<String> {
    if params.get("state").map(String::as_str) != Some(state.expected_state.as_str()) {
        return callback_page(
            "Вход не выполнен",
            "Ссылка подтверждения недействительна или устарела. Вернитесь в Frostborn и повторите попытку входа.",
        );
    }
    let callback = ElybyCallback {
        code: params.get("code").cloned(),
        state: params.get("state").cloned(),
        error: params.get("error").cloned(),
        error_description: params.get("error_description").cloned(),
    };
    let success = callback.error.is_none() && callback.code.is_some();
    let _ = state.tx.send_if_modified(|current| {
        if current.is_none() {
            *current = Some(callback.clone());
            true
        } else {
            false
        }
    });
    if success {
        callback_page("Вход выполнен", "Можно закрыть эту вкладку и вернуться в Frostborn.")
    } else {
        callback_page("Вход не выполнен", "Вернитесь в Frostborn и повторите попытку входа.")
    }
}

/// Останавливает и удаляет просроченные Ely.by-потоки (listener и секреты не висят в памяти).
fn prune_expired_flows(state: &AppState) {
    let now = Instant::now();
    let expired: Vec<PendingElybyFlow> = {
        let mut flows = state
            .elyby_flows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let keys: Vec<String> = flows
            .iter()
            .filter(|(_, flow)| flow.expires_at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        keys.into_iter().filter_map(|key| flows.remove(&key)).collect()
    };
    for flow in expired {
        shutdown_flow(flow);
    }
}

pub async fn begin_elyby_login(state: &AppState) -> Result<ElybyFlowDto, AppError> {
    let (client_id, client_secret) = {
        let config = state.config.read().await;
        (
            config.elyby_client_id.trim().to_string(),
            config.elyby_client_secret.trim().to_string(),
        )
    };
    if client_id.is_empty() || client_secret.is_empty() {
        return Err(AppError::coded(
            "AUTH_NOT_CONFIGURED",
            "Не настроено OAuth-приложение Ely.by. Укажите client ID и client secret в «Общих настройках» → «Аккаунты».",
        ));
    }
    prune_expired_flows(state);
    let endpoints = ElybyEndpoints::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|err| {
        AppError::coded_details(
            "AUTH_LOOPBACK_FAILED",
            "Не удалось открыть локальный порт для завершения входа Ely.by.",
            err.to_string(),
        )
    })?;
    let addr = listener.local_addr().map_err(|err| {
        AppError::coded_details(
            "AUTH_LOOPBACK_FAILED",
            "Не удалось определить локальный адрес для входа Ely.by.",
            err.to_string(),
        )
    })?;
    let redirect_uri = format!("http://127.0.0.1:{}/callback", addr.port());
    let (verifier, challenge) = generate_pkce();
    let csrf_state = Uuid::new_v4().simple().to_string();
    let flow_id = Uuid::new_v4().to_string();
    let auth_url = build_authorize_url(&endpoints, &client_id, &redirect_uri, &csrf_state, &challenge)?;

    let (callback_tx, callback_rx) = watch::channel::<Option<ElybyCallback>>(None);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let app = Router::new()
        .route("/callback", get(callback_handler))
        .with_state(CallbackState {
            tx: callback_tx,
            expected_state: csrf_state.clone(),
        });
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    let flow = PendingElybyFlow {
        csrf_state,
        verifier,
        redirect_uri: redirect_uri.clone(),
        client_id,
        client_secret,
        callback_rx,
        cancelled: CancellationToken::new(),
        shutdown: Some(shutdown_tx),
        expires_at: Instant::now() + Duration::from_secs(LOGIN_TIMEOUT_SECONDS),
    };
    state
        .elyby_flows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(flow_id.clone(), flow);
    Ok(ElybyFlowDto {
        flow_id,
        auth_url,
        redirect_uri,
        expires_in: LOGIN_TIMEOUT_SECONDS,
    })
}

async fn wait_for_callback(mut rx: watch::Receiver<Option<ElybyCallback>>) -> Option<ElybyCallback> {
    loop {
        let current = { rx.borrow().clone() };
        if let Some(callback) = current {
            return Some(callback);
        }
        if rx.changed().await.is_err() {
            return None;
        }
    }
}

fn remove_flow(state: &AppState, flow_id: &str) -> Option<PendingElybyFlow> {
    state
        .elyby_flows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(flow_id)
}

fn shutdown_flow(mut flow: PendingElybyFlow) {
    flow.cancelled.cancel();
    if let Some(shutdown) = flow.shutdown.take() {
        let _ = shutdown.send(());
    }
}

pub async fn complete_elyby_login(state: &AppState, flow_id: &str) -> Result<AccountsView, AppError> {
    let (csrf_state, verifier, redirect_uri, client_id, client_secret, callback_rx, cancelled, expires_at) = {
        let flows = state
            .elyby_flows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(flow) = flows.get(flow_id) else {
            return Err(AppError::coded(
                "AUTH_FLOW_NOT_FOUND",
                "Сессия входа Ely.by не найдена. Начните вход заново.",
            ));
        };
        (
            flow.csrf_state.clone(),
            flow.verifier.clone(),
            flow.redirect_uri.clone(),
            flow.client_id.clone(),
            flow.client_secret.clone(),
            flow.callback_rx.clone(),
            flow.cancelled.clone(),
            flow.expires_at,
        )
    };
    let remaining = expires_at.saturating_duration_since(Instant::now());
    let callback = tokio::select! {
        _ = cancelled.cancelled() => {
            if let Some(flow) = remove_flow(state, flow_id) {
                shutdown_flow(flow);
            }
            return Err(AppError::coded("AUTH_CANCELLED", "Вход через Ely.by отменён."));
        }
        result = tokio::time::timeout(remaining, wait_for_callback(callback_rx)) => {
            match result {
                Ok(Some(callback)) => callback,
                Ok(None) => {
                    if let Some(flow) = remove_flow(state, flow_id) {
                        shutdown_flow(flow);
                    }
                    return Err(AppError::coded(
                        "AUTH_LOOPBACK_FAILED",
                        "Локальный сервер входа Ely.by был остановлен до завершения авторизации.",
                    ));
                }
                Err(_) => {
                    if let Some(flow) = remove_flow(state, flow_id) {
                        shutdown_flow(flow);
                    }
                    return Err(AppError::coded(
                        "AUTH_EXPIRED",
                        "Время ожидания входа Ely.by истекло. Начните вход заново.",
                    ));
                }
            }
        }
    };
    // Завершаем поток и освобождаем loopback-порт до сетевых запросов.
    if let Some(flow) = remove_flow(state, flow_id) {
        shutdown_flow(flow);
    }

    if let Some(error) = callback.error.as_deref() {
        if error == "access_denied" {
            return Err(AppError::coded(
                "AUTH_DECLINED",
                "Вход через Ely.by отклонён пользователем.",
            ));
        }
        return Err(AppError::coded_details(
            "AUTH_FAILED",
            "Ely.by отклонил авторизацию.",
            safe_detail(error),
        ));
    }
    if callback.state.as_deref() != Some(csrf_state.as_str()) {
        return Err(AppError::coded(
            "AUTH_STATE_MISMATCH",
            "Проверка state OAuth не пройдена. Повторите вход Ely.by.",
        ));
    }
    let code = callback
        .code
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::coded("AUTH_INVALID_RESPONSE", "Ely.by не вернул код авторизации."))?;

    let endpoints = ElybyEndpoints::default();
    let token = exchange_code_at(
        &state.http,
        &endpoints,
        &client_id,
        &client_secret,
        &redirect_uri,
        &code,
        &verifier,
    )
    .await?;
    let refresh_token = token.refresh_token.filter(|value| !value.is_empty()).ok_or_else(|| {
        AppError::coded(
            "AUTH_INVALID_RESPONSE",
            "Ely.by не вернул refresh_token. Проверьте scope offline_access приложения.",
        )
    })?;
    let profile = fetch_profile_at(&state.http, &endpoints, &token.access_token).await?;
    let tokens = ElybyTokens {
        refresh_token,
        minecraft_access_token: token.access_token,
        client_token: Uuid::new_v4().to_string(),
        expires_at: rfc3339_after(token.expires_in),
    };
    accounts::save_oauth_account(
        state,
        AccountType::Elyby,
        profile.username,
        profile.uuid,
        None,
        None,
        Some(tokens),
    )
    .await
}

pub async fn cancel_elyby_login(state: &AppState, flow_id: &str) -> Result<(), AppError> {
    if let Some(flow) = remove_flow(state, flow_id) {
        shutdown_flow(flow);
    }
    Ok(())
}

fn elyby_token_needs_refresh(tokens: &ElybyTokens) -> bool {
    if tokens.minecraft_access_token.trim().is_empty() || tokens.refresh_token.trim().is_empty() {
        return true;
    }
    match parse_rfc3339_seconds(&tokens.expires_at) {
        Some(expires_at) => now_unix_seconds().saturating_add(REFRESH_MARGIN_SECONDS) >= expires_at,
        None => true,
    }
}

async fn refresh_token_at(
    http: &reqwest::Client,
    endpoints: &ElybyEndpoints,
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<OAuthTokenResponse, AppError> {
    let response = http
        .post(&endpoints.token)
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("scope", ELYBY_SCOPE),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось обновить токен Ely.by.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if let Some(error) = parse_oauth_error(&body) {
        match error.error.as_str() {
            "invalid_request" | "invalid_grant" => {
                return Err(AppError::coded_details(
                    "AUTH_INVALID_GRANT",
                    "Сессия Ely.by истекла. Войдите в аккаунт заново.",
                    error.error,
                ));
            }
            "invalid_client" => {
                return Err(AppError::coded_details(
                    "AUTH_NOT_CONFIGURED",
                    "Ely.by отклонил client_id/client_secret OAuth-приложения. Проверьте настройки Ely.by.",
                    error.error,
                ));
            }
            _ => {
                return Err(AppError::coded_details(
                    "AUTH_REFRESH_FAILED",
                    "Не удалось обновить токен Ely.by.",
                    error.error,
                ));
            }
        }
    }
    if !status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_REFRESH_FAILED",
            "Не удалось обновить токен Ely.by.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let token: OAuthTokenResponse = serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "AUTH_INVALID_RESPONSE",
            "Ely.by вернул некорректный обновлённый токен.",
            err.to_string(),
        )
    })?;
    if token.access_token.trim().is_empty() {
        return Err(AppError::coded(
            "AUTH_INVALID_RESPONSE",
            "Ely.by вернул пустой access_token.",
        ));
    }
    Ok(token)
}

async fn refresh_elyby_account_inner(
    state: &AppState,
    account: Account,
    force: bool,
) -> Result<Account, AppError> {
    // Per-account мьютекс + перечитывание аккаунта под ним (защита от гонки ротации refresh_token).
    let lock = state.account_refresh_lock(&account.id);
    let _refresh_guard = lock.lock().await;
    let mut account = accounts::load_account(state, &account.id).await?;
    if account.needs_reauth {
        return Err(AppError::coded(
            "AUTH_REAUTH_REQUIRED",
            "Сессия Ely.by истекла. Войдите в аккаунт заново.",
        ));
    }
    let tokens = account.elyby.clone().ok_or_else(|| {
        AppError::coded(
            "AUTH_REAUTH_REQUIRED",
            "Аккаунт Ely.by не содержит токенов. Войдите заново.",
        )
    })?;
    if !force && !elyby_token_needs_refresh(&tokens) {
        return Ok(account);
    }
    let (client_id, client_secret) = {
        let config = state.config.read().await;
        (
            config.elyby_client_id.trim().to_string(),
            config.elyby_client_secret.trim().to_string(),
        )
    };
    if client_id.is_empty() || client_secret.is_empty() {
        return Err(AppError::coded(
            "AUTH_NOT_CONFIGURED",
            "Не настроено OAuth-приложение Ely.by. Укажите client ID и client secret в «Общих настройках».",
        ));
    }
    let endpoints = ElybyEndpoints::default();
    match refresh_token_at(
        &state.http,
        &endpoints,
        &client_id,
        &client_secret,
        &tokens.refresh_token,
    )
    .await
    {
        Ok(token) => {
            let refresh_token = token
                .refresh_token
                .filter(|value| !value.is_empty())
                .unwrap_or(tokens.refresh_token);
            if let Ok(profile) = fetch_profile_at(&state.http, &endpoints, &token.access_token).await {
                account.username = profile.username;
                account.uuid = profile.uuid;
            }
            account.elyby = Some(ElybyTokens {
                refresh_token,
                minecraft_access_token: token.access_token,
                client_token: tokens.client_token,
                expires_at: rfc3339_after(token.expires_in),
            });
            account.needs_reauth = false;
            accounts::update_account(state, account.clone()).await?;
            Ok(account)
        }
        Err(err) if err.code() == "AUTH_INVALID_GRANT" => {
            accounts::mark_reauth_required(state, &account.id).await?;
            Err(AppError::coded(
                "AUTH_REAUTH_REQUIRED",
                "Сессия Ely.by истекла. Войдите в аккаунт заново.",
            ))
        }
        Err(err) => Err(err),
    }
}

pub async fn ensure_valid_account(state: &AppState, account: Account) -> Result<Account, AppError> {
    refresh_elyby_account_inner(state, account, false).await
}

pub async fn force_refresh_account(state: &AppState, account: Account) -> Result<Account, AppError> {
    refresh_elyby_account_inner(state, account, true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::Json;

    #[test]
    fn pkce_matches_rfc7636_vector() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let (verifier, challenge) = generate_pkce();
        assert_eq!(verifier.len(), 64);
        assert!(verifier.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_eq!(pkce_challenge(&verifier), challenge);
    }

    #[test]
    fn builds_authorize_url_with_state_and_pkce() {
        let endpoints = ElybyEndpoints::default();
        let url = build_authorize_url(
            &endpoints,
            "client-1",
            "http://127.0.0.1:4567/callback",
            "state-1",
            "challenge-1",
        )
        .expect("url");
        let parsed = url::Url::parse(&url).expect("parse");
        assert_eq!(parsed.host_str(), Some("account.ely.by"));
        assert_eq!(parsed.path(), "/oauth2/v1");
        let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("client_id").map(String::as_str), Some("client-1"));
        assert_eq!(pairs.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(pairs.get("state").map(String::as_str), Some("state-1"));
        assert_eq!(pairs.get("code_challenge").map(String::as_str), Some("challenge-1"));
        assert_eq!(pairs.get("code_challenge_method").map(String::as_str), Some("S256"));
        assert!(pairs.get("scope").expect("scope").contains("offline_access"));
        assert!(pairs.get("scope").expect("scope").contains("minecraft_server_session"));
    }

    async fn spawn_mock(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn exchanges_code_and_refreshes_on_mock_server() {
        let router = Router::new()
            .route(
                "/token",
                post(|body: String| async move {
                    if body.contains("grant_type=refresh_token") {
                        assert!(body.contains("refresh_token=refresh-1"));
                        Json(serde_json::json!({
                            "access_token": "oauth-2",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        }))
                    } else {
                        assert!(body.contains("grant_type=authorization_code"));
                        assert!(body.contains("code=code-123"));
                        assert!(body.contains("code_verifier=verifier-123"));
                        Json(serde_json::json!({
                            "access_token": "oauth-1",
                            "refresh_token": "refresh-1",
                            "expires_in": 86400,
                            "token_type": "Bearer"
                        }))
                    }
                }),
            )
            .route(
                "/info",
                get(|headers: axum::http::HeaderMap| async move {
                    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    let name = if auth == "Bearer oauth-2" { "ElyRefresh" } else { "ElyUser" };
                    Json(serde_json::json!({
                        "uuid": "ffc8fdc9-5824-509e-8a57-c99b940fb996",
                        "username": name
                    }))
                }),
            );
        let base = spawn_mock(router).await;
        let endpoints = ElybyEndpoints {
            authorize: format!("{base}/authorize"),
            token: format!("{base}/token"),
            account_info: format!("{base}/info"),
        };
        let client = reqwest::Client::new();
        let token = exchange_code_at(
            &client,
            &endpoints,
            "client",
            "secret",
            "http://127.0.0.1:0/callback",
            "code-123",
            "verifier-123",
        )
        .await
        .expect("exchange");
        assert_eq!(token.access_token, "oauth-1");
        assert_eq!(token.refresh_token.as_deref(), Some("refresh-1"));
        let profile = fetch_profile_at(&client, &endpoints, &token.access_token).await.expect("profile");
        assert_eq!(profile.username, "ElyUser");
        assert_eq!(profile.uuid, "ffc8fdc9-5824-509e-8a57-c99b940fb996");

        let refreshed = refresh_token_at(&client, &endpoints, "client", "secret", "refresh-1")
            .await
            .expect("refresh");
        assert_eq!(refreshed.access_token, "oauth-2");
        assert!(refreshed.refresh_token.is_none());
        let profile2 = fetch_profile_at(&client, &endpoints, "oauth-2").await.expect("profile2");
        assert_eq!(profile2.username, "ElyRefresh");
    }
}
