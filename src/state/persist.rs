use crate::state::pane::{PaneState, SortColumn, SortOrder, TabLockMode, TabState};
use crate::state::{AppState, PaneSide};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const STATE_FILENAME: &str = "state.json";
const TEMP_STATE_FILENAME: &str = "state.json.tmp";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PersistedPaneSide {
    #[default]
    Left,
    Right,
}

impl From<PaneSide> for PersistedPaneSide {
    fn from(side: PaneSide) -> Self {
        match side {
            PaneSide::Left => Self::Left,
            PaneSide::Right => Self::Right,
        }
    }
}

impl From<PersistedPaneSide> for PaneSide {
    fn from(side: PersistedPaneSide) -> Self {
        match side {
            PersistedPaneSide::Left => Self::Left,
            PersistedPaneSide::Right => Self::Right,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PersistedSortColumn {
    #[default]
    Name,
    Extension,
    Size,
    Modified,
}

impl From<SortColumn> for PersistedSortColumn {
    fn from(col: SortColumn) -> Self {
        match col {
            SortColumn::Name => Self::Name,
            SortColumn::Extension => Self::Extension,
            SortColumn::Size => Self::Size,
            SortColumn::Modified => Self::Modified,
        }
    }
}

impl From<PersistedSortColumn> for SortColumn {
    fn from(col: PersistedSortColumn) -> Self {
        match col {
            PersistedSortColumn::Name => Self::Name,
            PersistedSortColumn::Extension => Self::Extension,
            PersistedSortColumn::Size => Self::Size,
            PersistedSortColumn::Modified => Self::Modified,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PersistedTabLockMode {
    #[default]
    Unlocked,
    Locked,
    LockedAllowChange,
}

impl From<TabLockMode> for PersistedTabLockMode {
    fn from(mode: TabLockMode) -> Self {
        match mode {
            TabLockMode::Unlocked => Self::Unlocked,
            TabLockMode::Locked => Self::Locked,
            TabLockMode::LockedAllowChange => Self::LockedAllowChange,
        }
    }
}

impl From<PersistedTabLockMode> for TabLockMode {
    fn from(mode: PersistedTabLockMode) -> Self {
        match mode {
            PersistedTabLockMode::Unlocked => Self::Unlocked,
            PersistedTabLockMode::Locked => Self::Locked,
            PersistedTabLockMode::LockedAllowChange => Self::LockedAllowChange,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedTab {
    pub path: PathBuf,
    pub sort_column: PersistedSortColumn,
    pub sort_ascending: bool,
    pub filter_text: String,
    pub show_hidden: bool,
    pub lock_mode: PersistedTabLockMode,
    pub locked_root: Option<PathBuf>,
}

impl Default for PersistedTab {
    fn default() -> Self {
        Self {
            path: PathBuf::from("/"),
            sort_column: PersistedSortColumn::Name,
            sort_ascending: true,
            filter_text: String::new(),
            show_hidden: false,
            lock_mode: PersistedTabLockMode::Unlocked,
            locked_root: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PersistedPane {
    pub tabs: Vec<PersistedTab>,
    pub active_tab: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnWidths {
    pub name: f32,
    pub size: f32,
    pub modified: f32,
}

impl Default for ColumnWidths {
    fn default() -> Self {
        Self {
            name: 260.0,
            size: 85.0,
            modified: 135.0,
        }
    }
}

impl ColumnWidths {
    pub fn clamped(self) -> Self {
        Self {
            name: self.name.clamp(120.0, 1200.0),
            size: self.size.clamp(50.0, 400.0),
            modified: self.modified.clamp(80.0, 500.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    ZhCn,
    EnUs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AccentColor {
    #[default]
    SystemBlue,
    LunaPurple,
}

pub const DEFAULT_FILE_LIST_FONT_SIZE: f32 = 14.0;
pub const MIN_FILE_LIST_FONT_SIZE: f32 = 11.0;
pub const MAX_FILE_LIST_FONT_SIZE: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub show_hidden_default: bool,
    pub confirm_trash: bool,
    pub watch_debounce_ms: u64,
    pub theme_mode: ThemeMode,
    pub accent_color: AccentColor,
    pub language: Language,
    pub sidebar_open: bool,
    pub file_list_font_size: f32,
    pub auto_silent_update: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_hidden_default: false,
            confirm_trash: true,
            watch_debounce_ms: 200,
            theme_mode: ThemeMode::Dark,
            accent_color: AccentColor::SystemBlue,
            language: Language::ZhCn,
            sidebar_open: true,
            file_list_font_size: DEFAULT_FILE_LIST_FONT_SIZE,
            auto_silent_update: true,
        }
    }
}

impl Preferences {
    pub fn clamped(self) -> Self {
        let font_size = if self.file_list_font_size.is_finite() {
            self.file_list_font_size
                .clamp(MIN_FILE_LIST_FONT_SIZE, MAX_FILE_LIST_FONT_SIZE)
        } else {
            DEFAULT_FILE_LIST_FONT_SIZE
        };
        Self {
            show_hidden_default: self.show_hidden_default,
            confirm_trash: self.confirm_trash,
            watch_debounce_ms: self.watch_debounce_ms.clamp(50, 2000),
            theme_mode: self.theme_mode,
            accent_color: self.accent_color,
            language: self.language,
            sidebar_open: self.sidebar_open,
            file_list_font_size: font_size,
            auto_silent_update: self.auto_silent_update,
        }
    }
}

/// Configurable parameters for the 4 built-in preview & media modules
/// (Image/EXIF, Markdown/Text, Audio, Video).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewSettings {
    // Module 1: Image browsing & EXIF
    pub image_enabled: bool,
    pub image_show_exif: bool,
    pub image_exif_auto_orient: bool,
    pub image_auto_play_anim: bool,
    pub image_max_dimension: u32,
    pub image_max_mb: u32,

    // Module 2: Markdown & Text rendering
    pub markdown_enabled: bool,
    pub markdown_default_rendered: bool,
    pub text_max_kb: u32,
    pub text_max_lines: u32,

    // Module 3: Audio metadata & cover art
    pub audio_enabled: bool,
    pub audio_show_cover: bool,
    pub audio_cover_max_dimension: u32,

    // Module 4: Video metadata & fast playback
    pub video_enabled: bool,
    pub video_extract_poster: bool,
    pub video_auto_play: bool,
    pub video_max_dimension: u32,
    pub video_target_fps: u32,
    pub ffmpeg_custom_dir: String,

    // Module 5: PDF preview
    pub pdf_enabled: bool,
    pub pdf_max_dimension: u32,

    // Module 6: Archive preview
    pub archive_enabled: bool,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            image_enabled: true,
            image_show_exif: true,
            image_exif_auto_orient: true,
            image_auto_play_anim: true,
            image_max_dimension: 2_048,
            image_max_mb: 25,

            markdown_enabled: true,
            markdown_default_rendered: true,
            text_max_kb: 256,
            text_max_lines: 2_000,

            audio_enabled: true,
            audio_show_cover: true,
            audio_cover_max_dimension: 512,

            video_enabled: true,
            video_extract_poster: true,
            video_auto_play: false,
            video_max_dimension: 640,
            video_target_fps: 20,
            ffmpeg_custom_dir: String::new(),

            pdf_enabled: true,
            pdf_max_dimension: 1_600,

            archive_enabled: true,
        }
    }
}

impl PreviewSettings {
    pub fn clamped(self) -> Self {
        Self {
            image_enabled: self.image_enabled,
            image_show_exif: self.image_show_exif,
            image_exif_auto_orient: self.image_exif_auto_orient,
            image_auto_play_anim: self.image_auto_play_anim,
            image_max_dimension: self.image_max_dimension.clamp(512, 4_096),
            image_max_mb: self.image_max_mb.clamp(2, 100),

            markdown_enabled: self.markdown_enabled,
            markdown_default_rendered: self.markdown_default_rendered,
            text_max_kb: self.text_max_kb.clamp(32, 2_048),
            text_max_lines: self.text_max_lines.clamp(200, 10_000),

            audio_enabled: self.audio_enabled,
            audio_show_cover: self.audio_show_cover,
            audio_cover_max_dimension: self.audio_cover_max_dimension.clamp(128, 1_024),

            video_enabled: self.video_enabled,
            video_extract_poster: self.video_extract_poster,
            video_auto_play: self.video_auto_play,
            video_max_dimension: self.video_max_dimension.clamp(320, 1_280),
            video_target_fps: self.video_target_fps.clamp(8, 30),
            ffmpeg_custom_dir: self.ffmpeg_custom_dir.trim().to_string(),

            pdf_enabled: self.pdf_enabled,
            pdf_max_dimension: self.pdf_max_dimension.clamp(512, 2_048),

            archive_enabled: self.archive_enabled,
        }
    }

    pub fn text_max_bytes(&self) -> usize {
        (self.text_max_kb.clamp(32, 2_048) as usize) * 1024
    }

    pub fn image_max_bytes(&self) -> u64 {
        (self.image_max_mb.clamp(2, 100) as u64) * 1024 * 1024
    }
}

/// Serializable sidebar favorite entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedFavorite {
    pub label: String,
    #[serde(default)]
    pub badge: String,
    pub path: PathBuf,
}

/// Serializable snapshot of persistent application state (excludes transient session state).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedAppState {
    pub schema_version: u32,
    pub active_side: PersistedPaneSide,
    pub left_pane: PersistedPane,
    pub right_pane: PersistedPane,
    pub column_widths: ColumnWidths,
    pub preferences: Preferences,
    pub preview_settings: PreviewSettings,
    #[serde(default)]
    pub update_mirror: String,
    pub favorites: Option<Vec<PersistedFavorite>>,
    pub quick_apps: Vec<PersistedFavorite>,
}

impl Default for PersistedAppState {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            active_side: PersistedPaneSide::Left,
            left_pane: PersistedPane::default(),
            right_pane: PersistedPane::default(),
            column_widths: ColumnWidths::default(),
            preferences: Preferences::default(),
            preview_settings: PreviewSettings::default(),
            update_mirror: String::new(),
            favorites: None,
            quick_apps: Vec::new(),
        }
    }
}

/// Returns the cross-platform configuration directory for Luna Commander.
pub fn default_config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "lunacommander", "LunaCommander")
        .map(|dirs| dirs.config_dir().to_path_buf())
}

/// Resolves `path` to an existing directory, walking up ancestors or falling back to `fallback_dir`.
pub fn resolve_valid_dir(path: &Path, fallback_dir: &Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    for ancestor in path.ancestors().skip(1) {
        if !ancestor.as_os_str().is_empty() && ancestor.is_dir() {
            return ancestor.to_path_buf();
        }
    }
    fallback_dir.to_path_buf()
}

/// Loads `state.json` from `config_dir`, safely falling back to defaults on missing/corrupt files.
pub fn load_state_from_dir(
    config_dir: &Path,
    fallback_left: &Path,
    fallback_right: &Path,
) -> (PersistedAppState, Option<String>) {
    let path = config_dir.join(STATE_FILENAME);
    let raw = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut state = PersistedAppState::default();
            sanitize_state(&mut state, fallback_left, fallback_right);
            return (state, None);
        }
        Err(err) => {
            let mut state = PersistedAppState::default();
            sanitize_state(&mut state, fallback_left, fallback_right);
            return (
                state,
                Some(format!("Failed to read config '{}': {err}", path.display())),
            );
        }
    };

    match serde_json::from_str::<PersistedAppState>(&raw) {
        Ok(mut state) => {
            sanitize_state(&mut state, fallback_left, fallback_right);
            (state, None)
        }
        Err(err) => {
            let mut state = PersistedAppState::default();
            sanitize_state(&mut state, fallback_left, fallback_right);
            (
                state,
                Some(format!(
                    "Corrupt config '{}' ({err}); using defaults.",
                    path.display()
                )),
            )
        }
    }
}

/// Sanitizes loaded state: enforces >= 1 tab per pane, valid `active_tab`, valid dirs, and clamped widths.
pub fn sanitize_state(
    state: &mut PersistedAppState,
    fallback_left: &Path,
    fallback_right: &Path,
) {
    state.schema_version = CURRENT_SCHEMA_VERSION;
    state.column_widths = state.column_widths.clamped();
    state.preferences = state.preferences.clamped();
    state.preview_settings = state.preview_settings.clone().clamped();
    state.update_mirror = state.update_mirror.trim().to_string();

    sanitize_pane(&mut state.left_pane, fallback_left);
    sanitize_pane(&mut state.right_pane, fallback_right);
}

fn sanitize_pane(pane: &mut PersistedPane, fallback_dir: &Path) {
    if pane.tabs.is_empty() {
        pane.tabs.push(PersistedTab {
            path: fallback_dir.to_path_buf(),
            ..Default::default()
        });
    } else {
        for tab in &mut pane.tabs {
            tab.path = resolve_valid_dir(&tab.path, fallback_dir);
            tab.locked_root = tab
                .locked_root
                .take()
                .map(|r| resolve_valid_dir(&r, fallback_dir));
        }
    }
    if pane.active_tab >= pane.tabs.len() {
        pane.active_tab = pane.tabs.len() - 1;
    }
}

/// Atomically writes `state.json` inside `config_dir` via a sibling temp file,
/// `flush` + `sync_all`, and `rename`. Cleans up temp file on failure.
pub fn save_state_to_dir(config_dir: &Path, state: &PersistedAppState) -> Result<(), String> {
    std::fs::create_dir_all(config_dir)
        .map_err(|e| format!("Failed to create config dir '{}': {e}", config_dir.display()))?;

    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("Failed to serialize app state: {e}"))?;

    let tmp_path = config_dir.join(TEMP_STATE_FILENAME);
    let final_path = config_dir.join(STATE_FILENAME);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp_path, &final_path)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to save config '{}': {err}",
            final_path.display()
        ));
    }

    Ok(())
}

