use super::library::MediaCategory;
use super::*;

impl ZineApp {
    pub(super) fn filmstrip(&mut self, ctx: &egui::Context) {
        let height = if self.media_strip_open { 178. } else { 42. };
        egui::TopBottomPanel::bottom("filmstrip")
            .exact_height(height)
            .show(ctx, |ui| {
                if !self.media_strip_open {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.add_space(6.);
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 30.),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.strong("Project media");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if strip_chevron_button(
                                            ui,
                                            theme::Icon::ChevronUp,
                                            "Show media",
                                        )
                                        .clicked()
                                        {
                                            self.media_strip_open = true;
                                        }
                                    },
                                );
                            },
                        );
                    });
                    return;
                }
                if ui.rect_contains_pointer(ui.max_rect())
                    && !ui.input(|i| i.modifiers.ctrl || i.modifiers.command)
                {
                    let delta = ui.input_mut(|i| {
                        let delta = i.smooth_scroll_delta.x + i.smooth_scroll_delta.y;
                        i.smooth_scroll_delta = egui::Vec2::ZERO;
                        delta
                    });
                    self.media.strip_scroll = (self.media.strip_scroll - delta).max(0.);
                }

                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    ui.add_space(6.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.strong("Project media");
                            egui::ComboBox::from_id_salt("strip-media-category")
                                .width(110.)
                                .selected_text(match self.media.category {
                                    MediaCategory::Images => "Images",
                                    MediaCategory::Vectors => "Vector graphics",
                                    MediaCategory::Fonts => "Fonts",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut self.media.category,
                                        MediaCategory::Images,
                                        "Images",
                                    );
                                    ui.selectable_value(
                                        &mut self.media.category,
                                        MediaCategory::Vectors,
                                        "Vector graphics",
                                    );
                                    ui.selectable_value(
                                        &mut self.media.category,
                                        MediaCategory::Fonts,
                                        "Fonts",
                                    );
                                });
                            egui::ComboBox::from_id_salt("filmstrip_folder")
                                .width(140.)
                                .selected_text(if self.folder.is_empty() {
                                    "All media"
                                } else {
                                    &self.folder
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut self.folder,
                                        String::new(),
                                        "All media",
                                    );
                                    let folders = self.media_folders();
                                    for folder in folders {
                                        ui.selectable_value(
                                            &mut self.folder,
                                            folder.clone(),
                                            folder,
                                        );
                                    }
                                });
                            ui.checkbox(&mut self.unused, "Unused");
                            ui.add_sized(
                                [180., ui.spacing().interact_size.y],
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("Search media")
                                    .margin(egui::Margin::symmetric(8, 4))
                                    .vertical_align(egui::Align::Center),
                            );
                            ui.label(
                                RichText::new("Drag to page · double-click to place or replace")
                                    .size(11.)
                                    .color(MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if strip_chevron_button(
                                        ui,
                                        theme::Icon::ChevronDown,
                                        "Collapse media strip",
                                    )
                                    .clicked()
                                    {
                                        self.media_strip_open = false;
                                    }
                                },
                            );
                        },
                    );
                    ui.add_space(8.);
                    ui.separator();
                });
                let fonts = self.media.category == MediaCategory::Fonts;
                let ids = if fonts {
                    self.filtered_fonts()
                } else {
                    self.filtered_assets()
                };
                let strip = egui::ScrollArea::horizontal()
                    .id_salt("project-media-strip")
                    .horizontal_scroll_offset(self.media.strip_scroll)
                    .show_viewport(ui, |ui, viewport| {
                        let stride = 140.;
                        ui.set_min_size(egui::vec2(ids.len() as f32 * stride, 112.));
                        let first = (viewport.left() / stride).floor().max(0.) as usize;
                        let last = ((viewport.right() / stride).ceil() as usize).min(ids.len());
                        let origin = ui.min_rect().min;
                        for (index, id) in ids.iter().enumerate().take(last).skip(first) {
                            let rect = egui::Rect::from_min_size(
                                origin + egui::vec2(index as f32 * stride, 0.),
                                egui::vec2(132., 112.),
                            );
                            let mut tile = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            if fonts {
                                self.font_tile(&mut tile, ctx, *id, egui::vec2(132., 90.));
                            } else {
                                self.asset_tile(&mut tile, ctx, *id, egui::vec2(132., 90.), true);
                            }
                        }
                        if ids.is_empty() {
                            ui.label(
                                RichText::new("Import, drop, or paste photographs to begin.")
                                    .color(MUTED),
                            );
                        }
                    });
                self.media.strip_scroll = strip.state.offset.x;
            });
    }
}

fn strip_chevron_button(ui: &mut egui::Ui, icon: super::theme::Icon, tip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(26.), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        ui.painter().rect(
            rect,
            3.,
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    // Keep the 26 px hit target while drawing a larger chevron inside it.
    super::theme::paint_icon(ui.painter(), rect.shrink(4.), icon, visuals.fg_stroke.color);
    response.on_hover_text(tip)
}
