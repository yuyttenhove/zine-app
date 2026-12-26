//! Empty text boxes are drawn on the page; hints never enter document content.
use super::*;
#[cfg(test)]
use egui::vec2;
use egui::{pos2, Rect};
fn shape_draft(tool: Tool, start: egui::Pos2, mut end: egui::Pos2, free: bool) -> Object {
    let line = tool == Tool::Line;
    if !line && !free {
        let delta = end - start;
        let side = delta.x.abs().max(delta.y.abs());
        end = start
            + egui::vec2(
                if delta.x < 0. { -side } else { side },
                if delta.y < 0. { -side } else { side },
            );
    }
    let rect = Rect::from_two_pos(start, end);
    let center = start + (end - start) / 2.;
    Object {
        id: 0,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: if line {
            center.x - start.distance(end) / 2.
        } else {
            rect.left()
        },
        y: if line { center.y - 0.5 } else { rect.top() },
        width: if line {
            start.distance(end)
        } else {
            rect.width()
        },
        height: if line { 1. } else { rect.height() },
        kind: ObjectKind::Shape {
            shape: if line {
                zine::model::ShapeKind::Line
            } else {
                zine::model::ShapeKind::Ellipse
            },
            color: [120, 150, 155],
            fill_enabled: !line,
            stroke: if line { Some([35, 37, 39]) } else { None },
            stroke_width: 0.3,
            rotation: if line {
                (end.y - start.y).atan2(end.x - start.x).to_degrees()
            } else {
                0.
            },
        },
    }
}

