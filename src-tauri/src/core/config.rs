use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::core::storage;
use crate::error::AppError;
use crate::events::entities;
use crate::paths::AppPaths;
use crate::state::AppState;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Публичный OAuth client ID Microsoft по умолчанию.
/// Реальный публичный идентификатор приложения Azure закрепляется на Этапе 5;
/// до этого поле можно заполнить вручную в config.json или Общих настройках.
pub const DEFAULT_MICROSOFT_CLIENT_ID: &str = "";

/// Ключ CurseForge API, вшитый при сборке (из `FROSTBORN_CURSEFORGE_API_KEY` / локального `.env`).
/// В исходниках ключа нет; если при сборке он не передан — строка пустая.
pub const BUILTIN_CURSEFORGE_API_KEY: &str = match option_env!("FROSTBORN_CURSEFORGE_API_KEY") {
    Some(value) => value,
    None => "",
};

pub fn builtin_curseforge_api_key() -> &'static str {
    BUILTIN_CURSEFORGE_API_KEY.trim()
}

pub const MIN_MEMORY_MB: u32 = 512;
pub const MAX_MEMORY_MB: u32 = 1_048_576;
pub const MIN_WINDOW_WIDTH: u32 = 320;
pub const MAX_WINDOW_WIDTH: u32 = 7_680;
pub const MIN_WINDOW_HEIGHT: u32 = 240;
pub const MAX_WINDOW_HEIGHT: u32 = 4_320;
pub const MIN_KEEP_PER_WORLD: u32 = 1;
pub const MAX_KEEP_PER_WORLD: u32 = 100;

