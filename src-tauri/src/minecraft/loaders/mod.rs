pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod quilt;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::core::instances::{self, Instance, InstanceDetailDto, LoaderInfo, LoaderKind};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::java;
use crate::minecraft::download::{download_jobs, DownloadJob};
use crate::minecraft::version::{
    ensure_vanilla_json_in, merge_versions, read_version_json, version_json_path, VersionJson,
};
use crate::paths::parse_instance_id;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoaderVersionDto {
    pub version: String,
    pub stable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoaderVersionListDto {
    pub versions: Vec<LoaderVersionDto>,
}

pub fn loader_label(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Vanilla => "Vanilla",
        LoaderKind::Fabric => "Fabric",
        LoaderKind::Quilt => "Quilt",
        LoaderKind::Forge => "Forge",
        LoaderKind::Neoforge => "NeoForge",
    }
}

/// Проверяет версию загрузчика до подстановки в URL и файлы метаданных.
pub fn validate_loader_version(raw: &str) -> Result<String, AppError> {
    let version = raw.trim();
    if version.is_empty() {
        return Err(AppError::invalid_input("Не указана версия загрузчика."));
    }
    if version.len() > 64
        || !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(AppError::invalid_input("Некорректная версия загрузчика."));
    }
    Ok(version.to_string())
}

/// Разбирает тело `.sha1`-файла Maven: первый токен из 40 hex-символов.
pub fn parse_sha1_text(body: &str) -> Option<String> {
    let token = body.split_whitespace().next()?;
    if token.len() == 40 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

/// Загружает SHA-1 артефакта из `<url>.sha1` или заголовка `X-Checksum-Sha1`.
/// Результат проверки контрольной суммы инсталлятора загрузчика.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallerChecksum {
    Sha1(String),
    Sha256(String),
}

const CHECKSUM_REQUEST_TIMEOUT: Duration = Duration::from_secs(12);

fn parse_sha256_text(body: &str) -> Option<String> {
    let token = body.split_whitespace().next()?;
    if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

fn parse_sha1_body(body: &str) -> Option<String> {
    parse_sha1_text(body)
}

fn installer_host(artifact_url: &str) -> String {
    url::Url::parse(artifact_url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .unwrap_or_else(|| "сервер загрузки".to_string())
}

fn server_unreachable_error(label: &str, artifact_url: &str, details: impl Into<String>) -> AppError {
    let host = installer_host(artifact_url);
    AppError::coded_details(
        "LOADER_SERVER_UNREACHABLE",
        format!(
            "Сервер загрузки {label} недоступен ({host}). Проверьте подключение к интернету или VPN и нажмите «Повторить»."
        ),
        details,
    )
}

enum SidecarResult {
    Found(String),
    NotFound,
    NetworkFailed(String),
}

async fn fetch_sidecar(
    http: &reqwest::Client,
    url: &str,
    parse: fn(&str) -> Option<String>,
    attempts: u32,
) -> (SidecarResult, bool) {
    let attempts = attempts.max(1);
    let mut last_error = String::new();
    for attempt in 1..=attempts {
        match http
            .get(url)
            .timeout(CHECKSUM_REQUEST_TIMEOUT)
            .send()
            .await
        {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    if let Ok(body) = response.text().await {
                        if let Some(token) = parse(&body) {
                            return (SidecarResult::Found(token), true);
                        }
                    }
                    // Сервер ответил, но формат файла неожиданный — пробуем другой источник.
                    return (SidecarResult::NotFound, true);
                }
                if status.is_server_error() && attempt < attempts {
                    tokio::time::sleep(Duration::from_millis(300 * attempt as u64)).await;
                    continue;
                }
                return (SidecarResult::NotFound, true);
            }
            Err(err) => {
                last_error = err.to_string();
                if attempt < attempts {
                    tokio::time::sleep(Duration::from_millis(300 * attempt as u64)).await;
                }
            }
        }
    }
    (SidecarResult::NetworkFailed(last_error), false)
}

