# AGENTS.md — Dual-Pane Cross-Platform File Manager (Pure Rust + egui / eframe)

## 1. Project Overview & Goals
Build a fast, keyboard-first, **Total Commander–inspired dual-pane file manager** across **macOS, Windows, and Linux** using **pure Rust** and **`egui` (`eframe` + `egui_extras`)**.
- **Primary dev host:** macOS (Apple Silicon / Intel), with cross-platform correctness for Windows and Linux.
- **Core UX:** Left/Right dual panes, independent tabs per pane, active-pane focus (`Tab` switch, `Enter` open/enter, `Backspace` parent dir, `F5` copy, `F6` move, `F7` mkdir, `F8`/trash delete, `Space`/batch selection), virtualized file tables for large directories, and non-blocking background file tasks with conflict resolution.

---

## 2. Recommended Module Structure (`src/`)
Keep UI rendering strictly decoupled from blocking filesystem I/O and OS integrations:
- `src/main.rs` — Window creation (`eframe::run_native`), font initialization (including CJK fallback fonts), and app startup.
- `src/app.rs` — Top-level `FileManagerApp` implementing `eframe::App`, draining background worker messages, dispatching global shortcuts, and composing layout.
- `src/state/`
  - `mod.rs` — Root `AppState`, active pane (`PaneSide::Left | PaneSide::Right`), modal/dialog stack, and active background task registry.
  - `pane.rs` — `PaneState`, `TabState` (current path, history stack, entries, sort order, filter text, cursor index, selected paths, scroll-to-cursor flag).
  - `tasks.rs` — `TaskState`, progress tracking, and `FileConflict` resolution queue.
- `src/io/`
  - `worker.rs` — Background worker pool / threads receiving `IoCommand` via `crossbeam_channel` or `std::sync::mpsc` and emitting `IoEvent` + calling `egui::Context::request_repaint()`.
  - `dir.rs` — Directory reading, metadata extraction, sorting, and incremental filtering.
  - `ops.rs` — Copy, move, mkdir, rename, trash deletion, conflict detection, and cancellation handling.
  - `platform.rs` — OS-specific helpers (`#[cfg(target_os = "...")]`) for drives/mounts, hidden files, trash, and opening files with system apps.
- `src/ui/`
  - `pane_view.rs` — Path bar, tab bar, virtualized file table (`TableBuilder` / `show_rows`), and status footer.
  - `dialogs.rs` — Conflict resolution modal (`Overwrite`, `Skip`, `Rename`, `Apply All`), mkdir/rename input dialogs, and confirmation prompts.
  - `shortcuts.rs` — Centralized keyboard shortcut dispatcher with modal & text-input focus guards.

---

## 3. Core Architecture & Rendering Rules (`egui` / `eframe`)

### A. Dual-Pane & Tab State Model
- Maintain symmetric `left_pane: PaneState` and `right_pane: PaneState`, plus `active_side: PaneSide`.
- Each `PaneState` holds `tabs: Vec<TabState>` and `active_tab: usize`.
- For dual-pane actions (`F5` Copy, `F6` Move), derive **source** from the active tab of `active_side` (selected items, or the item under cursor if selection is empty) and **destination** from the active tab of the opposite pane.
- Track `cursor_index: usize` independently of `selected_paths: HashSet<PathBuf>`. When `cursor_index` moves via keyboard (`Up`/`Down`/`PageUp`/`PageDown`/`Home`/`End`), set `scroll_to_cursor = true` so the table scrolls only as needed to keep the cursor row visible.

### B. Virtualized List & Reactive Repaint Discipline
- **Always use virtualized row rendering** (`egui_extras::TableBuilder::body` with `.rows(row_height, row_count, ...)` or `ScrollArea::vertical().show_rows(...)`). Never iterate and build widgets for all entries in a directory unconditionally.
- **No busy-loop rendering:** Do not call `ctx.request_repaint()` unconditionally every frame when idle. Call `ctx.request_repaint()` from background worker threads only when new `IoEvent` progress, directory results, or filesystem watch updates are sent.
- **Keep `update()` pure and fast:** Never call `std::fs::read_dir`, `std::fs::metadata`, `std::fs::copy`, or recursive directory size calculations inside `eframe::App::update`.
- **CJK & Monospace Fonts:** Load system CJK fonts at startup in `eframe::CreationContext` (e.g., macOS `PingFang.ttc` / `Hiragino Sans GB.ttc`, Windows `msyh.ttc`, Linux Noto Sans CJK) so Chinese/Japanese/Korean filenames render cleanly without missing-glyph boxes.

### C. Background I/O Worker & Channel Protocol
- Spawn background worker thread(s) at startup holding a cloned `egui::Context`.
- Communicate strictly via typed channels (`IoCommand` -> worker, `IoEvent` -> UI):
  - `IoCommand`: `ReadDir { pane, tab_id, path }`, `CopyEntries { task_id, sources, target_dir }`, `MoveEntries { task_id, sources, target_dir }`, `CreateDir { path }`, `RenameEntry { from, to }`, `TrashEntries { task_id, paths }`, `ResolveConflict { task_id, resolution }`, `CancelTask { task_id }`.
  - `IoEvent`: `DirLoaded { pane, tab_id, result }`, `TaskProgress { ... }`, `TaskConflict { task_id, conflict }`, `TaskFinished { ... }`.
