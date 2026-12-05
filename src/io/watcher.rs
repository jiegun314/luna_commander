use crate::io::IoEvent;
use crossbeam_channel::{select, unbounded, Sender};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(200);

/// Abstraction over filesystem watch registration so unit tests can verify
/// sync & error-degradation behavior without hitting OS watch limits.
pub trait WatchBackend {
    fn watch_dir(&mut self, path: &Path) -> Result<(), String>;
    fn unwatch_dir(&mut self, path: &Path) -> Result<(), String>;
}

/// Native `notify::RecommendedWatcher` backend using `RecursiveMode::NonRecursive`.
pub struct NotifyWatchBackend {
    watcher: RecommendedWatcher,
}

impl NotifyWatchBackend {
    pub fn new(watcher: RecommendedWatcher) -> Self {
        Self { watcher }
    }
}

impl WatchBackend for NotifyWatchBackend {
    fn watch_dir(&mut self, path: &Path) -> Result<(), String> {
        self.watcher
            .watch(path, RecursiveMode::NonRecursive)
            .map_err(|e| format!("watch failed for '{}': {e}", path.display()))
    }

    fn unwatch_dir(&mut self, path: &Path) -> Result<(), String> {
        self.watcher
            .unwatch(path)
            .map_err(|e| format!("unwatch failed for '{}': {e}", path.display()))
    }
}

/// Tracks the currently watched directory set and diffs additions/removals.
pub struct WatchTracker<B: WatchBackend> {
    pub watched_dirs: HashSet<PathBuf>,
    pub degraded_dirs: HashMap<PathBuf, String>,
    backend: B,
}

impl<B: WatchBackend> WatchTracker<B> {
    pub fn new(backend: B) -> Self {
        Self {
            watched_dirs: HashSet::new(),
            degraded_dirs: HashMap::new(),
            backend,
        }
    }

    /// Synchronizes watched directories to match `desired` without failing
    /// if individual directories cannot be watched.
    pub fn sync_dirs(&mut self, desired: &HashSet<PathBuf>) {
        let to_unwatch: Vec<PathBuf> = self
            .watched_dirs
            .difference(desired)
            .cloned()
            .collect();
        for dir in to_unwatch {
            let _ = self.backend.unwatch_dir(&dir);
            self.watched_dirs.remove(&dir);
        }
        self.degraded_dirs.retain(|dir, _| desired.contains(dir));

        let to_watch: Vec<PathBuf> = desired
            .difference(&self.watched_dirs)
            .cloned()
            .collect();
        for dir in to_watch {
            match self.backend.watch_dir(&dir) {
                Ok(()) => {
                    self.watched_dirs.insert(dir.clone());
                    self.degraded_dirs.remove(&dir);
                }
                Err(err) => {
                    // Gracefully degrade on unsupported mounts / permission-denied / watch limits.
                    self.degraded_dirs.insert(dir, err);
                }
            }
        }
    }
}

/// Coalesces rapid bursts of filesystem events per watched directory.
pub struct DebounceQueue {
    window: Duration,
    pending: HashMap<PathBuf, Instant>,
}

