use std::time::Instant;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::auth::accounts::{self, Account, AccountType, AccountsView, MicrosoftTokens};
use crate::core::time::{now_unix_seconds, parse_rfc3339_seconds, rfc3339_after};
use crate::error::AppError;
use crate::state::AppState;

pub const MS_SCOPE: &str = "XboxLive.signin offline_access";
const REFRESH_MARGIN_SECONDS: u64 = 300;

/// Официальные endpoint'ы Microsoft/Xbox/Minecraft. Изолированы для тестов на локальном сервере.
#[derive(Debug, Clone)]
pub struct MicrosoftEndpoints {
    pub device_code: String,
    pub token: String,
    pub xbl: String,
    pub xsts: String,
    pub mc_login: String,
    pub mc_profile: String,
}

impl Default for MicrosoftEndpoints {
    fn default() -> Self {
        Self {
            device_code: "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode".to_string(),
            token: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token".to_string(),
            xbl: "https://user.auth.xboxlive.com/user/authenticate".to_string(),
            xsts: "https://xsts.auth.xboxlive.com/xsts/authorize".to_string(),
            mc_login: "https://api.minecraftservices.com/authentication/login_with_xbox".to_string(),
            mc_profile: "https://api.minecraftservices.com/minecraft/profile".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrosoftFlowDto {
    pub flow_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrosoftPollDto {
    /// `pending` | `slow_down` | `complete`.
    pub status: String,
    pub interval: Option<u64>,
    pub accounts: Option<AccountsView>,
}

#[derive(Debug, Clone)]
pub struct PendingMicrosoftFlow {
    pub client_id: String,
    pub device_code: String,
    pub interval: u64,
    pub expires_at: Instant,
    pub cancelled: CancellationToken,
    /// Токен уже получен и идёт цепочка Xbox → Minecraft: повторные poll не запускают её заново.
    pub granting: bool,
}

/// Удаляет просроченные потоки (кроме `keep_id`), чтобы карта не росла и не держала секреты.
fn prune_expired_flows(state: &AppState, keep_id: Option<&str>) {
    let now = Instant::now();
    let mut flows = state
        .microsoft_flows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    flows.retain(|id, flow| Some(id.as_str()) == keep_id || flow.expires_at > now);
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    #[serde(default = "default_verification_uri")]
    pub verification_uri: String,
    pub expires_in: u64,
    #[serde(default = "default_poll_interval")]
    pub interval: u64,
    #[serde(default)]
    pub message: Option<String>,
}

fn default_verification_uri() -> String {
    "https://www.microsoft.com/link".to_string()
}

fn default_poll_interval() -> u64 {
    5
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MsTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicrosoftProfile {
    pub uuid: String,
    pub name: String,
    pub skin_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceTokenPoll {
    Granted(MsTokenResponse),
    Pending,
    SlowDown,
    Declined,
    Expired,
}

#[derive(Debug, Clone)]
struct OAuthErrorBody {
    error: String,
    error_description: Option<String>,
}

fn parse_oauth_error(body: &str) -> Option<OAuthErrorBody> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let error = value.get("error")?.as_str()?.to_string();
    let error_description = value
        .get("error_description")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    Some(OAuthErrorBody {
        error,
        error_description,
    })
}

pub(crate) fn parse_device_code(value: &serde_json::Value) -> Result<DeviceCodeResponse, AppError> {
    serde_json::from_value(value.clone()).map_err(|err| {
        AppError::coded_details(
            "AUTH_INVALID_RESPONSE",
            "Microsoft вернул некорректный ответ Device Code Flow.",
            err.to_string(),
        )
    })
}

pub(crate) fn parse_token_poll_body(status: u16, body: &str) -> Result<DeviceTokenPoll, AppError> {
    if (200..300).contains(&status) {
        let token: MsTokenResponse = serde_json::from_str(body).map_err(|err| {
            AppError::coded_details(
                "AUTH_INVALID_RESPONSE",
                "Microsoft вернул некорректный токен.",
                err.to_string(),
            )
        })?;
        if token.access_token.is_empty() {
            return Err(AppError::coded(
                "AUTH_INVALID_RESPONSE",
                "Microsoft вернул пустой access_token.",
            ));
        }
        return Ok(DeviceTokenPoll::Granted(token));
    }
    let Some(error) = parse_oauth_error(body) else {
        return Err(AppError::coded_details(
            "AUTH_NETWORK",
            "Не удалось войти через Microsoft: неожиданный ответ сервера.",
            format!("HTTP {status}"),
        ));
    };
    match error.error.as_str() {
        "authorization_pending" => Ok(DeviceTokenPoll::Pending),
        "slow_down" => Ok(DeviceTokenPoll::SlowDown),
        "authorization_declined" | "access_denied" => Ok(DeviceTokenPoll::Declined),
        "expired_token" | "bad_verification_code" => Ok(DeviceTokenPoll::Expired),
        other => Err(AppError::coded_details(
            "AUTH_FAILED",
            "Microsoft отклонил запрос авторизации.",
            format!("{other}: {}", error.error_description.unwrap_or_default()),
        )),
    }
}

/// Разбор XErr из тела ответа XSTS.
pub fn parse_xerr(value: &serde_json::Value) -> Option<u64> {
    value.get("XErr").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|text| text.parse::<u64>().ok()))
    })
}

/// Понятная ошибка по коду XErr.
pub fn xerr_error(code: u64) -> AppError {
    match code {
        2148916233 => AppError::coded_details(
            "AUTH_NO_XBOX",
            "У аккаунта Microsoft нет профиля Xbox Live. Создайте его на xbox.com и повторите вход.",
            format!("XErr {code}"),
        ),
        2148916238 => AppError::coded_details(
            "AUTH_CHILD_ACCOUNT",
            "Детский аккаунт Xbox требует согласия семьи (Microsoft Family). Попросите организатора семьи разрешить вход.",
            format!("XErr {code}"),
        ),
        2148916235 => AppError::coded_details(
            "AUTH_XBOX_REGION",
            "Xbox Live недоступен в вашем регионе.",
            format!("XErr {code}"),
        ),
        _ => AppError::coded_details(
            "AUTH_XBOX_REQUIRED",
            "Не удалось авторизоваться в Xbox Live. Проверьте аккаунт Microsoft и повторите попытку.",
            format!("XErr {code}"),
        ),
    }
}

/// Извлекает UUID/имя/скин из ответа `minecraft/profile`.
pub fn parse_minecraft_profile(value: &serde_json::Value) -> Result<MicrosoftProfile, AppError> {
    let raw_id = value
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::coded("AUTH_INVALID_RESPONSE", "Профиль Minecraft не содержит id."))?;
    let uuid = Uuid::parse_str(raw_id.trim())
        .map_err(|_| AppError::coded("AUTH_INVALID_RESPONSE", "Профиль Minecraft содержит некорректный UUID."))?
        .hyphenated()
        .to_string();
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| AppError::coded("AUTH_INVALID_RESPONSE", "Профиль Minecraft не содержит имени."))?
        .to_string();
    let skin_url = value
        .get("skins")
        .and_then(|v| v.as_array())
        .and_then(|skins| {
            skins
                .iter()
                .find(|skin| skin.get("state").and_then(|s| s.as_str()) == Some("ACTIVE"))
                .or_else(|| skins.first())
        })
        .and_then(|skin| skin.get("url").and_then(|u| u.as_str()))
        .filter(|url| url.starts_with("https://"))
        .map(str::to_string);
    Ok(MicrosoftProfile { uuid, name, skin_url })
}