- Drain all pending `IoEvent` messages at the top of `FileManagerApp::update` using `try_recv()` before rendering UI widgets.
- Support cooperative cancellation (`Arc<AtomicBool>`) for every long-running copy, move, delete, or recursive search task.

---

## 4. Keyboard Shortcut & Focus Rules
Centralize shortcut handling in `src/ui/shortcuts.rs` and run it **before** pane widgets consume navigation keys:
1. **Priority / Focus Layers (Highest to Lowest):**
   - **Layer 1 — Active Modal Dialog (Conflict, Rename, Mkdir, Confirm):** Blocks all underlying pane shortcuts. `Enter` confirms primary action, `Esc` cancels/closes dialog.
   - **Layer 2 — Focused `TextEdit` (Path bar, Quick filter):** While `ctx.memory(|m| m.focused().is_some())` for a text input, do **not** trigger single-key or `Space`/`Backspace`/`F5`–`F8` pane shortcuts. `Esc` blurs the input and returns focus to the active pane.
   - **Layer 3 — Active Pane File Table:**
     - `Tab`: Switch `active_side` between Left and Right pane (consume event so `egui` does not cycle widget focus unexpectedly).
     - `Up` / `Down` / `PageUp` / `PageDown` / `Home` / `End`: Move `cursor_index`.
     - `Space` or `Insert`: Toggle selection on current cursor row and advance cursor by 1.
     - `Enter`: If cursor item is a directory, navigate into it; if a file, open via platform default handler.
     - `Backspace`: Navigate to parent directory.
     - `F5`: Copy selected (or cursor) items from active pane to opposite pane.
     - `F6`: Move selected (or cursor) items from active pane to opposite pane.
     - `F7`: Open "New Folder" modal in active pane's directory.
     - `F8` / `Delete`: Move selected (or cursor) items to OS Trash / Recycle Bin.
     - `Ctrl/Cmd + R`: Refresh active pane.
     - `Ctrl/Cmd + A`: Select all visible entries in active tab.

---

## 5. High-Risk Areas & Mandatory Guardrails

### A. Destructive File Operations & Data Loss Risk
- **Never test destructive file operations (`delete`, `move`, `overwrite`) on real user directories or unisolated project folders.** Always use `tempfile::TempDir` in unit/integration tests and isolated scratch folders during manual testing.
- **Default to OS Trash / Recycle Bin** (e.g., via the `trash` crate) for standard `F8`/`Delete` actions. Require an explicit, separate confirmation flow for permanent deletion.
- **Conflict Resolution (`F5` / `F6`):** Never silently overwrite existing destination files. When a destination collision occurs, pause the worker task on a channel/condvar, emit `IoEvent::TaskConflict`, and wait for user choice (`Overwrite`, `Skip`, `Rename`, `OverwriteAll`, `SkipAll`, `CancelTask`).
- **Cross-device Moves (`F6`):** Remember `std::fs::rename` fails across filesystems/volumes (`EXDEV`). Implement fallback copy-then-verify-then-remove for cross-volume moves, and never delete the source if copying failed.

### B. Cross-Platform & Filesystem Edge Cases
- Keep paths as `PathBuf` internally; use `to_string_lossy()` only when formatting display strings so non-UTF-8 filenames on Unix never panic.
- Handle OS differences explicitly with `#[cfg(target_os = "...")]`:
  - **macOS:** `.app` bundles (directories that look like apps), dotfiles, native Trash, TCC protected folder errors (`~/Desktop`, `~/Documents`, external volumes).
  - **Windows:** Drive root enumeration (`C:\`, `D:\`), UNC/network paths, case-insensitive name collisions (`foo.txt` vs `FOO.TXT`).
  - **Linux:** Mount points, broken symlinks, case-sensitive filenames, XDG open behavior.
- Never abort an entire directory read when one entry fails `metadata()` (e.g., broken symlink or permission denied); record an entry-level warning/fallback metadata and display the rest of the directory.

### C. Verification Before Completing Any Task
- Run `cargo check`, `cargo test`, and `cargo clippy --all-targets` before finishing a milestone or feature.
- Report exact commands executed, test coverage added (especially for file ops and conflict logic), and any remaining platform edge cases.

---

## 6. Recommended Implementation Milestones
1. **Milestone 1 — Dual-Pane Skeleton & Virtual Table:** `eframe` window, CJK font setup, Left/Right `PaneState`, background `ReadDir` worker, virtualized `TableBuilder` list, sorting, and `Tab`/arrow/`Enter`/`Backspace` navigation.
2. **Milestone 2 — Core File Operations & Conflict Modal:** `F5` copy, `F6` move (including cross-volume fallback), `F7` mkdir, inline/modal rename, `F8` Trash delete, `Space` multi-select, progress bar, and `FileConflict` resolution modal.
3. **Milestone 3 — Multi-Tab, Quick Filter & Search:** Per-pane tab bar (`Ctrl/Cmd+T`, `Ctrl/Cmd+W`), instant filter bar, and background recursive search with jump-to-result.
4. **Milestone 4 — Live Directory Watch, Persistence & Polish:** Filesystem watcher (`notify` crate) for auto-refresh, saved pane paths/column widths, and cross-platform packaging checks.

---

## 7. Collaboration Rules for Antigravity
- Make small, focused, reviewable changes aligned with the current milestone; do not refactor unrelated modules unless requested.
- Keep `src/ui/` free of direct `std::fs` calls—route all filesystem I/O through `src/io/`.
- State assumptions clearly when requirements are ambiguous, and highlight any remaining cross-platform or edge-case risks in your summary.