use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::auth::accounts;
use crate::core::config::JvmPreset;
use crate::core::instances::{self, Instance, LastSession};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::diagnostics::console::{ConsoleBuffer, LogLine, CONSOLE_BUFFER_CAPACITY};
use crate::diagnostics::crash::{analyze_crash, CrashAnalysis};
use crate::error::AppError;
use crate::events::{entities, EventSink};
use crate::java;
use crate::minecraft::args::{
    build_launch_plan, effective_memory, total_ram_mb, LaunchArgContext, Platform,
};
use crate::minecraft::files::{classpath_for_plan, ensure_files, plan_files};
use crate::minecraft::rules::RuleContext;
use crate::minecraft::version::{game_dir_for_instance, resolve_for_instance};
use crate::paths::{parse_instance_id, AppPaths};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummaryDto {
    pub session_id: String,
    pub running: bool,
    /// Игровое окно инициализировано (или игра работает достаточно долго без стартового краша).
    pub ready: bool,
    pub started_at: String,
    pub exit_code: Option<i32>,
    pub stopped_by_user: bool,
    pub finished_at: Option<String>,
    pub crash_analysis: Option<CrashAnalysis>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleHistoryDto {
    pub session: Option<SessionSummaryDto>,
    pub lines: Vec<LogLine>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchStartedDto {
    pub session_id: String,
    pub instance_id: String,
    pub started_at: String,
}

pub struct GameSession {
    pub session_id: String,
    pub instance_id: uuid::Uuid,
    pub running: bool,
    pub ready: bool,
    pub started_at: String,
    pub exit_code: Option<i32>,
    pub stopped_by_user: bool,
    pub finished_at: Option<String>,
    pub buffer: Arc<Mutex<ConsoleBuffer>>,
    pub child: Arc<tokio::sync::Mutex<Option<Child>>>,
    /// PID процесса Java — для гарантированного завершения при выходе из приложения.
    pub pid: Option<u32>,
    guard: Option<OwnedMutexGuard<()>>,
    pub crash_analysis: Option<CrashAnalysis>,
}

/// Хранит текущую/последнюю игровую сессию (одна игра одновременно).
pub struct SessionHub {
    inner: Mutex<Option<GameSession>>,
}

impl Default for SessionHub {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionHub {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<GameSession>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn active_instance(&self) -> Option<uuid::Uuid> {
        let guard = self.lock();
        guard
            .as_ref()
            .filter(|session| session.running)
            .map(|session| session.instance_id)
    }

    pub fn is_running(&self, instance_id: &uuid::Uuid) -> bool {
        self.active_instance().as_ref() == Some(instance_id)
    }

    pub fn is_ready(&self, instance_id: &uuid::Uuid) -> bool {
        let guard = self.lock();
        guard
            .as_ref()
            .filter(|session| session.running && session.instance_id == *instance_id)
            .map(|session| session.ready)
            .unwrap_or(false)
    }

    /// Помечает сессию готовой (окно игры инициализировано). Возвращает true при первом переходе.
    pub fn mark_ready(&self, session_id: &str) -> bool {
        let mut guard = self.lock();
        let Some(session) = guard
            .as_mut()
            .filter(|session| session.running && session.session_id == session_id)
        else {
            return false;
        };
        if session.ready {
            return false;
        }
        session.ready = true;
        true
    }

    pub fn start(&self, session: GameSession) -> Result<(), AppError> {
        let mut guard = self.lock();
        if guard.as_ref().is_some_and(|current| current.running) {
            return Err(AppError::coded(
                "GAME_ALREADY_RUNNING",
                "Игра уже запущена. Остановите текущую игру перед запуском другой сборки.",
            ));
        }
        *guard = Some(session);
        Ok(())
    }

    pub fn mark_stopped(&self, instance_id: &uuid::Uuid) -> Option<Arc<tokio::sync::Mutex<Option<Child>>>> {
        let mut guard = self.lock();
        let session = guard.as_mut()?;
        if !session.running || session.instance_id != *instance_id {
            return None;
        }
        session.stopped_by_user = true;
        Some(session.child.clone())
    }

    pub fn is_stopped(&self, session_id: &str) -> bool {
        let guard = self.lock();
        guard
            .as_ref()
            .filter(|session| session.session_id == session_id)
            .map(|session| session.stopped_by_user)
            .unwrap_or(false)
    }

    /// Завершает сессию и возвращает блокировку сборки: вызывающий держит её до конца
    /// обновления статистики, чтобы не потерять параллельные изменения `instance.json`.
    pub fn finish(
        &self,
        session_id: &str,
        exit_code: Option<i32>,
        stopped_by_user: bool,
        analysis: Option<CrashAnalysis>,
        finished_at: String,
    ) -> Option<(uuid::Uuid, Option<OwnedMutexGuard<()>>)> {
        let mut guard = self.lock();
        let session = guard
            .as_mut()
            .filter(|session| session.session_id == session_id)?;
        session.running = false;
        session.ready = false;
        session.exit_code = exit_code;
        session.stopped_by_user = stopped_by_user;
        session.finished_at = Some(finished_at);
        session.crash_analysis = analysis;
        let instance_id = session.instance_id;
        let instance_guard = session.guard.take();
        Some((instance_id, instance_guard))
    }

    pub fn history_for(&self, instance_id: &uuid::Uuid) -> ConsoleHistoryDto {
        let guard = self.lock();
        let Some(session) = guard.as_ref().filter(|session| session.instance_id == *instance_id) else {
            return ConsoleHistoryDto {
                session: None,
                lines: Vec::new(),
            };
        };
        let lines = session
            .buffer
            .lock()
            .map(|buffer| buffer.lines())
            .unwrap_or_default();
        ConsoleHistoryDto {
            session: Some(SessionSummaryDto {
                session_id: session.session_id.clone(),
                running: session.running,
                ready: session.ready,
                started_at: session.started_at.clone(),
                exit_code: session.exit_code,
                stopped_by_user: session.stopped_by_user,
                finished_at: session.finished_at.clone(),
                crash_analysis: session.crash_analysis.clone(),
            }),
            lines,
        }
    }

    /// Синхронно завершает дочерний процесс игры при выходе из приложения.
    /// Помимо `try_lock` использует PID: `wait_for_game_exit` периодически держит мьютекс child.
    pub fn force_kill_all_sync(&self) {
        let mut guard = self.lock();
        if let Some(session) = guard.as_mut() {
            if session.running {
                session.stopped_by_user = true;
                if let Ok(mut child_guard) = session.child.try_lock() {
                    if let Some(child) = child_guard.as_mut() {
                        let _ = child.start_kill();
                    }
                }
                if let Some(pid) = session.pid {
                    kill_pid_force(pid);
                }
            }
        }
    }
}

fn kill_pid_force(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output();
    }
}

fn emit_game_state(
    events: &Arc<dyn EventSink>,
    instance_id: &str,
    session_id: &str,
    state: &str,
    exit_code: Option<i32>,
    stopped_by_user: Option<bool>,
    crash: Option<&CrashAnalysis>,
    error: Option<&str>,
) {
    let mut payload = serde_json::json!({
        "instanceId": instance_id,
        "sessionId": session_id,
        "state": state,
        "exitCode": exit_code,
        "stoppedByUser": stopped_by_user,
        "crashAnalysis": crash,
    });
    if let Some(message) = error {
        payload["error"] = serde_json::json!({ "message": message });
    }
    events.emit("game-state", payload);
}

async fn read_stream<R>(
    stream: &'static str,
    reader: Option<R>,
    buffer: Arc<Mutex<ConsoleBuffer>>,
    tx: tokio::sync::mpsc::UnboundedSender<LogLine>,
) where
    R: AsyncRead + Unpin + Send + 'static,
{
    let Some(reader) = reader else {
        return;
    };
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let item = {
            let mut guard = buffer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.push(stream, &line)
        };
        if tx.send(item).is_err() {
            break;
        }
    }
}

fn flush_log_batch(
    events: &Arc<dyn EventSink>,
    instance_id: &str,
    session_id: &str,
    batch: &mut Vec<LogLine>,
) {
    if batch.is_empty() {
        return;
    }
    let lines = std::mem::take(batch);
    events.emit(
        "game-log",
        serde_json::json!({
            "instanceId": instance_id,
            "sessionId": session_id,
            "lines": lines,
        }),
    );
}

async fn update_instance_after_game(
    paths: &AppPaths,
    instances_lock: &AsyncMutex<()>,
    instance_id: &uuid::Uuid,
    exit_code: Option<i32>,
    finished_at: &str,
    stopped_by_user: bool,
    elapsed_seconds: u64,
    crash_category: Option<String>,
) -> Result<(), AppError> {
    // Сериализуем read-modify-write с update_instance/delete_instance/созданием сборок.
    let _instances_guard = instances_lock.lock().await;
    let path = paths
        .instance_dir(&instance_id.to_string())?
        .join("instance.json");
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|err| AppError::storage_io("Не удалось прочитать instance.json после игры.", Some(err.to_string())))?;
    let mut instance: Instance = serde_json::from_slice(&bytes)
        .map_err(|err| AppError::storage_io("instance.json повреждён.", Some(err.to_string())))?;
    instance.updated_at = finished_at.to_string();
    instance.last_played_at = Some(finished_at.to_string());
    instance.playtime_seconds = instance.playtime_seconds.saturating_add(elapsed_seconds);
    instance.last_session = Some(LastSession {
        exit_code,
        finished_at: Some(finished_at.to_string()),
        stopped_by_user: Some(stopped_by_user),
        crash_category,
    });
    storage::write_json(&path, &instance, false)
        .map_err(|err| AppError::storage_io("Не удалось сохранить статистику игры.", Some(err.to_string())))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameLineSignal {
    None,
    WindowStarted,
    StartupCrash,
}

/// Классифицирует строку лога игры: признаки инициализации окна и фатальные стартовые ошибки.
fn classify_game_line(line: &str) -> GameLineSignal {
    let lower = line.to_ascii_lowercase();
    // Признаки того, что клиент дошёл до создания окна/рендера.
    if line.contains("Backend library: LWJGL")
        || line.contains("GL info:")
        || line.contains("Created: ")
        || line.contains("OpenAL initialized")
        || line.contains("Sound engine started")
        || line.contains("Started render thread")
        || line.contains("Reloading ResourceManager")
    {
        return GameLineSignal::WindowStarted;
    }
    let fatal = lower.contains("unsupportedclassversionerror")
        || lower.contains("unsupportedclassversion")
        || lower.contains("mixininitialisationerror")
        || lower.contains("mixinapplyerror")
        || lower.contains("mixintransformererror")
        || lower.contains("mixin apply failed")
        || (lower.contains("mixin") && (lower.contains("error") || lower.contains("failed") || lower.contains("exception")))
        || lower.contains("incompatible mods found")
        || lower.contains("mod loading has failed")
        || lower.contains("mod resolution failed")
        || lower.contains("missing or unsupported mandatory dependencies")
        || lower.contains("unmet dependency")
        || lower.contains("incompatible mod set")
        || lower.contains("failed to load mod")
        || lower.contains("duplicate mods")
        || lower.contains("a fatal error has been detected by the java runtime")
        || lower.contains("exception_access_violation")
        || lower.contains("could not create the java virtual machine")
        || lower.contains("could not find or load main class")
        || lower.contains("error: linkageerror occurred")
        || lower.contains("java.lang.outofmemoryerror")
        || lower.contains("compatibility level java_")
        || lower.contains("level is not supported by the active jre");
    if fatal {
        GameLineSignal::StartupCrash
    } else {
        GameLineSignal::None
    }
}

struct WaiterResources {
    hub: Arc<SessionHub>,
    events: Arc<dyn EventSink>,
    paths: AppPaths,
    instances_lock: Arc<AsyncMutex<()>>,
    instance_id: uuid::Uuid,
    mc_version: String,
    game_dir: PathBuf,
    session_id: String,
    started_system: SystemTime,
    child: Arc<tokio::sync::Mutex<Option<Child>>>,
    buffer: Arc<Mutex<ConsoleBuffer>>,
    log_task: tokio::task::JoinHandle<()>,
    window_started: Arc<AtomicBool>,
    startup_crash: Arc<AtomicBool>,
}

async fn wait_for_game_exit(res: WaiterResources) {
    let mut crash_detected_at: Option<tokio::time::Instant> = None;
    let status = loop {
        tokio::time::sleep(Duration::from_millis(120)).await;
        // Стартовый краш (например, Fabric Loader с окном ошибки): даём логам дописаться
        // и завершаем зависший процесс, чтобы не показывать «Игра запущена».
        if res.startup_crash.load(Ordering::Relaxed)
            && !res.window_started.load(Ordering::Relaxed)
        {
            let detected = *crash_detected_at.get_or_insert_with(tokio::time::Instant::now);
            if detected.elapsed() >= Duration::from_millis(2500) {
                let mut guard = res.child.lock().await;
                if let Some(child) = guard.as_mut() {
                    let _ = child.kill().await;
                    let status = child.wait().await.ok();
                    *guard = None;
                    break status;
                }
                break None;
            }
        }
        let mut guard = res.child.lock().await;
        if let Some(child) = guard.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    *guard = None;
                    break Some(status);
                }
                Ok(None) => {}
                Err(_) => {
                    let _ = child.kill().await;
                    *guard = None;
                    break None;
                }
            }
        } else {
            break None;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(3), res.log_task).await;

    let exit_code = status.and_then(|status| status.code());
    let stopped_by_user = res.hub.is_stopped(&res.session_id);
    let window_started = res.window_started.load(Ordering::Relaxed);
    let stderr_tail: Vec<String> = {
        let lines = res
            .buffer
            .lock()
            .map(|buffer| buffer.lines())
            .unwrap_or_default();
        lines
            .into_iter()
            .filter(|line| line.stream == "stderr" || line.level == "ERROR" || line.level == "WARN")
            .rev()
            .take(300)
            .map(|line| line.line)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    };
    let analysis = if !stopped_by_user && exit_code.unwrap_or(1) != 0 {
        Some(analyze_crash(
            &res.mc_version,
            &res.game_dir,
            exit_code,
            &stderr_tail,
        ))
    } else {
        None
    };
    let finished_at = now_rfc3339();
    let elapsed_seconds = res
        .started_system
        .elapsed()
        .unwrap_or_default()
        .as_secs();

    let finished = res.hub.finish(
        &res.session_id,
        exit_code,
        stopped_by_user,
        analysis.clone(),
        finished_at.clone(),
    );
    // Держим блокировку сборки до завершения записи статистики (не теряем параллельные правки).
    let _instance_guard = finished.and_then(|(_, guard)| guard);
    tracing::info!(
        session_id = %res.session_id,
        exit_code = ?exit_code,
        stopped_by_user,
        "Игровая сессия завершена"
    );
    let instance_id_text = res.instance_id.to_string();
    let state_name = if stopped_by_user || exit_code == Some(0) {
        "exited"
    } else {
        "failed"
    };
    emit_game_state(
        &res.events,
        &instance_id_text,
        &res.session_id,
        state_name,
        exit_code,
        Some(stopped_by_user),
        analysis.as_ref(),
        None,
    );
    let _ = update_instance_after_game(
        &res.paths,
        &res.instances_lock,
        &res.instance_id,
        exit_code,
        &finished_at,
        stopped_by_user,
        // Время в игре не начисляем, если окно так и не стартовало или игра упала на старте.
        if window_started && !(analysis.is_some() && elapsed_seconds < 60) {
            elapsed_seconds
        } else {
            0
        },
        analysis.as_ref().map(|analysis| analysis.category.clone()),
    )
    .await;
    res.events.data_changed(entities::INSTANCES, Some(&instance_id_text));
}

