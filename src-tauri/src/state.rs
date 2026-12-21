use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, RwLock};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::auth::accounts::{self, AccountsFile};
use crate::auth::elyby::PendingElybyFlow;
use crate::auth::microsoft::PendingMicrosoftFlow;
use crate::core::config::{self, AppConfig};
use crate::error::AppError;
use crate::events::EventSink;
use crate::minecraft::launch::SessionHub;
use crate::p2p::host::P2pHub;
use crate::paths::AppPaths;

struct TaskEntry {
    cancellation: CancellationToken,
    _kind: String,
    _label: String,
}

/// Глобальное состояние backend, управляемое Tauri.
pub struct AppState {
    pub paths: AppPaths,
    pub config: RwLock<AppConfig>,
    pub accounts: RwLock<AccountsFile>,
    /// Сериализует обновления config.json (read-modify-write).
    pub config_lock: AsyncMutex<()>,
    /// Сериализует обновления accounts.json (read-modify-write).
    pub accounts_lock: AsyncMutex<()>,
    /// Сериализует создание/изменение/удаление сборок.
    /// `Arc` позволяет фоновой задаче завершения игры дождаться блокировки при записи статистики.
    pub instances_lock: Arc<AsyncMutex<()>>,
    pub launch_lock: AsyncMutex<()>,
    /// Сериализует установку/замену рантаймов Java (Temurin).
    pub java_install_lock: AsyncMutex<()>,
    /// Сериализует чтение/запись снимка «Мои привычки» (shared/habits).
    pub habits_lock: AsyncMutex<()>,
    instance_locks: Mutex<HashMap<Uuid, Arc<AsyncMutex<()>>>>,
    pub http: reqwest::Client,
    tasks: Mutex<HashMap<String, TaskEntry>>,
    pub events: Arc<dyn EventSink>,
    pub session_hub: Arc<SessionHub>,
    pub p2p_hub: Arc<P2pHub>,
    /// Активные потоки Device Code Flow Microsoft (сетевые ожидания не удерживают блокировки).
    pub microsoft_flows: Mutex<HashMap<String, PendingMicrosoftFlow>>,
    /// Активные OAuth-потоки Ely.by с временным loopback-listener.
    pub elyby_flows: Mutex<HashMap<String, PendingElybyFlow>>,
    /// Мьютексы обновления токенов по id аккаунта.
    account_refresh_locks: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

impl AppState {
    pub fn new(paths: AppPaths, events: Arc<dyn EventSink>) -> Result<Self, AppError> {
        paths.ensure_dirs()?;
        let config = config::load_or_create(&paths)?;
        let accounts = accounts::load_or_create(&paths)?;
        let http = reqwest::Client::builder()
            .user_agent(format!("Frostborn/{}", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|err| AppError::internal(format!("Не удалось создать HTTP-клиент: {err}")))?;
        Ok(Self {
            paths,
            config: RwLock::new(config),
            accounts: RwLock::new(accounts),
            config_lock: AsyncMutex::new(()),
            accounts_lock: AsyncMutex::new(()),
            instances_lock: Arc::new(AsyncMutex::new(())),
            launch_lock: AsyncMutex::new(()),
            java_install_lock: AsyncMutex::new(()),
            habits_lock: AsyncMutex::new(()),
            instance_locks: Mutex::new(HashMap::new()),
            http,
            tasks: Mutex::new(HashMap::new()),
            events,
            session_hub: Arc::new(SessionHub::new()),
            p2p_hub: Arc::new(P2pHub::new()),
            microsoft_flows: Mutex::new(HashMap::new()),
            elyby_flows: Mutex::new(HashMap::new()),
            account_refresh_locks: Mutex::new(HashMap::new()),
        })
    }

    pub fn data_changed(&self, entity: &str, instance_id: Option<&str>) {
        self.events.data_changed(entity, instance_id);
    }

    pub fn instance_lock(&self, id: &Uuid) -> Arc<AsyncMutex<()>> {
        let mut map = self
            .instance_locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.entry(*id)
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    /// Per-account мьютекс обновления OAuth-токенов (ротация refresh_token не должна гоняться).
    pub fn account_refresh_lock(&self, account_id: &str) -> Arc<AsyncMutex<()>> {
        let mut map = self
            .account_refresh_locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.entry(account_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    /// Удаляет запись блокировки удалённой сборки, чтобы карта не росла бесконечно.
    pub fn forget_instance_lock(&self, id: &Uuid) {
        let mut map = self
            .instance_locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.remove(id);
    }

    /// Пытается занять эксклюзивную блокировку сборки; если она уже занята — `INSTANCE_BUSY`.
    pub fn try_lock_instance(&self, id: &Uuid) -> Result<OwnedMutexGuard<()>, AppError> {
        let lock = self.instance_lock(id);
        lock.try_lock_owned().map_err(|_| {
            AppError::coded(
                "INSTANCE_BUSY",
                "Сборка уже запущена или для неё выполняется другая операция.",
            )
        })
    }

    fn lock_tasks(&self) -> MutexGuard<'_, HashMap<String, TaskEntry>> {
        self.tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Регистрирует длительную задачу и возвращает токен её отмены.
    pub fn register_task(
        &self,
        task_id: String,
        kind: &str,
        label: &str,
    ) -> Result<CancellationToken, AppError> {
        if task_id.trim().is_empty() {
            return Err(AppError::invalid_input(
                "Идентификатор задачи не может быть пустым.",
            ));
        }
        let mut tasks = self.lock_tasks();
        if tasks.contains_key(&task_id) {
            return Err(AppError::invalid_input(
                "Задача с таким идентификатором уже выполняется.",
            ));
        }
        let token = CancellationToken::new();
        tasks.insert(
            task_id,
            TaskEntry {
                cancellation: token.clone(),
                _kind: kind.to_string(),
                _label: label.to_string(),
            },
        );
        Ok(token)
    }

    /// Запрашивает отмену активной задачи. Повторная отмена безопасна.
    pub fn cancel_task(&self, task_id: &str) -> Result<(), AppError> {
        let tasks = self.lock_tasks();
        let entry = tasks.get(task_id).ok_or_else(AppError::task_not_found)?;
        entry.cancellation.cancel();
        Ok(())
    }

    /// Удаляет задачу из реестра после завершения или отмены.
    pub fn finish_task(&self, task_id: &str) {
        self.lock_tasks().remove(task_id);
    }

    /// При выходе из приложения все зарегистрированные задачи получают сигнал отмены.
    pub fn shutdown(&self) {
        {
            let tasks = self.lock_tasks();
            for entry in tasks.values() {
                entry.cancellation.cancel();
            }
        }
        {
            let mut flows = self
                .microsoft_flows
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for (_, flow) in flows.drain() {
                flow.cancelled.cancel();
            }
        }
        {
            let mut flows = self
                .elyby_flows
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for (_, mut flow) in flows.drain() {
                flow.cancelled.cancel();
                if let Some(shutdown) = flow.shutdown.take() {
                    let _ = shutdown.send(());
                }
            }
        }
        self.session_hub.force_kill_all_sync();
        self.p2p_hub.force_kill_sync();
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::TestEnv;

    #[test]
    fn task_registry_supports_register_cancel_and_finish() {
        let env = TestEnv::new();
        let token = env
            .state
            .register_task("task-1".to_string(), "java", "Загрузка Java")
            .expect("register");
        assert!(!token.is_cancelled());

        env.state.cancel_task("task-1").expect("cancel");
        assert!(token.is_cancelled());
        // Повторная отмена идемпотентна, пока задача не удалена из реестра.
        env.state.cancel_task("task-1").expect("cancel again");

        let duplicate = env
            .state
            .register_task("task-1".to_string(), "java", "Дубликат")
            .expect_err("duplicate");
        assert_eq!(duplicate.code(), "INVALID_INPUT");

        env.state.finish_task("task-1");
        let missing = env.state.cancel_task("task-1").expect_err("finished");
        assert_eq!(missing.code(), "TASK_NOT_FOUND");

        let empty = env
            .state
            .register_task("   ".to_string(), "java", "Пустая")
            .expect_err("empty id");
        assert_eq!(empty.code(), "INVALID_INPUT");
    }

    #[test]
    fn shutdown_cancels_all_registered_tasks() {
        let env = TestEnv::new();
        let first = env
            .state
            .register_task("a".to_string(), "minecraft", "Файлы")
            .expect("first");
        let second = env
            .state
            .register_task("b".to_string(), "p2p", "Синхронизация")
            .expect("second");
        env.state.shutdown();
        assert!(first.is_cancelled());
        assert!(second.is_cancelled());
    }
}
