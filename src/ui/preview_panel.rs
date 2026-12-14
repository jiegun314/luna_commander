use crate::io::preview::{
    AnimationFrame, AudioMetadata, PreviewContent, VideoMetadata, VideoPoster, format_duration,
    format_duration_ms,
};
use crate::state::persist::PreviewSettings;
use crate::state::preview::{ImageViewportState, ImageZoomMode, PreviewState, VideoPlaybackState};
use crate::ui::icons::add_square_icon_button;
use crate::ui::pane_view::format_bytes;
use egui::{Color32, RichText};
use egui_commonmark::CommonMarkViewer;
use lucide_icons::Icon;
use std::time::{Duration, Instant};

/// Action emitted by the Quick View / Preview panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPanelAction {
    None,
    Close,
    PrevImage,
    NextImage,
    PlayVideoFrom { start_ms: u64 },
    PauseVideo,
    OpenCurrentExternally,
    OpenSettings,
}

/// Renders the right-docked read-only Quick View / Preview panel (and optional Lightbox overlay).
pub fn render_preview_panel(
    ui: &mut egui::Ui,
    preview: &mut PreviewState,
    settings: &PreviewSettings,
) -> PreviewPanelAction {
    let mut action = PreviewPanelAction::None;

    egui::Panel::right("luna_preview_panel")
        .resizable(true)
        .default_size(340.0)
        .min_size(220.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Preview");
                if let Some(ref p) = preview.current_path {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.to_string_lossy().into_owned());
                    ui.weak(name);
                }

                let is_markdown = matches!(preview.content, PreviewContent::Markdown { .. });
                let show_line_num_toggle = matches!(preview.content, PreviewContent::Text { .. })
                    || (is_markdown && preview.markdown_raw_mode);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if add_square_icon_button(ui, Icon::X, false, true)
                        .on_hover_text("Close preview (F3 / Ctrl+Q)")
                        .clicked()
                    {
                        action = PreviewPanelAction::Close;
                    }
                    if add_square_icon_button(ui, Icon::SlidersHorizontal, false, true)
                        .on_hover_text("预览与媒体模块设置")
                        .clicked()
                    {
                        action = PreviewPanelAction::OpenSettings;
                    }
                    if is_markdown {
                        ui.toggle_value(&mut preview.markdown_raw_mode, "Raw")
                            .on_hover_text("Toggle Markdown raw source / rendered view");
                    }
                    if show_line_num_toggle {
                        ui.toggle_value(&mut preview.show_line_numbers, "#")
                            .on_hover_text("Toggle line numbers");
                    }
                });
            });

            ui.separator();

            if preview.is_loading {
                ui.weak("Loading preview...");
                return;
            }

            let active_req_id = preview.active_request_id;
            let mut active_image_disp: Option<(egui::TextureId, egui::Vec2)> = None;
            match &preview.content {
                PreviewContent::Image {
                    width,
                    height,
                    rgba,
                    frames,
                    ..
                } => {
                    if frames.len() > 1 {
                        ensure_anim_textures(ui, &mut preview.anim_textures, active_req_id, frames);
                        let (frame_idx, delay_ms) = advance_animation_frame(
                            ui.ctx(),
                            frames,
                            &mut preview.anim_frame_idx,
                            &mut preview.anim_last_tick,
                            preview.anim_paused,
                        );
                        if let Some((_, handles)) = &preview.anim_textures
                            && let Some(handle) = handles.get(frame_idx)
                        {
                            let f = &frames[frame_idx];
                            active_image_disp = Some((
                                handle.id(),
                                egui::vec2((f.width as f32).max(1.0), (f.height as f32).max(1.0)),
                            ));
                        }
                        let _ = delay_ms;
                    } else {
                        ensure_preview_texture(
                            ui,
                            &mut preview.image_texture,
                            active_req_id,
                            *width,
                            *height,
                            rgba,
                        );
                        if let Some((_, handle)) = &preview.image_texture {
                            active_image_disp = Some((
                                handle.id(),
                                egui::vec2((*width as f32).max(1.0), (*height as f32).max(1.0)),
                            ));
                        }
                    }
                }
                PreviewContent::Audio {
                    cover: Some(cover),
                    ..
                } => {
                    ensure_preview_texture(
                        ui,
                        &mut preview.image_texture,
                        active_req_id,
                        cover.width,
                        cover.height,
                        &cover.rgba,
                    );
                }
                PreviewContent::Video { poster, .. } => {
                    if let Some(p) = poster {
                        ensure_preview_texture(
                            ui,
                            &mut preview.image_texture,
                            active_req_id,
                            p.width,
                            p.height,
                            &p.rgba,
                        );
                    }
                    sync_video_stream_texture(ui, &mut preview.video_playback);
                }
                _ => {}
            }

            let tex_id = preview.image_texture.as_ref().map(|(_, h)| h.id());
            let mut viewport = preview.image_viewport;
            let mut anim_paused = preview.anim_paused;
            let mut open_lightbox = false;
            let anim_frame_idx = preview.anim_frame_idx;

            match &preview.content {
                PreviewContent::Empty => {
                    ui.weak("No file selected.");
                }
                PreviewContent::Directory {
                    name,
                    total_entries,
                } => {
                    ui.strong(format!("[{name}]"));
                    if let Some(count) = total_entries {
                        ui.label(format!("Directory ({count} items)"));
                    } else {
                        ui.label("Directory");
                    }
                }
                PreviewContent::Error(msg) => {
                    ui.colored_label(Color32::from_rgb(220, 100, 100), msg);
                }
                PreviewContent::Image {
                    width,
                    height,
                    original_width,
                    original_height,
                    file_size,
                    scaled_down,
                    frames,
                    metadata,
                    ..
                } => {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!(
                            "{original_width} × {original_height} px | {}",
                            format_bytes(*file_size)
                        ));
                        if *scaled_down {
                            ui.colored_label(
                                Color32::from_rgb(230, 180, 75),
                                format!("(已等比缩略至 {width}×{height} 预览)"),
                            );
                        }
                    });
                    if let Some(meta) = metadata {
                        let parts = meta.summary_parts();
                        if !parts.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak(parts.join(" · "));
                            });
                        }
                    }

                    let image_size = active_image_disp
                        .map(|(_, sz)| sz)
                        .unwrap_or_else(|| egui::vec2((*width as f32).max(1.0), (*height as f32).max(1.0)));
                    let est_viewport = ui.available_size().max(egui::vec2(60.0, 60.0));
                    let zoom_pct =
                        (viewport.effective_zoom(image_size, est_viewport) * 100.0).round();

                    ui.horizontal_wrapped(|ui| {
                        if add_square_icon_button(ui, Icon::ChevronLeft, false, true)
                            .on_hover_text("Previous image in folder")
                            .clicked()
                        {
                            action = PreviewPanelAction::PrevImage;
                        }
                        if add_square_icon_button(ui, Icon::ChevronRight, false, true)
                            .on_hover_text("Next image in folder")
                            .clicked()
                        {
                            action = PreviewPanelAction::NextImage;
                        }
                        if ui
                            .selectable_label(
                                viewport.mode == ImageZoomMode::FitToView,
                                "适应窗口",
                            )
                            .clicked()
                        {
                            viewport.set_fit_to_view();
                        }
                        if ui
                            .selectable_label(
                                viewport.mode == ImageZoomMode::ActualSize1x,
                                "1:1",
                            )
                            .clicked()
                        {
                            viewport.set_actual_size();
                        }
                        if frames.len() > 1 {
                            let icon = if anim_paused { Icon::Play } else { Icon::Pause };
                            if add_square_icon_button(ui, icon, false, true)
                                .on_hover_text(if anim_paused {
                                    "Resume animation"
                                } else {
                                    "Pause animation"
                                })
                                .clicked()
                            {
                                anim_paused = !anim_paused;
                            }
                            ui.weak(format!("{}/{}", anim_frame_idx + 1, frames.len()));
                        }
                        if add_square_icon_button(ui, Icon::Maximize2, false, true)
                            .on_hover_text("Open Lightbox viewer")
                            .clicked()
                        {
                            open_lightbox = true;
                        }
                        ui.weak(format!("{zoom_pct:.0}%"));
                    });
                    ui.separator();

                    if !preview.image_lightbox
                        && let Some((tid, disp_img_size)) = active_image_disp
                    {
                        render_image_canvas(ui, tid, disp_img_size, &mut viewport);
                    }
                }
                PreviewContent::Audio {
                    file_size,
                    metadata,
                    cover,
                } => {
                    render_audio_preview(ui, *file_size, metadata, cover.as_ref(), tex_id);
                }
                PreviewContent::Video {
                    file_size,
                    ffmpeg_available,
                    metadata,
                    poster,
                    note,
                } => {
                    render_video_preview(
                        ui,
                        *file_size,
                        *ffmpeg_available,
                        metadata,
                        poster.as_ref(),
                        note.as_deref(),
                        tex_id,
                        &mut preview.video_playback,
                        &mut action,
                    );
                }
                PreviewContent::Binary {
                    file_size,
                    header_hex_dump,
                } => {
                    ui.label(format!(
                        "Binary file ({}) — text preview disabled.",
                        format_bytes(*file_size)
                    ));
                    ui.weak("Press Enter to open with the system default application.");
                    ui.separator();
                    egui::ScrollArea::both()
                        .id_salt("preview_binary_scroll")
                        .auto_shrink([false, false])
                        .max_height(ui.available_height().max(1.0))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(header_hex_dump).monospace().size(12.0),
                                )
                                .selectable(true),
                            );
                        });
                }
                PreviewContent::Markdown {
                    raw,
                    lines,
                    truncated,
                    total_bytes,
                    line_count,
                    ..
                } => {
                    render_text_header(ui, *line_count, *total_bytes, *truncated, settings);
                    ui.separator();
                    if preview.markdown_raw_mode {
                        render_text_rows(ui, lines, preview.show_line_numbers);
                    } else {
                        let avail_h = ui.available_height().max(1.0);
                        egui::ScrollArea::vertical()
                            .id_salt("preview_markdown_scroll")
                            .auto_shrink([false, false])
                            .max_height(avail_h)
                            .show(ui, |ui| {
                                CommonMarkViewer::new().show(
                                    ui,
                                    &mut preview.commonmark_cache,
                                    raw,
                                );
                            });
                    }
                }
                PreviewContent::Text {
                    lines,
                    truncated,
                    total_bytes,
                    line_count,
                } => {
                    render_text_header(ui, *line_count, *total_bytes, *truncated, settings);
                    ui.separator();
                    render_text_rows(ui, lines, preview.show_line_numbers);
                }
            }
            preview.image_viewport = viewport;
            preview.anim_paused = anim_paused;
            if open_lightbox {
                preview.image_lightbox = true;
            }
        });

    if preview.image_lightbox {
        render_image_lightbox(ui.ctx(), preview, &mut action);
    }

    action
}