impl DebounceQueue {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            pending: HashMap::new(),
        }
    }

    /// Maps a `notify::Event` to affected watched directories and schedules debounced refresh.
    pub fn record_notify_event(
        &mut self,
        event: &Event,
        watched_dirs: &HashSet<PathBuf>,
        now: Instant,
    ) {
        let deadline = now + self.window;
        let mut matched_any = false;

        for p in &event.paths {
            if watched_dirs.contains(p) {
                self.pending.insert(p.clone(), deadline);
                matched_any = true;
            } else if let Some(parent) = p.parent()
                && watched_dirs.contains(parent)
            {
                self.pending.insert(parent.to_path_buf(), deadline);
                matched_any = true;
            }
        }

        if event.need_rescan() && !matched_any {
            self.record_rescan_all(watched_dirs, now);
        }
    }

    /// Marks all currently watched directories for refresh (e.g. on event overflow / rescan).
    pub fn record_rescan_all(&mut self, watched_dirs: &HashSet<PathBuf>, now: Instant) {
        let deadline = now + self.window;
        for dir in watched_dirs {
            self.pending.insert(dir.clone(), deadline);
        }
    }

    /// Drains all directories whose debounce window has elapsed by `now`.
    pub fn drain_ready(&mut self, now: Instant) -> Vec<PathBuf> {
        let ready: Vec<PathBuf> = self
            .pending
            .iter()
            .filter_map(|(dir, &deadline)| (now >= deadline).then_some(dir.clone()))
            .collect();
        for dir in &ready {
            self.pending.remove(dir);
        }
        ready
    }

    /// Returns the earliest pending deadline, if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().copied().min()
    }
}

enum WatchCmd {
    SyncDirs(HashSet<PathBuf>),
    Shutdown,
}

/// Handle to the background directory-watcher thread.
pub struct DirWatcherHandle {
    cmd_tx: Sender<WatchCmd>,
}