fn safe_error_detail(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() > 200 {
        trimmed.chars().take(200).collect()
    } else {
        trimmed.to_string()
    }
}

pub(crate) async fn request_device_code(
    http: &reqwest::Client,
    endpoints: &MicrosoftEndpoints,
    client_id: &str,
) -> Result<DeviceCodeResponse, AppError> {
    let response = http
        .post(&endpoints.device_code)
        .form(&[("client_id", client_id), ("scope", MS_SCOPE)])
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось связаться с Microsoft для начала входа.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let description = parse_oauth_error(&body)
            .and_then(|e| e.error_description)
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        return Err(AppError::coded_details(
            "AUTH_FAILED",
            "Microsoft не выдал код устройства. Проверьте client ID и включённый Device Code Flow.",
            safe_error_detail(&description),
        ));
    }
    let value: serde_json::Value = serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "AUTH_INVALID_RESPONSE",
            "Microsoft вернул некорректный ответ Device Code Flow.",
            err.to_string(),
        )
    })?;
    let parsed = parse_device_code(&value)?;
    if parsed.device_code.is_empty() || parsed.user_code.is_empty() {
        return Err(AppError::coded(
            "AUTH_INVALID_RESPONSE",
            "Microsoft вернул пустой код устройства.",
        ));
    }
    Ok(parsed)
}

