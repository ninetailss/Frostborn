use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::config::{
    validate_memory, validate_window, JvmPreset, MemoryDto, MemorySettings, WindowSettings,
};
use crate::core::progress::TaskReporter;
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::paths::{parse_instance_id, path_to_string, AppPaths, GAME_SUBDIRS};
use crate::state::AppState;

pub const INSTANCE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_QUICK_JOIN_PORT: u16 = 25565;
pub const MAX_INSTANCE_NAME_LEN: usize = 48;
pub const MAX_EXTRA_JVM_ARGS: usize = 64;
pub const MAX_EXTRA_JVM_ARG_LEN: usize = 1024;

// ---------------------------------------------------------------------------
// Сохраняемые модели (snake_case в instance.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoaderKind {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    #[serde(rename = "neoforge")]
    Neoforge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderInfo {
    pub kind: LoaderKind,
    pub version: Option<String>,
    pub resolved_version_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaSettings {
    pub mode: JavaMode,
    pub major: Option<u32>,
    pub executable: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JavaMode {
    Auto,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JvmSettings {
    pub preset: JvmPreset,
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickJoinSettings {
    pub server: Option<String>,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Created,
    Imported,
    Modpack,
    P2p,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceSource {
    pub kind: SourceKind,
    pub details: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastSession {
    pub exit_code: Option<i32>,
    pub finished_at: Option<String>,
    pub stopped_by_user: Option<bool>,
    pub crash_category: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub source: InstanceSource,
    pub minecraft_version: String,
    pub loader: LoaderInfo,
    pub java: JavaSettings,
    pub memory: MemorySettings,
    pub jvm: JvmSettings,
    pub window: WindowSettings,
    pub quick_join: QuickJoinSettings,
    pub last_account_id: Option<String>,
    pub playtime_seconds: u64,
    pub last_played_at: Option<String>,
    pub last_session: Option<LastSession>,
}

// ---------------------------------------------------------------------------
// IPC DTO (camelCase)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JvmDto {
    pub preset: JvmPreset,
    pub extra_args: Vec<String>,
}

impl From<&JvmSettings> for JvmDto {
    fn from(value: &JvmSettings) -> Self {
        Self {
            preset: value.preset,
            extra_args: value.extra_args.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoaderDto {
    pub kind: LoaderKind,
    pub version: Option<String>,
    pub resolved_version_id: Option<String>,
}

impl From<&LoaderInfo> for LoaderDto {
    fn from(value: &LoaderInfo) -> Self {
        Self {
            kind: value.kind,
            version: value.version.clone(),
            resolved_version_id: value.resolved_version_id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastSessionDto {
    pub exit_code: Option<i32>,
    pub finished_at: Option<String>,
    pub stopped_by_user: Option<bool>,
    pub crash_category: Option<String>,
}

impl From<&LastSession> for LastSessionDto {
    fn from(value: &LastSession) -> Self {
        Self {
            exit_code: value.exit_code,
            finished_at: value.finished_at.clone(),
            stopped_by_user: value.stopped_by_user,
            crash_category: value.crash_category.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceDto {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub source: InstanceSource,
    pub minecraft_version: String,
    pub loader: LoaderDto,
    pub java: JavaSettings,
    pub memory: MemoryDto,
    pub jvm: JvmDto,
    pub window: WindowSettings,
    pub quick_join: QuickJoinSettings,
    pub last_account_id: Option<String>,
    pub playtime_seconds: u64,
    pub last_played_at: Option<String>,
    pub last_session: Option<LastSessionDto>,
}

impl From<&Instance> for InstanceDto {
    fn from(value: &Instance) -> Self {
        Self {
            schema_version: value.schema_version,
            id: value.id.clone(),
            name: value.name.clone(),
            created_at: value.created_at.clone(),
            updated_at: value.updated_at.clone(),
            source: value.source.clone(),
            minecraft_version: value.minecraft_version.clone(),
            loader: LoaderDto::from(&value.loader),
            java: value.java.clone(),
            memory: MemoryDto::from(&value.memory),
            jvm: JvmDto::from(&value.jvm),
            window: value.window.clone(),
            quick_join: value.quick_join.clone(),
            last_account_id: value.last_account_id.clone(),
            playtime_seconds: value.playtime_seconds,
            last_played_at: value.last_played_at.clone(),
            last_session: value.last_session.as_ref().map(LastSessionDto::from),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstancePathsDto {
    pub instance_dir: String,
    pub game_dir: String,
    pub mods_dir: String,
    pub saves_dir: String,
    pub backups_dir: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceDetailDto {
    #[serde(flatten)]
    pub instance: InstanceDto,
    pub paths: InstancePathsDto,
    pub running: bool,
    /// Игровое окно инициализировано (имеет смысл только при `running = true`).
    pub game_ready: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceListDto {
    pub instances: Vec<InstanceDetailDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInstanceInput {
    pub name: String,
    pub minecraft_version: String,
    #[serde(default)]
    pub loader_kind: Option<LoaderKind>,
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstancePatch {
    pub name: Option<String>,
    pub memory: Option<MemoryDto>,
    pub jvm: Option<JvmDto>,
    pub window: Option<WindowSettings>,
    pub quick_join: Option<QuickJoinSettings>,
    pub java: Option<JavaSettings>,
}

// ---------------------------------------------------------------------------
// Валидация и нормализация
// ---------------------------------------------------------------------------

pub fn validate_instance_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    let len = name.chars().count();
    if len == 0 || len > MAX_INSTANCE_NAME_LEN {
        return Err(AppError::invalid_input(format!(
            "Название сборки должно содержать от 1 до {MAX_INSTANCE_NAME_LEN} символов."
        )));
    }
    if name == "." || name == ".." || name.ends_with('.') {
        return Err(AppError::invalid_input(
            "Название сборки не может заканчиваться точкой или состоять только из точек.",
        ));
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
    {
        return Err(AppError::invalid_input(
            "Название сборки содержит недопустимые символы: < > : \" / \\ | ? *.",
        ));
    }
    Ok(name.to_string())
}

pub fn validate_minecraft_version(raw: &str) -> Result<String, AppError> {
    let version = raw.trim();
    if version.is_empty() || version.len() > 32 {
        return Err(AppError::invalid_input(
            "Укажите версию Minecraft (до 32 символов), например 1.21.1.",
        ));
    }
    let valid_chars = version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    let starts_ok = version.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
    let has_digit = version.chars().any(|c| c.is_ascii_digit());
    if !valid_chars || !starts_ok || !has_digit {
        return Err(AppError::invalid_input(
            "Некорректная версия Minecraft. Примеры: 1.21.1, 1.20.5-pre1, 1.7.10.",
        ));
    }
    Ok(version.to_string())
}

pub fn validate_jvm(jvm: JvmSettings) -> Result<JvmSettings, AppError> {
    if jvm.extra_args.len() > MAX_EXTRA_JVM_ARGS {
        return Err(AppError::invalid_input(format!(
            "Слишком много дополнительных JVM-аргументов: максимум {MAX_EXTRA_JVM_ARGS}."
        )));
    }
    let mut args = Vec::with_capacity(jvm.extra_args.len());
    for arg in jvm.extra_args {
        if arg.contains('\0') || arg.contains('\n') || arg.contains('\r') {
            return Err(AppError::invalid_input(
                "JVM-аргумент не может содержать перевод строки или нулевой символ.",
            ));
        }
        if arg.len() > MAX_EXTRA_JVM_ARG_LEN {
            return Err(AppError::invalid_input(format!(
                "Слишком длинный JVM-аргумент: максимум {MAX_EXTRA_JVM_ARG_LEN} символов."
            )));
        }
        let trimmed = arg.trim();
        if !trimmed.is_empty() {
            // Classpath задаёт лаунчер: пользовательский -cp/-classpath тихо ломал бы запуск.
            if matches!(trimmed, "-cp" | "-classpath" | "--class-path")
                || trimmed.starts_with("-cp=")
                || trimmed.starts_with("-classpath=")
                || trimmed.starts_with("--class-path=")
            {
                return Err(AppError::invalid_input(
                    "Аргументы -cp/-classpath задаются лаунчером автоматически и не допускаются в дополнительных JVM-аргументах.",
                ));
            }
            args.push(trimmed.to_string());
        }
    }
    Ok(JvmSettings {
        preset: jvm.preset,
        extra_args: args,
    })
}

pub fn validate_quick_join(quick_join: QuickJoinSettings) -> Result<QuickJoinSettings, AppError> {
    if quick_join.port == 0 {
        return Err(AppError::invalid_input(
            "Порт сервера должен быть в диапазоне 1–65535.",
        ));
    }
    let server = match quick_join.server.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => {
            if value.len() > 255 || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(AppError::invalid_input(
                    "Адрес сервера должен быть не длиннее 255 символов и не содержать пробелов.",
                ));
            }
            Some(value.to_string())
        }
        _ => None,
    };
    Ok(QuickJoinSettings {
        server,
        port: quick_join.port,
    })
}

pub fn validate_java(java: JavaSettings) -> Result<JavaSettings, AppError> {
    match java.mode {
        JavaMode::Auto => Ok(JavaSettings {
            mode: JavaMode::Auto,
            major: None,
            executable: None,
        }),
        JavaMode::Manual => {
            let executable = java
                .executable
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    AppError::invalid_input(
                        "Для ручного режима Java укажите путь к исполняемому файлу java.",
                    )
                })?;
            if executable.len() > 1024
                || executable.contains('\0')
                || executable.contains('\n')
                || executable.contains('\r')
            {
                return Err(AppError::invalid_input(
                    "Некорректный путь к Java: не длиннее 1024 символов, без переводов строк.",
                ));
            }
            if let Some(major) = java.major {
                if !crate::java::is_supported_major(major) {
                    return Err(AppError::invalid_input(
                        "Поддерживаются только major-версии Java 8, 17, 21 и 25.",
                    ));
                }
            }
            Ok(JavaSettings {
                mode: JavaMode::Manual,
                major: java.major,
                executable: Some(executable.to_string()),
            })
        }
    }
}

pub fn validate_instance(instance: &Instance) -> Result<(), AppError> {
    if instance.schema_version != INSTANCE_SCHEMA_VERSION {
        return Err(AppError::invalid_input(format!(
            "Неподдерживаемая версия схемы instance.json: {}.",
            instance.schema_version
        )));
    }
    validate_instance_name(&instance.name)?;
    validate_minecraft_version(&instance.minecraft_version)?;
    validate_memory(&instance.memory)?;
    validate_window(&instance.window)?;
    validate_jvm(instance.jvm.clone())?;
    validate_quick_join(instance.quick_join.clone())?;
    validate_java(instance.java.clone())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Сервисы
// ---------------------------------------------------------------------------

fn detail_from_instance(
    paths: &AppPaths,
    instance: Instance,
    running: bool,
    game_ready: bool,
) -> Result<InstanceDetailDto, AppError> {
    let instance_dir = paths.instance_dir(&instance.id)?;
    detail_from_instance_in_dir(paths, instance, instance_dir, running, game_ready)
}

fn detail_from_instance_in_dir(
    paths: &AppPaths,
    instance: Instance,
    instance_dir: PathBuf,
    running: bool,
    game_ready: bool,
) -> Result<InstanceDetailDto, AppError> {
    let game_dir = instance_dir.join(".minecraft");
    let path_dto = InstancePathsDto {
        instance_dir: path_to_string(&instance_dir),
        game_dir: path_to_string(&game_dir),
        mods_dir: path_to_string(&game_dir.join("mods")),
        saves_dir: path_to_string(&game_dir.join("saves")),
        backups_dir: path_to_string(&paths.backups_dir_for(&instance.id)?),
    };
    Ok(InstanceDetailDto {
        instance: InstanceDto::from(&instance),
        paths: path_dto,
        running,
        game_ready: running && game_ready,
    })
}

fn io_read_error(err: std::io::Error) -> AppError {
    if err.kind() == std::io::ErrorKind::NotFound {
        AppError::instance_not_found()
    } else {
        AppError::storage_io(
            "Не удалось прочитать данные сборки.",
            Some(err.to_string()),
        )
    }
}

async fn read_instance_by_uuid(paths: &AppPaths, uuid: &Uuid) -> Result<Instance, AppError> {
    let canonical = uuid.to_string();
    let path = paths.instance_dir(&canonical)?.join("instance.json");
    let bytes = tokio::fs::read(&path).await.map_err(io_read_error)?;
    let instance: Instance = serde_json::from_slice(&bytes).map_err(|err| {
        AppError::storage_io(
            "Файл instance.json сборки повреждён.",
            Some(err.to_string()),
        )
    })?;
    if instance.id != canonical {
        return Err(AppError::storage_io(
            "Идентификатор сборки в instance.json не совпадает с каталогом.",
            None,
        ));
    }
    validate_instance(&instance).map_err(|err| {
        AppError::storage_io(
            "instance.json сборки содержит некорректные данные.",
            Some(err.to_string()),
        )
    })?;
    Ok(instance)
}

pub async fn list_instances(state: &AppState) -> Result<InstanceListDto, AppError> {
    let mut reader = tokio::fs::read_dir(&state.paths.instances_dir)
        .await
        .map_err(|err| {
            AppError::storage_io(
                "Не удалось прочитать каталог сборок.",
                Some(err.to_string()),
            )
        })?;

    let mut instances: Vec<InstanceDetailDto> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    while let Some(entry) = reader.next_entry().await.map_err(|err| {
        AppError::storage_io(
            "Не удалось прочитать каталог сборок.",
            Some(err.to_string()),
        )
    })? {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') {
            continue;
        }
        match entry.file_type().await {
            Ok(file_type) if file_type.is_dir() => {}
            _ => continue,
        }
        let path = entry.path().join("instance.json");
        let bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(err) => {
                warnings.push(format!(
                    "Сборка «{file_name}» пропущена: не удалось прочитать instance.json ({}).",
                    err.kind()
                ));
                continue;
            }
        };
        let instance: Instance = match serde_json::from_slice(&bytes) {
            Ok(instance) => instance,
            Err(_) => {
                warnings.push(format!(
                    "Сборка «{file_name}» пропущена: файл instance.json повреждён."
                ));
                continue;
            }
        };
        let Ok(folder_uuid) = Uuid::parse_str(&instance.id) else {
            warnings.push(format!(
                "Сборка «{file_name}» пропущена: некорректный идентификатор в instance.json."
            ));
            continue;
        };
        if instance.id != folder_uuid.to_string() {
            warnings.push(format!(
                "Сборка «{file_name}» пропущена: идентификатор в instance.json некорректен."
            ));
            continue;
        }
        if let Err(err) = validate_instance(&instance) {
            warnings.push(format!("Сборка «{file_name}» пропущена: {err}"));
            continue;
        }
        match detail_from_instance_in_dir(
            &state.paths,
            instance,
            entry.path(),
            state.session_hub.is_running(&folder_uuid),
            state.session_hub.is_ready(&folder_uuid),
        ) {
            Ok(detail) => instances.push(detail),
            Err(err) => warnings.push(format!("Сборка «{file_name}» пропущена: {err}")),
        }
    }

    instances.sort_by(|a, b| {
        b.instance
            .last_played_at
            .as_deref()
            .cmp(&a.instance.last_played_at.as_deref())
            .then_with(|| b.instance.created_at.cmp(&a.instance.created_at))
    });

    Ok(InstanceListDto {
        instances,
        warnings,
    })
}

pub async fn load_instance(state: &AppState, instance_id: &str) -> Result<Instance, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    read_instance_by_uuid(&state.paths, &uuid).await
}

pub async fn get_instance(state: &AppState, instance_id: &str) -> Result<InstanceDetailDto, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let instance = read_instance_by_uuid(&state.paths, &uuid).await?;
    detail_from_instance(
        &state.paths,
        instance,
        state.session_hub.is_running(&uuid),
        state.session_hub.is_ready(&uuid),
    )
}

pub async fn create_instance(
    state: &AppState,
    input: CreateInstanceInput,
) -> Result<InstanceDetailDto, AppError> {
    create_instance_inner(state, input, None).await
}

/// Создание сборки в рамках уже активной задачи (импорт, модпак): установка загрузчика
/// отменяется токеном этой задачи и шлёт прогресс в неё же, отдельная задача не регистрируется.
pub async fn create_instance_with_reporter(
    state: &AppState,
    input: CreateInstanceInput,
    reporter: &Arc<TaskReporter>,
) -> Result<InstanceDetailDto, AppError> {
    create_instance_inner(state, input, Some(reporter)).await
}

async fn create_instance_inner(
    state: &AppState,
    input: CreateInstanceInput,
    shared_reporter: Option<&Arc<TaskReporter>>,
) -> Result<InstanceDetailDto, AppError> {
    let name = validate_instance_name(&input.name)?;
    let minecraft_version = validate_minecraft_version(&input.minecraft_version)?;
    let loader_kind = input.loader_kind.unwrap_or(LoaderKind::Vanilla);
    let loader_version = match loader_kind {
        LoaderKind::Vanilla => None,
        _ => Some(crate::minecraft::loaders::validate_loader_version(
            input.loader_version.as_deref().unwrap_or(""),
        )?),
    };

    let _guard = state.instances_lock.lock().await;
    let config = state.config.read().await.clone();
    let id = Uuid::new_v4();
    let now = now_rfc3339();

    let instance = Instance {
        schema_version: INSTANCE_SCHEMA_VERSION,
        id: id.to_string(),
        name,
        created_at: now.clone(),
        updated_at: now,
        source: InstanceSource {
            kind: SourceKind::Created,
            details: None,
        },
        minecraft_version,
        loader: LoaderInfo {
            kind: loader_kind,
            version: loader_version.clone(),
            resolved_version_id: None,
        },
        java: JavaSettings {
            mode: JavaMode::Auto,
            major: None,
            executable: None,
        },
        memory: config.default_memory.clone(),
        jvm: JvmSettings {
            preset: config.default_jvm_preset,
            extra_args: Vec::new(),
        },
        window: config.default_window.clone(),
        quick_join: QuickJoinSettings {
            server: None,
            port: DEFAULT_QUICK_JOIN_PORT,
        },
        last_account_id: None,
        playtime_seconds: 0,
        last_played_at: None,
        last_session: None,
    };
    validate_instance(&instance)?;

    let staging = state.paths.instances_dir.join(format!(".creating-{}", id.simple()));
    let final_dir = state
        .paths
        .new_instance_dir(&instance.id, &instance.name)?;

    let build_result: Result<(), AppError> = async {
        let game_dir = staging.join(".minecraft");
        tokio::fs::create_dir_all(&game_dir).await.map_err(|err| {
            AppError::storage_io(
                "Не удалось создать каталог новой сборки.",
                Some(err.to_string()),
            )
        })?;
        for subdir in GAME_SUBDIRS {
            tokio::fs::create_dir_all(game_dir.join(subdir))
                .await
                .map_err(|err| {
                    AppError::storage_io(
                        "Не удалось создать каталоги сборки.",
                        Some(err.to_string()),
                    )
                })?;
        }
        // «Мои привычки» применяются к новой сборке до её публикации (если включено apply_on_create).
        crate::core::habits::apply_for_new_game_dir(
            state,
            &game_dir,
            crate::core::habits::HabitTrigger::Create,
        )
        .await?;
        storage::write_json(&staging.join("instance.json"), &instance, false).map_err(|err| {
            AppError::storage_io(
                "Не удалось сохранить instance.json новой сборки.",
                Some(err.to_string()),
            )
        })?;
        Ok(())
    }
    .await;

    if let Err(err) = build_result {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(err);
    }

    if let Err(err) = tokio::fs::rename(&staging, &final_dir).await {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(AppError::storage_io(
            "Не удалось зарегистрировать каталог новой сборки.",
            Some(err.to_string()),
        ));
    }

    drop(_guard);
    let detail = detail_from_instance(&state.paths, instance, false, false)?;
    state.data_changed(entities::INSTANCES, Some(&detail.instance.id));

    if loader_kind != LoaderKind::Vanilla {
        let Some(loader_version) = loader_version else {
            return Ok(detail);
        };
        let install_result = match shared_reporter {
            Some(reporter) => {
                crate::minecraft::loaders::install_loader_shared(
                    state,
                    &detail.instance.id,
                    loader_kind,
                    &loader_version,
                    reporter,
                )
                .await
            }
            None => {
                crate::minecraft::loaders::install_loader(
                    state,
                    &detail.instance.id,
                    loader_kind,
                    loader_version,
                    input.task_id.clone(),
                )
                .await
            }
        };
        if let Err(err) = install_result {
            // Создание сборки атомарно: если загрузчик не установился, убираем только что созданный каталог.
            let _ = tokio::fs::remove_dir_all(&final_dir).await;
            state.data_changed(entities::INSTANCES, Some(&detail.instance.id));
            let message = format!("Не удалось установить загрузчик: {}", err);
            return Err(match err.details() {
                Some(details) => AppError::coded_details(err.code(), message, details.to_string()),
                None => AppError::coded(err.code(), message),
            });
        }
        return get_instance(state, &detail.instance.id).await;
    }

    Ok(detail)
}

pub async fn update_instance(
    state: &AppState,
    instance_id: &str,
    patch: InstancePatch,
) -> Result<InstanceDetailDto, AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let _instance_guard = state.try_lock_instance(&uuid)?;

    let _guard = state.instances_lock.lock().await;
    let mut instance = read_instance_by_uuid(&state.paths, &uuid).await?;
    let original_name = instance.name.clone();

    if let Some(name) = patch.name {
        instance.name = validate_instance_name(&name)?;
    }
    if let Some(memory) = patch.memory {
        let memory = MemorySettings::from(memory);
        validate_memory(&memory)?;
        instance.memory = memory;
    }
    if let Some(jvm) = patch.jvm {
        instance.jvm = validate_jvm(JvmSettings {
            preset: jvm.preset,
            extra_args: jvm.extra_args,
        })?;
    }
    if let Some(window) = patch.window {
        validate_window(&window)?;
        instance.window = window;
    }
    if let Some(quick_join) = patch.quick_join {
        instance.quick_join = validate_quick_join(quick_join)?;
    }
    if let Some(java) = patch.java {
        instance.java = validate_java(java)?;
    }

    instance.updated_at = now_rfc3339();
    validate_instance(&instance)?;

    let instance_dir = state.paths.instance_dir(&instance.id)?;
    let path = instance_dir.join("instance.json");
    storage::write_json(&path, &instance, false).map_err(|err| {
        AppError::storage_io(
            "Не удалось сохранить instance.json сборки.",
            Some(err.to_string()),
        )
    })?;

    if instance.name != original_name {
        if let Ok(target) = state
            .paths
            .renamed_instance_dir(&instance.id, &instance.name, &instance_dir)
        {
            if target != instance_dir {
                let _ = tokio::fs::rename(&instance_dir, &target).await;
            }
        }
    }

    let detail = detail_from_instance(
        &state.paths,
        instance,
        state.session_hub.is_running(&uuid),
        state.session_hub.is_ready(&uuid),
    )?;
    state.data_changed(entities::INSTANCES, Some(&detail.instance.id));
    Ok(detail)
}

pub async fn delete_instance(state: &AppState, instance_id: &str) -> Result<(), AppError> {
    let uuid = parse_instance_id(instance_id)?;
    let canonical = uuid.to_string();
    if state.session_hub.is_running(&uuid) {
        return Err(AppError::coded(
            "INSTANCE_HAS_RUNNING_GAME",
            "Нельзя удалить сборку, пока игра запущена. Сначала остановите игру.",
        ));
    }
    let _instance_guard = state.try_lock_instance(&uuid)?;

    let _guard = state.instances_lock.lock().await;
    let dir = state.paths.instance_dir(&canonical)?;
    if tokio::fs::metadata(&dir).await.is_err() {
        return Err(AppError::instance_not_found());
    }

    // Сначала атомарно скрываем каталог, затем удаляем: сборка исчезает из списка сразу.
    let tombstone = state.paths.instances_dir.join(format!(".deleting-{}", uuid.simple()));
    if let Err(err) = tokio::fs::rename(&dir, &tombstone).await {
        return Err(AppError::storage_io(
            "Не удалось удалить сборку: каталог занят другим процессом.",
            Some(err.to_string()),
        ));
    }
    let remove_result = tokio::fs::remove_dir_all(&tombstone).await;
    // Резервные копии миров принадлежат сборке — удаляем их вместе с ней.
    let backups_dir = state.paths.backups_dir_for(&canonical)?;
    let backups_result = if backups_dir.exists() {
        tokio::fs::remove_dir_all(&backups_dir).await
    } else {
        Ok(())
    };
    state.data_changed(entities::BACKUPS, Some(&canonical));
    state.data_changed(entities::INSTANCES, Some(&canonical));
    drop(_guard);
    drop(_instance_guard);
    state.forget_instance_lock(&uuid);
    remove_result.map_err(|err| {
        AppError::storage_io(
            "Сборка скрыта из списка, но не все файлы удалось удалить.",
            Some(err.to_string()),
        )
    })?;
    backups_result.map_err(|err| {
        AppError::storage_io(
            "Сборка удалена, но не удалось удалить резервные копии миров.",
            Some(err.to_string()),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::MemoryMode;
    use crate::test_support::TestEnv;

    fn create_input(name: &str, version: &str) -> CreateInstanceInput {
        CreateInstanceInput {
            name: name.to_string(),
            minecraft_version: version.to_string(),
            loader_kind: None,
            loader_version: None,
            task_id: None,
        }
    }

    #[test]
    fn validates_names_and_versions() {
        assert_eq!(validate_instance_name("  Моя сборка  ").expect("name"), "Моя сборка");
        assert!(validate_instance_name("").is_err());
        assert!(validate_instance_name(".").is_err());
        assert!(validate_instance_name("pack.").is_err());
        assert!(validate_instance_name("a/b").is_err());
        assert!(validate_instance_name(&"x".repeat(49)).is_err());

        assert_eq!(validate_minecraft_version(" 1.21.1 ").expect("version"), "1.21.1");
        assert!(validate_minecraft_version("").is_err());
        assert!(validate_minecraft_version("latest").is_err());
        assert!(validate_minecraft_version("1.21 1").is_err());
        assert!(validate_minecraft_version("1.20.5-pre1").is_ok());
    }

    #[test]
    fn validates_quick_join_and_java() {
        assert!(validate_quick_join(QuickJoinSettings { server: None, port: 0 }).is_err());
        assert!(validate_quick_join(QuickJoinSettings {
            server: Some("bad server".to_string()),
            port: 25565
        })
        .is_err());
        let normalized = validate_quick_join(QuickJoinSettings {
            server: Some("  mc.example.org  ".to_string()),
            port: 25565,
        })
        .expect("quick join");
        assert_eq!(normalized.server.as_deref(), Some("mc.example.org"));

        let auto = validate_java(JavaSettings {
            mode: JavaMode::Auto,
            major: Some(21),
            executable: Some("ignored".to_string()),
        })
        .expect("auto");
        assert!(auto.major.is_none() && auto.executable.is_none());

        assert!(validate_java(JavaSettings {
            mode: JavaMode::Manual,
            major: None,
            executable: None
        })
        .is_err());
        assert!(validate_java(JavaSettings {
            mode: JavaMode::Manual,
            major: Some(11),
            executable: Some("java".to_string())
        })
        .is_err());
        assert!(validate_java(JavaSettings {
            mode: JavaMode::Manual,
            major: Some(17),
            executable: Some("C:/Java/bin/java.exe".to_string())
        })
        .is_ok());
        assert!(validate_java(JavaSettings {
            mode: JavaMode::Manual,
            major: Some(25),
            executable: Some("C:/Java25/bin/java.exe".to_string())
        })
        .is_ok());
    }

    #[tokio::test]
    async fn create_persists_instance_with_game_dirs_and_snake_case_json() {
        let env = TestEnv::new();
        let detail = create_instance(&env.state, create_input("  Тестовая сборка  ", " 1.21.1 "))
            .await
            .expect("create");

        assert_eq!(detail.instance.name, "Тестовая сборка");
        assert_eq!(detail.instance.minecraft_version, "1.21.1");
        assert_eq!(detail.instance.loader.kind, LoaderKind::Vanilla);
        assert_eq!(detail.instance.jvm.preset, JvmPreset::G1gc);
        assert_eq!(detail.instance.quick_join.port, 25565);
        assert!(!detail.running);

        let instance_dir = env.state.paths.instance_dir(&detail.instance.id).expect("dir");
        let expected_dir_name = format!(
            "Тестовая сборка ({})",
            &detail.instance.id.replace('-', "")[..8]
        );
        assert_eq!(
            instance_dir.file_name().and_then(|name| name.to_str()),
            Some(expected_dir_name.as_str())
        );
        for subdir in GAME_SUBDIRS {
            assert!(
                instance_dir.join(".minecraft").join(subdir).is_dir(),
                "missing {subdir}"
            );
        }
        assert!(instance_dir.join("instance.json").is_file());
        assert!(detail.paths.game_dir.ends_with(".minecraft"));

        let on_disk: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(instance_dir.join("instance.json")).expect("read instance.json"),
        )
        .expect("json");
        assert_eq!(on_disk["minecraft_version"], "1.21.1");
        assert_eq!(on_disk["jvm"]["extra_args"], serde_json::json!([]));
        assert_eq!(on_disk["memory"]["max_mb"], 4096);
        assert_eq!(on_disk["source"]["kind"], "created");

        let ipc = serde_json::to_value(&detail).expect("serialize dto");
        assert_eq!(ipc["minecraftVersion"], "1.21.1");
        assert_eq!(ipc["memory"]["maxMb"], 4096);
        assert_eq!(ipc["jvm"]["extraArgs"], serde_json::json!([]));
        assert_eq!(ipc["quickJoin"]["port"], 25565);
        assert_eq!(ipc["running"], false);
        assert_eq!(ipc["gameReady"], false);
        assert!(ipc.get("minecraft_version").is_none());
        assert!(ipc["paths"]["gameDir"].is_string());
        assert!(ipc["loader"].get("resolvedVersionId").is_some());

        assert_eq!(
            env.events(),
            vec![("instances".to_string(), Some(detail.instance.id.clone()))]
        );

        let listed = list_instances(&env.state).await.expect("list");
        assert_eq!(listed.instances.len(), 1);
        assert!(listed.warnings.is_empty());
        let fetched = get_instance(&env.state, &detail.instance.id).await.expect("get");
        assert_eq!(fetched.instance.id, detail.instance.id);
    }

    #[tokio::test]
    async fn create_rejects_invalid_input_without_side_effects() {
        let env = TestEnv::new();
        let error = create_instance(&env.state, create_input("", "1.21.1"))
            .await
            .expect_err("empty name");
        assert_eq!(error.code(), "INVALID_INPUT");
        let error = create_instance(&env.state, create_input("Pack", "latest"))
            .await
            .expect_err("bad version");
        assert_eq!(error.code(), "INVALID_INPUT");
        assert!(env.events().is_empty());
        let listed = list_instances(&env.state).await.expect("list");
        assert!(listed.instances.is_empty());
    }

    #[tokio::test]
    async fn update_persists_launch_settings_and_rejects_invalid_values() {
        let env = TestEnv::new();
        let created = create_instance(&env.state, create_input("Pack", "1.20.4"))
            .await
            .expect("create");
        let id = created.instance.id.clone();
        env.clear_events();

        let updated = update_instance(
            &env.state,
            &id,
            InstancePatch {
                name: Some("Новое имя".to_string()),
                memory: Some(MemoryDto {
                    mode: MemoryMode::Manual,
                    min_mb: 512,
                    max_mb: 6144,
                }),
                jvm: Some(JvmDto {
                    preset: JvmPreset::Zgc,
                    extra_args: vec![
                        "  -XX:+UseStringDeduplication  ".to_string(),
                        "   ".to_string(),
                        "-Dfile.encoding=UTF-8".to_string(),
                    ],
                }),
                window: Some(WindowSettings {
                    width: 1920,
                    height: 1080,
                    fullscreen: true,
                }),
                quick_join: Some(QuickJoinSettings {
                    server: Some(" mc.example.org ".to_string()),
                    port: 25566,
                }),
                java: Some(JavaSettings {
                    mode: JavaMode::Manual,
                    major: Some(17),
                    executable: Some(" C:/Java/bin/java.exe ".to_string()),
                }),
            },
        )
        .await
        .expect("update");

        assert_eq!(updated.instance.name, "Новое имя");
        assert_eq!(updated.instance.memory.max_mb, 6144);
        assert_eq!(updated.instance.jvm.extra_args.len(), 2);
        assert_eq!(updated.instance.window.width, 1920);
        assert_eq!(updated.instance.quick_join.server.as_deref(), Some("mc.example.org"));
        assert_eq!(updated.instance.java.executable.as_deref(), Some("C:/Java/bin/java.exe"));

        // Перечитываем с диска, а не только из ответа команды.
        env.clear_events();
        let fetched = get_instance(&env.state, &id).await.expect("fetch");
        assert_eq!(fetched.instance.name, "Новое имя");
        assert_eq!(fetched.instance.jvm.preset, JvmPreset::Zgc);
        assert_eq!(fetched.instance.jvm.extra_args[0], "-XX:+UseStringDeduplication");
        let renamed_dir = env.state.paths.instance_dir(&id).expect("renamed dir");
        let expected_renamed = format!("Новое имя ({})", &id.replace('-', "")[..8]);
        assert_eq!(
            renamed_dir.file_name().and_then(|name| name.to_str()),
            Some(expected_renamed.as_str())
        );

        let error = update_instance(
            &env.state,
            &id,
            InstancePatch {
                memory: Some(MemoryDto {
                    mode: MemoryMode::Manual,
                    min_mb: 2048,
                    max_mb: 1024,
                }),
                ..InstancePatch::default()
            },
        )
        .await
        .expect_err("invalid memory");
        assert_eq!(error.code(), "INVALID_INPUT");
        let still = get_instance(&env.state, &id).await.expect("still there");
        assert_eq!(still.instance.memory.max_mb, 6144);

        let missing = update_instance(&env.state, &Uuid::new_v4().to_string(), InstancePatch::default())
            .await
            .expect_err("missing");
        assert_eq!(missing.code(), "INSTANCE_NOT_FOUND");
    }

    #[tokio::test]
    async fn new_instance_inherits_current_config_defaults() {
        let env = TestEnv::new();
        crate::core::config::update_config(
            &env.state,
            crate::core::config::ConfigPatch {
                default_memory: Some(MemoryDto {
                    mode: MemoryMode::Manual,
                    min_mb: 512,
                    max_mb: 6144,
                }),
                default_jvm_preset: Some(JvmPreset::Zgc),
                default_window: Some(WindowSettings {
                    width: 1280,
                    height: 720,
                    fullscreen: true,
                }),
                ..crate::core::config::ConfigPatch::default()
            },
        )
        .await
        .expect("update config defaults");

        let created = create_instance(&env.state, create_input("Defaults pack", "1.21.1"))
            .await
            .expect("create");
        assert_eq!(created.instance.memory.mode, MemoryMode::Manual);
        assert_eq!(created.instance.memory.max_mb, 6144);
        assert_eq!(created.instance.jvm.preset, JvmPreset::Zgc);
        assert_eq!(created.instance.window.width, 1280);
        assert_eq!(created.instance.window.height, 720);
        assert!(created.instance.window.fullscreen);
    }

    #[tokio::test]
    async fn create_with_shared_reporter_cancels_loader_install_and_rolls_back() {
        let env = TestEnv::new();
        let token = env
            .state
            .register_task("import-task".into(), "minecraft", "Импорт сборки")
            .expect("register");
        env.state.cancel_task("import-task").expect("cancel");
        let reporter = Arc::new(TaskReporter::new(
            env.state.events.clone(),
            "import-task".into(),
            "minecraft",
            "Импорт сборки",
            token,
        ));
        let error = create_instance_with_reporter(
            &env.state,
            CreateInstanceInput {
                name: "Imported Pack".into(),
                minecraft_version: "1.21.1".into(),
                loader_kind: Some(LoaderKind::Fabric),
                loader_version: Some("0.16.9".into()),
                task_id: None,
            },
            &reporter,
        )
        .await
        .expect_err("cancelled import");
        assert_eq!(error.code(), "TASK_CANCELLED");
        // Регистрация дублирующей задачи не требовалась, а каталог сборки откатился.
        let listed = list_instances(&env.state).await.expect("list");
        assert!(listed.instances.is_empty());
        env.state.finish_task("import-task");
    }

    #[tokio::test]
    async fn delete_removes_instance_and_emits_event() {
        let env = TestEnv::new();
        let created = create_instance(&env.state, create_input("Delete me", "1.21.1"))
            .await
            .expect("create");
        let id = created.instance.id.clone();
        let dir = env.state.paths.instance_dir(&id).expect("instance dir");
        assert!(dir.exists());
        env.clear_events();

        delete_instance(&env.state, &id).await.expect("delete");
        assert!(!dir.exists());
        assert_eq!(
            env.events(),
            vec![
                ("backups".to_string(), Some(id.clone())),
                ("instances".to_string(), Some(id.clone())),
            ]
        );
        let error = get_instance(&env.state, &id).await.expect_err("gone");
        assert_eq!(error.code(), "INSTANCE_NOT_FOUND");
        let error = delete_instance(&env.state, &id).await.expect_err("gone again");
        assert_eq!(error.code(), "INSTANCE_NOT_FOUND");
        let error = get_instance(&env.state, "../escape").await.expect_err("bad id");
        assert_eq!(error.code(), "INSTANCE_NOT_FOUND");
    }

    #[tokio::test]
    async fn list_skips_corrupted_instances_with_warning() {
        let env = TestEnv::new();
        let valid = create_instance(&env.state, create_input("Valid", "1.21.1"))
            .await
            .expect("create");
        let broken_dir = env.state.paths.instances_dir.join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&broken_dir).expect("mkdir");
        std::fs::write(broken_dir.join("instance.json"), b"{not json").expect("write broken");

        let listed = list_instances(&env.state).await.expect("list");
        assert_eq!(listed.instances.len(), 1);
        assert_eq!(listed.instances[0].instance.id, valid.instance.id);
        assert_eq!(listed.warnings.len(), 1);
        assert!(listed.warnings[0].contains("повреждён"));
    }
}
