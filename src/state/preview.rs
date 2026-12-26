use crate::io::preview::{
    DEFAULT_VIDEO_PREVIEW_MAX_WIDTH, PreviewContent, VideoFrameSlot, VideoPlaybackParams,
};
use crate::state::persist::PreviewSettings;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(100);
pub const MIN_IMAGE_ZOOM: f32 = 0.05;
pub const MAX_IMAGE_ZOOM: f32 = 16.0;

/// Zoom mode for the built-in image preview viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageZoomMode {
    FitToView,
    ActualSize1x,
    Custom,
}

/// In-flight drag payload for dragging an entry out of the archive preview panel into a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePreviewDrag {
    pub archive_path: PathBuf,
    pub inner_dir: String,
    pub inner_path: String,
    pub display_name: String,
}

/// Interactive zoom & pan state for the built-in image preview canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageViewportState {
    pub mode: ImageZoomMode,
    pub zoom: f32,
    pub pan: egui::Vec2,
}

impl Default for ImageViewportState {
    fn default() -> Self {
        Self {
            mode: ImageZoomMode::FitToView,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
        }
    }
}

impl ImageViewportState {
    /// Resets viewport back to FitToView with zero pan.
    pub fn reset(&mut self) {
        self.mode = ImageZoomMode::FitToView;
        self.zoom = 1.0;
        self.pan = egui::Vec2::ZERO;
    }

    /// Computes the zoom factor that fits `image_size` inside `viewport_size` without upscaling past 1x.
    pub fn fit_zoom(image_size: egui::Vec2, viewport_size: egui::Vec2) -> f32 {
        if !image_size.x.is_finite()
            || !image_size.y.is_finite()
            || !viewport_size.x.is_finite()
            || !viewport_size.y.is_finite()
            || image_size.x <= 0.0
            || image_size.y <= 0.0
            || viewport_size.x <= 0.0
            || viewport_size.y <= 0.0
        {
            return 1.0;
        }
        (viewport_size.x / image_size.x)
            .min(viewport_size.y / image_size.y)
            .min(1.0)
            .clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM)
    }

    /// Returns the effective clamped zoom factor for the current mode.
    pub fn effective_zoom(&self, image_size: egui::Vec2, viewport_size: egui::Vec2) -> f32 {
        match self.mode {
            ImageZoomMode::FitToView => Self::fit_zoom(image_size, viewport_size),
            ImageZoomMode::ActualSize1x => 1.0,
            ImageZoomMode::Custom => {
                if self.zoom.is_finite() {
                    self.zoom.clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM)
                } else {
                    1.0
                }
            }
        }
    }

    /// Switches to FitToView and clears pan.
    pub fn set_fit_to_view(&mut self) {
        self.mode = ImageZoomMode::FitToView;
        self.pan = egui::Vec2::ZERO;
    }

    /// Switches to 1:1 actual pixel size and clears pan.
    pub fn set_actual_size(&mut self) {
        self.mode = ImageZoomMode::ActualSize1x;
        self.zoom = 1.0;
        self.pan = egui::Vec2::ZERO;
    }

    /// Toggles between 1:1 actual pixel size and FitToView.
    pub fn toggle_fit_or_1x(&mut self) {
        if self.mode == ImageZoomMode::ActualSize1x {
            self.set_fit_to_view();
        } else {
            self.set_actual_size();
        }
    }

    /// Accumulates drag delta into `pan` and enters `Custom` mode.
    pub fn pan_by(&mut self, delta: egui::Vec2, image_size: egui::Vec2, viewport_size: egui::Vec2) {
        if !delta.x.is_finite() || !delta.y.is_finite() || delta == egui::Vec2::ZERO {
            return;
        }
        if self.mode != ImageZoomMode::Custom {
            self.zoom = self.effective_zoom(image_size, viewport_size);
            self.mode = ImageZoomMode::Custom;
        }
        self.pan += delta;
    }

    /// Zooms by `factor` anchored at `pointer_rel_center` (pointer position minus viewport center).
    pub fn zoom_around_pointer(
        &mut self,
        factor: f32,
        pointer_rel_center: egui::Vec2,
        image_size: egui::Vec2,
        viewport_size: egui::Vec2,
    ) {
        if !factor.is_finite()
            || factor <= 0.0
            || !pointer_rel_center.x.is_finite()
            || !pointer_rel_center.y.is_finite()
        {
            return;
        }
        let old_zoom = self.effective_zoom(image_size, viewport_size);
        let new_zoom = (old_zoom * factor).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
        let ratio = new_zoom / old_zoom;
        self.pan = pointer_rel_center - (pointer_rel_center - self.pan) * ratio;
        self.zoom = new_zoom;
        self.mode = ImageZoomMode::Custom;
    }
}