pub(crate) async fn poll_token_once(
    http: &reqwest::Client,
    endpoints: &MicrosoftEndpoints,
    client_id: &str,
    device_code: &str,
) -> Result<DeviceTokenPoll, AppError> {
    let response = http
        .post(&endpoints.token)
        .form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", client_id),
            ("device_code", device_code),
        ])
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось опросить состояние входа Microsoft.",
                err.to_string(),
            )
        })?;
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    parse_token_poll_body(status, &body)
}

pub(crate) async fn refresh_token_request(
    http: &reqwest::Client,
    endpoints: &MicrosoftEndpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<MsTokenResponse, AppError> {
    let response = http
        .post(&endpoints.token)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("scope", MS_SCOPE),
        ])
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось обновить токен Microsoft.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if let Some(error) = parse_oauth_error(&body) {
        if error.error == "invalid_grant" || error.error == "interaction_required" {
            return Err(AppError::coded_details(
                "AUTH_INVALID_GRANT",
                "Сессия Microsoft истекла. Войдите в аккаунт заново.",
                error.error,
            ));
        }
        return Err(AppError::coded_details(
            "AUTH_REFRESH_FAILED",
            "Не удалось обновить токен Microsoft.",
            error.error,
        ));
    }
    if !status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_REFRESH_FAILED",
            "Не удалось обновить токен Microsoft.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let token: MsTokenResponse = serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "AUTH_INVALID_RESPONSE",
            "Microsoft вернул некорректный обновлённый токен.",
            err.to_string(),
        )
    })?;
    if token.access_token.is_empty() {
        return Err(AppError::coded(
            "AUTH_INVALID_RESPONSE",
            "Microsoft вернул пустой access_token.",
        ));
    }
    Ok(token)
}