/// Запоминает аккаунт, с которым запускалась сборка (`last_account_id` из PROJECT_PLAN §5).
async fn persist_last_account(
    state: &AppState,
    instance: &Instance,
    account_id: &str,
) -> Result<(), AppError> {
    if instance.last_account_id.as_deref() == Some(account_id) {
        return Ok(());
    }
    let _instances_guard = state.instances_lock.lock().await;
    let path = state
        .paths
        .instance_dir(&instance.id)?
        .join("instance.json");
    let bytes = tokio::fs::read(&path).await.map_err(|err| {
        AppError::storage_io("Не удалось прочитать instance.json сборки.", Some(err.to_string()))
    })?;
    let mut stored: Instance = serde_json::from_slice(&bytes).map_err(|err| {
        AppError::storage_io("instance.json сборки повреждён.", Some(err.to_string()))
    })?;
    stored.last_account_id = Some(account_id.to_string());
    storage::write_json(&path, &stored, false).map_err(|err| {
        AppError::storage_io("Не удалось сохранить привязку аккаунта к сборке.", Some(err.to_string()))
    })
}

async fn launch_prepare(
    state: &AppState,
    instance: Instance,
    guard: OwnedMutexGuard<()>,
    reporter: Arc<TaskReporter>,
) -> Result<LaunchStartedDto, AppError> {
    let instance_uuid = parse_instance_id(&instance.id)?;
    let account = accounts::resolve_launch_account(state, instance.last_account_id.as_deref()).await?;
    persist_last_account(state, &instance, &account.account_id).await?;

    // Загрузчик (если выбран) устанавливается и сливается с Vanilla до подбора Java и проверки файлов.
    let instance = crate::minecraft::loaders::ensure_loader_for_launch(state, instance, &reporter).await?;

    reporter.set_stage("preparing", Some("Подбор Java…"));
    let resolved = resolve_for_instance(state, &instance).await?;
    let resolved_java_major = resolved
        .json
        .java_version
        .as_ref()
        .and_then(|info| info.major_version);
    let runtime = java::ensure_runtime_for_resolved(state, &instance, resolved_java_major, None).await?;
    if instance.jvm.preset == JvmPreset::Zgc && runtime.major < 21 {
        return Err(AppError::coded(
            "JAVA_UNSUPPORTED",
            "Пресет ZGC требует Java 21+. Выберите Java 21 или другой пресет JVM в настройках запуска.",
        ));
    }

    reporter.set_stage("preparing", Some("Проверка файлов Minecraft…"));
    ensure_files(state, &instance, &reporter).await?;

    reporter.set_stage("preparing", Some("Подготовка аргументов запуска…"));
    let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
    let shared_dir = state.paths.shared_minecraft_dir();
    let files_ctx = RuleContext::current(BTreeMap::new());
    let file_plan = plan_files(&resolved.json, &shared_dir, &files_ctx)?;
    let classpath = classpath_for_plan(&file_plan, &shared_dir);
    let (min_memory_mb, max_memory_mb) = effective_memory(&instance.memory, total_ram_mb());
    let assets_index_name = resolved
        .json
        .assets
        .clone()
        .or_else(|| {
            resolved
                .json
                .asset_index
                .as_ref()
                .map(|index| index.id.clone())
        })
        .unwrap_or_default();
    let arg_ctx = LaunchArgContext {
        game_dir: game_dir.clone(),
        assets_root: shared_dir.join("assets"),
        libraries_dir: shared_dir.join("libraries"),
        natives_dir: game_dir.join("natives"),
        launcher_name: "Frostborn".to_string(),
        launcher_version: env!("CARGO_PKG_VERSION").to_string(),
        classpath,
        account,
        version_name: resolved.resolved_id.clone(),
        assets_index_name,
        min_memory_mb,
        max_memory_mb,
        jvm_preset: instance.jvm.preset,
        extra_jvm_args: instance.jvm.extra_args.clone(),
        window: instance.window.clone(),
        quick_join: instance.quick_join.clone(),
        mc_version: instance.minecraft_version.clone(),
    };
    let platform = Platform::current();
    let plan = build_launch_plan(&resolved.json, &arg_ctx, &platform)?;

    // Авто-бэкап миров перед запуском: ошибка бэкапа отменяет запуск.
    {
        let backups_enabled = state.config.read().await.backups.before_launch;
        let saves_dir = game_dir.join("saves");
        let has_worlds = tokio::task::spawn_blocking({
            let saves = saves_dir.clone();
            move || crate::core::backups::has_worlds(&saves)
        })
        .await
        .unwrap_or(false);
        if backups_enabled && has_worlds {
            let backup_reporter = Arc::new(TaskReporter::new(
                state.events.clone(),
                reporter.task_id().to_string(),
                "backup",
                "Резервное копирование миров",
                reporter.token().clone(),
            ));
            let count = crate::core::backups::auto_backup_for_operation(
                state,
                &instance,
                crate::core::backups::BackupTrigger::BeforeLaunch,
                Some(backup_reporter.as_ref()),
            )
            .await
            .map_err(|err| {
                backup_reporter.finish_error(&err.to_string());
                err
            })?;
            let _ = count;
            backup_reporter.finish_ok(Some("Резервные копии миров созданы."));
        }
    }

    reporter.set_stage("preparing", Some("Запуск Java…"));
    let mut command = Command::new(&runtime.executable);
    command
        .args(plan.full_jvm_args())
        .current_dir(&game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|err| {
        AppError::coded_details(
            "GAME_LAUNCH_FAILED",
            "Не удалось запустить процесс Java для игры.",
            err.to_string(),
        )
    })?;
    let child_pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let session_id = uuid::Uuid::new_v4().to_string();
    let started_at = now_rfc3339();
    let started_system = SystemTime::now();
    let buffer = Arc::new(Mutex::new(ConsoleBuffer::new(CONSOLE_BUFFER_CAPACITY)));
    let child_arc = Arc::new(tokio::sync::Mutex::new(Some(child)));
    let window_started = Arc::new(AtomicBool::new(false));
    let startup_crash = Arc::new(AtomicBool::new(false));

    let (log_tx, mut log_rx) = tokio::sync::mpsc::unbounded_channel::<LogLine>();
    let stdout_handle = tokio::spawn(read_stream("stdout", stdout, buffer.clone(), log_tx.clone()));
    let stderr_handle = tokio::spawn(read_stream("stderr", stderr, buffer.clone(), log_tx.clone()));
    drop(log_tx);
    let batch_events = state.events.clone();
    let batch_instance = instance.id.to_string();
    let batch_session = session_id.clone();
    let batch_hub = state.session_hub.clone();
    let batch_window_started = window_started.clone();
    let batch_startup_crash = startup_crash.clone();
    let batch_task = tokio::spawn(async move {
        let mut batch: Vec<LogLine> = Vec::new();
        let mut interval = tokio::time::interval(Duration::from_millis(50));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let batch_started = tokio::time::Instant::now();
        let mut fallback_ready = false;
        loop {
            tokio::select! {
                message = log_rx.recv() => {
                    match message {
                        Some(line) => {
                            if !batch_window_started.load(Ordering::Relaxed)
                                && !batch_startup_crash.load(Ordering::Relaxed)
                            {
                                match classify_game_line(&line.line) {
                                    GameLineSignal::WindowStarted => {
                                        if !batch_window_started.swap(true, Ordering::Relaxed) {
                                            batch_hub.mark_ready(&batch_session);
                                            emit_game_state(
                                                &batch_events,
                                                &batch_instance,
                                                &batch_session,
                                                "running",
                                                None,
                                                Some(false),
                                                None,
                                                None,
                                            );
                                        }
                                    }
                                    GameLineSignal::StartupCrash => {
                                        batch_startup_crash.store(true, Ordering::Relaxed);
                                    }
                                    GameLineSignal::None => {}
                                }
                            }
                            batch.push(line);
                            if batch.len() >= 100 {
                                flush_log_batch(&batch_events, &batch_instance, &batch_session, &mut batch);
                            }
                        }
                        None => {
                            flush_log_batch(&batch_events, &batch_instance, &batch_session, &mut batch);
                            break;
                        }
                    }
                }
                _ = interval.tick() => {
                    flush_log_batch(&batch_events, &batch_instance, &batch_session, &mut batch);
                    // Неизвестный формат логов: считаем игру запущенной, если 20 секунд нет краша.
                    if !fallback_ready
                        && !batch_window_started.load(Ordering::Relaxed)
                        && !batch_startup_crash.load(Ordering::Relaxed)
                        && batch_started.elapsed() >= Duration::from_secs(20)
                    {
                        fallback_ready = true;
                        if !batch_window_started.swap(true, Ordering::Relaxed) {
                            batch_hub.mark_ready(&batch_session);
                            emit_game_state(
                                &batch_events,
                                &batch_instance,
                                &batch_session,
                                "running",
                                None,
                                Some(false),
                                None,
                                None,
                            );
                        }
                    }
                }
            }
        }
    });
    let log_task = tokio::spawn(async move {
        let _ = tokio::join!(stdout_handle, stderr_handle);
        let _ = batch_task.await;
    });

    let hub_session = GameSession {
        session_id: session_id.clone(),
        instance_id: instance_uuid,
        running: true,
        ready: false,
        started_at: started_at.clone(),
        exit_code: None,
        stopped_by_user: false,
        finished_at: None,
        buffer: buffer.clone(),
        child: child_arc.clone(),
        pid: child_pid,
        guard: Some(guard),
        crash_analysis: None,
    };
    if let Err(err) = state.session_hub.start(hub_session) {
        if let Some(child) = child_arc.lock().await.as_mut() {
            let _ = child.kill().await;
        }
        let _ = log_task.await;
        return Err(err);
    }

    emit_game_state(
        &state.events,
        &instance.id.to_string(),
        &session_id,
        "starting",
        None,
        Some(false),
        None,
        None,
    );
    let waiter = WaiterResources {
        hub: state.session_hub.clone(),
        events: state.events.clone(),
        paths: state.paths.clone(),
        instances_lock: state.instances_lock.clone(),
        instance_id: instance_uuid,
        mc_version: instance.minecraft_version.clone(),
        game_dir,
        session_id: session_id.clone(),
        started_system,
        child: child_arc,
        buffer,
        log_task,
        window_started,
        startup_crash,
    };
    tokio::spawn(wait_for_game_exit(waiter));

    Ok(LaunchStartedDto {
        session_id,
        instance_id: instance.id.to_string(),
        started_at,
    })
}

