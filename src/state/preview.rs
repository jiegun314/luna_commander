use crate::io::preview::PreviewContent;
use std::path::PathBuf;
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

/// State for the optional Quick View / Preview panel.
pub struct PreviewState {
    pub is_open: bool,
    pub active_request_id: u64,
    next_request_id: u64,
    pub current_path: Option<PathBuf>,
    pub pending_path: Option<PathBuf>,
    pending_since: Option<Instant>,
    debounce: Duration,
    pub is_loading: bool,
    pub show_line_numbers: bool,
    pub content: PreviewContent,
    pub image_texture: Option<(u64, egui::TextureHandle)>,
    pub image_viewport: ImageViewportState,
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
            active_request_id: 0,
            next_request_id: 1,
            current_path: None,
            pending_path: None,
            pending_since: None,
            debounce: PREVIEW_DEBOUNCE,
            is_loading: false,
            show_line_numbers: true,
            content: PreviewContent::Empty,
            image_texture: None,
            image_viewport: ImageViewportState::default(),
        }
    }

    /// Opens or closes the preview panel. Closing clears cached content to free memory.
    pub fn set_open(&mut self, open: bool) {
        self.is_open = open;
        if !open {
            self.current_path = None;
            self.pending_path = None;
            self.pending_since = None;
            self.is_loading = false;
            self.content = PreviewContent::Empty;
            self.image_texture = None;
            self.image_viewport.reset();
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
        Some((id, path))
    }

    /// Applies a loaded preview only if `request_id` and `path` match the latest active request.
    /// Returns `true` if applied, `false` if stale and discarded.
    pub fn apply_loaded(
        &mut self,
        request_id: u64,
        path: PathBuf,
        content: PreviewContent,
    ) -> bool {
        if !self.is_open
            || request_id != self.active_request_id
            || self.current_path.as_ref() != Some(&path)
        {
            return false;
        }
        self.content = content;
        self.image_texture = None;
        self.image_viewport.reset();
        self.is_loading = false;
        true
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
}