pub(crate) async fn login_with_xbox_token(
    http: &reqwest::Client,
    endpoints: &MicrosoftEndpoints,
    ms_access_token: &str,
    refresh_token: String,
) -> Result<(MicrosoftProfile, MicrosoftTokens), AppError> {
    // 1. Xbox Live
    let xbl_body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={ms_access_token}")
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let xbl_response = http
        .post(&endpoints.xbl)
        .json(&xbl_body)
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details("AUTH_NETWORK", "Не удалось связаться с Xbox Live.", err.to_string())
        })?;
    let xbl_status = xbl_response.status();
    let xbl_text = xbl_response.text().await.unwrap_or_default();
    if !xbl_status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_XBOX_FAILED",
            "Xbox Live отклонил авторизацию токена Microsoft.",
            format!("HTTP {}", xbl_status.as_u16()),
        ));
    }
    let xbl_json: serde_json::Value = serde_json::from_str(&xbl_text).map_err(|err| {
        AppError::coded_details("AUTH_INVALID_RESPONSE", "Xbox Live вернул некорректный ответ.", err.to_string())
    })?;
    let xbl_token = xbl_json
        .get("Token")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AppError::coded("AUTH_INVALID_RESPONSE", "Xbox Live не вернул токен."))?
        .to_string();
    let xui = xbl_json
        .get("DisplayClaims")
        .and_then(|v| v.get("xui"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first());
    let uhs = xui
        .and_then(|v| v.get("uhs"))
        .and_then(|v| v.as_str())
        .filter(|u| !u.is_empty())
        .ok_or_else(|| {
            AppError::coded(
                "AUTH_INVALID_RESPONSE",
                "Xbox Live не вернул идентификатор пользователя (uhs).",
            )
        })?
        .to_string();
    let xuid = xui
        .and_then(|v| v.get("xid"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    // 2. XSTS
    let xsts_body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let xsts_response = http
        .post(&endpoints.xsts)
        .json(&xsts_body)
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details("AUTH_NETWORK", "Не удалось связаться с XSTS.", err.to_string())
        })?;
    let xsts_status = xsts_response.status();
    let xsts_text = xsts_response.text().await.unwrap_or_default();
    let xsts_json: serde_json::Value = serde_json::from_str(&xsts_text).unwrap_or(serde_json::Value::Null);
    if !xsts_status.is_success() {
        if let Some(code) = parse_xerr(&xsts_json) {
            return Err(xerr_error(code));
        }
        return Err(AppError::coded_details(
            "AUTH_XBOX_REQUIRED",
            "XSTS отклонил авторизацию Xbox Live.",
            format!("HTTP {}", xsts_status.as_u16()),
        ));
    }
    let xsts_token = xsts_json
        .get("Token")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AppError::coded("AUTH_INVALID_RESPONSE", "XSTS не вернул токен."))?
        .to_string();

    // 3. Minecraft login
    let mc_response = http
        .post(&endpoints.mc_login)
        .json(&serde_json::json!({
            "identityToken": format!("XBL3.0 x={uhs};{xsts_token}")
        }))
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось связаться с сервисом авторизации Minecraft.",
                err.to_string(),
            )
        })?;
    let mc_status = mc_response.status();
    let mc_text = mc_response.text().await.unwrap_or_default();
    if !mc_status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_MINECRAFT_FAILED",
            "Сервис Minecraft отклонил вход. Повторите попытку позже.",
            format!("HTTP {}", mc_status.as_u16()),
        ));
    }
    let mc_json: serde_json::Value = serde_json::from_str(&mc_text).map_err(|err| {
        AppError::coded_details("AUTH_INVALID_RESPONSE", "Minecraft вернул некорректный токен.", err.to_string())
    })?;
    let mc_access_token = mc_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AppError::coded("AUTH_INVALID_RESPONSE", "Minecraft не вернул access_token."))?
        .to_string();
    let expires_in = mc_json.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(86_400);

    // 4. Профиль Minecraft
    let profile_response = http
        .get(&endpoints.mc_profile)
        .bearer_auth(&mc_access_token)
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось получить профиль Minecraft.",
                err.to_string(),
            )
        })?;
    let profile_status = profile_response.status();
    if profile_status.as_u16() == 404 {
        return Err(AppError::coded(
            "AUTH_NO_MINECRAFT",
            "На этом аккаунте Microsoft нет профиля Minecraft Java Edition. Купите игру или создайте профиль на minecraft.net.",
        ));
    }
    if profile_status.as_u16() == 401 {
        return Err(AppError::coded(
            "AUTH_MINECRAFT_FAILED",
            "Minecraft не принял токен доступа. Повторите вход.",
        ));
    }
    let profile_text = profile_response.text().await.unwrap_or_default();
    if !profile_status.is_success() {
        return Err(AppError::coded_details(
            "AUTH_MINECRAFT_FAILED",
            "Не удалось получить профиль Minecraft.",
            format!("HTTP {}", profile_status.as_u16()),
        ));
    }
    let profile_json: serde_json::Value = serde_json::from_str(&profile_text).map_err(|err| {
        AppError::coded_details("AUTH_INVALID_RESPONSE", "Профиль Minecraft содержит некорректный JSON.", err.to_string())
    })?;
    let profile = parse_minecraft_profile(&profile_json)?;

    let tokens = MicrosoftTokens {
        refresh_token,
        minecraft_access_token: mc_access_token,
        minecraft_token_expires_at: rfc3339_after(expires_in),
        xuid,
    };
    Ok((profile, tokens))
}