/// Запускает сборку: подбирает Java, готовит файлы, собирает аргументы и стартует процесс.
pub async fn launch_instance(
    state: &AppState,
    instance_id: &str,
) -> Result<LaunchStartedDto, AppError> {
    tracing::info!(instance_id, "Запрос запуска сборки");
    let _launch_guard = state.launch_lock.lock().await;
    let uuid = parse_instance_id(instance_id)?;
    if state.session_hub.active_instance().is_some() {
        return Err(AppError::coded(
            "GAME_ALREADY_RUNNING",
            "Игра уже запущена. Остановите текущую игру перед запуском другой сборки.",
        ));
    }
    let guard = state.try_lock_instance(&uuid)?;
    let instance = instances::load_instance(state, instance_id).await?;
    let label = format!("Запуск «{}»", instance.name);
    let (task_id, reporter) = begin_task(state, None, "launch", &label)?;
    let result = launch_prepare(state, instance, guard, reporter.clone()).await;
    match &result {
        Ok(started) => {
            tracing::info!(instance_id, session_id = %started.session_id, "Игровая сессия запущена");
            reporter.finish_ok(Some("Игра запущена."));
        }
        Err(err) => {
            tracing::warn!(instance_id, code = err.code(), error = %err, "Не удалось запустить сборку");
            if err.code() == "TASK_CANCELLED" {
                reporter.finish_cancelled();
            } else {
                reporter.finish_error(&err.to_string());
            }
        }
    }
    state.finish_task(&task_id);
    result
}