impl ZineApp {
    pub(super) fn insert_text_frame(&mut self, page: usize, rect: Rect) -> u64 {
        let id = self.doc.id();
        self.doc.pages[page].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: rect.left(),
            y: rect.top(),
            width: rect.width(),
            height: rect.height(),
            kind: ObjectKind::Text {
                text: String::new(),
                font: TextFont::Sans,
                alignment: TextAlign::Left,
                size: 14.,
                color: [35, 37, 39],
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        self.page = page;
        self.selected = Some(id);
        self.selection.clear();
        self.tool = Tool::Select;
        self.begin_text_edit(page, id);
        id
    }
    pub(super) fn insert_rectangle_frame(&mut self, page: usize, rect: Rect) -> u64 {
        let id = self.doc.id();
        self.doc.pages[page].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: rect.left(),
            y: rect.top(),
            width: rect.width(),
            height: rect.height(),
            kind: ObjectKind::Rectangle {
                color: [120, 150, 155],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.,
            },
        });
        self.page = page;
        self.selected = Some(id);
        self.selection.clear();
        self.tool = Tool::Select;
        id
    }
    pub(super) fn draw_text_tool(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        page: usize,
        paper: Rect,
        scale: f32,
    ) {
        if !matches!(
            self.tool,
            Tool::Text | Tool::Rectangle | Tool::Ellipse | Tool::Line
        ) || self.canvas_panning
        {
            self.text_draw = None;
            return;
        }
        let response = ui
            .interact(
                paper.intersect(ui.clip_rect()),
                ui.id().with(("draw-text", page)),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        if response.drag_started() {
            if let Some(origin) = ctx
                .input(|i| i.pointer.press_origin())
                .filter(|p| paper.contains(*p))
            {
                let local = (origin - paper.min) / scale;
                self.text_draw = Some((page, [local.x, local.y]));
                self.page = page;
                self.selected = None;
                self.selection.clear();
            }
        }
        if let Some((source, start)) = self.text_draw {
            if source != page {
                return;
            }
            if let Some(pointer) = ctx.pointer_latest_pos() {
                let local = (pointer - paper.min) / scale;
                let end = pos2(
                    local.x.clamp(0., self.doc.settings.width),
                    local.y.clamp(0., self.doc.settings.height),
                );
                if matches!(self.tool, Tool::Ellipse | Tool::Line) {
                    let mut draft = shape_draft(
                        self.tool,
                        pos2(start[0], start[1]),
                        end,
                        ctx.input(|i| i.modifiers.shift),
                    );
                    super::objects::paint_rectangle(ui.painter(), &draft, paper, scale);
                    if ctx.input(|i| i.pointer.primary_released()) {
                        self.text_draw = None;
                        if draft.width >= 2. && draft.height > 0. {
                            draft.id = self.doc.id();
                            self.selected = Some(draft.id);
                            self.doc.pages[page].objects.push(draft);
                            self.tool = Tool::Select;
                        } else {
                            self.status = "Drag to draw a larger shape.".into();
                        }
                    }
                } else {
                    let rect = Rect::from_two_pos(pos2(start[0], start[1]), end);
                    let preview = Rect::from_min_size(
                        paper.min + rect.min.to_vec2() * scale,
                        rect.size() * scale,
                    );
                    ui.painter().rect_filled(
                        preview,
                        0.,
                        egui::Color32::from_rgba_unmultiplied(102, 150, 203, 24),
                    );
                    ui.painter().rect_stroke(
                        preview,
                        0.,
                        egui::Stroke::new(1_f32, BLUE),
                        egui::StrokeKind::Inside,
                    );
                    if ctx.input(|i| i.pointer.primary_released()) {
                        self.text_draw = None;
                        if rect.width() >= 2. && rect.height() >= 2. {
                            if self.tool == Tool::Rectangle {
                                self.insert_rectangle_frame(page, rect);
                            } else {
                                self.insert_text_frame(page, rect);
                            }
                        } else {
                            self.status = "Drag to draw a larger box.".into();
                        }
                    }
                }
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.text_draw = None;
            self.tool = Tool::Select;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drawn_empty_text_has_requested_geometry_and_no_placeholder_content() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.insert_text_frame(0, Rect::from_min_size(pos2(23., 31.), vec2(54., 27.)));
        let object = app.doc.pages[0]
            .objects
            .iter()
            .find(|o| o.id == id)
            .unwrap();
        assert_eq!(
            (object.x, object.y, object.width, object.height),
            (23., 31., 54., 27.)
        );
        let ObjectKind::Text { text, .. } = &object.kind else {
            panic!()
        };
        assert!(text.is_empty());
        assert_eq!(app.editing_text, Some((0, id)));
        let saved = serde_json::to_string(&app.doc).unwrap();
        assert!(!saved.contains("Click to add text"));
    }
    #[test]
    fn drawn_rectangle_has_requested_geometry_and_persistent_appearance() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.insert_rectangle_frame(1, Rect::from_min_size(pos2(17., 23.), vec2(44., 31.)));
        let object = app.doc.pages[1]
            .objects
            .iter()
            .find(|o| o.id == id)
            .unwrap();
        assert_eq!(
            (object.x, object.y, object.width, object.height),
            (17., 23., 44., 31.)
        );
        assert_eq!(app.editing_text, None);
        assert_eq!(app.selected, Some(id));
        let ObjectKind::Rectangle {
            fill_enabled,
            stroke,
            rotation,
            ..
        } = object.kind
        else {
            panic!()
        };
        assert!(fill_enabled);
        assert_eq!(stroke, None);
        assert_eq!(rotation, 0.);
    }
    #[test]
    fn new_documents_are_ten_pages_with_untitled_filename() {
        let doc = Document::default();
        assert_eq!(doc.pages.len(), 10);
        assert_eq!(format!("{}.zine", doc.title), "untitled.zine");
    }
    #[test]
    fn native_draw_circle_shift_ellipse_and_lines_retain_geometry_and_style() {
        for (tool, shift, end) in [
            (Tool::Ellipse, false, pos2(180., 160.)),
            (Tool::Ellipse, true, pos2(180., 160.)),
            (Tool::Line, false, pos2(180., 100.)),
            (Tool::Line, false, pos2(80., 180.)),
            (Tool::Line, false, pos2(50., 50.)),
        ] {
            let ctx = egui::Context::default();
            let mut app = ZineApp::new(&ctx);
            app.tool = tool;
            let paper = Rect::from_min_size(pos2(40., 40.), vec2(296., 420.));
            let start = pos2(80., 100.);
            let modifiers = egui::Modifiers {
                shift,
                ..Default::default()
            };
            for (point, pressed) in [
                (start, None),
                (start, Some(true)),
                (end, None),
                (end, Some(false)),
            ] {
                let mut events = vec![egui::Event::PointerMoved(point)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    });
                }
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(500., 550.))),
                        events,
                        modifiers,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.draw_text_tool(ui, ctx, 0, paper, 2.));
                    },
                );
            }
            assert_eq!(app.doc.pages[0].objects.len(), 1);
            let object = &app.doc.pages[0].objects[0];
            if tool == Tool::Ellipse {
                assert_eq!(object.width, 50.);
                assert_eq!(object.height, if shift { 30. } else { 50. });
                assert!(matches!(
                    object.kind,
                    ObjectKind::Shape {
                        shape: zine::model::ShapeKind::Ellipse,
                        fill_enabled: true,
                        ..
                    }
                ));
            } else {
                let geometry = zine::typography::text_geometry(object).unwrap();
                for (actual, screen) in [
                    geometry.world([0., object.height / 2.]),
                    geometry.world([object.width, object.height / 2.]),
                ]
                .into_iter()
                .zip([start, end])
                {
                    let expected = (screen - paper.min) / 2.;
                    assert!(
                        (actual[0] - expected.x).abs() < 0.001
                            && (actual[1] - expected.y).abs() < 0.001
                    );
                }
                assert!(matches!(
                    object.kind,
                    ObjectKind::Shape {
                        shape: zine::model::ShapeKind::Line,
                        fill_enabled: false,
                        stroke: Some(_),
                        ..
                    }
                ));
            }
            app.doc.validate().unwrap();
            assert_eq!(
                serde_json::from_str::<Document>(&serde_json::to_string(&app.doc).unwrap())
                    .unwrap(),
                app.doc
            );
            assert!(app.tool == Tool::Select);
        }
    }

    #[test]
    fn native_drag_draws_text_and_rectangle_at_pointer_geometry() {
        for tool in [Tool::Text, Tool::Rectangle] {
            let ctx = egui::Context::default();
            let mut app = ZineApp::new(&ctx);
            app.tool = tool;
            let paper = Rect::from_min_size(pos2(40., 40.), vec2(296., 420.));
            let start = pos2(80., 100.);
            let end = pos2(180., 160.);
            for (point, pressed) in [
                (start, None),
                (start, Some(true)),
                (end, None),
                (end, Some(false)),
            ] {
                let mut events = vec![egui::Event::PointerMoved(point)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(500., 550.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.draw_text_tool(ui, ctx, 0, paper, 2.));
                    },
                );
            }
            assert_eq!(app.doc.pages[0].objects.len(), 1);
            let object = &app.doc.pages[0].objects[0];
            assert_eq!(
                (object.x, object.y, object.width, object.height),
                (20., 30., 50., 30.)
            );
            if let ObjectKind::Text { text, .. } = &object.kind {
                assert!(text.is_empty());
            } else {
                assert!(tool == Tool::Rectangle);
            }
        }
    }
}