async fn fetch_head_checksum(
    http: &reqwest::Client,
    artifact_url: &str,
) -> Option<InstallerChecksum> {
    let response = http
        .head(artifact_url)
        .timeout(CHECKSUM_REQUEST_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    if let Some(value) = response
        .headers()
        .get("x-checksum-sha1")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_sha1_body)
    {
        return Some(InstallerChecksum::Sha1(value));
    }
    if let Some(value) = response
        .headers()
        .get("x-checksum-sha256")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_sha256_text)
    {
        return Some(InstallerChecksum::Sha256(value));
    }
    None
}

/// Получает контрольную сумму инсталлятора: `<url>.sha1`, затем `<url>.sha256`,
/// затем заголовки HEAD `x-checksum-sha1/sha256`. Сеть и отсутствие суммы различаются.
async fn fetch_installer_checksum(
    http: &reqwest::Client,
    artifact_url: &str,
    label: &str,
) -> Result<InstallerChecksum, AppError> {
    let mut any_response = false;
    let mut last_network_error = String::new();

    let (sha1_result, sha1_responded) = fetch_sidecar(
        http,
        &format!("{artifact_url}.sha1"),
        parse_sha1_body,
        2,
    )
    .await;
    any_response |= sha1_responded;
    match sha1_result {
        SidecarResult::Found(sha1) => return Ok(InstallerChecksum::Sha1(sha1)),
        SidecarResult::NotFound => {}
        SidecarResult::NetworkFailed(err) => last_network_error = err,
    }

    let (sha256_result, sha256_responded) = fetch_sidecar(
        http,
        &format!("{artifact_url}.sha256"),
        parse_sha256_text,
        1,
    )
    .await;
    any_response |= sha256_responded;
    match sha256_result {
        SidecarResult::Found(sha256) => return Ok(InstallerChecksum::Sha256(sha256)),
        SidecarResult::NotFound => {}
        SidecarResult::NetworkFailed(err) => {
            if last_network_error.is_empty() {
                last_network_error = err;
            }
        }
    }

    // HEAD имеет смысл только если сервер хоть раз ответил: иначе он лишь добавит ожидание.
    if any_response {
        if let Some(checksum) = fetch_head_checksum(http, artifact_url).await {
            return Ok(checksum);
        }
    }

    if any_response {
        Err(AppError::coded_details(
            "LOADER_CHECKSUM_MISSING",
            format!(
                "Не удалось проверить целостность инсталлятора {label}: сервер не отдал контрольную сумму."
            ),
            artifact_url.to_string(),
        ))
    } else {
        Err(server_unreachable_error(label, artifact_url, last_network_error))
    }
}

