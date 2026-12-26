//! Shared color controls and an app-window eyedropper; sampled pixels never enter project media.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Target {
    Document,
    Page(usize),
    Text(u64),
    Fill(u64),
    Stroke(u64),
}
#[derive(Default)]
pub(super) struct ColorControls {
    palette: Vec<[u8; 3]>,
    picking: Option<Target>,
    image: Option<std::sync::Arc<egui::ColorImage>>,
    capture_wait: u8,
}
impl ColorControls {
    fn update_palette(&mut self, doc: &Document) {
        let mut colors = vec![doc.settings.background];
        for page in &doc.pages {
            if let Some(color) = page.background {
                colors.push(color);
            }
            for object in &page.objects {
                match object.kind {
                    ObjectKind::Text {
                        color, box_style, ..
                    } => {
                        colors.push(color);
                        if box_style.fill_enabled {
                            colors.push(box_style.fill);
                        }
                        if let Some(color) = box_style.stroke {
                            colors.push(color);
                        }
                    }
                    ObjectKind::Rectangle {
                        color,
                        fill_enabled,
                        stroke,
                        ..
                    }
                    | ObjectKind::Shape {
                        color,
                        fill_enabled,
                        stroke,
                        ..
                    } => {
                        if fill_enabled {
                            colors.push(color);
                        }
                        if let Some(color) = stroke {
                            colors.push(color);
                        }
                    }
                    ObjectKind::Image { stroke, .. } => {
                        if let Some(color) = stroke {
                            colors.push(color);
                        }
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        colors.retain(|color| seen.insert(*color));
        self.palette = colors;
    }
    pub(super) fn picker(
        &mut self,
        ui: &mut egui::Ui,
        color: &mut [u8; 3],
        target: Target,
    ) -> bool {
        let previous = *color;
        let popup_id = ui.auto_id_with("document-color-picker");
        let response = ui
            .add(
                egui::Button::new("   ")
                    .fill(Color32::from_rgb(color[0], color[1], color[2]))
                    .stroke(egui::Stroke::new(1_f32, Color32::from_gray(180)))
                    .min_size(egui::vec2(36., 20.)),
            )
            .on_hover_text(format!(
                "Color #{:02X}{:02X}{:02X}",
                color[0], color[1], color[2]
            ));
        if response.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(popup_id));
        }
        egui::popup_below_widget(
            ui,
            popup_id,
            &response,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                // Reserve enough width for the input-type/copy buttons and three
                // RGB drag values even when every channel has three digits.
                ui.set_width(336.);
                ui.spacing_mut().slider_width = 321.;
                let mut selected = Color32::from_rgb(color[0], color[1], color[2]);
                if egui::color_picker::color_picker_color32(
                    ui,
                    &mut selected,
                    egui::color_picker::Alpha::Opaque,
                ) {
                    *color = [selected.r(), selected.g(), selected.b()];
                }
                ui.separator();
                ui.label("Document colors");
                egui::ScrollArea::vertical()
                    .id_salt("document-colors")
                    .max_height(100.)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for c in &self.palette {
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(22., 22.),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    rect.shrink(1.),
                                    2.,
                                    Color32::from_rgb(c[0], c[1], c[2]),
                                );
                                ui.painter().rect_stroke(
                                    rect.shrink(1.),
                                    2.,
                                    egui::Stroke::new(1_f32, Color32::from_gray(120)),
                                    egui::StrokeKind::Inside,
                                );
                                if response
                                    .on_hover_text(format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
                                    .clicked()
                                {
                                    *color = *c;
                                }
                            }
                        });
                    });
                ui.separator();
                if theme::icon_text_button(ui, theme::Icon::Eyedropper, "Eyedropper", true)
                    .on_hover_text(
                        "Sample a color from anywhere in this app window; Escape cancels",
                    )
                    .clicked()
                {
                    self.picking = Some(target);
                    self.image = None;
                    self.capture_wait = 2;
                    ui.memory_mut(|memory| memory.close_popup());
                    ui.ctx().request_repaint();
                }
            },
        );
        *color != previous
    }
    fn sample(&self, point: egui::Pos2, area: egui::Rect) -> Option<[u8; 3]> {
        let image = self.image.as_ref()?;
        let x = ((point.x - area.left()) / area.width() * image.size[0] as f32)
            .floor()
            .clamp(0., image.size[0].saturating_sub(1) as f32) as usize;
        let y = ((point.y - area.top()) / area.height() * image.size[1] as f32)
            .floor()
            .clamp(0., image.size[1].saturating_sub(1) as f32) as usize;
        let pixel = image[(x, y)];
        Some([pixel.r(), pixel.g(), pixel.b()])
    }
    fn paint_preview(&self, ctx: &egui::Context) {
        let Some(point) = ctx.pointer_latest_pos() else {
            return;
        };
        let Some(color) = self.sample(point, ctx.screen_rect()) else {
            return;
        };
        let area = ctx.screen_rect();
        let size = egui::vec2(114., 34.);
        let x = if point.x + 20. + size.x <= area.right() {
            point.x + 20.
        } else {
            point.x - 20. - size.x
        };
        let y = if point.y + 22. + size.y <= area.bottom() {
            point.y + 22.
        } else {
            point.y - 22. - size.y
        };
        let min = egui::pos2(x.max(area.left()), y.max(area.top()));
        let rect = egui::Rect::from_min_size(min, size);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("eyedropper-preview"),
        ));
        painter.rect_filled(rect, 4., Color32::from_gray(25));
        painter.rect_stroke(
            rect,
            4.,
            egui::Stroke::new(1_f32, Color32::from_gray(130)),
            egui::StrokeKind::Inside,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(min + egui::vec2(6., 6.), egui::vec2(22., 22.)),
            2.,
            Color32::from_rgb(color[0], color[1], color[2]),
        );
        painter.text(
            min + egui::vec2(35., 17.),
            egui::Align2::LEFT_CENTER,
            format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]),
            egui::FontId::monospace(12.),
            Color32::WHITE,
        );
    }
}
impl ZineApp {
    pub(super) fn update_color_picker(&mut self, ctx: &egui::Context) {
        self.colors.update_palette(&self.doc);
        if self.colors.picking.is_none() {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.colors.picking = None;
            self.colors.image = None;
            return;
        }
        if self.colors.capture_wait > 0 {
            self.colors.capture_wait -= 1;
            if self.colors.capture_wait == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            ctx.request_repaint();
        }
        for event in ctx.input(|i| i.raw.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = event {
                self.colors.image = Some(image);
            }
        }
        egui::Area::new(egui::Id::new("eyedropper-surface"))
            .order(egui::Order::Foreground)
            .fixed_pos(ctx.screen_rect().min)
            .show(ctx, |ui| {
                ui.allocate_response(ctx.screen_rect().size(), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::Crosshair);
            });
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        // Sampling uses a stable window capture; keep the document stationary.
        ctx.input_mut(|input| {
            input.raw_scroll_delta = egui::Vec2::ZERO;
            input.smooth_scroll_delta = egui::Vec2::ZERO;
            input
                .events
                .retain(|event| !matches!(event, egui::Event::MouseWheel { .. }));
        });
        self.colors.paint_preview(ctx);
        self.status = "Eyedropper: click a color in this app window, or press Escape.".into();
        let point = ctx.input(|i| {
            if i.pointer.primary_clicked() {
                i.pointer.interact_pos()
            } else {
                None
            }
        });
        let Some(point) = point else {
            return;
        };
        let Some(color) = self.colors.sample(point, ctx.screen_rect()) else {
            return;
        };
        let target = self.colors.picking.take().unwrap();
        match target {
            Target::Document => self.doc.settings.background = color,
            Target::Page(page) => {
                if let Some(page) = self.doc.pages.get_mut(page) {
                    page.background = Some(color);
                }
            }
            Target::Text(id) | Target::Fill(id) | Target::Stroke(id) => {
                for page in &mut self.doc.pages {
                    if let Some(object) = page.objects.iter_mut().find(|o| o.id == id) {
                        match (&mut object.kind, target) {
                            (ObjectKind::Text { color: current, .. }, Target::Text(_)) => {
                                *current = color
                            }
                            (ObjectKind::Text { box_style, .. }, Target::Fill(_)) => {
                                box_style.fill = color;
                                box_style.fill_enabled = true;
                            }
                            (ObjectKind::Text { box_style, .. }, Target::Stroke(_)) => {
                                box_style.stroke = Some(color);
                            }
                            (
                                ObjectKind::Rectangle {
                                    color: current,
                                    fill_enabled,
                                    ..
                                }
                                | ObjectKind::Shape {
                                    color: current,
                                    fill_enabled,
                                    ..
                                },
                                Target::Fill(_),
                            ) => {
                                *current = color;
                                *fill_enabled = true;
                            }
                            (
                                ObjectKind::Rectangle { stroke, .. }
                                | ObjectKind::Shape { stroke, .. }
                                | ObjectKind::Image { stroke, .. },
                                Target::Stroke(_),
                            ) => *stroke = Some(color),
                            _ => {}
                        }
                    }
                }
            }
        }
        self.colors.update_palette(&self.doc);
        self.colors.image = None;
        self.status = format!(
            "Color sampled: #{:02X}{:02X}{:02X}",
            color[0], color[1], color[2]
        );
        // Consume the picking click so it cannot also select, draw, or move an object.
        ctx.input_mut(|input| {
            input.pointer = egui::PointerState::default();
            input
                .events
                .retain(|event| !matches!(event, egui::Event::PointerButton { .. }));
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_swatches_are_unique_and_remove_colors_of_deleted_elements() {
        let mut state = ColorControls::default();
        let mut doc = Document::default();
        doc.settings.background = [10, 20, 30];
        doc.pages[0].background = Some([10, 20, 30]);
        doc.pages[1].background = Some([30, 40, 50]);
        let id = doc.id();
        doc.pages[0].objects.push(zine::model::Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 0.,
            y: 0.,
            width: 20.,
            height: 20.,
            kind: ObjectKind::Rectangle {
                color: [80, 90, 100],
                fill_enabled: true,
                stroke: Some([10, 20, 30]),
                stroke_width: 0.3,
                rotation: 0.,
            },
        });
        state.update_palette(&doc);
        assert_eq!(
            state.palette,
            vec![[10, 20, 30], [80, 90, 100], [30, 40, 50]]
        );
        doc.pages[0].objects.clear();
        state.update_palette(&doc);
        assert_eq!(state.palette, vec![[10, 20, 30], [30, 40, 50]]);
    }
}
#[cfg(test)]
mod eyedropper_tests {
    use super::*;
    #[test]
    fn text_ink_fill_and_stroke_are_independent_eyedropper_targets_and_document_colors() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.insert_text_frame(
            0,
            egui::Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(60., 30.)),
        );
        app.finish_text_edit();
        for (target, picked) in [
            (Target::Text(id), [11, 22, 33]),
            (Target::Fill(id), [44, 55, 66]),
            (Target::Stroke(id), [77, 88, 99]),
        ] {
            app.colors.picking = Some(target);
            app.colors.image = Some(std::sync::Arc::new(egui::ColorImage::new(
                [10, 10],
                Color32::from_rgb(picked[0], picked[1], picked[2]),
            )));
            for pressed in [true, false] {
                let point = egui::pos2(20., 20.);
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(200., 100.),
                        )),
                        events: vec![
                            egui::Event::PointerMoved(point),
                            egui::Event::PointerButton {
                                pos: point,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| app.update_color_picker(ctx),
                );
            }
        }
        let ObjectKind::Text {
            color, box_style, ..
        } = &mut app.doc.pages[0].objects[0].kind
        else {
            panic!()
        };
        assert_eq!(*color, [11, 22, 33]);
        assert_eq!(box_style.fill, [44, 55, 66]);
        assert!(box_style.fill_enabled);
        assert_eq!(box_style.stroke, Some([77, 88, 99]));
        assert!(app.colors.palette.contains(&[11, 22, 33]));
        assert!(app.colors.palette.contains(&[44, 55, 66]));
        assert!(app.colors.palette.contains(&[77, 88, 99]));
        box_style.fill_enabled = false;
        app.colors.update_palette(&app.doc);
        assert!(!app.colors.palette.contains(&[44, 55, 66]));
        assert!(app.colors.palette.contains(&[77, 88, 99]));
    }
    #[test]
    fn eyedropper_samples_viewport_pixels_and_writes_only_its_target() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.colors.picking = Some(Target::Page(1));
        app.colors.image = Some(std::sync::Arc::new(egui::ColorImage::new(
            [100, 50],
            Color32::from_rgb(17, 89, 130),
        )));
        let point = egui::pos2(90., 30.);
        for pressed in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(200., 100.),
                )),
                events: vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.update_color_picker(ctx));
        }
        assert_eq!(app.doc.pages[1].background, Some([17, 89, 130]));
        assert_eq!(app.doc.pages[0].background, None);
        assert!(app.colors.picking.is_none());
        assert!(app.colors.image.is_none());
        assert!(app.colors.palette.contains(&[17, 89, 130]));
    }
}