fn ensure_anim_textures(
    ui: &egui::Ui,
    anim_textures: &mut Option<(u64, Vec<egui::TextureHandle>)>,
    active_req_id: u64,
    frames: &[AnimationFrame],
) {
    let needs_upload = anim_textures
        .as_ref()
        .is_none_or(|(id, handles)| *id != active_req_id || handles.len() != frames.len());
    if needs_upload {
        let handles = frames
            .iter()
            .enumerate()
            .map(|(idx, frame)| {
                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width as usize, frame.height as usize],
                    &frame.rgba,
                );
                ui.ctx().load_texture(
                    format!("preview_anim_{active_req_id}_{idx}"),
                    color_image,
                    egui::TextureOptions::LINEAR,
                )
            })
            .collect();
        *anim_textures = Some((active_req_id, handles));
    }
}

fn advance_animation_frame(
    ctx: &egui::Context,
    frames: &[AnimationFrame],
    frame_idx: &mut usize,
    last_tick: &mut Option<Instant>,
    paused: bool,
) -> (usize, u32) {
    if frames.is_empty() {
        return (0, 100);
    }
    if *frame_idx >= frames.len() {
        *frame_idx = 0;
    }
    let delay_ms = frames[*frame_idx].delay_ms.max(20);
    if paused {
        *last_tick = None;
        return (*frame_idx, delay_ms);
    }

    let now = Instant::now();
    let last = last_tick.get_or_insert(now);
    let elapsed_ms = now.duration_since(*last).as_millis() as u64;
    if elapsed_ms >= delay_ms as u64 {
        *frame_idx = (*frame_idx + 1) % frames.len();
        *last_tick = Some(now);
        let next_delay = frames[*frame_idx].delay_ms.max(20);
        ctx.request_repaint_after(Duration::from_millis(next_delay as u64));
        return (*frame_idx, next_delay);
    }

    let remaining = (delay_ms as u64).saturating_sub(elapsed_ms).max(10);
    ctx.request_repaint_after(Duration::from_millis(remaining));
    (*frame_idx, delay_ms)
}