/// Interactive streaming state for the built-in `ffmpeg` video preview player.
pub struct VideoPlaybackState {
    pub active_session_id: u64,
    next_session_id: u64,
    pub is_playing: bool,
    pub position_ms: u64,
    pub seek_dragging_ms: Option<u64>,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub frame_slot: VideoFrameSlot,
    pub stream_texture: Option<(u64, [usize; 2], egui::TextureHandle)>,
    pub last_error: Option<String>,
}

impl Default for VideoPlaybackState {
    fn default() -> Self {
        Self {
            active_session_id: 0,
            next_session_id: 1,
            is_playing: false,
            position_ms: 0,
            seek_dragging_ms: None,
            cancel_flag: None,
            frame_slot: Arc::new(Mutex::new(None)),
            stream_texture: None,
            last_error: None,
        }
    }
}

impl VideoPlaybackState {
    /// Signals the background `ffmpeg` worker to stop without resetting timeline position.
    pub fn stop_active_stream(&mut self) {
        if let Some(flag) = self.cancel_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.is_playing = false;
    }

    /// Stops any active stream and clears timeline position and cached frame textures.
    pub fn reset(&mut self) {
        self.stop_active_stream();
        self.active_session_id = 0;
        self.position_ms = 0;
        self.seek_dragging_ms = None;
        self.stream_texture = None;
        self.last_error = None;
        if let Ok(mut slot) = self.frame_slot.lock() {
            *slot = None;
        }
    }
}

impl Drop for VideoPlaybackState {
    fn drop(&mut self) {
        self.stop_active_stream();
    }
}

/// State for the optional Quick View / Preview panel.
pub struct PreviewState {
    pub is_open: bool,
    pub detached: bool,
    pub active_request_id: u64,
    next_request_id: u64,
    pub current_path: Option<PathBuf>,
    pub pending_path: Option<PathBuf>,
    pending_since: Option<Instant>,
    debounce: Duration,
    pub is_loading: bool,
    pub show_line_numbers: bool,
    pub markdown_raw_mode: bool,
    pub content: PreviewContent,
    pub image_texture: Option<(u64, egui::TextureHandle)>,
    pub anim_textures: Option<(u64, Vec<egui::TextureHandle>)>,
    pub anim_frame_idx: usize,
    pub anim_last_tick: Option<Instant>,
    pub anim_paused: bool,
    pub image_lightbox: bool,
    pub image_viewport: ImageViewportState,
    pub video_playback: VideoPlaybackState,
    pub archive_drag: Option<ArchivePreviewDrag>,
    pub commonmark_cache: egui_commonmark::CommonMarkCache,
}

impl Default for PreviewState {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewState {
    pub fn new() -> Self {
        Self {
            is_open: false,
            detached: false,
            active_request_id: 0,
            next_request_id: 1,
            current_path: None,
            pending_path: None,
            pending_since: None,
            debounce: PREVIEW_DEBOUNCE,
            is_loading: false,
            show_line_numbers: true,
            markdown_raw_mode: false,
            content: PreviewContent::Empty,
            image_texture: None,
            anim_textures: None,
            anim_frame_idx: 0,
            anim_last_tick: None,
            anim_paused: false,
            image_lightbox: false,
            image_viewport: ImageViewportState::default(),
            video_playback: VideoPlaybackState::default(),
            archive_drag: None,
            commonmark_cache: egui_commonmark::CommonMarkCache::default(),
        }
    }

