use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::AppError;
use crate::events::{emit_task_progress, EventSink, TaskProgress};
use crate::state::AppState;

/// Потокобезопасный отправитель прогресса длительной задачи.
/// Троттлит события (~10/сек), финальные события отправляются принудительно.
pub struct TaskReporter {
    task_id: String,
    kind: String,
    label: String,
    events: Arc<dyn EventSink>,
    token: CancellationToken,
    last_emit: Mutex<Instant>,
    stage: Mutex<String>,
    message: Mutex<Option<String>>,
    current: AtomicU64,
    total: AtomicU64,
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
}

impl TaskReporter {
    pub fn new(
        events: Arc<dyn EventSink>,
        task_id: String,
        kind: &str,
        label: &str,
        token: CancellationToken,
    ) -> Arc<Self> {
        let reporter = Arc::new(Self {
            task_id,
            kind: kind.to_string(),
            label: label.to_string(),
            events,
            token,
            last_emit: Mutex::new(Instant::now() - Duration::from_secs(1)),
            stage: Mutex::new("starting".to_string()),
            message: Mutex::new(None),
            current: AtomicU64::new(0),
            total: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(0),
        });
        reporter.emit(true);
        reporter
    }

    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    pub fn check_cancelled(&self) -> Result<(), AppError> {
        if self.token.is_cancelled() {
            Err(AppError::coded("TASK_CANCELLED", "Операция отменена."))
        } else {
            Ok(())
        }
    }

    pub fn set_stage(&self, stage: &str, message: Option<&str>) {
        if let Ok(mut guard) = self.stage.lock() {
            *guard = stage.to_string();
        }
        if let Ok(mut guard) = self.message.lock() {
            *guard = message.map(str::to_string);
        }
        self.emit(true);
    }

    #[allow(dead_code)]
    pub fn set_message(&self, message: Option<&str>) {
        if let Ok(mut guard) = self.message.lock() {
            *guard = message.map(str::to_string);
        }
        self.emit(true);
    }

    pub fn set_totals(&self, items: u64, bytes: u64) {
        self.total.store(items, Ordering::Relaxed);
        self.bytes_total.store(bytes, Ordering::Relaxed);
        self.emit(false);
    }

    #[allow(dead_code)]
    pub fn set_current(&self, items: u64) {
        self.current.store(items, Ordering::Relaxed);
        self.emit(false);
    }

    pub fn item_done(&self) {
        self.current.fetch_add(1, Ordering::Relaxed);
        self.emit(false);
    }

    pub fn add_bytes(&self, bytes: u64) {
        self.bytes_done.fetch_add(bytes, Ordering::Relaxed);
        self.emit(false);
    }

    fn snapshot(&self, percent_override: Option<f64>) -> TaskProgress {
        let stage = self
            .stage
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "running".to_string());
        let message = self.message.lock().ok().and_then(|g| g.clone());
        let total = self.total.load(Ordering::Relaxed);
        let current = self.current.load(Ordering::Relaxed);
        let bytes_total = self.bytes_total.load(Ordering::Relaxed);
        let bytes_done = self.bytes_done.load(Ordering::Relaxed);
        let percent = percent_override.or_else(|| {
            if bytes_total > 0 {
                Some(((bytes_done as f64 / bytes_total as f64) * 100.0).clamp(0.0, 100.0))
            } else if total > 0 {
                Some(((current as f64 / total as f64) * 100.0).clamp(0.0, 100.0))
            } else {
                None
            }
        });
        TaskProgress {
            task_id: self.task_id.clone(),
            kind: self.kind.clone(),
            stage,
            label: self.label.clone(),
            current,
            total: (total > 0).then_some(total),
            bytes_done: (bytes_total > 0).then_some(bytes_done.min(bytes_total)),
            bytes_total: (bytes_total > 0).then_some(bytes_total),
            percent,
            message,
        }
    }

    pub fn emit(&self, force: bool) {
        if !force {
            if let Ok(mut last) = self.last_emit.lock() {
                if last.elapsed() < Duration::from_millis(90) {
                    return;
                }
                *last = Instant::now();
            }
        } else if let Ok(mut last) = self.last_emit.lock() {
            *last = Instant::now();
        }
        emit_task_progress(self.events.as_ref(), &self.snapshot(None));
    }

    fn finish_with(&self, stage: &str, message: Option<&str>, percent: Option<f64>) {
        if let Ok(mut guard) = self.stage.lock() {
            *guard = stage.to_string();
        }
        if let Ok(mut guard) = self.message.lock() {
            *guard = message.map(str::to_string);
        }
        let total = self.total.load(Ordering::Relaxed);
        if total > 0 {
            self.current.store(total, Ordering::Relaxed);
        }
        let bytes_total = self.bytes_total.load(Ordering::Relaxed);
        if bytes_total > 0 {
            self.bytes_done.store(bytes_total, Ordering::Relaxed);
        }
        emit_task_progress(self.events.as_ref(), &self.snapshot(percent));
    }

    pub fn finish_ok(&self, message: Option<&str>) {
        self.finish_with("done", message, Some(100.0));
    }

    pub fn finish_error(&self, message: &str) {
        self.finish_with("error", Some(message), None);
    }

    pub fn finish_cancelled(&self) {
        self.finish_with("cancelled", Some("Операция отменена."), None);
    }
}

/// Регистрирует задачу в AppState и создаёт отправитель прогресса.
pub fn begin_task(
    state: &AppState,
    requested_id: Option<String>,
    kind: &str,
    label: &str,
) -> Result<(String, Arc<TaskReporter>), AppError> {
    let task_id = requested_id
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let token = state.register_task(task_id.clone(), kind, label)?;
    let reporter = TaskReporter::new(
        state.events.clone(),
        task_id.clone(),
        kind,
        label,
        token,
    );
    Ok((task_id, reporter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    #[test]
    fn reporter_emits_final_100_percent() {
        let env = TestEnv::new();
        let token = env
            .state
            .register_task("t-progress".to_string(), "test", "Тест")
            .expect("register");
        let reporter = TaskReporter::new(
            env.state.events.clone(),
            "t-progress".to_string(),
            "test",
            "Тест",
            token,
        );
        reporter.set_totals(4, 1000);
        reporter.item_done();
        reporter.add_bytes(250);
        reporter.finish_ok(Some("Готово"));
        assert_eq!(reporter.check_cancelled().is_ok(), true);
        env.state.finish_task("t-progress");
        env.state.cancel_task("t-progress").expect_err("finished");
    }
}