/// Captures a `PersistedAppState` snapshot from live `AppState`.
pub fn snapshot_from_app_state(state: &AppState) -> PersistedAppState {
    PersistedAppState {
        schema_version: CURRENT_SCHEMA_VERSION,
        active_side: state.active_side.into(),
        left_pane: snapshot_pane(&state.left_pane),
        right_pane: snapshot_pane(&state.right_pane),
        column_widths: state.column_widths.clamped(),
        preferences: state.preferences.clamped(),
        preview_settings: state.preview_settings.clone().clamped(),
        update_mirror: state.update_mirror_input.trim().to_string(),
        favorites: if state.sidebar.favorites_customized {
            Some(
                state
                    .sidebar
                    .sections
                    .favorites
                    .iter()
                    .map(|f| PersistedFavorite {
                        label: f.label.clone(),
                        badge: f.badge.clone(),
                        path: f.path.clone(),
                    })
                    .collect(),
            )
        } else {
            None
        },
        quick_apps: state
            .sidebar
            .quick_apps
            .iter()
            .map(|a| PersistedFavorite {
                label: a.label.clone(),
                badge: a.badge.clone(),
                path: a.path.clone(),
            })
            .collect(),
    }
}

fn snapshot_pane(pane: &PaneState) -> PersistedPane {
    PersistedPane {
        tabs: pane
            .tabs
            .iter()
            .map(|t| PersistedTab {
                path: t.current_path.clone(),
                sort_column: t.sort_order.column.into(),
                sort_ascending: t.sort_order.ascending,
                filter_text: t.filter_text.clone(),
                show_hidden: t.show_hidden,
                lock_mode: t.lock_mode.into(),
                locked_root: t.locked_root.clone(),
            })
            .collect(),
        active_tab: pane.active_tab,
    }
}