// ---------------------------------------------------------------------------
// Сохраняемые модели (snake_case в JSON на диске)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMode {
    Auto,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySettings {
    pub mode: MemoryMode,
    pub min_mb: u32,
    pub max_mb: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JvmPreset {
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "g1gc")]
    G1gc,
    #[serde(rename = "zgc")]
    Zgc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSettings {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitsConfig {
    pub enabled: bool,
    pub apply_on_create: bool,
    pub apply_on_import: bool,
    pub apply_options: bool,
    pub apply_servers: bool,
    pub apply_resourcepacks: bool,
}

impl Default for HabitsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            apply_on_create: true,
            apply_on_import: true,
            apply_options: true,
            apply_servers: true,
            apply_resourcepacks: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupsConfig {
    pub before_launch: bool,
    pub before_sync: bool,
    pub keep_per_world: u32,
}

impl Default for BackupsConfig {
    fn default() -> Self {
        Self {
            before_launch: true,
            before_sync: true,
            keep_per_world: 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pConfig {
    pub prefer_upnp: bool,
}

impl Default for P2pConfig {
    fn default() -> Self {
        Self { prefer_upnp: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaConfig {
    pub prefer_local_runtime: bool,
}

impl Default for JavaConfig {
    fn default() -> Self {
        Self {
            prefer_local_runtime: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub language: String,
    pub microsoft_client_id: String,
    /// OAuth-приложение Ely.by (регистрируется на account.ely.by/dev/applications).
    #[serde(default)]
    pub elyby_client_id: String,
    #[serde(default)]
    pub elyby_client_secret: String,
    pub curseforge_api_key: String,
    /// Использовать встроенный в сборку ключ CurseForge, если пользовательский пуст.
    pub curseforge_use_builtin_key: bool,
    pub default_memory: MemorySettings,
    pub default_jvm_preset: JvmPreset,
    pub default_window: WindowSettings,
    pub habits: HabitsConfig,
    pub backups: BackupsConfig,
    pub p2p: P2pConfig,
    pub java: JavaConfig,
}

impl AppConfig {
    /// Действующий ключ CurseForge: пользовательский ключ из config.json,
    /// а если он пуст — встроенный в сборку (если он есть).
    pub fn effective_curseforge_api_key(&self) -> String {
        let custom = self.curseforge_api_key.trim();
        if !custom.is_empty() {
            custom.to_string()
        } else if self.curseforge_use_builtin_key {
            builtin_curseforge_api_key().to_string()
        } else {
            String::new()
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            language: "ru".to_string(),
            microsoft_client_id: DEFAULT_MICROSOFT_CLIENT_ID.to_string(),
            elyby_client_id: String::new(),
            elyby_client_secret: String::new(),
            curseforge_api_key: String::new(),
            curseforge_use_builtin_key: true,
            default_memory: MemorySettings {
                mode: MemoryMode::Auto,
                min_mb: MIN_MEMORY_MB,
                max_mb: 4096,
            },
            default_jvm_preset: JvmPreset::G1gc,
            default_window: WindowSettings {
                width: 854,
                height: 480,
                fullscreen: false,
            },
            habits: HabitsConfig::default(),
            backups: BackupsConfig::default(),
            p2p: P2pConfig::default(),
            java: JavaConfig::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// IPC DTO (camelCase)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDto {
    pub mode: MemoryMode,
    pub min_mb: u32,
    pub max_mb: u32,
}

impl From<&MemorySettings> for MemoryDto {
    fn from(value: &MemorySettings) -> Self {
        Self {
            mode: value.mode,
            min_mb: value.min_mb,
            max_mb: value.max_mb,
        }
    }
}

impl From<MemoryDto> for MemorySettings {
    fn from(value: MemoryDto) -> Self {
        Self {
            mode: value.mode,
            min_mb: value.min_mb,
            max_mb: value.max_mb,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HabitsDto {
    pub enabled: bool,
    pub apply_on_create: bool,
    pub apply_on_import: bool,
    pub apply_options: bool,
    pub apply_servers: bool,
    pub apply_resourcepacks: bool,
}

impl From<&HabitsConfig> for HabitsDto {
    fn from(value: &HabitsConfig) -> Self {
        Self {
            enabled: value.enabled,
            apply_on_create: value.apply_on_create,
            apply_on_import: value.apply_on_import,
            apply_options: value.apply_options,
            apply_servers: value.apply_servers,
            apply_resourcepacks: value.apply_resourcepacks,
        }
    }
}

impl From<HabitsDto> for HabitsConfig {
    fn from(value: HabitsDto) -> Self {
        Self {
            enabled: value.enabled,
            apply_on_create: value.apply_on_create,
            apply_on_import: value.apply_on_import,
            apply_options: value.apply_options,
            apply_servers: value.apply_servers,
            apply_resourcepacks: value.apply_resourcepacks,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupsDto {
    pub before_launch: bool,
    pub before_sync: bool,
    pub keep_per_world: u32,
}

impl From<&BackupsConfig> for BackupsDto {
    fn from(value: &BackupsConfig) -> Self {
        Self {
            before_launch: value.before_launch,
            before_sync: value.before_sync,
            keep_per_world: value.keep_per_world,
        }
    }
}

impl From<BackupsDto> for BackupsConfig {
    fn from(value: BackupsDto) -> Self {
        Self {
            before_launch: value.before_launch,
            before_sync: value.before_sync,
            keep_per_world: value.keep_per_world,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pDto {
    pub prefer_upnp: bool,
}

impl From<&P2pConfig> for P2pDto {
    fn from(value: &P2pConfig) -> Self {
        Self {
            prefer_upnp: value.prefer_upnp,
        }
    }
}

impl From<P2pDto> for P2pConfig {
    fn from(value: P2pDto) -> Self {
        Self {
            prefer_upnp: value.prefer_upnp,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaConfigDto {
    pub prefer_local_runtime: bool,
}

impl From<&JavaConfig> for JavaConfigDto {
    fn from(value: &JavaConfig) -> Self {
        Self {
            prefer_local_runtime: value.prefer_local_runtime,
        }
    }
}

impl From<JavaConfigDto> for JavaConfig {
    fn from(value: JavaConfigDto) -> Self {
        Self {
            prefer_local_runtime: value.prefer_local_runtime,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub schema_version: u32,
    pub language: String,
    pub microsoft_client_id: String,
    pub elyby_client_id: String,
    pub elyby_client_secret_set: bool,
    pub elyby_client_secret_hint: Option<String>,
    pub curseforge_api_key_set: bool,
    pub curseforge_api_key_hint: Option<String>,
    /// Действующий ключ — встроенный в сборку (пользовательский ключ не задан).
    pub curseforge_api_key_builtin: bool,
    /// В сборку вшит ключ CurseForge (даже если сейчас используется пользовательский).
    pub curseforge_api_key_builtin_available: bool,
    pub default_memory: MemoryDto,
    pub default_jvm_preset: JvmPreset,
    pub default_window: WindowSettings,
    pub habits: HabitsDto,
    pub backups: BackupsDto,
    pub p2p: P2pDto,
    pub java: JavaConfigDto,
}

fn mask_secret(value: &str) -> String {
    let suffix: String = if value.chars().count() >= 8 {
        let chars: Vec<char> = value.chars().collect();
        chars[chars.len() - 4..].iter().collect()
    } else {
        String::new()
    };
    format!("••••{suffix}")
}

impl ConfigView {
    pub fn from_config(config: &AppConfig) -> Self {
        let effective_key = config.effective_curseforge_api_key();
        let builtin_available =
            config.curseforge_use_builtin_key && !builtin_curseforge_api_key().is_empty();
        let builtin_active = config.curseforge_api_key.trim().is_empty() && !effective_key.is_empty();
        let (key_set, hint) = if effective_key.is_empty() {
            (false, None)
        } else {
            (true, Some(mask_secret(&effective_key)))
        };
        let (secret_set, secret_hint) = if config.elyby_client_secret.is_empty() {
            (false, None)
        } else {
            (true, Some(mask_secret(&config.elyby_client_secret)))
        };
        Self {
            schema_version: config.schema_version,
            language: config.language.clone(),
            microsoft_client_id: config.microsoft_client_id.clone(),
            elyby_client_id: config.elyby_client_id.clone(),
            elyby_client_secret_set: secret_set,
            elyby_client_secret_hint: secret_hint,
            curseforge_api_key_set: key_set,
            curseforge_api_key_hint: hint,
            curseforge_api_key_builtin: builtin_active,
            curseforge_api_key_builtin_available: builtin_available,
            default_memory: MemoryDto::from(&config.default_memory),
            default_jvm_preset: config.default_jvm_preset,
            default_window: config.default_window.clone(),
            habits: HabitsDto::from(&config.habits),
            backups: BackupsDto::from(&config.backups),
            p2p: P2pDto::from(&config.p2p),
            java: JavaConfigDto::from(&config.java),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConfigPatch {
    pub language: Option<String>,
    pub microsoft_client_id: Option<String>,
    pub elyby_client_id: Option<String>,
    /// `Some("")` очищает сохранённый секрет. `None` — оставить без изменений.
    pub elyby_client_secret: Option<String>,
    /// `Some("")` очищает сохранённый ключ. `None` — оставить без изменений.
    pub curseforge_api_key: Option<String>,
    pub default_memory: Option<MemoryDto>,
    pub default_jvm_preset: Option<JvmPreset>,
    pub default_window: Option<WindowSettings>,
    pub habits: Option<HabitsDto>,
    pub backups: Option<BackupsDto>,
    pub p2p: Option<P2pDto>,
    pub java: Option<JavaConfigDto>,
}

// ---------------------------------------------------------------------------
// Валидация
// ---------------------------------------------------------------------------

pub fn validate_memory(memory: &MemorySettings) -> Result<(), AppError> {
    if memory.min_mb < MIN_MEMORY_MB {
        return Err(AppError::invalid_input(format!(
            "Минимальный объём памяти не может быть меньше {MIN_MEMORY_MB} МиБ."
        )));
    }
    if memory.max_mb < memory.min_mb {
        return Err(AppError::invalid_input(
            "Максимальный объём памяти (-Xmx) не может быть меньше минимального (-Xms).",
        ));
    }
    if memory.max_mb > MAX_MEMORY_MB {
        return Err(AppError::invalid_input(format!(
            "Слишком большой объём памяти: максимум {MAX_MEMORY_MB} МиБ."
        )));
    }
    Ok(())
}

pub fn validate_window(window: &WindowSettings) -> Result<(), AppError> {
    if !(MIN_WINDOW_WIDTH..=MAX_WINDOW_WIDTH).contains(&window.width) {
        return Err(AppError::invalid_input(format!(
            "Ширина окна должна быть от {MIN_WINDOW_WIDTH} до {MAX_WINDOW_WIDTH} пикселей."
        )));
    }
    if !(MIN_WINDOW_HEIGHT..=MAX_WINDOW_HEIGHT).contains(&window.height) {
        return Err(AppError::invalid_input(format!(
            "Высота окна должна быть от {MIN_WINDOW_HEIGHT} до {MAX_WINDOW_HEIGHT} пикселей."
        )));
    }
    Ok(())
}

fn validate_client_id(value: &str) -> Result<(), AppError> {
    if value.is_empty() {
        return Ok(());
    }
    if value.chars().count() > 128 || !value.chars().all(|c| c.is_ascii_graphic()) {
        return Err(AppError::invalid_input(
            "Microsoft client ID должен состоять из видимых ASCII-символов без пробелов (до 128 символов).",
        ));
    }
    Ok(())
}

fn validate_curseforge_key(value: &str) -> Result<(), AppError> {
    if value.chars().count() > 256 || !value.chars().all(|c| c.is_ascii_graphic()) {
        return Err(AppError::invalid_input(
            "API-ключ CurseForge должен состоять из видимых ASCII-символов без пробелов (до 256 символов).",
        ));
    }
    Ok(())
}

fn validate_elyby_credentials(client_id: &str, client_secret: &str) -> Result<(), AppError> {
    if client_id.chars().count() > 128 || !client_id.chars().all(|c| c.is_ascii_graphic()) {
        return Err(AppError::invalid_input(
            "Ely.by client ID должен состоять из видимых ASCII-символов без пробелов (до 128 символов).",
        ));
    }
    if client_secret.chars().count() > 256 || !client_secret.chars().all(|c| c.is_ascii_graphic()) {
        return Err(AppError::invalid_input(
            "Ely.by client secret должен состоять из видимых ASCII-символов без пробелов (до 256 символов).",
        ));
    }
    Ok(())
}

pub fn validate_config(config: &AppConfig) -> Result<(), AppError> {
    if config.schema_version != CONFIG_SCHEMA_VERSION {
        return Err(AppError::invalid_input(format!(
            "Неподдерживаемая версия схемы config.json: {}.",
            config.schema_version
        )));
    }
    if config.language != "ru" {
        return Err(AppError::invalid_input(
            "Сейчас поддерживается только язык интерфейса «ru».",
        ));
    }
    validate_client_id(&config.microsoft_client_id)?;
    validate_elyby_credentials(&config.elyby_client_id, &config.elyby_client_secret)?;
    // Пустой ключ допустим; непустой проверяется на отсутствие пробелов/управляющих символов.
    validate_curseforge_key(&config.curseforge_api_key)?;
    validate_memory(&config.default_memory)?;
    validate_window(&config.default_window)?;
    if !(MIN_KEEP_PER_WORLD..=MAX_KEEP_PER_WORLD).contains(&config.backups.keep_per_world) {
        return Err(AppError::invalid_input(format!(
            "Хранить бэкапов на мир должно быть от {MIN_KEEP_PER_WORLD} до {MAX_KEEP_PER_WORLD}."
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Загрузка / сохранение / обновление
// ---------------------------------------------------------------------------

pub fn load_or_create(paths: &AppPaths) -> Result<AppConfig, AppError> {
    if !paths.config_file.exists() {
        let config = AppConfig::default();
        save_config(&paths.config_file, &config)?;
        return Ok(config);
    }

    let mut config: AppConfig = storage::read_json(&paths.config_file).map_err(|err| {
        AppError::config_io(
            "Не удалось прочитать config.json. Исправьте или удалите повреждённый файл.",
            Some(err.to_string()),
        )
    })?;

    if config.schema_version == 0 {
        config.schema_version = CONFIG_SCHEMA_VERSION;
    }
    if config.schema_version > CONFIG_SCHEMA_VERSION {
        return Err(AppError::config_io(
            format!(
                "config.json создан более новой версией Frostborn (schema_version = {}).",
                config.schema_version
            ),
            None,
        ));
    }
    validate_config(&config).map_err(|err| {
        AppError::config_io(
            "Некорректные параметры в config.json.",
            Some(err.to_string()),
        )
    })?;
    Ok(config)
}

pub fn save_config(path: &Path, config: &AppConfig) -> Result<(), AppError> {
    validate_config(config).map_err(|err| AppError::config_io(err.to_string(), None))?;
    // Файл содержит CurseForge API key, поэтому на Unix запись закрыта правами 0600.
    storage::write_json(path, config, true)
        .map_err(|err| AppError::config_io("Не удалось сохранить config.json.", Some(err.to_string())))
}

pub fn apply_patch(config: &mut AppConfig, patch: ConfigPatch) -> Result<(), AppError> {
    if let Some(language) = patch.language {
        config.language = language.trim().to_string();
    }
    if let Some(client_id) = patch.microsoft_client_id {
        let value = client_id.trim().to_string();
        validate_client_id(&value)?;
        config.microsoft_client_id = value;
    }
    if let Some(client_id) = patch.elyby_client_id {
        let value = client_id.trim().to_string();
        validate_elyby_credentials(&value, "")?;
        config.elyby_client_id = value;
    }
    if let Some(client_secret) = patch.elyby_client_secret {
        let value = client_secret.trim();
        validate_elyby_credentials("", value)?;
        config.elyby_client_secret = value.to_string();
    }
    if let Some(api_key) = patch.curseforge_api_key {
        let value = api_key.trim();
        if value.is_empty() {
            config.curseforge_api_key.clear();
        } else {
            validate_curseforge_key(value)?;
            config.curseforge_api_key = value.to_string();
        }
    }
    if let Some(memory) = patch.default_memory {
        let memory = MemorySettings::from(memory);
        validate_memory(&memory)?;
        config.default_memory = memory;
    }
    if let Some(preset) = patch.default_jvm_preset {
        config.default_jvm_preset = preset;
    }
    if let Some(window) = patch.default_window {
        validate_window(&window)?;
        config.default_window = window;
    }
    if let Some(habits) = patch.habits {
        config.habits = HabitsConfig::from(habits);
    }
    if let Some(backups) = patch.backups {
        if !(MIN_KEEP_PER_WORLD..=MAX_KEEP_PER_WORLD).contains(&backups.keep_per_world) {
            return Err(AppError::invalid_input(format!(
                "Хранить бэкапов на мир должно быть от {MIN_KEEP_PER_WORLD} до {MAX_KEEP_PER_WORLD}."
            )));
        }
        config.backups = BackupsConfig::from(backups);
    }
    if let Some(p2p) = patch.p2p {
        config.p2p = P2pConfig::from(p2p);
    }
    if let Some(java) = patch.java {
        config.java = JavaConfig::from(java);
    }
    Ok(())
}

pub async fn get_config(state: &AppState) -> ConfigView {
    let config = state.config.read().await;
    ConfigView::from_config(&config)
}

pub async fn update_config(state: &AppState, patch: ConfigPatch) -> Result<ConfigView, AppError> {
    let _guard = state.config_lock.lock().await;
    let mut next = state.config.read().await.clone();
    apply_patch(&mut next, patch)?;
    validate_config(&next)?;
    save_config(&state.paths.config_file, &next)?;
    *state.config.write().await = next.clone();
    state.data_changed(entities::CONFIG, None);
    Ok(ConfigView::from_config(&next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    #[test]
    fn default_config_uses_snake_case_on_disk() {
        let value = serde_json::to_value(AppConfig::default()).expect("serialize");
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["default_memory"]["min_mb"], 512);
        assert_eq!(value["habits"]["apply_on_create"], true);
        assert_eq!(value["backups"]["keep_per_world"], 5);
        assert_eq!(value["p2p"]["prefer_upnp"], true);
        assert_eq!(value["java"]["prefer_local_runtime"], true);
        assert_eq!(value["curseforge_use_builtin_key"], true);
        assert!(value.get("defaultMemory").is_none());
    }

    #[test]
    fn legacy_config_without_builtin_flag_uses_builtin_curseforge_key() {
        let mut value = serde_json::to_value(AppConfig::default()).expect("serialize");
        let object = value.as_object_mut().expect("object");
        object.remove("curseforge_use_builtin_key");
        object.insert(
            "curseforge_api_key".to_string(),
            serde_json::Value::String(String::new()),
        );
        let config: AppConfig = serde_json::from_value(value).expect("legacy config");
        assert!(config.curseforge_use_builtin_key);
        assert_eq!(
            config.effective_curseforge_api_key(),
            builtin_curseforge_api_key()
        );
    }

    #[test]
    fn validation_rejects_bad_values() {
        let mut config = AppConfig::default();
        config.default_memory.max_mb = 256;
        assert!(validate_config(&config).is_err());

        let mut config = AppConfig::default();
        config.default_window.width = 100;
        assert!(validate_config(&config).is_err());

        let mut config = AppConfig::default();
        config.backups.keep_per_world = 0;
        assert!(validate_config(&config).is_err());

        let mut config = AppConfig::default();
        config.microsoft_client_id = "bad id".to_string();
        assert!(validate_config(&config).is_err());
    }

    #[tokio::test]
    async fn update_config_masks_and_clears_api_key() {
        let env = TestEnv::new();
        let view = update_config(
            &env.state,
            ConfigPatch {
                curseforge_api_key: Some("  secret-key-123456  ".to_string()),
                ..ConfigPatch::default()
            },
        )
        .await
        .expect("update config");

        assert!(view.curseforge_api_key_set);
        assert!(!view.curseforge_api_key_builtin);
        assert_eq!(view.curseforge_api_key_hint.as_deref(), Some("••••3456"));
        let serialized = serde_json::to_string(&view).expect("serialize view");
        assert!(!serialized.contains("secret-key-123456"));
        assert_eq!(
            env.state.config.read().await.curseforge_api_key,
            "secret-key-123456"
        );

        let on_disk: AppConfig = storage::read_json(&env.state.paths.config_file).expect("read config");
        assert_eq!(on_disk.curseforge_api_key, "secret-key-123456");
        assert_eq!(env.events(), vec![("config".to_string(), None)]);

        let cleared = update_config(
            &env.state,
            ConfigPatch {
                curseforge_api_key: Some(String::new()),
                ..ConfigPatch::default()
            },
        )
        .await
        .expect("clear key");
        let builtin = builtin_curseforge_api_key();
        assert_eq!(
            cleared.curseforge_api_key_builtin_available,
            !builtin.is_empty()
        );
        if builtin.is_empty() {
            assert!(!cleared.curseforge_api_key_set);
            assert!(cleared.curseforge_api_key_hint.is_none());
            assert!(!cleared.curseforge_api_key_builtin);
        } else {
            assert!(cleared.curseforge_api_key_set);
            assert!(cleared.curseforge_api_key_builtin);
            assert_eq!(cleared.curseforge_api_key_hint, Some(mask_secret(builtin)));
            assert!(!serde_json::to_string(&cleared).unwrap().contains(builtin));
        }
    }

    #[test]
    fn effective_curseforge_key_prefers_custom_and_falls_back_to_builtin() {
        let mut config = AppConfig::default();
        assert_eq!(
            config.effective_curseforge_api_key(),
            builtin_curseforge_api_key()
        );
        config.curseforge_api_key = "  custom-key-123456  ".to_string();
        assert_eq!(config.effective_curseforge_api_key(), "custom-key-123456");
        config.curseforge_api_key.clear();
        assert_eq!(
            config.effective_curseforge_api_key(),
            builtin_curseforge_api_key()
        );
        config.curseforge_use_builtin_key = false;
        assert_eq!(config.effective_curseforge_api_key(), "");
        let builtin = builtin_curseforge_api_key();
        assert!(builtin.is_empty() || builtin.chars().all(|c| c.is_ascii_graphic()));
    }

    #[tokio::test]
    async fn update_config_rejects_invalid_patch_without_changing_state() {
        let env = TestEnv::new();
        let before = env.state.config.read().await.clone();
        let error = update_config(
            &env.state,
            ConfigPatch {
                default_window: Some(WindowSettings {
                    width: 10,
                    height: 480,
                    fullscreen: false,
                }),
                ..ConfigPatch::default()
            },
        )
        .await
        .expect_err("must fail");
        assert_eq!(error.code(), "INVALID_INPUT");
        assert_eq!(*env.state.config.read().await, before);
        assert!(env.events().is_empty());
    }

    #[test]
    fn initializes_config_file_in_data_dir() {
        let env = TestEnv::new();
        assert!(env.state.paths.config_file.exists());
        assert!(env.state.paths.instances_dir.exists());
        assert!(env.state.paths.accounts_file.exists());
    }
}
