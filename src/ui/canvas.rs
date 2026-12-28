use super::*;
use theme::{icon_button, Icon};

impl ZineApp {
    pub(super) fn paint_paper(&self, p: &egui::Painter, r: egui::Rect, scale: f32, page: usize) {
        let s = &self.doc.settings;
        let background = self.doc.pages[page].background.unwrap_or(s.background);
        p.rect_filled(
            r.translate(egui::vec2(4., 5.)),
            0.,
            Color32::from_black_alpha(65),
        );
        p.rect_filled(
            r.expand(s.bleed * scale),
            0.,
            Color32::from_rgb(background[0], background[1], background[2]),
        );
        p.rect_stroke(
            r,
            0.,
            egui::Stroke::new(1_f32, Color32::from_gray(25)),
            egui::StrokeKind::Inside,
        );
        if self.guides {
            dashed_rect(
                p,
                r.expand(s.bleed * scale),
                Color32::from_rgb(180, 104, 101),
            );
            let left_page = s.facing && page % 2 == 1;
            let left = if left_page {
                s.margin_outside
            } else {
                s.margin_inside
            };
            let right = if left_page {
                s.margin_inside
            } else {
                s.margin_outside
            };
            dashed_rect(
                p,
                egui::Rect::from_min_max(
                    r.min + egui::vec2(left, s.margin_top) * scale,
                    r.max - egui::vec2(right, s.margin_bottom) * scale,
                ),
                Color32::from_rgba_unmultiplied(101, 151, 204, 145),
            );
        }
    }
    pub(super) fn editor(&mut self, ctx: &egui::Context) {
        self.context_toolbar(ctx);
        self.filmstrip(ctx);
        egui::SidePanel::left("tools")
            .exact_width(66.)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(12.);
                for (icon, tool, tip, enabled) in [
                    (Icon::Select, Some(Tool::Select), "Select / transform", true),
                    (
                        Icon::Hand,
                        Some(Tool::Hand),
                        "Hand / pan · hold Space temporarily",
                        true,
                    ),
                    (
                        Icon::Crop,
                        Some(Tool::Crop),
                        "Crop · transform the original behind a fixed crop",
                        self.selected_image().is_some(),
                    ),
                    (Icon::Text, Some(Tool::Text), "Text · draw a text box", true),
                    (Icon::Rectangle, Some(Tool::Rectangle), "Rectangle", true),
                    (
                        Icon::Ellipse,
                        Some(Tool::Ellipse),
                        "Ellipse · draw a circle, hold Shift for an ellipse",
                        true,
                    ),
                    (Icon::Line, Some(Tool::Line), "Line · drag to draw", true),
                    (
                        Icon::Scissors,
                        Some(Tool::Cut),
                        "Cut · click an element to move it to the clipboard",
                        true,
                    ),
                ] {
                    if icon_button(ui, icon, 42., tool == Some(self.tool), enabled, tip).clicked() {
                        if let Some(tool) = tool {
                            match tool {
                                Tool::Select
                                | Tool::Hand
                                | Tool::Text
                                | Tool::Rectangle
                                | Tool::Ellipse
                                | Tool::Line
                                | Tool::Cut => {
                                    self.finish_crop(false);
                                    self.finish_text_edit();
                                    self.tool = tool;
                                }
                                Tool::Crop => self.start_crop(),
                            }
                        }
                    }
                    ui.add_space(3.);
                }
            });
        self.navigator(ctx);
        self.inspector(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PASTEBOARD))
            .show(ctx, |ui| {
                egui::TopBottomPanel::bottom("layout_help")
                    .exact_height(25.)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(theme::PASTEBOARD.gamma_multiply(0.9))
                            .inner_margin(egui::Margin::symmetric(8, 0)),
                    )
                    .show_inside(ui, |ui| self.layout_help(ui));
                let canvas = ui.available_rect_before_wrap();
                ui.scope_builder(egui::UiBuilder::new().max_rect(canvas), |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(canvas));
                    self.document_view(ui, ctx);
                });
            });
    }
    fn layout_help(&self, ui: &mut egui::Ui) {
        let help = if self.crop.is_some() {
            "Crop · Drag image · Scale corners · Shift: free scale · Ctrl: 5° rotation"
        } else {
            match self.tool {
                Tool::Cut => "Cut · Click an element to cut it to the clipboard · Ctrl+V to paste",
                Tool::Text => "Text · Drag to draw a text box · Double-click text to edit",
                Tool::Ellipse => "Ellipse · Drag to draw a circle · Shift: free proportions",
                Tool::Rectangle => "Rectangle · Drag to draw",
                Tool::Line => "Line · Drag to draw · Ctrl: 5° steps",
                Tool::Hand => "Hand · Drag to pan · Hold Space and move to pan temporarily",
                _ => "Drag: move · Shift-drag: constrain · Ctrl+C/V: copy/paste · Ctrl+wheel: zoom",
            }
        };
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_height(25.);
            ui.add(egui::Label::new(egui::RichText::new(help).small().color(MUTED)).truncate());
        });
    }
    pub(super) fn crop_controls(&mut self, ui: &mut egui::Ui) -> [egui::Response; 6] {
        let done = ui.button("Done");
        if done.clicked() {
            self.finish_crop(false);
        }
        let cancel = ui.button("Cancel");
        if cancel.clicked() {
            self.finish_crop(true);
        }
        let [left, right, horizontal, vertical] = self.image_actions(ui);
        [done, cancel, left, right, horizontal, vertical]
    }
    fn image_actions(&mut self, ui: &mut egui::Ui) -> [egui::Response; 4] {
        let crop = self.crop.is_some();
        let responses = [
            (Icon::RotateLeft, "Rotate 90° counterclockwise"),
            (Icon::Rotate, "Rotate 90° clockwise"),
            (Icon::MirrorHorizontal, "Mirror horizontally"),
            (Icon::MirrorVertical, "Mirror vertically"),
        ]
        .map(|(icon, tip)| icon_button(ui, icon, 32., false, self.selected_image().is_some(), tip));
        if let Some(action) = responses.iter().position(|r| r.clicked()) {
            if let Some((index, _, mut geometry)) = self.selected_image() {
                if crop {
                    let corners = geometry.source_corners();
                    let center = [
                        (corners[0][0] + corners[2][0]) / 2.,
                        (corners[0][1] + corners[2][1]) / 2.,
                    ];
                    match action {
                        0 => geometry.rotate_source(-90., center),
                        1 => geometry.rotate_source(90., center),
                        2 => geometry.mirror_source(true),
                        _ => geometry.mirror_source(false),
                    }
                } else {
                    match action {
                        0 => geometry.frame.rotation -= 90.,
                        1 => geometry.frame.rotation += 90.,
                        2 => {
                            geometry.source[0] = -geometry.source[0];
                            geometry.source[2] = -geometry.source[2];
                            geometry.source[4] = geometry.frame.width - geometry.source[4];
                        }
                        _ => {
                            geometry.source[1] = -geometry.source[1];
                            geometry.source[3] = -geometry.source[3];
                            geometry.source[5] = geometry.frame.height - geometry.source[5];
                        }
                    }
                }
                geometry.write(&mut self.doc.pages[self.page].objects[index]);
            }
        }
        responses
    }

    fn context_toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("context_toolbar")
            .exact_height(46.)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    self.snapping_menu(ui);
                    ui.separator();
                    if self.selection_locked() {
                        ui.disable();
                    }
                    let can_align = self.crop.is_none() && self.selected_ids().len() > 1;
                    for (icon, tip, alignment) in [
                        (
                            Icon::AlignLeft,
                            "Align left edges",
                            grouping::Alignment::Left,
                        ),
                        (
                            Icon::AlignCenter,
                            "Align horizontal centers",
                            grouping::Alignment::Center,
                        ),
                        (
                            Icon::AlignRight,
                            "Align right edges",
                            grouping::Alignment::Right,
                        ),
                        (Icon::AlignTop, "Align top edges", grouping::Alignment::Top),
                        (
                            Icon::AlignMiddle,
                            "Align vertical centers",
                            grouping::Alignment::Middle,
                        ),
                        (
                            Icon::AlignBottom,
                            "Align bottom edges",
                            grouping::Alignment::Bottom,
                        ),
                    ] {
                        if icon_button(ui, icon, 32., false, can_align, tip).clicked() {
                            self.align_selection(alignment);
                        }
                    }
                    ui.separator();
                    let kind = self
                        .selected
                        .and_then(|id| {
                            self.doc.pages[self.page]
                                .objects
                                .iter()
                                .find(|o| o.id == id)
                        })
                        .map(|o| o.kind.clone());
                    if self.selected_ids().len() > 1 {
                        // Group transforms use their own oriented frame below.
                    } else if matches!(kind, Some(ObjectKind::Image { .. })) {
                        if self.crop.is_some() {
                            self.crop_controls(ui);
                        } else {
                            if theme::icon_text_button(ui, Icon::Crop, "Crop", true).clicked() {
                                self.start_crop();
                            }
                            self.image_actions(ui);
                        }
                        ui.separator();
                    } else if matches!(kind, Some(ObjectKind::Text { .. })) {
                        self.text_toolbar(ui);
                        ui.separator();
                    }
                    self.transform_toolbar(ui);
                });
            });
    }
    fn transform_toolbar(&mut self, ui: &mut egui::Ui) {
        if self.selected_ids().len() > 1 {
            if let Some(mut geometry) = self.selected_group_frame() {
                let before = geometry.frame;
                ui.label("W");
                let mut w = before.width;
                if number_toolbar(ui, &mut w, " mm") {
                    let factor = w.max(0.5) / before.width;
                    geometry.frame.width = w.max(0.5);
                    geometry.frame.height = before.height * factor;
                }
                ui.label("H");
                let mut h = geometry.frame.height;
                if number_toolbar(ui, &mut h, " mm") {
                    let factor = h.max(0.5) / before.height;
                    geometry.frame.height = h.max(0.5);
                    geometry.frame.width = before.width * factor;
                }
                theme::icon(ui, Icon::Rotate, 20.);
                number_toolbar(ui, &mut geometry.frame.rotation, "°");
                self.transform_group(self.page, &self.selected_ids(), before, geometry.frame);
            }
            return;
        }
        let Some(index) = self.selected.and_then(|id| {
            self.doc.pages[self.page]
                .objects
                .iter()
                .position(|o| o.id == id)
        }) else {
            return;
        };
        let object = self.doc.pages[self.page].objects[index].clone();
        let image = self.selected_image();
        let Some(mut g) = image
            .as_ref()
            .map(|(_, _, g)| *g)
            .or_else(|| zine::typography::text_geometry(&object))
        else {
            return;
        };
        let line = matches!(
            object.kind,
            ObjectKind::Shape {
                shape: ShapeKind::Line,
                ..
            }
        );
        let mut width = g.frame.width;
        let mut height = g.frame.height;
        ui.label("W");
        let mut changed = ui
            .add(
                super::fine_drag::DragValue::new(&mut width)
                    .range(0.5..=5000.)
                    .suffix(" mm"),
            )
            .changed();
        if !line {
            ui.label("H");
            changed |= ui
                .add(
                    super::fine_drag::DragValue::new(&mut height)
                        .range(0.5..=5000.)
                        .suffix(" mm"),
                )
                .changed();
        }
        if changed {
            g.resize_frame([0., 0., width, height], self.crop.is_none());
        }
        theme::icon(ui, Icon::Rotate, 20.);
        let crop = self.crop.is_some();
        let mut angle = if crop {
            g.source[1].atan2(g.source[0]).to_degrees()
        } else {
            g.frame.rotation
        };
        let old = angle;
        if ui
            .add(
                super::fine_drag::DragValue::new(&mut angle)
                    .speed(0.2)
                    .suffix("°"),
            )
            .changed()
        {
            changed = true;
            angle = super::objects::constrained_angle(angle, false);
            if crop {
                g.rotate_source(angle - old, [g.frame.width / 2., g.frame.height / 2.]);
            } else {
                g.frame.rotation = angle;
            }
        }
        if !changed {
            return;
        }
        let target = &mut self.doc.pages[self.page].objects[index];
        if image.is_some() {
            g.write(target);
        } else {
            target.x = g.frame.x;
            target.y = g.frame.y;
            target.width = g.frame.width;
            target.height = g.frame.height;
            if let ObjectKind::Text { rotation, .. }
            | ObjectKind::Rectangle { rotation, .. }
            | ObjectKind::Shape { rotation, .. } = &mut target.kind
            {
                *rotation = g.frame.rotation;
            }
        }
    }
}
fn dashed_rect(p: &egui::Painter, r: egui::Rect, color: Color32) {
    for (a, b) in [
        (r.left_top(), r.right_top()),
        (r.right_top(), r.right_bottom()),
        (r.right_bottom(), r.left_bottom()),
        (r.left_bottom(), r.left_top()),
    ] {
        let delta = b - a;
        let length = delta.length();
        if length <= 0. {
            continue;
        }
        let dir = delta / length;
        let mut n = 0.;
        while n < length {
            p.line_segment(
                [a + dir * n, a + dir * (n + 5.).min(length)],
                egui::Stroke::new(1_f32, color),
            );
            n += 9.;
        }
    }
}