/// Останавливает запущенную игру (принудительно завершает процесс Java).
pub async fn stop_instance(state: &AppState, instance_id: &str) -> Result<(), AppError> {
    tracing::info!(instance_id, "Запрос остановки игры");
    let uuid = parse_instance_id(instance_id)?;
    let child_arc = state.session_hub.mark_stopped(&uuid).ok_or_else(|| {
        AppError::coded("GAME_NOT_RUNNING", "Игра для этой сборки сейчас не запущена.")
    })?;
    let mut guard = child_arc.lock().await;
    if let Some(child) = guard.as_mut() {
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_hub_tracks_running_and_history() {
        let hub = SessionHub::new();
        let instance_id = uuid::Uuid::new_v4();
        let session_id = "s-1".to_string();
        let buffer = Arc::new(Mutex::new(ConsoleBuffer::new(10)));
        buffer.lock().expect("buf").push("stdout", "[12:00:00] [main/INFO]: hello");
        hub.start(GameSession {
            session_id: session_id.clone(),
            instance_id,
            running: true,
            ready: false,
            started_at: now_rfc3339(),
            exit_code: None,
            stopped_by_user: false,
            finished_at: None,
            buffer,
            child: Arc::new(tokio::sync::Mutex::new(None)),
            pid: None,
            guard: None,
            crash_analysis: None,
        })
        .expect("start");
        assert_eq!(hub.active_instance(), Some(instance_id));
        assert!(hub.is_running(&instance_id));
        assert!(!hub.is_ready(&instance_id));
        assert!(hub.mark_ready(&session_id));
        assert!(!hub.mark_ready(&session_id));
        assert!(hub.is_ready(&instance_id));
        let history = hub.history_for(&instance_id);
        assert_eq!(history.lines.len(), 1);
        assert!(history.session.as_ref().is_some_and(|session| session.running && session.ready));
        let stopped = hub
            .finish(&session_id, Some(0), false, None, now_rfc3339())
            .map(|(instance_id, _guard)| instance_id);
        assert_eq!(stopped, Some(instance_id));
        assert!(!hub.is_running(&instance_id));
        let history = hub.history_for(&instance_id);
        assert!(history.session.as_ref().is_some_and(|session| !session.running && session.exit_code == Some(0)));
        // Вторая сессия может быть запущена после завершения первой.
        let buffer2 = Arc::new(Mutex::new(ConsoleBuffer::new(10)));
        hub.start(GameSession {
            session_id: "s-2".to_string(),
            instance_id,
            running: true,
            ready: false,
            started_at: now_rfc3339(),
            exit_code: None,
            stopped_by_user: false,
            finished_at: None,
            buffer: buffer2,
            child: Arc::new(tokio::sync::Mutex::new(None)),
            pid: None,
            guard: None,
            crash_analysis: None,
        })
        .expect("second start");
    }

    #[test]
    fn classifies_window_start_and_startup_crash_lines() {
        assert_eq!(
            classify_game_line("[Render thread/INFO]: Backend library: LWJGL version 3.3.3"),
            GameLineSignal::WindowStarted
        );
        assert_eq!(
            classify_game_line("[main/ERROR]: MixinInitialisationError: The requested compatibility level JAVA_25 could not be set"),
            GameLineSignal::StartupCrash
        );
        assert_eq!(
            classify_game_line("java.lang.UnsupportedClassVersionError: class file version 69.0"),
            GameLineSignal::StartupCrash
        );
        assert_eq!(
            classify_game_line("[Render thread/INFO]: Loaded 7 recipes"),
            GameLineSignal::None
        );
    }
}