pub(crate) async fn refresh_chain_with_endpoints(
    http: &reqwest::Client,
    endpoints: &MicrosoftEndpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<(MicrosoftProfile, MicrosoftTokens), AppError> {
    let token = refresh_token_request(http, endpoints, client_id, refresh_token).await?;
    let rotated = token
        .refresh_token
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| refresh_token.to_string());
    login_with_xbox_token(http, endpoints, &token.access_token, rotated).await
}

fn token_needs_refresh(tokens: &MicrosoftTokens) -> bool {
    if tokens.minecraft_access_token.trim().is_empty() {
        return true;
    }
    match parse_rfc3339_seconds(&tokens.minecraft_token_expires_at) {
        Some(expires_at) => now_unix_seconds().saturating_add(REFRESH_MARGIN_SECONDS) >= expires_at,
        None => true,
    }
}

async fn refresh_account_inner(
    state: &AppState,
    account: Account,
    force: bool,
) -> Result<Account, AppError> {
    // Per-account мьютекс + перечитывание актуального аккаунта под ним:
    // параллельный refresh (запуск + кнопка «Обновить») не тратит ротированный refresh_token дважды.
    let lock = state.account_refresh_lock(&account.id);
    let _refresh_guard = lock.lock().await;
    let mut account = accounts::load_account(state, &account.id).await?;
    if account.needs_reauth {
        return Err(AppError::coded(
            "AUTH_REAUTH_REQUIRED",
            "Сессия Microsoft истекла. Войдите в аккаунт заново.",
        ));
    }
    let tokens = account.microsoft.clone().ok_or_else(|| {
        AppError::coded(
            "AUTH_REAUTH_REQUIRED",
            "Аккаунт Microsoft не содержит токенов. Войдите заново.",
        )
    })?;
    if !force && !token_needs_refresh(&tokens) {
        return Ok(account);
    }
    let client_id = state.config.read().await.microsoft_client_id.trim().to_string();
    if client_id.is_empty() {
        return Err(AppError::coded(
            "AUTH_NOT_CONFIGURED",
            "Не задан Microsoft client ID. Укажите его в «Общих настройках».",
        ));
    }
    let endpoints = MicrosoftEndpoints::default();
    match refresh_chain_with_endpoints(&state.http, &endpoints, &client_id, &tokens.refresh_token).await {
        Ok((profile, new_tokens)) => {
            account.username = profile.name;
            account.uuid = profile.uuid;
            account.skin_url = profile.skin_url;
            account.microsoft = Some(new_tokens);
            account.needs_reauth = false;
            accounts::update_account(state, account.clone()).await?;
            Ok(account)
        }
        Err(err) if err.code() == "AUTH_INVALID_GRANT" => {
            accounts::mark_reauth_required(state, &account.id).await?;
            Err(AppError::coded(
                "AUTH_REAUTH_REQUIRED",
                "Сессия Microsoft истекла. Войдите в аккаунт заново.",
            ))
        }
        Err(err) => Err(err),
    }
}

pub async fn ensure_valid_account(state: &AppState, account: Account) -> Result<Account, AppError> {
    refresh_account_inner(state, account, false).await
}

pub async fn force_refresh_account(state: &AppState, account: Account) -> Result<Account, AppError> {
    refresh_account_inner(state, account, true).await
}