fn render_image_canvas(
    ui: &mut egui::Ui,
    tid: egui::TextureId,
    image_size: egui::Vec2,
    viewport: &mut ImageViewportState,
) {
    let avail = ui.available_size().max(egui::vec2(1.0, 1.0));
    let (canvas_rect, canvas_resp) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());

    if canvas_resp.double_clicked() {
        viewport.toggle_fit_or_1x();
    }
    if canvas_resp.dragged_by(egui::PointerButton::Primary) {
        viewport.pan_by(canvas_resp.drag_delta(), image_size, canvas_rect.size());
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if canvas_resp.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.01 {
            let factor = (scroll_y * 0.0025).exp();
            let pointer_rel = canvas_resp
                .hover_pos()
                .map_or(egui::Vec2::ZERO, |p| p - canvas_rect.center());
            viewport.zoom_around_pointer(factor, pointer_rel, image_size, canvas_rect.size());
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }

    if ui.is_rect_visible(canvas_rect) {
        let eff_zoom = viewport.effective_zoom(image_size, canvas_rect.size());
        let disp_size = image_size * eff_zoom;
        let img_center = canvas_rect.center() + viewport.pan;
        let img_rect = egui::Rect::from_center_size(img_center, disp_size);
        let clipped = ui.painter().with_clip_rect(canvas_rect);
        clipped.image(
            tid,
            img_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

fn render_image_lightbox(
    ctx: &egui::Context,
    preview: &mut PreviewState,
    action: &mut PreviewPanelAction,
) {
    let (esc_pressed, left_pressed, right_pressed, space_pressed) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
            i.key_pressed(egui::Key::Space),
        )
    });

    if esc_pressed {
        preview.image_lightbox = false;
        return;
    }
    if left_pressed {
        *action = PreviewPanelAction::PrevImage;
    } else if right_pressed {
        *action = PreviewPanelAction::NextImage;
    }

    let screen_rect = ctx.content_rect();
    egui::Area::new(egui::Id::new("luna_image_lightbox"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen_rect.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen_rect.size());
            ui.set_max_size(screen_rect.size());

            let backdrop_resp = ui.allocate_rect(screen_rect, egui::Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(215));

            let panel_rect = screen_rect.shrink(28.0);
            let mut close_lightbox = backdrop_resp.clicked()
                && backdrop_resp
                    .interact_pointer_pos()
                    .is_some_and(|pos| !panel_rect.contains(pos));

            ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                egui::Frame::NONE
                    .fill(Color32::from_rgb(24, 24, 28))
                    .corner_radius(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(ref p) = preview.current_path {
                                let name = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.to_string_lossy().into_owned());
                                ui.strong(RichText::new(name).color(Color32::WHITE));
                            }
                            if let PreviewContent::Image {
                                original_width,
                                original_height,
                                file_size,
                                frames,
                                ..
                            } = &preview.content
                            {
                                ui.weak(format!(
                                    "{original_width}×{original_height} · {}",
                                    format_bytes(*file_size)
                                ));
                                if frames.len() > 1 && space_pressed {
                                    preview.anim_paused = !preview.anim_paused;
                                }
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if add_square_icon_button(ui, Icon::X, false, true)
                                        .on_hover_text("Close Lightbox (Esc)")
                                        .clicked()
                                    {
                                        close_lightbox = true;
                                    }
                                    if add_square_icon_button(ui, Icon::ChevronRight, false, true)
                                        .on_hover_text("Next image (Right Arrow)")
                                        .clicked()
                                    {
                                        *action = PreviewPanelAction::NextImage;
                                    }
                                    if add_square_icon_button(ui, Icon::ChevronLeft, false, true)
                                        .on_hover_text("Previous image (Left Arrow)")
                                        .clicked()
                                    {
                                        *action = PreviewPanelAction::PrevImage;
                                    }
                                    if ui
                                        .selectable_label(
                                            preview.image_viewport.mode == ImageZoomMode::ActualSize1x,
                                            "1:1",
                                        )
                                        .clicked()
                                    {
                                        preview.image_viewport.set_actual_size();
                                    }
                                    if ui
                                        .selectable_label(
                                            preview.image_viewport.mode == ImageZoomMode::FitToView,
                                            "适应窗口",
                                        )
                                        .clicked()
                                    {
                                        preview.image_viewport.set_fit_to_view();
                                    }
                                },
                            );
                        });
                        ui.separator();

                        if preview.is_loading {
                            ui.centered_and_justified(|ui| {
                                ui.weak("Loading image...");
                            });
                        } else if let PreviewContent::Image {
                            width,
                            height,
                            frames,
                            ..
                        } = &preview.content
                        {
                            let disp = if frames.len() > 1 {
                                preview.anim_textures.as_ref().and_then(|(_, handles)| {
                                    let idx = preview.anim_frame_idx.min(handles.len().saturating_sub(1));
                                    handles.get(idx).map(|h| {
                                        let f = &frames[idx];
                                        (
                                            h.id(),
                                            egui::vec2(
                                                (f.width as f32).max(1.0),
                                                (f.height as f32).max(1.0),
                                            ),
                                        )
                                    })
                                })
                            } else {
                                preview.image_texture.as_ref().map(|(_, h)| {
                                    (
                                        h.id(),
                                        egui::vec2((*width as f32).max(1.0), (*height as f32).max(1.0)),
                                    )
                                })
                            };

                            if let Some((tid, img_size)) = disp {
                                render_image_canvas(
                                    ui,
                                    tid,
                                    img_size,
                                    &mut preview.image_viewport,
                                );
                            }
                        }
                    });
            });

            if close_lightbox {
                preview.image_lightbox = false;
            }
        });
}