impl DirWatcherHandle {
    pub fn spawn(event_tx: Sender<IoEvent>, ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = unbounded::<WatchCmd>();
        let (fs_tx, fs_rx) = unbounded::<notify::Result<Event>>();

        let _ = std::thread::Builder::new()
            .name("luna-dir-watcher".to_string())
            .spawn(move || {
                let watcher = match notify::recommended_watcher(move |res| {
                    let _ = fs_tx.send(res);
                }) {
                    Ok(w) => w,
                    Err(_) => return,
                };

                let mut tracker = WatchTracker::new(NotifyWatchBackend::new(watcher));
                let mut debouncer = DebounceQueue::new(DEFAULT_DEBOUNCE);

                loop {
                    let now = Instant::now();
                    if let Some(deadline) = debouncer.next_deadline() {
                        let wait = deadline.saturating_duration_since(now);
                        select! {
                            recv(cmd_rx) -> msg => {
                                match msg {
                                    Ok(WatchCmd::SyncDirs(dirs)) => tracker.sync_dirs(&dirs),
                                    Ok(WatchCmd::Shutdown) | Err(_) => break,
                                }
                            }
                            recv(fs_rx) -> res => {
                                match res {
                                    Ok(Ok(ev)) => debouncer.record_notify_event(&ev, &tracker.watched_dirs, Instant::now()),
                                    Ok(Err(_)) => debouncer.record_rescan_all(&tracker.watched_dirs, Instant::now()),
                                    Err(_) => break,
                                }
                            }
                            default(wait) => {
                                let ready = debouncer.drain_ready(Instant::now());
                                if !ready.is_empty() {
                                    let _ = event_tx.send(IoEvent::WatchedDirsChanged { dirs: ready });
                                    ctx.request_repaint();
                                }
                            }
                        }
                    } else {
                        select! {
                            recv(cmd_rx) -> msg => {
                                match msg {
                                    Ok(WatchCmd::SyncDirs(dirs)) => tracker.sync_dirs(&dirs),
                                    Ok(WatchCmd::Shutdown) | Err(_) => break,
                                }
                            }
                            recv(fs_rx) -> res => {
                                match res {
                                    Ok(Ok(ev)) => debouncer.record_notify_event(&ev, &tracker.watched_dirs, Instant::now()),
                                    Ok(Err(_)) => debouncer.record_rescan_all(&tracker.watched_dirs, Instant::now()),
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                }
            });

        Self { cmd_tx }
    }

    pub fn sync_dirs(&self, dirs: HashSet<PathBuf>) {
        let _ = self.cmd_tx.send(WatchCmd::SyncDirs(dirs));
    }
}

impl Drop for DirWatcherHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(WatchCmd::Shutdown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, EventAttributes};
    use notify::EventKind;
    use tempfile::TempDir;

    struct MockWatchBackend {
        fail_on: Option<PathBuf>,
        watched_calls: Vec<PathBuf>,
        unwatched_calls: Vec<PathBuf>,
    }

    impl MockWatchBackend {
        fn new(fail_on: Option<PathBuf>) -> Self {
            Self {
                fail_on,
                watched_calls: Vec::new(),
                unwatched_calls: Vec::new(),
            }
        }
    }

    impl WatchBackend for MockWatchBackend {
        fn watch_dir(&mut self, path: &Path) -> Result<(), String> {
            if self.fail_on.as_deref() == Some(path) {
                return Err("mock watch error".to_string());
            }
            self.watched_calls.push(path.to_path_buf());
            Ok(())
        }

        fn unwatch_dir(&mut self, path: &Path) -> Result<(), String> {
            self.unwatched_calls.push(path.to_path_buf());
            Ok(())
        }
    }

    #[test]
    fn tracker_syncs_deduped_dirs_and_degrades_on_watch_error() {
        let root = TempDir::new().expect("tempdir");
        let dir_a = root.path().join("a");
        let dir_b = root.path().join("b");
        let dir_bad = root.path().join("restricted");

        let mut tracker = WatchTracker::new(MockWatchBackend::new(Some(dir_bad.clone())));

        // Sync with a, b, and restricted (watch error on restricted must not panic)
        let desired_1: HashSet<PathBuf> = [dir_a.clone(), dir_b.clone(), dir_bad.clone()]
            .into_iter()
            .collect();
        tracker.sync_dirs(&desired_1);

        assert!(tracker.watched_dirs.contains(&dir_a));
        assert!(tracker.watched_dirs.contains(&dir_b));
        assert!(!tracker.watched_dirs.contains(&dir_bad));
        assert!(tracker.degraded_dirs.contains_key(&dir_bad));

        // Switch/close tab leaving only dir_a -> dir_b is unwatched, degraded_dirs cleaned
        let desired_2: HashSet<PathBuf> = [dir_a.clone()].into_iter().collect();
        tracker.sync_dirs(&desired_2);

        assert_eq!(tracker.watched_dirs.len(), 1);
        assert!(tracker.watched_dirs.contains(&dir_a));
        assert!(tracker.degraded_dirs.is_empty());
        assert_eq!(tracker.backend.unwatched_calls, vec![dir_b]);
    }

    #[test]
    fn debouncer_coalesces_burst_events_and_handles_rescan() {
        let root = TempDir::new().expect("tempdir");
        let dir_a = root.path().join("a");
        let dir_b = root.path().join("b");
        let watched: HashSet<PathBuf> = [dir_a.clone(), dir_b.clone()].into_iter().collect();

        let mut debouncer = DebounceQueue::new(Duration::from_millis(200));
        let t0 = Instant::now();

        // Rapid burst of 3 file events in dir_a within 50ms
        for i in 0..3 {
            let ev = Event {
                kind: EventKind::Create(CreateKind::File),
                paths: vec![dir_a.join(format!("file_{i}.txt"))],
                attrs: EventAttributes::new(),
            };
            debouncer.record_notify_event(&ev, &watched, t0 + Duration::from_millis(i * 20));
        }

        // Before debounce window expires: nothing ready
        assert!(debouncer.drain_ready(t0 + Duration::from_millis(100)).is_empty());

        // After 240ms: coalesced into a single refresh for dir_a
        let ready = debouncer.drain_ready(t0 + Duration::from_millis(250));
        assert_eq!(ready, vec![dir_a.clone()]);

        // Rescan signal refreshes all watched dirs
        let t1 = t0 + Duration::from_millis(300);
        debouncer.record_rescan_all(&watched, t1);
        let mut rescan_ready = debouncer.drain_ready(t1 + Duration::from_millis(210));
        rescan_ready.sort();
        let mut expected = vec![dir_a, dir_b];
        expected.sort();
        assert_eq!(rescan_ready, expected);
    }
}