pub fn resolved_version_id(kind: LoaderKind, mc_version: &str, loader_version: &str) -> String {
    let prefix = match kind {
        LoaderKind::Vanilla => "vanilla",
        LoaderKind::Fabric => "fabric",
        LoaderKind::Quilt => "quilt",
        LoaderKind::Forge => "forge",
        LoaderKind::Neoforge => "neoforge",
    };
    let raw = format!("{prefix}-{mc_version}-{loader_version}");
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub async fn list_loader_versions(
    state: &AppState,
    kind: LoaderKind,
    mc_version: &str,
) -> Result<LoaderVersionListDto, AppError> {
    let versions = match kind {
        LoaderKind::Vanilla => Vec::new(),
        LoaderKind::Fabric => fabric::list_loaders(state, mc_version).await?,
        LoaderKind::Quilt => quilt::list_loaders(state, mc_version).await?,
        LoaderKind::Forge => forge::list_loaders(state, mc_version)
            .await?
            .into_iter()
            .map(|version| LoaderVersionDto { version, stable: true })
            .collect(),
        LoaderKind::Neoforge => neoforge::list_loaders(state, mc_version)
            .await?
            .into_iter()
            .map(|version| LoaderVersionDto { version, stable: true })
            .collect(),
    };
    Ok(LoaderVersionListDto { versions })
}

/// Создаёт фиктивный launcher_profiles.json, без которого инсталлятор Forge/NeoForge падает.
pub fn ensure_fake_launcher_profiles(game_dir: &Path) -> Result<(), AppError> {
    let path = game_dir.join("launcher_profiles.json");
    let contents = br#"{"profiles":{},"selectedProfile":"","clientToken":"","authentication":{},"version":3}"#;
    storage::write_atomic(&path, contents, false).map_err(|err| {
        AppError::coded_details(
            "STORAGE_IO",
            "Не удалось создать launcher_profiles.json для инсталлятора загрузчика.",
            err.to_string(),
        )
    })
}

fn version_dir_names(game_dir: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Ok(entries) = std::fs::read_dir(game_dir.join("versions")) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                names.insert(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    names
}

fn find_installed_child_json(
    game_dir: &Path,
    before_dirs: &HashSet<String>,
    hint: &str,
    mc_version: &str,
    resolved_id: &str,
) -> Option<PathBuf> {
    let versions_root = game_dir.join("versions");
    let entries = std::fs::read_dir(&versions_root).ok()?;
    let mut new_candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut fallback: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if dir_name == resolved_id || dir_name == mc_version {
            continue;
        }
        let json_path = entry.path().join(format!("{dir_name}.json"));
        if !json_path.is_file() {
            continue;
        }
        let Ok(json) = read_version_json(&json_path) else {
            continue;
        };
        if json.main_class.is_none() || json.id == resolved_id || json.id == mc_version {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if !before_dirs.contains(&dir_name) {
            new_candidates.push((modified, json_path.clone()));
        }
        let lower_id = json.id.to_ascii_lowercase();
        let lower_hint = hint.to_ascii_lowercase();
        if lower_id.contains(&lower_hint)
            || lower_id.contains("forge")
            || lower_id.contains("neoforge")
            || json.inherits_from.is_some()
        {
            fallback.push((modified, json_path));
        }
    }
    new_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    fallback.sort_by(|a, b| b.0.cmp(&a.0));
    new_candidates
        .into_iter()
        .next()
        .or_else(|| fallback.into_iter().next())
        .map(|(_, path)| path)
}

fn installer_log_tail(log: &str) -> String {
    let trimmed = log.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 2500 {
        trimmed.to_string()
    } else {
        chars[chars.len() - 2500..].iter().collect()
    }
}

/// Запускает `java -jar installer.jar --installClient <game_dir>` с фиктивным launcher_profiles.json.
/// Отмена задачи завершает процесс инсталлятора (`kill_on_drop`).
pub async fn run_installer_jar(
    java_executable: &str,
    installer_jar: &Path,
    game_dir: &Path,
    label: &str,
    token: &CancellationToken,
) -> Result<(), AppError> {
    ensure_fake_launcher_profiles(game_dir)?;
    let mut command = Command::new(java_executable);
    command
        .arg("-jar")
        .arg(installer_jar)
        .arg("--installClient")
        .arg(game_dir)
        .current_dir(game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let output = tokio::select! {
        _ = token.cancelled() => {
            return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
        }
        result = tokio::time::timeout(Duration::from_secs(600), command.output()) => {
            result
                .map_err(|_| {
                    AppError::coded(
                        "LOADER_INSTALL_FAILED",
                        format!("Инсталлятор {label} не завершился за 10 минут."),
                    )
                })?
                .map_err(|err| {
                    AppError::coded_details(
                        "LOADER_INSTALL_FAILED",
                        format!("Не удалось запустить инсталлятор {label}."),
                        err.to_string(),
                    )
                })?
        }
    };
    if !output.status.success() {
        let mut log = String::from_utf8_lossy(&output.stdout).into_owned();
        log.push('\n');
        log.push_str(&String::from_utf8_lossy(&output.stderr));
        return Err(AppError::coded_details(
            "LOADER_INSTALL_FAILED",
            format!(
                "Инсталлятор {label} завершился с кодом {}.",
                output.status.code().unwrap_or(-1)
            ),
            installer_log_tail(&log),
        ));
    }
    Ok(())
}

async fn install_via_installer(
    state: &AppState,
    game_dir: &Path,
    kind: LoaderKind,
    mc_version: &str,
    loader_version: &str,
    installer_url: &str,
    label: &str,
    resolved_id: &str,
    reporter: &Arc<TaskReporter>,
) -> Result<VersionJson, AppError> {
    let required_major = java::required_java_major_for_loader(mc_version, kind);
    reporter.set_stage("preparing", Some(&format!("Подбор Java {required_major} для инсталлятора {label}…")));
    let runtime = java::ensure_runtime_for_major(state, required_major, None, None).await?;

    let installers_dir = game_dir.join(".frostborn").join("installers");
    tokio::fs::create_dir_all(&installers_dir)
        .await
        .map_err(|err| AppError::storage_io("Не удалось создать каталог инсталляторов.", Some(err.to_string())))?;
    let safe_version: String = loader_version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let installer_path = installers_dir.join(format!(
        "{}-{safe_version}-installer.jar",
        label.to_ascii_lowercase()
    ));
    let _ = tokio::fs::remove_file(&installer_path).await;

    reporter.check_cancelled()?;
    let checksum = fetch_installer_checksum(&state.http, installer_url, label).await?;
    let before = version_dir_names(game_dir);
    let (sha1, sha256) = match checksum {
        InstallerChecksum::Sha1(value) => (Some(value), None),
        InstallerChecksum::Sha256(value) => (None, Some(value)),
    };
    let job = DownloadJob {
        url: installer_url.to_string(),
        destination: installer_path.clone(),
        sha1,
        sha256,
        sha512: None,
        size: None,
        label: Some(format!("{label} {loader_version} installer.jar")),
        api_key: None,
    };
    if let Err(err) = download_jobs(&state.http, reporter, vec![job], 1).await {
        if err.code() == "TASK_CANCELLED" {
            return Err(err);
        }
        return Err(match err.code() {
            "DOWNLOAD_FAILED" => {
                server_unreachable_error(label, installer_url, err.to_string())
            }
            _ => err,
        });
    }

    reporter.set_stage("installing", Some(&format!("Инсталлятор {label} {loader_version}…")));
    let run_result = run_installer_jar(
        &runtime.executable,
        &installer_path,
        game_dir,
        label,
        reporter.token(),
    )
    .await;
    let _ = tokio::fs::remove_file(&installer_path).await;
    run_result?;

    let hint = loader_version.split('.').next().unwrap_or(loader_version).to_string();
    let Some(child_path) = find_installed_child_json(
        game_dir,
        &before,
        if label == "NeoForge" { "neoforge" } else { &hint },
        mc_version,
        resolved_id,
    ) else {
        return Err(AppError::coded(
            "LOADER_INSTALL_FAILED",
            format!("Инсталлятор {label} завершился успешно, но установленный профиль версии не найден."),
        ));
    };
    read_version_json(&child_path)
}

async fn install_and_merge(
    state: &AppState,
    instance: &Instance,
    kind: LoaderKind,
    version: &str,
    reporter: &Arc<TaskReporter>,
) -> Result<(String, VersionJson), AppError> {
    if kind == LoaderKind::Vanilla {
        return Err(AppError::invalid_input("Vanilla не требует установки загрузчика."));
    }
    // Отмена задачи должна срабатывать до сетевых запросов (получение Vanilla-профиля и т.д.).
    reporter.check_cancelled()?;
    let version = validate_loader_version(version)?;
    let version = version.as_str();
    let shared_dir = state.paths.shared_minecraft_dir();
    let mc_version = instance.minecraft_version.clone();
    reporter.set_stage(
        "preparing",
        Some(&format!("Получение Vanilla-профиля {mc_version}…")),
    );
    let vanilla = ensure_vanilla_json_in(state, &shared_dir, &mc_version).await?;
    let resolved_id = resolved_version_id(kind, &mc_version, version);

    let child = match kind {
        LoaderKind::Fabric => fabric::fetch_profile(state, &mc_version, version).await?,
        LoaderKind::Quilt => quilt::fetch_profile(state, &mc_version, version).await?,
        LoaderKind::Forge => {
            let url = forge::installer_url(&mc_version, version);
            install_via_installer(state, &shared_dir, kind, &mc_version, version, &url, "Forge", &resolved_id, reporter).await?
        }
        LoaderKind::Neoforge => {
            let url = neoforge::installer_url(&mc_version, version);
            install_via_installer(state, &shared_dir, kind, &mc_version, version, &url, "NeoForge", &resolved_id, reporter).await?
        }
        LoaderKind::Vanilla => unreachable!(),
    };

    let merged = merge_versions(&vanilla, &child, &resolved_id, &mc_version);
    if merged.main_class.is_none() {
        return Err(AppError::coded(
            "LOADER_INSTALL_FAILED",
            "Слитый профиль загрузчика не содержит mainClass.",
        ));
    }
    let path = version_json_path(&shared_dir, &resolved_id);
    reporter.set_stage("installing", Some("Сохранение профиля запуска…"));
    storage::write_json(&path, &merged, false).map_err(|err| {
        AppError::coded_details(
            "LOADER_INSTALL_FAILED",
            "Не удалось сохранить слитый профиль загрузчика.",
            err.to_string(),
        )
    })?;
    Ok((resolved_id, merged))
}

async fn persist_loader_metadata(
    state: &AppState,
    uuid: &uuid::Uuid,
    kind: LoaderKind,
    version: &str,
    resolved_id: &str,
) -> Result<Instance, AppError> {
    // Сборки хранятся в читаемых папках `instances/<Имя> (<id>)`, путь ищем через AppPaths.
    let path = state
        .paths
        .instance_dir(&uuid.to_string())?
        .join("instance.json");
    let bytes = tokio::fs::read(&path).await.map_err(|err| {
        AppError::storage_io("Не удалось прочитать instance.json сборки.", Some(err.to_string()))
    })?;
    let mut instance: Instance = serde_json::from_slice(&bytes).map_err(|err| {
        AppError::storage_io("instance.json сборки повреждён.", Some(err.to_string()))
    })?;
    instance.loader = LoaderInfo {
        kind,
        version: Some(version.to_string()),
        resolved_version_id: Some(resolved_id.to_string()),
    };
    instance.updated_at = now_rfc3339();
    storage::write_json(&path, &instance, false).map_err(|err| {
        AppError::storage_io("Не удалось сохранить данные загрузчика.", Some(err.to_string()))
    })?;
    let id_text = uuid.to_string();
    state.data_changed(entities::INSTANCES, Some(&id_text));
    Ok(instance)
}

/// Устанавливает загрузчик и сохраняет метаданные, используя уже удерживаемую блокировку сборки
/// и текущую задачу (без регистрации новой задачи).
pub(crate) async fn install_loader_into_instance(
    state: &AppState,
    instance: &Instance,
    kind: LoaderKind,
    loader_version: &str,
    reporter: &Arc<TaskReporter>,
) -> Result<Instance, AppError> {
    if kind == LoaderKind::Vanilla {
        return Err(AppError::invalid_input("Vanilla не требует установки загрузчика."));
    }
    let version = validate_loader_version(loader_version)?;
    let (resolved_id, _) = install_and_merge(state, instance, kind, &version, reporter).await?;
    let uuid = parse_instance_id(&instance.id)?;
    persist_loader_metadata(state, &uuid, kind, &version, &resolved_id).await
}

/// Устанавливает загрузчик в сборку, сливает профиль с Vanilla и сохраняет resolved version JSON.
pub async fn install_loader(
    state: &AppState,
    instance_id: &str,
    kind: LoaderKind,
    loader_version: String,
    task_id: Option<String>,
) -> Result<InstanceDetailDto, AppError> {
    if kind == LoaderKind::Vanilla {
        return Err(AppError::invalid_input("Vanilla не требует установки загрузчика."));
    }
    let uuid = parse_instance_id(instance_id)?;
    let version = validate_loader_version(&loader_version)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let instance = instances::load_instance(state, instance_id).await?;
    let label = format!("Установка {} {version}", loader_label(kind));
    let (task_id, reporter) = begin_task(state, task_id, "loader", &label)?;
    let result = install_loader_into_instance(state, &instance, kind, &version, &reporter).await;
    let outcome = match result {
        Ok(_) => {
            reporter.finish_ok(Some("Загрузчик установлен."));
            instances::get_instance(state, instance_id).await
        }
        Err(err) => {
            if err.code() == "TASK_CANCELLED" {
                reporter.finish_cancelled();
            } else {
                reporter.finish_error(&err.to_string());
            }
            Err(err)
        }
    };
    state.finish_task(&task_id);
    outcome
}

/// Устанавливает загрузчик в рамках уже зарегистрированной задачи (импорт, модпак):
/// новая задача не создаётся, прогресс и отмена идут через переданный `reporter`.
pub(crate) async fn install_loader_shared(
    state: &AppState,
    instance_id: &str,
    kind: LoaderKind,
    loader_version: &str,
    reporter: &Arc<TaskReporter>,
) -> Result<InstanceDetailDto, AppError> {
    if kind == LoaderKind::Vanilla {
        return Err(AppError::invalid_input("Vanilla не требует установки загрузчика."));
    }
    let uuid = parse_instance_id(instance_id)?;
    let version = validate_loader_version(loader_version)?;
    let _guard = state.try_lock_instance(&uuid)?;
    let instance = instances::load_instance(state, instance_id).await?;
    install_loader_into_instance(state, &instance, kind, &version, reporter).await?;
    instances::get_instance(state, instance_id).await
}

/// Гарантирует наличие установленного resolved-профиля загрузчика перед проверкой файлов и запуском.
pub async fn ensure_loader_for_launch(
    state: &AppState,
    instance: Instance,
    reporter: &Arc<TaskReporter>,
) -> Result<Instance, AppError> {
    if instance.loader.kind == LoaderKind::Vanilla {
        return Ok(instance);
    }
    let shared_dir = state.paths.shared_minecraft_dir();
    if let Some(resolved_id) = &instance.loader.resolved_version_id {
        let path = version_json_path(&shared_dir, resolved_id);
        if let Ok(json) = read_version_json(&path) {
            if json.main_class.is_some() {
                return Ok(instance);
            }
        }
    }
    let version = match instance.loader.version.clone().filter(|value| !value.trim().is_empty()) {
        Some(value) => value,
        None => {
            let list = list_loader_versions(state, instance.loader.kind, &instance.minecraft_version).await?;
            list.versions
                .first()
                .map(|item| item.version.clone())
                .ok_or_else(|| {
                    AppError::coded(
                        "LOADER_NOT_FOUND",
                        format!(
                            "Не найдено доступных версий {} для Minecraft {}.",
                            loader_label(instance.loader.kind),
                            instance.minecraft_version
                        ),
                    )
                })?
        }
    };
    reporter.set_stage(
        "installing",
        Some(&format!("Установка {} {version}…", loader_label(instance.loader.kind))),
    );
    install_loader_into_instance(state, &instance, instance.loader.kind, &version, reporter).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn builds_resolved_version_ids() {
        assert_eq!(
            resolved_version_id(LoaderKind::Fabric, "1.21.1", "0.16.5"),
            "fabric-1.21.1-0.16.5"
        );
        assert_eq!(
            resolved_version_id(LoaderKind::Forge, "1.20.1", "47.2.0"),
            "forge-1.20.1-47.2.0"
        );
        assert_eq!(
            resolved_version_id(LoaderKind::Neoforge, "1.21.1", "21.1.72"),
            "neoforge-1.21.1-21.1.72"
        );
    }

    #[test]
    fn parses_maven_metadata_and_sorts_versions() {
        let xml = "<metadata><versioning><versions><version>1.20.1-47.1.0</version><version>1.20.1-47.2.0</version><version>1.19.4-45.1.0</version></versions></versioning></metadata>";
        let mut versions: Vec<String> = forge::parse_maven_metadata(xml)
            .into_iter()
            .filter_map(|item| item.strip_prefix("1.20.1-").map(str::to_string))
            .collect();
        forge::sort_versions_desc(&mut versions);
        assert_eq!(versions, vec!["47.2.0".to_string(), "47.1.0".to_string()]);
    }

    #[test]
    fn neoforge_prefix_and_installer_urls() {
        assert_eq!(neoforge::version_prefix("1.21.1").as_deref(), Some("21.1."));
        assert_eq!(neoforge::version_prefix("1.20.4").as_deref(), Some("20.4."));
        assert!(neoforge::installer_url("1.20.1", "47.1.106").ends_with("forge-1.20.1-47.1.106-installer.jar"));
        assert!(neoforge::installer_url("1.21.1", "21.1.72").ends_with("neoforge-21.1.72-installer.jar"));
        assert!(forge::installer_url("1.20.1", "47.2.0").ends_with("forge-1.20.1-47.2.0-installer.jar"));
    }

    #[test]
    fn parses_sha1_checksum_text() {
        let sha = "0deb8e547a9e3f098a4c9f082903499703c52f5d";
        assert_eq!(parse_sha1_text(&format!("{sha}  forge-installer.jar\n")), Some(sha.to_string()));
        assert_eq!(parse_sha1_text(&sha.to_uppercase()), Some(sha.to_string()));
        assert_eq!(parse_sha1_text("<html>not found</html>"), None);
        assert_eq!(parse_sha1_text("abc"), None);
    }

    #[test]
    fn validates_loader_version_characters() {
        assert_eq!(validate_loader_version(" 0.16.9 ").expect("valid"), "0.16.9");
        assert_eq!(validate_loader_version("47.3.0").expect("valid"), "47.3.0");
        assert!(validate_loader_version("  ").is_err());
        assert!(validate_loader_version("1.0/../../evil").is_err());
        assert!(validate_loader_version("1.0?x=1").is_err());
        assert!(validate_loader_version(&"1".repeat(65)).is_err());
    }

    #[tokio::test]
    async fn persists_loader_metadata_in_readable_instance_folder() {
        use crate::test_support::TestEnv;
        let env = TestEnv::new();
        let created = instances::create_instance(
            &env.state,
            crate::core::instances::CreateInstanceInput {
                name: "Fabric Pack".into(),
                minecraft_version: "1.21.1".into(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .expect("create instance");
        let uuid = parse_instance_id(&created.instance.id).expect("uuid");
        let dir = env
            .state
            .paths
            .instance_dir(&created.instance.id)
            .expect("instance dir");
        // Новая сборка лежит в читаемой папке, а не в legacy-каталоге с UUID.
        assert!(dir.ends_with(format!("Fabric Pack ({})", &uuid.simple().to_string()[..8])));
        assert!(!env.state.paths.instances_dir.join(uuid.to_string()).exists());

        let updated = persist_loader_metadata(&env.state, &uuid, LoaderKind::Fabric, "0.16.9", "fabric-1.21.1-0.16.9")
            .await
            .expect("persist loader metadata");
        assert_eq!(updated.loader.kind, LoaderKind::Fabric);
        assert_eq!(updated.loader.version.as_deref(), Some("0.16.9"));
        assert_eq!(updated.loader.resolved_version_id.as_deref(), Some("fabric-1.21.1-0.16.9"));

        let reloaded = instances::load_instance(&env.state, &created.instance.id)
            .await
            .expect("load instance");
        assert_eq!(reloaded.loader.kind, LoaderKind::Fabric);
        assert_eq!(reloaded.loader.resolved_version_id.as_deref(), Some("fabric-1.21.1-0.16.9"));
    }

    #[test]
    fn creates_fake_launcher_profiles() {
        let root = std::env::temp_dir().join(format!("frostborn-loader-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("mkdir");
        ensure_fake_launcher_profiles(&root).expect("profiles");
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("launcher_profiles.json")).expect("read"))
                .expect("json");
        assert!(value["profiles"].is_object());
        assert_eq!(value["version"], 3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn finds_new_installed_forge_profile() {
        let root = std::env::temp_dir().join(format!("frostborn-loader-{}", Uuid::new_v4()));
        let versions = root.join("versions");
        std::fs::create_dir_all(versions.join("1.20.1").join("1.20.1")).expect("mkdir");
        std::fs::write(
            versions.join("1.20.1").join("1.20.1.json"),
            r#"{"id":"1.20.1","mainClass":"net.minecraft.client.main.Main"}"#,
        )
        .expect("write");
        let before = version_dir_names(&root);
        let forge_dir = versions.join("1.20.1-forge-47.2.0");
        std::fs::create_dir_all(&forge_dir).expect("mkdir");
        std::fs::write(
            forge_dir.join("1.20.1-forge-47.2.0.json"),
            r#"{"id":"1.20.1-forge-47.2.0","inheritsFrom":"1.20.1","mainClass":"cpw.mods.bootstraplauncher.BootstrapLauncher"}"#,
        )
        .expect("write");
        let found = find_installed_child_json(&root, &before, "47", "1.20.1", "forge-1.20.1-47.2.0")
            .expect("installed profile");
        assert!(found.ends_with("1.20.1-forge-47.2.0.json"));
        let _ = std::fs::remove_dir_all(root);
    }

    async fn start_test_http<F>(handler: F) -> String
    where
        F: Fn(&str, &str) -> (u16, Vec<(&'static str, String)>, String) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handler = std::sync::Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]);
                    let mut first = request.lines().next().unwrap_or("").split_whitespace();
                    let method = first.next().unwrap_or("");
                    let path = first.next().unwrap_or("");
                    let (status, headers, body) = handler(method, path);
                    let reason = if status == 200 { "OK" } else { "Not Found" };
                    let mut response = format!("HTTP/1.1 {status} {reason}\r\n");
                    for (name, value) in headers {
                        response.push_str(&format!("{name}: {value}\r\n"));
                    }
                    response.push_str(&format!(
                        "Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    ));
                    let _ = socket.write_all(response.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(body.as_bytes()).await;
                    }
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn installer_checksum_falls_back_to_sha256() {
        let base = start_test_http(|method, path| {
            if method == "GET" && path.ends_with(".sha256") {
                (200, vec![], format!("{}  installer.jar\n", "ab".repeat(32)))
            } else {
                (404, vec![], String::new())
            }
        })
        .await;
        let client = reqwest::Client::new();
        let checksum = fetch_installer_checksum(&client, &format!("{base}/installer.jar"), "NeoForge")
            .await
            .expect("checksum");
        assert_eq!(checksum, InstallerChecksum::Sha256("ab".repeat(32)));
    }

    #[tokio::test]
    async fn installer_checksum_uses_head_header() {
        let sha1 = "0deb8e547a9e3f098a4c9f082903499703c52f5d";
        let base = start_test_http(move |method, path| {
            if method == "HEAD" && path == "/installer.jar" {
                (
                    200,
                    vec![("x-checksum-sha1", sha1.to_string())],
                    String::new(),
                )
            } else {
                (404, vec![], String::new())
            }
        })
        .await;
        let client = reqwest::Client::new();
        let checksum = fetch_installer_checksum(&client, &format!("{base}/installer.jar"), "NeoForge")
            .await
            .expect("checksum");
        assert_eq!(checksum, InstallerChecksum::Sha1(sha1.to_string()));
    }

    #[tokio::test]
    async fn installer_checksum_reports_missing_when_server_has_no_checksums() {
        let base = start_test_http(|_, _| (404, vec![], String::new())).await;
        let client = reqwest::Client::new();
        let error = fetch_installer_checksum(&client, &format!("{base}/installer.jar"), "NeoForge")
            .await
            .expect_err("missing checksum");
        assert_eq!(error.code(), "LOADER_CHECKSUM_MISSING");
        assert!(error.to_string().contains("целостность"));
        assert!(!error.to_string().contains("контрольную сумму инсталлятора"));
    }

    #[tokio::test]
    async fn installer_checksum_reports_unreachable_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        let client = reqwest::Client::new();
        let error = fetch_installer_checksum(
            &client,
            &format!("http://{addr}/installer.jar"),
            "NeoForge",
        )
        .await
        .expect_err("unreachable");
        assert_eq!(error.code(), "LOADER_SERVER_UNREACHABLE");
        assert!(error.to_string().contains("Сервер загрузки NeoForge недоступен"));
        assert!(error.to_string().contains("Повторить"));
    }
}
