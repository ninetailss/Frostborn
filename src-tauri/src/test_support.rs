use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use crate::events::EventSink;
use crate::paths::AppPaths;
use crate::state::AppState;

/// Тестовый приёмник событий: записывает пары (entity, instanceId).
#[derive(Default)]
pub struct RecordingSink {
    events: Mutex<Vec<(String, Option<String>)>>,
}

impl EventSink for RecordingSink {
    fn data_changed(&self, entity: &str, instance_id: Option<&str>) {
        self.events
            .lock()
            .expect("recording sink lock")
            .push((entity.to_string(), instance_id.map(str::to_string)));
    }
}

/// Изолированное окружение `<DATA_DIR>` во временном каталоге для тестов сервисов.
pub struct TestEnv {
    pub root: PathBuf,
    pub state: AppState,
    pub sink: Arc<RecordingSink>,
}

impl TestEnv {
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("frostborn-test-{}", Uuid::new_v4()));
        let sink = Arc::new(RecordingSink::default());
        let paths = AppPaths::from_root(root.clone());
        let state = AppState::new(paths, sink.clone()).expect("initialize test state");
        Self { root, state, sink }
    }

    pub fn events(&self) -> Vec<(String, Option<String>)> {
        self.sink
            .events
            .lock()
            .expect("recording sink lock")
            .clone()
    }

    pub fn clear_events(&self) {
        self.sink
            .events
            .lock()
            .expect("recording sink lock")
            .clear();
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
