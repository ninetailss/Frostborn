use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// Имена сущностей события `data-changed`.
pub mod entities {
    pub const CONFIG: &str = "config";
    pub const INSTANCES: &str = "instances";
    pub const ACCOUNTS: &str = "accounts";
    pub const HABITS: &str = "habits";
    pub const BACKUPS: &str = "backups";
    pub const MODS: &str = "mods";
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataChangedEvent {
    pub entity: String,
    pub instance_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgress {
    pub task_id: String,
    pub kind: String,
    pub stage: String,
    pub label: String,
    pub current: u64,
    pub total: Option<u64>,
    pub bytes_done: Option<u64>,
    pub bytes_total: Option<u64>,
    pub percent: Option<f64>,
    pub message: Option<String>,
}

/// Абстракция передачи событий во frontend. Позволяет тестировать сервисы без Tauri.
pub trait EventSink: Send + Sync {
    fn data_changed(&self, entity: &str, instance_id: Option<&str>);

    /// Произвольное событие (task-progress, game-log, game-state, p2p-status и т.д.).
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = (event, payload);
    }
}

pub struct TauriEventSink {
    handle: AppHandle,
}

impl TauriEventSink {
    pub fn new(handle: AppHandle) -> Self {
        Self { handle }
    }
}

impl EventSink for TauriEventSink {
    fn data_changed(&self, entity: &str, instance_id: Option<&str>) {
        let payload = DataChangedEvent {
            entity: entity.to_string(),
            instance_id: instance_id.map(str::to_string),
        };
        // Ошибка доставки события не должна ломать уже выполненную операцию.
        let _ = self.handle.emit("data-changed", payload);
    }

    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.handle.emit(event, payload);
    }
}

pub fn emit_json(events: &dyn EventSink, event: &str, payload: &impl Serialize) {
    if let Ok(value) = serde_json::to_value(payload) {
        events.emit(event, value);
    }
}

pub fn emit_task_progress(events: &dyn EventSink, progress: &TaskProgress) {
    emit_json(events, "task-progress", progress);
}