    /// Opens or closes the preview panel. Closing clears cached content to free memory.
    pub fn set_open(&mut self, open: bool) {
        self.is_open = open;
        if !open {
            self.detached = false;
            self.current_path = None;
            self.pending_path = None;
            self.pending_since = None;
            self.is_loading = false;
            self.content = PreviewContent::Empty;
            self.image_texture = None;
            self.anim_textures = None;
            self.anim_frame_idx = 0;
            self.anim_last_tick = None;
            self.anim_paused = false;
            self.image_lightbox = false;
            self.image_viewport.reset();
            self.video_playback.reset();
            self.archive_drag = None;
            self.commonmark_cache = egui_commonmark::CommonMarkCache::default();
        }
    }

    /// Notifies preview state of the active pane's current cursor path.
    pub fn on_cursor_path(&mut self, path: Option<PathBuf>, now: Instant) {
        if !self.is_open {
            return;
        }
        match path {
            None => {
                self.pending_path = None;
                self.pending_since = None;
                self.current_path = None;
                self.is_loading = false;
                self.content = PreviewContent::Empty;
                self.image_texture = None;
                self.image_viewport.reset();
                self.video_playback.reset();
            }
            Some(p) => {
                if self.current_path.as_ref() == Some(&p) && self.pending_path.is_none() {
                    return;
                }
                if self.pending_path.as_ref() != Some(&p) {
                    self.pending_path = Some(p);
                    self.pending_since = Some(now);
                }
            }
        }
    }

    /// Returns `true` if a debounced cursor preview request is waiting to fire.
    pub fn has_pending_debounce(&self) -> bool {
        self.is_open && self.pending_since.is_some()
    }

    /// Returns `(request_id, path)` when the cursor debounce window has elapsed.
    pub fn take_ready_request(&mut self, now: Instant) -> Option<(u64, PathBuf)> {
        if !self.is_open {
            return None;
        }
        let since = self.pending_since?;
        if now.duration_since(since) < self.debounce {
            return None;
        }
        let path = self.pending_path.take()?;
        self.pending_since = None;

        let id = self.next_request_id;
        self.next_request_id += 1;
        self.active_request_id = id;
        self.current_path = Some(path.clone());
        self.is_loading = true;
        self.video_playback.reset();
        Some((id, path))
    }

    /// Immediately allocates a new preview request for `path` bypassing cursor debounce
    /// (used for explicit Prev/Next image navigation and live settings reload).
    pub fn request_immediate(&mut self, path: PathBuf) -> Option<(u64, PathBuf)> {
        if !self.is_open {
            return None;
        }
        self.pending_path = None;
        self.pending_since = None;
        let id = self.next_request_id;
        self.next_request_id += 1;
        self.active_request_id = id;
        self.current_path = Some(path.clone());
        self.is_loading = true;
        self.video_playback.reset();
        Some((id, path))
    }

    /// Allocates a new preview request for rendering a specific 1-based page of the current PDF.
    pub fn request_pdf_page(&mut self, page: usize) -> Option<(u64, PathBuf, usize)> {
        if !self.is_open {
            return None;
        }
        let path = self.current_path.clone()?;
        let id = self.next_request_id;
        self.next_request_id += 1;
        self.active_request_id = id;
        self.is_loading = true;
        Some((id, path, page.max(1)))
    }

    /// Allocates a new preview request for browsing a subdirectory inside the current archive.
    pub fn request_archive_dir(&mut self, inner_dir: String) -> Option<(u64, PathBuf, String)> {
        if !self.is_open {
            return None;
        }
        let path = self.current_path.clone()?;
        let id = self.next_request_id;
        self.next_request_id += 1;
        self.active_request_id = id;
        self.is_loading = true;
        self.archive_drag = None;
        Some((id, path, inner_dir))
    }