fn number_toolbar(ui: &mut egui::Ui, value: &mut f32, suffix: &str) -> bool {
    ui.add(
        super::fine_drag::DragValue::new(value)
            .speed(0.2)
            .suffix(suffix),
    )
    .changed()
}

#[cfg(test)]
mod interaction_tests {
    use super::*;

    fn canvas_frame(app: &mut ZineApp, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800., 600.),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.draw_objects(
                    ui,
                    ctx,
                    0,
                    egui::Rect::from_min_size(egui::pos2(50., 50.), egui::vec2(148., 210.)),
                    1.,
                );
            });
        });
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn overview_reveals_active_page_and_preserves_manual_browsing() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let mut time = 0.;
        let mut render = |app: &mut ZineApp, events: Vec<egui::Event>| {
            time += 0.05;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 500.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.navigator(ctx);
                    egui::CentralPanel::default().show(ctx, |_| {});
                },
            )
        };
        let marker = |output: &egui::FullOutput| {
            output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.stroke.color == BLUE && r.stroke.width == 2. => {
                    Some((r.rect, s.clip_rect))
                }
                _ => None,
            })
        };
        render(&mut app, vec![]);
        app.page = 9;
        app.add_object(Tool::Rectangle);
        let object_id = app.selected.unwrap();
        for _ in 0..15 {
            render(&mut app, vec![]);
        }
        let (rect, clip) = marker(&render(&mut app, vec![])).expect("active row was not painted");
        assert!(
            clip.contains_rect(rect),
            "last page was not revealed: {rect:?} in {clip:?}"
        );
        // Browsing upwards must not continuously pull the overview back down.
        render(
            &mut app,
            vec![
                egui::Event::PointerMoved(egui::pos2(100., 200.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., 800.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for _ in 0..15 {
            render(&mut app, vec![]);
        }
        if let Some((rect, clip)) = marker(&render(&mut app, vec![])) {
            assert!(
                !clip.intersects(rect),
                "manual overview browsing was overridden"
            );
        }
        app.select_object(9, object_id, false, false);
        for _ in 0..15 {
            render(&mut app, vec![]);
        }
        let (rect, clip) = marker(&render(&mut app, vec![])).expect("selection reveal failed");
        assert!(clip.contains_rect(rect));
        // A layout toggle must reveal the same active page at its new row.
        app.doc.settings.facing = false;
        for _ in 0..15 {
            render(&mut app, vec![]);
        }
        let (rect, clip) = marker(&render(&mut app, vec![])).expect("layout-toggle reveal failed");
        assert!(clip.contains_rect(rect));
    }

    #[test]
    fn pointer_move_and_resize_accumulate_across_frames() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.add_object(Tool::Rectangle);
        let object = &mut app.doc.pages[0].objects[0];
        object.x = 10.;
        object.y = 10.;
        object.width = 60.;
        object.height = 40.;
        let start = egui::pos2(75., 75.);
        canvas_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(start)]);
        canvas_frame(&mut app, &ctx, vec![button(start, true)]);
        for pos in [
            egui::pos2(85., 85.),
            egui::pos2(95., 95.),
            egui::pos2(105., 105.),
        ] {
            canvas_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(pos)]);
        }
        canvas_frame(&mut app, &ctx, vec![button(egui::pos2(105., 105.), false)]);
        let object = &app.doc.pages[0].objects[0];
        assert_eq!((object.x, object.y), (40., 40.));
        let handle = egui::pos2(150., 130.);
        canvas_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(handle)]);
        canvas_frame(&mut app, &ctx, vec![button(handle, true)]);
        for pos in [egui::pos2(160., 140.), egui::pos2(170., 150.)] {
            canvas_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(pos)]);
        }
        canvas_frame(&mut app, &ctx, vec![button(egui::pos2(170., 150.), false)]);
        let object = &app.doc.pages[0].objects[0];
        assert_eq!((object.width, object.height), (80., 60.));
        assert_eq!((object.x, object.y), (40., 40.));
    }

    #[test]
    fn all_three_workspaces_render_without_mutating_the_document() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.add_object(Tool::Text);
        let original = app.doc.clone();
        for mode in [Mode::Setup, Mode::Edit, Mode::Media] {
            app.mode = mode;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 960.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    app.top(ctx);
                    match mode {
                        Mode::Setup => app.setup(ctx),
                        Mode::Edit => app.editor(ctx),
                        Mode::Media => app.library(ctx),
                    }
                },
            );
            assert!(!output.shapes.is_empty());
            assert_eq!(app.doc, original);
        }
    }
    #[test]
    fn blank_facing_page_click_activates_the_target_page() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.page = 1;
        app.canvas_scroll_to = Some(1);
        let render = |app: &mut ZineApp, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 960.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.top(ctx);
                    app.editor(ctx);
                },
            )
        };
        let output = render(&mut app, vec![]);
        let bg = app.doc.settings.background;
        let right_paper = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r)
                    if r.fill == Color32::from_rgb(bg[0], bg[1], bg[2])
                        && r.rect.height() > 200.
                        && s.clip_rect.contains(r.rect.center()) =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.center().x.total_cmp(&b.center().x))
            .unwrap();
        let pos = right_paper.center();
        render(&mut app, vec![egui::Event::PointerMoved(pos)]);
        render(&mut app, vec![button(pos, true)]);
        render(&mut app, vec![button(pos, false)]);
        assert_eq!(app.page, 2);
        assert!(app.selected.is_none());
    }
    #[test]
    fn selected_image_actions_rotate_the_crop_and_mirror_the_visible_content() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let asset = app.doc.id();
        app.doc.assets.push(Asset {
            id: asset,
            name: "Example".into(),
            path: "media/example.png".into(),
            width: 1200,
            height: 800,
            folder: String::new(),
            tags: Vec::new(),
        });
        app.place_image(asset);
        let render = |app: &mut ZineApp, events| {
            let mut points = [egui::Pos2::ZERO; 4];
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            points = app.image_actions(ui).map(|r| r.rect.center());
                        });
                    });
                },
            );
            points
        };
        let original = app.selected_image().unwrap().2;
        for action in [1, 2, 2, 3, 3] {
            let points = render(&mut app, vec![]);
            let point = points[action];
            for pressed in [true, false] {
                render(
                    &mut app,
                    vec![egui::Event::PointerMoved(point), button(point, pressed)],
                );
            }
            assert!(app.crop.is_none());
            let actual = app.selected_image().unwrap().2;
            assert_eq!(actual.frame.rotation, original.frame.rotation + 90.);
        }
        let actual = app.selected_image().unwrap().2;
        assert_eq!(actual.source, original.source);
    }
    #[test]
    fn tooltip_bar_is_confined_between_both_editor_side_panels() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1350., 900.),
                )),
                ..Default::default()
            },
            |ctx| app.editor(ctx),
        );
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1350., 900.),
                )),
                ..Default::default()
            },
            |ctx| app.editor(ctx),
        );
        let help=output.shapes.iter().find(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Shift-drag"))).expect("help text");
        assert!(
            help.clip_rect.left() >= 320. && help.clip_rect.right() <= 1350. - 282.,
            "{:?}",
            help.clip_rect
        );
    }
    #[test]
    fn dragging_spreads_reorders_only_interior_blocks_in_facing_mode() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        assert!(app.doc.settings.facing);
        let ids: Vec<u64> = app.doc.pages.iter().map(|page| page.id).collect();
        let became = app.doc.pages[1].id;
        app.page = 1;
        assert!(app.reorder_spread(1, 3));
        let order: Vec<u64> = app.doc.pages.iter().map(|page| page.id).collect();
        assert_eq!(
            order,
            vec![ids[0], ids[3], ids[4], ids[1], ids[2], ids[5], ids[6], ids[7], ids[8], ids[9]]
        );
        let spreads = app.doc.spreads();
        assert_eq!(
            spreads[1]
                .iter()
                .map(|&index| app.doc.pages[index].id)
                .collect::<Vec<_>>(),
            vec![ids[3], ids[4]]
        );
        assert_eq!(
            spreads[2]
                .iter()
                .map(|&index| app.doc.pages[index].id)
                .collect::<Vec<_>>(),
            vec![ids[1], ids[2]]
        );
        assert_eq!(app.page, 3);
        assert_eq!(app.doc.pages[app.page].id, became);

        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        assert!(!app.reorder_spread(0, 2), "front cover stays fixed");
        assert!(!app.reorder_spread(5, 1), "back cover stays fixed");

        let mut app = ZineApp::new(&ctx);
        app.doc.settings.facing = false;
        let ids: Vec<u64> = app.doc.pages.iter().map(|page| page.id).collect();
        assert!(app.reorder_spread(3, 0));
        let order: Vec<u64> = app.doc.pages.iter().map(|page| page.id).collect();
        assert_eq!(order[0], ids[3]);
        assert_eq!(&order[1..4], &ids[0..3]);
    }
}
