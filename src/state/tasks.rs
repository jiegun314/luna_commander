use crate::state::PaneSide;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Category of a background file operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Copy,
    Move,
    Trash,
    Extract,
    Archive,
}

/// Live state of an in-flight background task.
#[derive(Debug, Clone)]
pub struct ActiveTask {
    #[allow(dead_code)]
    pub id: u64,
    #[allow(dead_code)]
    pub kind: TaskKind,
    pub label: String,
    pub completed: usize,
    pub total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current_item: Option<String>,
    pub cancel_flag: Arc<AtomicBool>,
    #[allow(dead_code)]
    pub source_pane: PaneSide,
    #[allow(dead_code)]
    pub source_tab_id: u64,
    #[allow(dead_code)]
    pub source_dir: PathBuf,
}

impl ActiveTask {
    /// Signals cooperative cancellation to the background worker.
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    /// Returns true if cancellation has been requested.
    pub fn is_cancelling(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }
}

/// Registry of active background tasks keyed by `task_id`.
#[derive(Default)]
pub struct TaskRegistry {
    tasks: HashMap<u64, ActiveTask>,
    next_task_id: u64,
}

impl TaskRegistry {
    pub fn new() -> Self {
        Self {
            tasks: HashMap::new(),
            next_task_id: 1,
        }
    }

    /// Allocates a new task ID and inserts the task into the registry.
    pub fn insert_new(
        &mut self,
        kind: TaskKind,
        label: String,
        total: usize,
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
    ) -> (u64, Arc<AtomicBool>) {
        let id = self.next_task_id;
        self.next_task_id += 1;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.tasks.insert(
            id,
            ActiveTask {
                id,
                kind,
                label,
                completed: 0,
                total,
                bytes_done: 0,
                bytes_total: 0,
                current_item: None,
                cancel_flag: Arc::clone(&cancel_flag),
                source_pane,
                source_tab_id,
                source_dir,
            },
        );
        (id, cancel_flag)
    }

    pub fn update_progress(
        &mut self,
        task_id: u64,
        completed: usize,
        total: usize,
        bytes_done: u64,
        bytes_total: u64,
        current_item: Option<String>,
    ) {
        if let Some(task) = self.tasks.get_mut(&task_id) {
            task.completed = completed;
            task.total = total;
            task.bytes_done = bytes_done;
            task.bytes_total = bytes_total;
            task.current_item = current_item;
        }
    }

    pub fn remove(&mut self, task_id: u64) -> Option<ActiveTask> {
        self.tasks.remove(&task_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ActiveTask> {
        self.tasks.values()
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }
}