fn ensure_preview_texture(
    ui: &egui::Ui,
    image_texture: &mut Option<(u64, egui::TextureHandle)>,
    active_req_id: u64,
    width: u32,
    height: u32,
    rgba: &[u8],
) {
    let needs_upload = image_texture
        .as_ref()
        .is_none_or(|(id, _)| *id != active_req_id);
    if needs_upload {
        let color_image =
            egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba);
        let handle = ui.ctx().load_texture(
            format!("preview_image_{active_req_id}"),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        *image_texture = Some((active_req_id, handle));
    }
}

fn render_audio_preview(
    ui: &mut egui::Ui,
    file_size: u64,
    metadata: &AudioMetadata,
    cover: Option<&crate::io::preview::AudioCover>,
    tex_id: Option<egui::TextureId>,
) {
    let avail_h = ui.available_height().max(1.0);
    egui::ScrollArea::vertical()
        .id_salt("preview_audio_scroll")
        .auto_shrink([false, false])
        .max_height(avail_h)
        .show(ui, |ui| {
            if let (Some(cover), Some(tid)) = (cover, tex_id) {
                let max_side = (ui.available_width() - 16.0).clamp(96.0, 220.0);
                let aspect = cover.width as f32 / (cover.height as f32).max(1.0);
                let disp = if aspect >= 1.0 {
                    egui::vec2(max_side, max_side / aspect)
                } else {
                    egui::vec2(max_side * aspect, max_side)
                };
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::new(tid, disp))
                        .corner_radius(6.0),
                );
                ui.add_space(6.0);
            }

            if let Some(title) = &metadata.title {
                ui.strong(RichText::new(title).size(15.0));
            }
            let sub: Vec<&str> = [metadata.artist.as_deref(), metadata.album.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            if !sub.is_empty() {
                ui.weak(sub.join(" — "));
            }
            if metadata.title.is_some() || !sub.is_empty() {
                ui.separator();
            }

            egui::Grid::new("preview_audio_meta_grid")
                .num_columns(2)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    audio_meta_row(ui, "Format", &metadata.format);
                    if let Some(ms) = metadata.duration_ms {
                        audio_meta_row(ui, "Duration", &format_duration_ms(ms));
                    }
                    if let Some(kbps) = metadata.bitrate_kbps {
                        audio_meta_row(ui, "Bitrate", &format!("{kbps} kbps"));
                    }
                    if let Some(hz) = metadata.sample_rate_hz {
                        let khz = hz as f64 / 1000.0;
                        audio_meta_row(ui, "Sample Rate", &format!("{khz:.1} kHz"));
                    }
                    if let Some(ch) = metadata.channels {
                        let label = match ch {
                            1 => "Mono (1 ch)".to_string(),
                            2 => "Stereo (2 ch)".to_string(),
                            n => format!("{n} ch"),
                        };
                        audio_meta_row(ui, "Channels", &label);
                    }
                    if let Some(depth) = metadata.bit_depth {
                        audio_meta_row(ui, "Bit Depth", &format!("{depth}-bit"));
                    }
                    if let Some(track) = metadata.track {
                        audio_meta_row(ui, "Track", &track.to_string());
                    }
                    if let Some(year) = metadata.year {
                        audio_meta_row(ui, "Year", &year.to_string());
                    }
                    if let Some(genre) = &metadata.genre {
                        audio_meta_row(ui, "Genre", genre);
                    }
                    audio_meta_row(ui, "File Size", &format_bytes(file_size));
                });

            ui.add_space(8.0);
            ui.weak("Press Enter to open with the system default application.");
        });
}