pub async fn begin_microsoft_login(state: &AppState) -> Result<MicrosoftFlowDto, AppError> {
    let client_id = state.config.read().await.microsoft_client_id.trim().to_string();
    if client_id.is_empty() {
        return Err(AppError::coded(
            "AUTH_NOT_CONFIGURED",
            "Не задан Microsoft client ID. Укажите публичный client ID приложения Azure в «Общих настройках».",
        ));
    }
    let endpoints = MicrosoftEndpoints::default();
    let response = request_device_code(&state.http, &endpoints, &client_id).await?;
    let flow_id = Uuid::new_v4().to_string();
    prune_expired_flows(state, None);
    let flow = PendingMicrosoftFlow {
        client_id,
        device_code: response.device_code.clone(),
        interval: response.interval.max(1),
        expires_at: Instant::now() + std::time::Duration::from_secs(response.expires_in.max(1)),
        cancelled: CancellationToken::new(),
        granting: false,
    };
    state
        .microsoft_flows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(flow_id.clone(), flow);
    Ok(MicrosoftFlowDto {
        flow_id,
        user_code: response.user_code,
        verification_uri: if response.verification_uri.is_empty() {
            default_verification_uri()
        } else {
            response.verification_uri
        },
        expires_in: response.expires_in,
        interval: response.interval.max(1),
        message: response.message,
    })
}

fn remove_flow(state: &AppState, flow_id: &str) -> Option<PendingMicrosoftFlow> {
    state
        .microsoft_flows
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(flow_id)
}

pub async fn poll_microsoft_login(state: &AppState, flow_id: &str) -> Result<MicrosoftPollDto, AppError> {
    prune_expired_flows(state, Some(flow_id));
    let (client_id, device_code, cancelled, expired, granting) = {
        let flows = state
            .microsoft_flows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(flow) = flows.get(flow_id) else {
            return Err(AppError::coded(
                "AUTH_FLOW_NOT_FOUND",
                "Сессия входа Microsoft не найдена. Начните вход заново.",
            ));
        };
        (
            flow.client_id.clone(),
            flow.device_code.clone(),
            flow.cancelled.clone(),
            Instant::now() >= flow.expires_at,
            flow.granting,
        )
    };
    if granting {
        // Цепочка Xbox → Minecraft уже выполняется другим poll-вызовом.
        return Ok(MicrosoftPollDto {
            status: "pending".to_string(),
            interval: None,
            accounts: None,
        });
    }
    if cancelled.is_cancelled() {
        remove_flow(state, flow_id);
        return Err(AppError::coded("AUTH_CANCELLED", "Вход через Microsoft отменён."));
    }
    if expired {
        remove_flow(state, flow_id);
        return Err(AppError::coded(
            "AUTH_EXPIRED",
            "Срок действия кода устройства истёк. Начните вход заново.",
        ));
    }
    let endpoints = MicrosoftEndpoints::default();
    let poll = poll_token_once(&state.http, &endpoints, &client_id, &device_code).await?;
    match poll {
        DeviceTokenPoll::Pending => Ok(MicrosoftPollDto {
            status: "pending".to_string(),
            interval: None,
            accounts: None,
        }),
        DeviceTokenPoll::SlowDown => {
            let interval = {
                let mut flows = state
                    .microsoft_flows
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                match flows.get_mut(flow_id) {
                    Some(flow) => {
                        flow.interval = flow.interval.saturating_add(5);
                        flow.interval
                    }
                    None => 10,
                }
            };
            Ok(MicrosoftPollDto {
                status: "slow_down".to_string(),
                interval: Some(interval),
                accounts: None,
            })
        }
        DeviceTokenPoll::Declined => {
            remove_flow(state, flow_id);
            Err(AppError::coded(
                "AUTH_DECLINED",
                "Вход через Microsoft отклонён пользователем.",
            ))
        }
        DeviceTokenPoll::Expired => {
            remove_flow(state, flow_id);
            Err(AppError::coded(
                "AUTH_EXPIRED",
                "Срок действия кода устройства истёк. Начните вход заново.",
            ))
        }
        DeviceTokenPoll::Granted(token) => {
            // Поток остаётся в карте до конца цепочки: cancel во время обмена токенами должен работать.
            {
                let mut flows = state
                    .microsoft_flows
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                match flows.get_mut(flow_id) {
                    Some(flow) if !flow.granting => flow.granting = true,
                    Some(_) => {
                        return Ok(MicrosoftPollDto {
                            status: "pending".to_string(),
                            interval: None,
                            accounts: None,
                        });
                    }
                    None => {
                        return Err(AppError::coded(
                            "AUTH_FLOW_NOT_FOUND",
                            "Сессия входа Microsoft не найдена. Начните вход заново.",
                        ));
                    }
                }
            }
            let result: Result<AccountsView, AppError> = async {
                if cancelled.is_cancelled() {
                    return Err(AppError::coded("AUTH_CANCELLED", "Вход через Microsoft отменён."));
                }
                let refresh_token = token.refresh_token.filter(|value| !value.is_empty()).ok_or_else(|| {
                    AppError::coded(
                        "AUTH_INVALID_RESPONSE",
                        "Microsoft не вернул refresh_token. Проверьте scope offline_access.",
                    )
                })?;
                let (profile, tokens) = login_with_xbox_token(&state.http, &endpoints, &token.access_token, refresh_token).await?;
                // Повторная проверка отмены прямо перед сохранением аккаунта.
                if cancelled.is_cancelled() {
                    return Err(AppError::coded("AUTH_CANCELLED", "Вход через Microsoft отменён."));
                }
                accounts::save_oauth_account(
                    state,
                    AccountType::Microsoft,
                    profile.name,
                    profile.uuid,
                    profile.skin_url,
                    Some(tokens),
                    None,
                )
                .await
            }
            .await;
            remove_flow(state, flow_id);
            let accounts = result?;
            Ok(MicrosoftPollDto {
                status: "complete".to_string(),
                interval: None,
                accounts: Some(accounts),
            })
        }
    }
}