    /// Forces an immediate reload of `current_path` (or `pending_path`) when preview settings change.
    pub fn force_reload_current(&mut self) -> Option<(u64, PathBuf)> {
        if !self.is_open {
            return None;
        }
        let target = self
            .pending_path
            .take()
            .or_else(|| self.current_path.clone())?;
        self.request_immediate(target)
    }

    /// Applies a loaded preview using default `PreviewSettings`.
    #[cfg(test)]
    pub fn apply_loaded(
        &mut self,
        request_id: u64,
        path: PathBuf,
        content: PreviewContent,
    ) -> bool {
        self.apply_loaded_with_settings(request_id, path, content, &PreviewSettings::default())
    }

    /// Applies a loaded preview only if `request_id` and `path` match the latest active request.
    /// Returns `true` if applied, `false` if stale and discarded.
    pub fn apply_loaded_with_settings(
        &mut self,
        request_id: u64,
        path: PathBuf,
        content: PreviewContent,
        settings: &PreviewSettings,
    ) -> bool {
        if !self.is_open
            || request_id != self.active_request_id
            || self.current_path.as_ref() != Some(&path)
        {
            return false;
        }
        self.content = content;
        self.image_texture = None;
        self.anim_textures = None;
        self.anim_frame_idx = 0;
        self.anim_last_tick = None;
        self.anim_paused = !settings.image_auto_play_anim;
        if !matches!(self.content, PreviewContent::Image { .. }) {
            self.image_lightbox = false;
        }
        self.image_viewport.reset();
        self.video_playback.reset();
        self.is_loading = false;
        true
    }

    /// Starts (or seeks & restarts) a background video playback session using default settings.
    #[cfg(test)]
    pub fn start_video_session(
        &mut self,
        start_ms: u64,
    ) -> Option<(VideoPlaybackParams, Arc<AtomicBool>, VideoFrameSlot)> {
        self.start_video_session_with_settings(start_ms, &PreviewSettings::default())
    }

    /// Starts (or seeks & restarts) a background video playback session from `start_ms`.
    pub fn start_video_session_with_settings(
        &mut self,
        start_ms: u64,
        settings: &PreviewSettings,
    ) -> Option<(VideoPlaybackParams, Arc<AtomicBool>, VideoFrameSlot)> {
        let path = self.current_path.clone()?;
        let PreviewContent::Video {
            ffmpeg_available,
            ref metadata,
            ref poster,
            ..
        } = self.content
        else {
            return None;
        };
        if !ffmpeg_available {
            return None;
        }

        self.video_playback.stop_active_stream();
        if let Ok(mut slot) = self.video_playback.frame_slot.lock() {
            *slot = None;
        }

        let clamped_start = match metadata.duration_ms {
            Some(dur) if dur > 0 && start_ms >= dur => 0,
            _ => start_ms,
        };

        let session_id = self.video_playback.next_session_id;
        self.video_playback.next_session_id += 1;
        self.video_playback.active_session_id = session_id;
        self.video_playback.is_playing = true;
        self.video_playback.position_ms = clamped_start;
        self.video_playback.last_error = None;

        let (src_width, src_height) = match (metadata.width, metadata.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => {
                // If poster was auto-rotated by ffmpeg and disagrees on landscape/portrait orientation, trust poster.
                if let Some(p) = poster
                    && p.width > 0
                    && p.height > 0
                    && (p.width > p.height) != (w > h)
                {
                    (p.width, p.height)
                } else {
                    (w, h)
                }
            }
            _ => poster
                .as_ref()
                .map(|p| (p.width, p.height))
                .unwrap_or((DEFAULT_VIDEO_PREVIEW_MAX_WIDTH, 360)),
        };

        let max_fps = settings.video_target_fps.clamp(8, 30);
        let target_fps = metadata
            .fps_tenths
            .map(|t| (t / 10).clamp(8, max_fps))
            .unwrap_or(max_fps);

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.video_playback.cancel_flag = Some(cancel_flag.clone());
        let frame_slot = self.video_playback.frame_slot.clone();

        let params = VideoPlaybackParams {
            session_id,
            path,
            start_ms: clamped_start,
            src_width,
            src_height,
            max_width: settings.video_max_dimension.clamp(320, 1_280),
            target_fps,
            custom_ffmpeg_dir: settings.ffmpeg_custom_dir.clone(),
        };

        Some((params, cancel_flag, frame_slot))
    }

