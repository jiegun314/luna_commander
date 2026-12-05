use crate::io::preview::PreviewContent;
use crate::state::preview::{ImageZoomMode, PreviewState};
use crate::ui::icons::add_square_icon_button;
use crate::ui::pane_view::format_bytes;
use egui::{Color32, RichText};
use lucide_icons::Icon;

/// Renders the right-docked read-only Quick View / Preview panel.
/// Returns `true` if the user clicked the close button.
pub fn render_preview_panel(ui: &mut egui::Ui, preview: &mut PreviewState) -> bool {
    let mut close_clicked = false;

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

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if add_square_icon_button(ui, Icon::X, false, true)
                        .on_hover_text("Close preview (F3 / Ctrl+Q)")
                        .clicked()
                    {
                        close_clicked = true;
                    }
                    ui.toggle_value(&mut preview.show_line_numbers, "#")
                        .on_hover_text("Toggle line numbers");
                });
            });

            ui.separator();

            if preview.is_loading {
                ui.weak("Loading preview...");
                return;
            }

            let active_req_id = preview.active_request_id;
            if let PreviewContent::Image {
                width,
                height,
                rgba,
                ..
            } = &preview.content
            {
                let needs_upload = preview
                    .image_texture
                    .as_ref()
                    .is_none_or(|(id, _)| *id != active_req_id);
                if needs_upload {
                    let color_image = egui::ColorImage::from_rgba_unmultiplied(
                        [*width as usize, *height as usize],
                        rgba,
                    );
                    let handle = ui.ctx().load_texture(
                        format!("preview_image_{active_req_id}"),
                        color_image,
                        egui::TextureOptions::LINEAR,
                    );
                    preview.image_texture = Some((active_req_id, handle));
                }
            }

            let tex_id = preview.image_texture.as_ref().map(|(_, h)| h.id());
            let mut viewport = preview.image_viewport;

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

                    let image_size = egui::vec2((*width as f32).max(1.0), (*height as f32).max(1.0));
                    let est_viewport = ui.available_size().max(egui::vec2(60.0, 60.0));
                    let zoom_pct =
                        (viewport.effective_zoom(image_size, est_viewport) * 100.0).round();

                    ui.horizontal_wrapped(|ui| {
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
                        ui.weak(format!("{zoom_pct:.0}%"));
                        ui.weak("滚轮缩放 · 拖拽平移 · 双击 1:1");
                    });
                    ui.separator();

                    if let Some(tid) = tex_id {
                        let avail = ui.available_size().max(egui::vec2(60.0, 60.0));
                        let (canvas_rect, canvas_resp) =
                            ui.allocate_exact_size(avail, egui::Sense::click_and_drag());

                        if canvas_resp.double_clicked() {
                            viewport.toggle_fit_or_1x();
                        }
                        if canvas_resp.dragged_by(egui::PointerButton::Primary) {
                            viewport.pan_by(
                                canvas_resp.drag_delta(),
                                image_size,
                                canvas_rect.size(),
                            );
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        } else if canvas_resp.hovered() {
                            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                            if scroll_y.abs() > 0.01 {
                                let factor = (scroll_y * 0.0025).exp();
                                let pointer_rel = canvas_resp
                                    .hover_pos()
                                    .map_or(egui::Vec2::ZERO, |p| p - canvas_rect.center());
                                viewport.zoom_around_pointer(
                                    factor,
                                    pointer_rel,
                                    image_size,
                                    canvas_rect.size(),
                                );
                            }
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }

                        if ui.is_rect_visible(canvas_rect) {
                            let eff_zoom =
                                viewport.effective_zoom(image_size, canvas_rect.size());
                            let disp_size = image_size * eff_zoom;
                            let img_center = canvas_rect.center() + viewport.pan;
                            let img_rect = egui::Rect::from_center_size(img_center, disp_size);
                            let clipped = ui.painter().with_clip_rect(canvas_rect);
                            clipped.image(
                                tid,
                                img_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::WHITE,
                            );
                        }
                    }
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
                        .max_height(ui.available_height().max(80.0))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(header_hex_dump).monospace().size(12.0),
                                )
                                .selectable(true),
                            );
                        });
                }
                PreviewContent::Text {
                    lines,
                    truncated,
                    total_bytes,
                    line_count,
                } => {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!(
                            "{line_count} lines | {}",
                            format_bytes(*total_bytes)
                        ));
                        if *truncated {
                            ui.colored_label(
                                Color32::from_rgb(230, 180, 75),
                                "(Truncated: head up to 256 KB / 2,000 lines)",
                            );
                        }
                    });
                    ui.separator();

                    let row_height = 20.0;
                    let show_nums = preview.show_line_numbers;
                    let avail_h = ui.available_height().max(80.0);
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
                                                egui::Label::new(
                                                    RichText::new(line).monospace().size(12.5),
                                                )
                                                .extend()
                                                .selectable(true),
                                            );
                                        });
                                    }
                                }
                            });
                    });
                }
            }
            preview.image_viewport = viewport;
        });

    close_clicked
}