/// Restores live `PaneState` tabs from a `PersistedPane` snapshot.
pub fn build_pane_from_persisted(persisted: &PersistedPane, start_tab_id: &mut u64) -> PaneState {
    let mut tabs = Vec::with_capacity(persisted.tabs.len().max(1));
    for pt in &persisted.tabs {
        let id = *start_tab_id;
        *start_tab_id += 1;
        let mut tab = TabState::new(id, pt.path.clone());
        tab.sort_order = SortOrder {
            column: pt.sort_column.into(),
            ascending: pt.sort_ascending,
        };
        tab.filter_text = pt.filter_text.clone();
        tab.show_hidden = pt.show_hidden;
        tab.lock_mode = pt.lock_mode.into();
        tab.locked_root = pt.locked_root.clone();
        tabs.push(tab);
    }
    let active_tab = persisted.active_tab.min(tabs.len().saturating_sub(1));
    PaneState { tabs, active_tab }
}

/// Debounces frequent state mutations before triggering background disk writes.
pub struct PersistenceDebouncer {
    window: Duration,
    dirty: bool,
    last_dirty_at: Option<Instant>,
}

impl PersistenceDebouncer {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            dirty: false,
            last_dirty_at: None,
        }
    }

    pub fn mark_dirty(&mut self, now: Instant) {
        self.dirty = true;
        self.last_dirty_at = Some(now);
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn take_if_ready(&mut self, now: Instant) -> bool {
        if self.dirty
            && let Some(t) = self.last_dirty_at
            && now.duration_since(t) >= self.window
        {
            self.dirty = false;
            self.last_dirty_at = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn roundtrip_serialization_preserves_tabs_widths_and_preferences() {
        let dir = TempDir::new().expect("tempdir");
        let left_dir = dir.path().join("left");
        let right_dir = dir.path().join("right");
        fs::create_dir_all(&left_dir).unwrap();
        fs::create_dir_all(&right_dir).unwrap();

        let state = PersistedAppState {
            schema_version: CURRENT_SCHEMA_VERSION,
            active_side: PersistedPaneSide::Right,
            left_pane: PersistedPane {
                tabs: vec![
                    PersistedTab {
                        path: left_dir.clone(),
                        sort_column: PersistedSortColumn::Size,
                        sort_ascending: false,
                        filter_text: ".rs".to_string(),
                        show_hidden: true,
                        ..Default::default()
                    },
                    PersistedTab {
                        path: right_dir.clone(),
                        ..Default::default()
                    },
                ],
                active_tab: 1,
            },
            right_pane: PersistedPane {
                tabs: vec![PersistedTab {
                    path: right_dir.clone(),
                    ..Default::default()
                }],
                active_tab: 0,
            },
            column_widths: ColumnWidths {
                name: 320.0,
                size: 100.0,
                modified: 160.0,
            },
            preferences: Preferences {
                show_hidden_default: true,
                confirm_trash: false,
                watch_debounce_ms: 250,
                theme_mode: ThemeMode::Light,
                accent_color: AccentColor::LunaPurple,
                language: Language::EnUs,
                sidebar_open: false,
                file_list_font_size: 16.0,
                auto_silent_update: false,
            },
            preview_settings: PreviewSettings {
                video_target_fps: 24,
                image_max_dimension: 4096,
                markdown_default_rendered: false,
                ..Default::default()
            },
            update_mirror: "https://ghfast.top".to_string(),
            favorites: None,
            quick_apps: Vec::new(),
        };

        save_state_to_dir(dir.path(), &state).expect("save_state_to_dir");
        let (loaded, warn) = load_state_from_dir(dir.path(), &left_dir, &right_dir);
        assert!(warn.is_none());
        assert_eq!(loaded, state);
        assert!(!dir.path().join(TEMP_STATE_FILENAME).exists());
    }

    #[test]
    fn corrupt_json_and_missing_fields_fallback_safely() {
        let dir = TempDir::new().expect("tempdir");
        let fb_left = dir.path().join("fb_left");
        let fb_right = dir.path().join("fb_right");
        fs::create_dir_all(&fb_left).unwrap();
        fs::create_dir_all(&fb_right).unwrap();

        // Corrupt JSON
        fs::write(dir.path().join(STATE_FILENAME), b"{ not valid json").unwrap();
        let (loaded, warn) = load_state_from_dir(dir.path(), &fb_left, &fb_right);
        assert!(warn.is_some());
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(loaded.left_pane.tabs.len(), 1);
        assert_eq!(loaded.right_pane.tabs.len(), 1);

        // Partial JSON with missing fields
        fs::write(
            dir.path().join(STATE_FILENAME),
            br#"{"active_side":"Right"}"#,
        )
        .unwrap();
        let (partial, warn2) = load_state_from_dir(dir.path(), &fb_left, &fb_right);
        assert!(warn2.is_none());
        assert_eq!(partial.active_side, PersistedPaneSide::Right);
        assert_eq!(partial.left_pane.tabs.len(), 1);
        assert_eq!(partial.column_widths, ColumnWidths::default());
        assert_eq!(partial.preferences.accent_color, AccentColor::SystemBlue);
    }

    #[test]
    fn missing_or_non_dir_paths_and_oob_active_tab_fallback_cleanly() {
        let dir = TempDir::new().expect("tempdir");
        let existing = dir.path().join("existing");
        let fallback = dir.path().join("fallback");
        let file_not_dir = dir.path().join("a_file.txt");
        fs::create_dir_all(&existing).unwrap();
        fs::create_dir_all(&fallback).unwrap();
        fs::write(&file_not_dir, b"hi").unwrap();

        let mut state = PersistedAppState {
            left_pane: PersistedPane {
                tabs: vec![
                    PersistedTab {
                        path: existing.join("deleted_subdir"),
                        ..Default::default()
                    },
                    PersistedTab {
                        path: file_not_dir,
                        ..Default::default()
                    },
                ],
                active_tab: 99,
            },
            right_pane: PersistedPane {
                tabs: vec![],
                active_tab: 5,
            },
            ..Default::default()
        };

        sanitize_state(&mut state, &fallback, &fallback);
        assert_eq!(state.left_pane.tabs[0].path, existing);
        assert_eq!(state.left_pane.tabs[1].path, dir.path());
        assert_eq!(state.left_pane.active_tab, 1);
        assert_eq!(state.right_pane.tabs.len(), 1);
        assert_eq!(state.right_pane.tabs[0].path, fallback);
        assert_eq!(state.right_pane.active_tab, 0);
    }

    #[test]
    fn custom_favorites_add_dedup_remove_and_roundtrip_persist() {
        let dir = TempDir::new().unwrap();
        let custom = dir.path().join("Projects");
        fs::create_dir_all(&custom).unwrap();

        let mut app = AppState::new(dir.path().to_path_buf(), dir.path().to_path_buf());
        assert!(!app.sidebar.favorites_customized);
        assert!(app.sidebar.add_favorite("Projects".to_string(), custom.clone()));
        assert!(!app.sidebar.add_favorite("Projects".to_string(), custom.clone()));
        assert!(app.sidebar.favorites_customized);

        let first_fav = app.sidebar.sections.favorites[0].path.clone();
        assert!(app.sidebar.remove_favorite(&first_fav));
        assert!(!app.sidebar.remove_favorite(&first_fav));

        let snap = snapshot_from_app_state(&app);
        save_state_to_dir(dir.path(), &snap).unwrap();
        let (loaded, warn) = load_state_from_dir(dir.path(), dir.path(), dir.path());
        assert!(warn.is_none());

        let restored = AppState::from_persisted(&loaded, None);
        assert!(restored.sidebar.favorites_customized);
        assert!(restored
            .sidebar
            .sections
            .favorites
            .iter()
            .any(|f| f.path == custom));
        assert!(!restored
            .sidebar
            .sections
            .favorites
            .iter()
            .any(|f| f.path == first_fav));
    }

    #[test]
    fn atomic_write_preserves_existing_file_on_error() {
        let dir = TempDir::new().expect("tempdir");
        let file_as_dir = dir.path().join("not_a_dir");
        fs::write(&file_as_dir, b"blocker").unwrap();

        // Attempting to save into a path where config_dir is a regular file must fail
        let err = save_state_to_dir(&file_as_dir, &PersistedAppState::default())
            .expect_err("saving when config_dir is a file should fail");
        assert!(err.contains("Failed to create config dir"));
        assert_eq!(fs::read(&file_as_dir).unwrap(), b"blocker");
    }

    #[test]
    fn debouncer_coalesces_rapid_changes() {
        let mut debouncer = PersistenceDebouncer::new(Duration::from_millis(400));
        let t0 = Instant::now();

        debouncer.mark_dirty(t0);
        debouncer.mark_dirty(t0 + Duration::from_millis(150));
        debouncer.mark_dirty(t0 + Duration::from_millis(300));

        assert!(debouncer.is_dirty());
        assert!(!debouncer.take_if_ready(t0 + Duration::from_millis(500)));
        assert!(debouncer.take_if_ready(t0 + Duration::from_millis(700)));
        assert!(!debouncer.is_dirty());
    }

    #[test]
    fn accent_color_persistence_and_legacy_fallback() {
        let dir = TempDir::new().expect("tempdir");
        let pane_dir = dir.path().join("pane");
        fs::create_dir_all(&pane_dir).unwrap();

        let mut app = AppState::new(pane_dir.clone(), pane_dir.clone());
        let mut debouncer = PersistenceDebouncer::new(Duration::from_millis(400));
        assert_eq!(app.preferences.accent_color, AccentColor::SystemBlue);

        app.preferences.theme_mode = ThemeMode::Light;
        app.preferences.accent_color = AccentColor::LunaPurple;
        debouncer.mark_dirty(Instant::now());
        assert!(debouncer.is_dirty());

        let snap = snapshot_from_app_state(&app);
        save_state_to_dir(dir.path(), &snap).expect("save");
        let (loaded, warn) = load_state_from_dir(dir.path(), &pane_dir, &pane_dir);
        assert!(warn.is_none());
        assert_eq!(loaded.preferences.theme_mode, ThemeMode::Light);
        assert_eq!(loaded.preferences.accent_color, AccentColor::LunaPurple);

        // Legacy JSON missing accent_color falls back cleanly to SystemBlue
        fs::write(
            dir.path().join(STATE_FILENAME),
            br#"{"preferences":{"theme_mode":"Dark"}}"#,
        )
        .unwrap();
        let (legacy, warn2) = load_state_from_dir(dir.path(), &pane_dir, &pane_dir);
        assert!(warn2.is_none());
        assert_eq!(legacy.preferences.accent_color, AccentColor::SystemBlue);
    }

    #[test]
    fn quick_apps_add_remove_and_roundtrip_persist() {
        use crate::state::{is_app_launch_candidate, DragItemPreview};

        let dir = TempDir::new().unwrap();
        let app_bundle = dir.path().join("Safari.app");
        let exe_file = dir.path().join("tool.exe");
        let plain_dir = dir.path().join("Docs");

        assert!(is_app_launch_candidate(&DragItemPreview {
            path: app_bundle.clone(),
            name: "Safari.app".to_string(),
            is_dir: true,
            origin_pos: [0.0, 0.0],
        }));
        assert!(is_app_launch_candidate(&DragItemPreview {
            path: exe_file.clone(),
            name: "tool.exe".to_string(),
            is_dir: false,
            origin_pos: [0.0, 0.0],
        }));
        assert!(!is_app_launch_candidate(&DragItemPreview {
            path: plain_dir,
            name: "Docs".to_string(),
            is_dir: true,
            origin_pos: [0.0, 0.0],
        }));

        let mut app = AppState::new(dir.path().to_path_buf(), dir.path().to_path_buf());
        assert!(app.sidebar.add_quick_app("Safari.app".to_string(), app_bundle.clone()));
        assert!(!app.sidebar.add_quick_app("Safari.app".to_string(), app_bundle.clone()));
        assert!(app.sidebar.add_quick_app("tool.exe".to_string(), exe_file.clone()));
        assert_eq!(app.sidebar.quick_apps[0].label, "Safari");

        let snap = snapshot_from_app_state(&app);
        save_state_to_dir(dir.path(), &snap).unwrap();
        let (loaded, warn) = load_state_from_dir(dir.path(), dir.path(), dir.path());
        assert!(warn.is_none());

        let mut restored = AppState::from_persisted(&loaded, None);
        assert_eq!(restored.sidebar.quick_apps.len(), 2);
        assert!(restored.sidebar.remove_quick_app(&app_bundle));
        assert_eq!(restored.sidebar.quick_apps.len(), 1);
        assert_eq!(restored.sidebar.quick_apps[0].path, exe_file);
    }
}