pub async fn cancel_microsoft_login(state: &AppState, flow_id: &str) -> Result<(), AppError> {
    if let Some(flow) = remove_flow(state, flow_id) {
        flow.cancelled.cancel();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use std::sync::Arc;

    #[test]
    fn maps_oauth_poll_errors() {
        assert_eq!(
            parse_token_poll_body(400, r#"{"error":"authorization_pending"}"#).expect("pending"),
            DeviceTokenPoll::Pending
        );
        assert_eq!(
            parse_token_poll_body(400, r#"{"error":"slow_down"}"#).expect("slow"),
            DeviceTokenPoll::SlowDown
        );
        assert_eq!(
            parse_token_poll_body(400, r#"{"error":"authorization_declined"}"#).expect("declined"),
            DeviceTokenPoll::Declined
        );
        assert_eq!(
            parse_token_poll_body(400, r#"{"error":"expired_token"}"#).expect("expired"),
            DeviceTokenPoll::Expired
        );
        let granted = parse_token_poll_body(200, r#"{"access_token":"ms-token"}"#).expect("granted");
        assert!(matches!(granted, DeviceTokenPoll::Granted(t) if t.access_token == "ms-token"));
    }

    #[test]
    fn maps_xerr_and_profile() {
        assert_eq!(parse_xerr(&serde_json::json!({"XErr": 2148916233u64})), Some(2148916233));
        assert_eq!(parse_xerr(&serde_json::json!({"XErr": "2148916238"})), Some(2148916238));
        assert_eq!(xerr_error(2148916233).code(), "AUTH_NO_XBOX");
        assert_eq!(xerr_error(2148916238).code(), "AUTH_CHILD_ACCOUNT");
        assert_eq!(xerr_error(2148916235).code(), "AUTH_XBOX_REGION");
        assert_eq!(xerr_error(1).code(), "AUTH_XBOX_REQUIRED");

        let profile = parse_minecraft_profile(&serde_json::json!({
            "id": "069a79f444e94726a5befca90e38aaf5",
            "name": "Notch",
            "skins": [
                {"state": "INACTIVE", "url": "https://example.invalid/old.png"},
                {"state": "ACTIVE", "url": "https://textures.minecraft.net/texture/abc"}
            ]
        }))
        .expect("profile");
        assert_eq!(profile.uuid, "069a79f4-44e9-4726-a5be-fca90e38aaf5");
        assert_eq!(profile.name, "Notch");
        assert_eq!(profile.skin_url.as_deref(), Some("https://textures.minecraft.net/texture/abc"));
        assert_eq!(parse_device_code(&serde_json::json!({"user_code": "ABC"})).unwrap_err().code(), "AUTH_INVALID_RESPONSE");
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
    async fn refresh_rotates_token_and_repeats_xbox_chain_on_mock_server() {
        let seen_refresh = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_refresh_clone = seen_refresh.clone();
        let router = Router::new()
            .route(
                "/token",
                post(move |body: String| {
                    let seen = seen_refresh_clone.clone();
                    async move {
                        seen.lock().expect("lock").push(body);
                        Json(serde_json::json!({
                            "access_token": "ms-access-new",
                            "refresh_token": "refresh-rotated",
                            "expires_in": 3600
                        }))
                    }
                }),
            )
            .route(
                "/xbl",
                post(|Json(body): Json<serde_json::Value>| async move {
                    assert_eq!(body["Properties"]["RpsTicket"], "d=ms-access-new");
                    Json(serde_json::json!({
                        "Token": "xbl-token",
                        "DisplayClaims": {"xui": [{"uhs": "user-hash", "xid": "12345"}]}
                    }))
                }),
            )
            .route(
                "/xsts",
                post(|Json(body): Json<serde_json::Value>| async move {
                    assert_eq!(body["Properties"]["UserTokens"][0], "xbl-token");
                    Json(serde_json::json!({"Token": "xsts-token"}))
                }),
            )
            .route(
                "/mc/login",
                post(|Json(body): Json<serde_json::Value>| async move {
                    assert_eq!(body["identityToken"], "XBL3.0 x=user-hash;xsts-token");
                    Json(serde_json::json!({"access_token": "mc-access", "expires_in": 86400}))
                }),
            )
            .route(
                "/mc/profile",
                axum::routing::get(|headers: axum::http::HeaderMap| async move {
                    assert_eq!(headers.get("authorization").and_then(|v| v.to_str().ok()), Some("Bearer mc-access"));
                    Json(serde_json::json!({"id": "069a79f444e94726a5befca90e38aaf5", "name": "Notch"}))
                }),
            );
        let base = spawn_mock(router).await;
        let endpoints = MicrosoftEndpoints {
            device_code: format!("{base}/device"),
            token: format!("{base}/token"),
            xbl: format!("{base}/xbl"),
            xsts: format!("{base}/xsts"),
            mc_login: format!("{base}/mc/login"),
            mc_profile: format!("{base}/mc/profile"),
        };
        let client = reqwest::Client::new();
        let (profile, tokens) = refresh_chain_with_endpoints(&client, &endpoints, "client", "refresh-old")
            .await
            .expect("refresh chain");
        assert_eq!(profile.name, "Notch");
        assert_eq!(tokens.refresh_token, "refresh-rotated");
        assert_eq!(tokens.minecraft_access_token, "mc-access");
        assert_eq!(tokens.xuid.as_deref(), Some("12345"));
        let requests = seen_refresh.lock().expect("lock").clone();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].contains("refresh_token=refresh-old"));
        assert!(requests[0].contains("grant_type=refresh_token"));
    }
}