    /// Pauses any active video playback session immediately.
    pub fn pause_video_session(&mut self) {
        self.video_playback.stop_active_stream();
    }

    /// Handles completion of a background video playback session if `session_id` matches.
    pub fn on_video_playback_finished(&mut self, session_id: u64, error: Option<String>) {
        if self.video_playback.active_session_id != session_id {
            return;
        }
        self.video_playback.is_playing = false;
        self.video_playback.cancel_flag = None;
        if let Some(err) = error {
            self.video_playback.last_error = Some(err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_preview_request_id_is_discarded_and_close_clears_cache() {
        let mut preview = PreviewState::new();
        preview.set_open(true);
        let t0 = Instant::now();

        let path_a = PathBuf::from("/tmp/a.txt");
        let path_b = PathBuf::from("/tmp/b.txt");

        preview.on_cursor_path(Some(path_a.clone()), t0);
        // Before 100ms debounce, not ready yet
        assert!(preview.take_ready_request(t0 + Duration::from_millis(50)).is_none());

        let (req_a, _) = preview
            .take_ready_request(t0 + Duration::from_millis(120))
            .expect("req_a should be ready");

        // Cursor moves to b.txt
        preview.on_cursor_path(Some(path_b.clone()), t0 + Duration::from_millis(130));
        let (req_b, _) = preview
            .take_ready_request(t0 + Duration::from_millis(250))
            .expect("req_b should be ready");

        // Stale response for req_a arrives after req_b was dispatched -> discarded
        let applied_stale = preview.apply_loaded(
            req_a,
            path_a,
            PreviewContent::Text {
                lines: vec!["old".to_string()],
                truncated: false,
                total_bytes: 3,
                line_count: 1,
            },
        );
        assert!(!applied_stale);

        // Current response for req_b -> applied
        let applied_curr = preview.apply_loaded(
            req_b,
            path_b,
            PreviewContent::Text {
                lines: vec!["new".to_string()],
                truncated: false,
                total_bytes: 3,
                line_count: 1,
            },
        );
        assert!(applied_curr);

        // Closing clears cached content
        preview.set_open(false);
        assert_eq!(preview.content, PreviewContent::Empty);
        assert!(preview.current_path.is_none());
    }

    #[test]
    fn image_viewport_fit_to_view_1x_and_reset_transitions() {
        let img = egui::vec2(1000.0, 500.0);
        let view = egui::vec2(500.0, 400.0);
        let mut vp = ImageViewportState::default();

        assert_eq!(vp.mode, ImageZoomMode::FitToView);
        assert!((vp.effective_zoom(img, view) - 0.5).abs() < 1e-5);

        vp.toggle_fit_or_1x();
        assert_eq!(vp.mode, ImageZoomMode::ActualSize1x);
        assert_eq!(vp.effective_zoom(img, view), 1.0);
        assert_eq!(vp.pan, egui::Vec2::ZERO);

        vp.pan_by(egui::vec2(25.0, -10.0), img, view);
        assert_eq!(vp.mode, ImageZoomMode::Custom);

        vp.set_fit_to_view();
        assert_eq!(vp.mode, ImageZoomMode::FitToView);
        assert_eq!(vp.pan, egui::Vec2::ZERO);
        assert!((vp.effective_zoom(img, view) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn image_viewport_clamps_zoom_bounds_and_rejects_invalid_factors() {
        let img = egui::vec2(400.0, 400.0);
        let view = egui::vec2(400.0, 400.0);
        let mut vp = ImageViewportState::default();

        vp.zoom_around_pointer(1_000_000.0, egui::Vec2::ZERO, img, view);
        assert_eq!(vp.effective_zoom(img, view), MAX_IMAGE_ZOOM);

        vp.zoom_around_pointer(0.000_001, egui::Vec2::ZERO, img, view);
        assert_eq!(vp.effective_zoom(img, view), MIN_IMAGE_ZOOM);

        let before = vp;
        vp.zoom_around_pointer(f32::NAN, egui::Vec2::ZERO, img, view);
        vp.zoom_around_pointer(f32::INFINITY, egui::Vec2::ZERO, img, view);
        vp.zoom_around_pointer(-2.0, egui::Vec2::ZERO, img, view);
        assert_eq!(vp, before);
    }

    #[test]
    fn image_viewport_pointer_anchored_zoom_and_pan_preserve_anchor() {
        let img = egui::vec2(800.0, 600.0);
        let view = egui::vec2(400.0, 300.0);
        let mut vp = ImageViewportState::default();
        vp.set_actual_size();

        let pointer = egui::vec2(60.0, -40.0);
        let old_zoom = vp.effective_zoom(img, view);
        let img_pt_before = (pointer - vp.pan) / old_zoom;

        vp.zoom_around_pointer(2.5, pointer, img, view);
        let new_zoom = vp.effective_zoom(img, view);
        let screen_pt_after = vp.pan + img_pt_before * new_zoom;
        assert!((screen_pt_after.x - pointer.x).abs() < 1e-4);
        assert!((screen_pt_after.y - pointer.y).abs() < 1e-4);

        let pan_before = vp.pan;
        vp.pan_by(egui::vec2(12.0, -8.0), img, view);
        vp.pan_by(egui::vec2(-2.0, 18.0), img, view);
        assert!((vp.pan.x - (pan_before.x + 10.0)).abs() < 1e-4);
        assert!((vp.pan.y - (pan_before.y + 10.0)).abs() < 1e-4);
    }

    #[test]
    fn video_session_lifecycle_cancels_previous_stream_on_seek_and_close() {
        use crate::io::preview::VideoMetadata;

        let mut preview = PreviewState::new();
        preview.set_open(true);
        let t0 = Instant::now();
        let path = PathBuf::from("/tmp/demo.mp4");
        preview.on_cursor_path(Some(path.clone()), t0);
        let (req_id, _) = preview
            .take_ready_request(t0 + Duration::from_millis(200))
            .expect("ready");

        preview.apply_loaded(
            req_id,
            path,
            PreviewContent::Video {
                file_size: 1024,
                ffmpeg_available: true,
                metadata: VideoMetadata {
                    duration_ms: Some(10_000),
                    width: Some(1280),
                    height: Some(720),
                    fps_tenths: Some(250),
                    ..Default::default()
                },
                poster: None,
                note: None,
            },
        );

        let (p1, flag1, _) = preview.start_video_session(2_000).expect("session 1");
        assert_eq!(p1.start_ms, 2_000);
        assert!(preview.video_playback.is_playing);
        assert!(!flag1.load(Ordering::Relaxed));

        // Seeking / starting a new session cancels flag1 immediately and wraps past duration to 0.
        let (p2, flag2, _) = preview.start_video_session(12_000).expect("session 2");
        assert!(flag1.load(Ordering::Relaxed));
        assert!(!flag2.load(Ordering::Relaxed));
        assert_eq!(p2.start_ms, 0);

        // Stale session finished event is ignored.
        preview.on_video_playback_finished(p1.session_id, None);
        assert!(preview.video_playback.is_playing);

        // Closing panel cancels active stream.
        preview.set_open(false);
        assert!(flag2.load(Ordering::Relaxed));
        assert!(!preview.video_playback.is_playing);
    }
}