fn audio_meta_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.weak(label);
    ui.label(value);
    ui.end_row();
}

fn sync_video_stream_texture(ui: &egui::Ui, playback: &mut VideoPlaybackState) {
    let incoming = playback.frame_slot.lock().ok().and_then(|mut s| s.take());
    let Some(frame) = incoming else {
        return;
    };
    if frame.session_id != playback.active_session_id {
        return;
    }

    playback.position_ms = frame.pts_ms;
    let dims = [frame.width as usize, frame.height as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(dims, &frame.rgba);

    match &mut playback.stream_texture {
        Some((sid, existing_dims, handle))
            if *sid == frame.session_id && *existing_dims == dims =>
        {
            handle.set(color_image, egui::TextureOptions::LINEAR);
        }
        _ => {
            let handle = ui.ctx().load_texture(
                format!("preview_video_stream_{}", frame.session_id),
                color_image,
                egui::TextureOptions::LINEAR,
            );
            playback.stream_texture = Some((frame.session_id, dims, handle));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_video_preview(
    ui: &mut egui::Ui,
    file_size: u64,
    ffmpeg_available: bool,
    metadata: &VideoMetadata,
    poster: Option<&VideoPoster>,
    note: Option<&str>,
    poster_tex_id: Option<egui::TextureId>,
    playback: &mut VideoPlaybackState,
    action: &mut PreviewPanelAction,
) {
    let avail_h = ui.available_height().max(1.0);
    egui::ScrollArea::vertical()
        .id_salt("preview_video_scroll")
        .auto_shrink([false, false])
        .max_height(avail_h)
        .show(ui, |ui| {
            let active_tex = playback
                .stream_texture
                .as_ref()
                .map(|(_, dims, h)| (h.id(), dims[0] as f32, dims[1] as f32))
                .or_else(|| {
                    poster
                        .zip(poster_tex_id)
                        .map(|(p, tid)| (tid, p.width as f32, p.height as f32))
                });

            if let Some((tid, fw, fh)) = active_tex {
                let max_w = (ui.available_width() - 4.0).max(120.0);
                let aspect = (fw / fh.max(1.0)).clamp(0.25, 4.0);
                let disp_h = (max_w / aspect).min(260.0);
                let disp_w = disp_h * aspect;
                let frame_box = egui::vec2(max_w, disp_h);
                let (box_rect, box_resp) =
                    ui.allocate_exact_size(frame_box, egui::Sense::click());
                ui.painter()
                    .rect_filled(box_rect, 6.0, Color32::from_rgb(16, 16, 20));
                let img_rect =
                    egui::Rect::from_center_size(box_rect.center(), egui::vec2(disp_w, disp_h));
                ui.painter().image(
                    tid,
                    img_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                if ffmpeg_available && box_resp.clicked() {
                    if playback.is_playing {
                        *action = PreviewPanelAction::PauseVideo;
                    } else {
                        *action = PreviewPanelAction::PlayVideoFrom {
                            start_ms: playback.position_ms,
                        };
                    }
                }
                ui.add_space(6.0);
            }

            if ffmpeg_available {
                ui.horizontal(|ui| {
                    let play_icon = if playback.is_playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    };
                    if add_square_icon_button(ui, play_icon, false, true)
                        .on_hover_text(if playback.is_playing {
                            "暂停预览"
                        } else {
                            "播放静音快速预览"
                        })
                        .clicked()
                    {
                        if playback.is_playing {
                            *action = PreviewPanelAction::PauseVideo;
                        } else {
                            *action = PreviewPanelAction::PlayVideoFrom {
                                start_ms: playback.position_ms,
                            };
                        }
                    }

                    if let Some(dur_ms) = metadata.duration_ms.filter(|&d| d > 0) {
                        let cur_ms = playback
                            .seek_dragging_ms
                            .unwrap_or(playback.position_ms)
                            .min(dur_ms);
                        ui.weak(format!(
                            "{} / {}",
                            format_duration(cur_ms / 1000),
                            format_duration(dur_ms / 1000)
                        ));

                        let mut slider_ms = cur_ms;
                        let slider_w = (ui.available_width() - 8.0).max(60.0);
                        let resp = ui.scope(|ui| {
                            ui.spacing_mut().slider_width = slider_w;
                            ui.add(
                                egui::Slider::new(&mut slider_ms, 0..=dur_ms)
                                    .show_value(false),
                            )
                        }).inner;

                        if resp.dragged() {
                            playback.seek_dragging_ms = Some(slider_ms);
                        } else if resp.drag_stopped() || resp.changed() {
                            playback.seek_dragging_ms = None;
                            playback.position_ms = slider_ms;
                            *action = PreviewPanelAction::PlayVideoFrom {
                                start_ms: slider_ms,
                            };
                        }
                    } else {
                        ui.weak(if playback.is_playing {
                            "播放中（静音预览）"
                        } else {
                            "就绪（静音预览）"
                        });
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.weak("静音快速预览");
                    if ui
                        .small_button("系统播放器打开")
                        .on_hover_text("使用系统默认播放器完整播放音视频 (Enter)")
                        .clicked()
                    {
                        *action = PreviewPanelAction::OpenCurrentExternally;
                    }
                });
                ui.separator();
            } else {
                if ui
                    .button("使用系统默认播放器打开")
                    .on_hover_text("Press Enter")
                    .clicked()
                {
                    *action = PreviewPanelAction::OpenCurrentExternally;
                }
                ui.add_space(4.0);
            }

            if let Some(err) = &playback.last_error {
                ui.colored_label(Color32::from_rgb(220, 100, 100), err);
                ui.add_space(4.0);
            } else if let Some(msg) = note {
                ui.colored_label(Color32::from_rgb(230, 180, 75), msg);
                ui.add_space(4.0);
            }

            if let Some(title) = &metadata.title {
                ui.strong(RichText::new(title).size(14.5));
                ui.add_space(4.0);
            }

            egui::Grid::new("preview_video_meta_grid")
                .num_columns(2)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    if let Some(container) = &metadata.container {
                        audio_meta_row(ui, "Container", container);
                    }
                    if let (Some(w), Some(h)) = (metadata.width, metadata.height) {
                        audio_meta_row(ui, "Resolution", &format!("{w} × {h} px"));
                    }
                    if let Some(dur_ms) = metadata.duration_ms {
                        let secs = dur_ms as f64 / 1000.0;
                        if dur_ms < 60_000 {
                            audio_meta_row(ui, "Duration", &format!("{secs:.1} s"));
                        } else {
                            audio_meta_row(ui, "Duration", &format_duration(dur_ms / 1000));
                        }
                    }
                    if let Some(vcodec) = &metadata.video_codec {
                        audio_meta_row(ui, "Video Codec", vcodec);
                    }
                    if let Some(fps10) = metadata.fps_tenths {
                        if fps10 % 10 == 0 {
                            audio_meta_row(ui, "Frame Rate", &format!("{} fps", fps10 / 10));
                        } else {
                            audio_meta_row(
                                ui,
                                "Frame Rate",
                                &format!("{:.1} fps", fps10 as f64 / 10.0),
                            );
                        }
                    }
                    if let Some(pix) = &metadata.pixel_format {
                        audio_meta_row(ui, "Pixel Format", pix);
                    }
                    if let Some(kbps) = metadata.overall_bitrate_kbps {
                        if kbps >= 1000 {
                            audio_meta_row(
                                ui,
                                "Bitrate",
                                &format!("{:.2} Mbps", kbps as f64 / 1000.0),
                            );
                        } else {
                            audio_meta_row(ui, "Bitrate", &format!("{kbps} kbps"));
                        }
                    }
                    if let Some(acodec) = &metadata.audio_codec {
                        let mut audio_desc = acodec.clone();
                        if let Some(hz) = metadata.audio_sample_rate_hz {
                            audio_desc.push_str(&format!(" · {:.1} kHz", hz as f64 / 1000.0));
                        }
                        if let Some(ch) = metadata.audio_channels {
                            let ch_str = match ch {
                                1 => "Mono",
                                2 => "Stereo",
                                _ => "",
                            };
                            if ch_str.is_empty() {
                                audio_desc.push_str(&format!(" · {ch} ch"));
                            } else {
                                audio_desc.push_str(&format!(" · {ch_str}"));
                            }
                        }
                        audio_meta_row(ui, "Audio Stream", &audio_desc);
                    }
                    audio_meta_row(ui, "File Size", &format_bytes(file_size));
                });

            ui.add_space(8.0);
            ui.weak("Press Enter to open with the system default application.");
        });
}

fn render_text_header(
    ui: &mut egui::Ui,
    line_count: usize,
    total_bytes: u64,
    truncated: bool,
    settings: &PreviewSettings,
) {
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!(
            "{line_count} lines | {}",
            format_bytes(total_bytes)
        ));
        if truncated {
            ui.colored_label(
                Color32::from_rgb(230, 180, 75),
                format!(
                    "(Truncated: head up to {} KB / {} lines)",
                    settings.text_max_kb, settings.text_max_lines
                ),
            );
        }
    });
}

fn render_text_rows(ui: &mut egui::Ui, lines: &[String], show_nums: bool) {
    let row_height = 20.0;
    let avail_h = ui.available_height().max(1.0);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = row_height;
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        egui::ScrollArea::both()
            .id_salt("preview_text_scroll")
            .auto_shrink([false, false])
            .max_height(avail_h)
            .show_rows(ui, row_height, lines.len(), |ui, row_range| {
                for idx in row_range {
                    if let Some(line) = lines.get(idx) {
                        ui.horizontal(|ui| {
                            if show_nums {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{:>4} ", idx + 1))
                                            .monospace()
                                            .size(12.0)
                                            .color(Color32::GRAY),
                                    )
                                    .selectable(false),
                                );
                            }
                            ui.add(
                                egui::Label::new(RichText::new(line).monospace().size(12.5))
                                    .extend()
                                    .selectable(true),
                            );
                        });
                    }
                }
            });
    });
}
