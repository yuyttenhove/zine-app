//! Shared continuous document surface. Coordinates never depend on viewport width.
use super::*;
use egui::{pos2, vec2, Rect};

const LEFT: f32 = 60.;
const TOP: f32 = 40.;
const GAP: f32 = 48.;

fn page_layout(doc: &Document, scale: f32) -> (Vec<(usize, Rect)>, egui::Vec2) {
    let width = doc.settings.width * scale;
    let height = doc.settings.height * scale;
    let spreads = doc.spreads();
    let mut pages = Vec::with_capacity(doc.pages.len());
    for (row, spread) in spreads.iter().enumerate() {
        for (slot, &page) in spread.iter().enumerate() {
            let x = if doc.settings.facing {
                // The cover occupies the right slot; a final back cover the left.
                if page == 0 {
                    width
                } else {
                    slot as f32 * width
                }
            } else {
                width / 2.
            };
            pages.push((
                page,
                Rect::from_min_size(
                    pos2(LEFT + x, TOP + row as f32 * (height + GAP)),
                    vec2(width, height),
                ),
            ));
        }
    }
    let content = vec2(
        LEFT * 2. + width * 2.,
        TOP * 2. + spreads.len() as f32 * (height + GAP) - GAP,
    );
    (pages, content)
}

impl ZineApp {
    pub(super) fn document_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let pointer_on_canvas = ctx
            .pointer_latest_pos()
            .is_some_and(|point| ui.clip_rect().contains(point));
        self.document_zoom_input(ui, ctx);
        let temporary_pan = pointer_on_canvas
            && ctx.input(|i| i.key_down(egui::Key::Space))
            && !ctx.wants_keyboard_input()
            && self.editing_text.is_none();
        let requested_pan = self.tool == Tool::Hand || temporary_pan;
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.pan_dragging = false;
        }
        if temporary_pan
            || (requested_pan && pointer_on_canvas && ctx.input(|i| i.pointer.primary_down()))
        {
            self.pan_dragging = true;
            self.object_drag = None;
        }
        self.canvas_panning = requested_pan || self.pan_dragging;
        if self.pan_dragging && !ctx.input(|i| i.pointer.primary_pressed()) {
            let motion = ctx.input_mut(|i| {
                let wheel = if temporary_pan {
                    let delta = i.smooth_scroll_delta;
                    i.smooth_scroll_delta = egui::Vec2::ZERO;
                    delta
                } else {
                    egui::Vec2::ZERO
                };
                i.pointer.delta() + wheel
            });
            self.set_canvas_offset(self.canvas_scroll - motion);
        }
        if self.canvas_panning && pointer_on_canvas {
            ctx.set_cursor_icon(if self.pan_dragging {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        let scale = 96. / 25.4 * self.zoom;
        let (mut pages, content_size) = page_layout(&self.doc, scale);
        for (_, rect) in &mut pages {
            *rect = rect.translate(self.canvas_padding);
        }
        let content_size = content_size + self.canvas_padding;
        if let Some(page) = self.canvas_scroll_to.take() {
            if let Some((_, rect)) = pages.iter().find(|(p, _)| *p == page) {
                self.canvas_scroll.y = (rect.top() - TOP).max(0.);
            }
        }
        // Retain a previous offset even if switching to a wider viewport would
        // otherwise clamp its scroll range and shift the document sideways.
        let content_size = content_size.max(ui.available_size() + self.canvas_scroll);
        let output = egui::ScrollArea::both()
            .id_salt("document_canvas")
            .auto_shrink([false, false])
            .drag_to_scroll(false)
            .scroll_offset(self.canvas_scroll)
            .show_viewport(ui, |ui, viewport| {
                ui.set_min_size(content_size);
                let min = ui.min_rect().min;
                let pixels = ctx.pixels_per_point();
                // Keep shared page origins on the same physical pixel even if
                // fractional font metrics slightly expand a neighboring panel.
                let origin = pos2(
                    (min.x * pixels).round() / pixels,
                    (min.y * pixels).round() / pixels,
                );
                let interactive = self.mode == Mode::Edit && !self.canvas_panning;
                if interactive {
                    let background = ui.interact(
                        Rect::from_min_size(origin, content_size),
                        ui.id().with("pasteboard"),
                        egui::Sense::click(),
                    );
                    if background.clicked() {
                        self.selected = None;
                        self.inspector_tab = InspectorTab::Page;
                        self.finish_crop(false);
                        self.finish_text_edit();
                    }
                }
                let visible: Vec<_> = pages
                    .iter()
                    .filter(|(page, rect)| {
                        rect.expand(self.doc.settings.bleed * scale + 28.)
                            .intersects(viewport)
                            || self.object_drag.is_some_and(|(source, _)| source == *page)
                    })
                    .map(|(page, rect)| (*page, rect.translate(origin.to_vec2())))
                    .collect();
                for (page, paper) in &visible {
                    self.paint_paper(ui.painter(), *paper, scale, *page);
                }
                for (page, paper) in &visible {
                    if interactive {
                        if paper.contains(ctx.pointer_latest_pos().unwrap_or(egui::Pos2::ZERO))
                            && ctx.input(|i| i.pointer.primary_pressed())
                        {
                            self.navigator_page = None;
                        }
                        let click = ui.interact(
                            *paper,
                            ui.id().with(("page_click", page)),
                            egui::Sense::click(),
                        );
                        if click.clicked() {
                            self.page = *page;
                            self.selected = None;
                            self.inspector_tab = InspectorTab::Page;
                            self.finish_crop(false);
                            self.finish_text_edit();
                        }
                    }
                    self.draw_objects(ui, ctx, *page, *paper, scale);
                    if interactive {
                        self.document_drop(ui, ctx, *page, *paper, scale);
                        self.draw_snap_guides(ui, *page, *paper, scale);
                        self.draw_text_tool(ui, ctx, *page, *paper, scale);
                    }
                    ui.painter().text(
                        paper.center_bottom() + vec2(0., 15.),
                        egui::Align2::CENTER_CENTER,
                        (page + 1).to_string(),
                        egui::FontId::proportional(11.),
                        MUTED,
                    );
                }
                if interactive {
                    if let Some(session) = &self.crop {
                        if let Some((page, paper)) =
                            visible.iter().find(|(page, _)| *page == session.page)
                        {
                            self.draw_crop_overlay(ui, ctx, *page, *paper, scale);
                        }
                    }
                }
                if interactive && self.crop.is_none() {
                    let screen_pages: Vec<_> = pages
                        .iter()
                        .map(|(page, rect)| (*page, rect.translate(origin.to_vec2())))
                        .collect();
                    self.draw_text_flow(ui, &screen_pages, scale);
                } else {
                    self.flow_drag = None;
                }
                if ctx.input(|i| i.pointer.primary_released()) {
                    if let Some((source, _)) = self.object_drag.take() {
                        if let Some(pointer) = ctx
                            .pointer_latest_pos()
                            .filter(|point| ui.clip_rect().contains(*point))
                        {
                            let source_rect = pages
                                .iter()
                                .find(|(page, _)| *page == source)
                                .map(|(_, rect)| rect.translate(origin.to_vec2()));
                            let destination = pages.iter().find(|(_, rect)| {
                                rect.translate(origin.to_vec2()).contains(pointer)
                            });
                            if let (Some(source_rect), Some((target, target_rect))) =
                                (source_rect, destination)
                            {
                                let target_rect = target_rect.translate(origin.to_vec2());
                                self.transfer_selection(
                                    source,
                                    *target,
                                    (source_rect.min - target_rect.min) / scale,
                                );
                                ctx.request_repaint();
                            }
                        }
                    }
                } else if !ctx.input(|i| i.pointer.primary_down()) {
                    self.object_drag = None;
                }
            });
        self.canvas_scroll = output.state.offset;
    }

    fn set_canvas_offset(&mut self, offset: egui::Vec2) {
        let extra = (-offset).max(egui::Vec2::ZERO);
        self.canvas_padding += extra;
        self.canvas_scroll = offset + extra;
    }

    /// Keep a point of the document under the cursor (or viewport center for
    /// keyboard shortcuts) while only scaling paper, objects and guides.
    fn document_zoom_input(&mut self, ui: &egui::Ui, ctx: &egui::Context) {
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let keyboard_step = ctx.input_mut(|input| {
            use egui::gui_zoom::kb_shortcuts::*;
            let increase =
                input.consume_shortcut(&ZOOM_IN) || input.consume_shortcut(&ZOOM_IN_SECONDARY);
            let decrease = input.consume_shortcut(&ZOOM_OUT);
            let reset = input.consume_shortcut(&ZOOM_RESET);
            (increase as i32 - decrease as i32, reset)
        });
        let viewport = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let pointer = ctx
            .pointer_latest_pos()
            .filter(|point| viewport.contains(*point));
        // egui provides the smoothed Ctrl/Command-wheel factor, including
        // subsequent animation frames. It does not alter global UI zoom.
        let wheel_factor = if pointer.is_some() {
            ctx.input(|input| input.zoom_delta())
        } else {
            1.
        };
        if pointer.is_some() && ctx.input(|i| i.modifiers.command || i.modifiers.ctrl) {
            ctx.input_mut(|i| {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
                i.raw_scroll_delta = egui::Vec2::ZERO;
            });
        }
        let old_zoom = self.zoom;
        let new_zoom = if let Some(zoom) = self.requested_zoom.take() {
            zoom
        } else if keyboard_step.1 {
            1.
        } else {
            (old_zoom + keyboard_step.0 as f32 * 0.1) * wheel_factor
        }
        .clamp(0.1, 3.);
        if (new_zoom - old_zoom).abs() <= f32::EPSILON {
            return;
        }
        let anchor = if wheel_factor != 1. {
            pointer.unwrap_or(viewport.center())
        } else {
            viewport.center()
        } - viewport.min;
        let point = anchor + self.canvas_scroll - self.canvas_padding;
        let (old_pages, _) = page_layout(&self.doc, old_zoom * 96. / 25.4);
        let (new_pages, _) = page_layout(&self.doc, new_zoom * 96. / 25.4);
        if let Some((index, (_, old_rect))) =
            old_pages.iter().enumerate().min_by(|(_, a), (_, b)| {
                let vertical =
                    |r: Rect| (r.top() - point.y).max(0.) + (point.y - r.bottom()).max(0.);
                vertical(a.1).total_cmp(&vertical(b.1)).then_with(|| {
                    a.1.distance_to_pos(point.to_pos2())
                        .total_cmp(&b.1.distance_to_pos(point.to_pos2()))
                })
            })
        {
            let new_point = new_pages[index].1.min.to_vec2()
                + (point - old_rect.min.to_vec2()) * (new_zoom / old_zoom);
            self.set_canvas_offset(new_point + self.canvas_padding - anchor);
        }
        self.zoom = new_zoom;
        ctx.request_repaint();
    }

    pub(super) fn transfer_selection(&mut self, source: usize, target: usize, offset: egui::Vec2) {
        if source == target || source >= self.doc.pages.len() || target >= self.doc.pages.len() {
            return;
        }
        let ids = self.selected_ids();
        let mut moved = Vec::new();
        self.doc.pages[source].objects.retain(|object| {
            if ids.contains(&object.id) {
                let mut object = object.clone();
                object.x += offset.x;
                object.y += offset.y;
                moved.push(object);
                false
            } else {
                true
            }
        });
        if moved.is_empty() {
            return;
        }
        self.doc.pages[target].objects.extend(moved);
        self.page = target;
        self.selection = ids;
        self.snap_state = None;
        self.snap_guides.clear();
        self.snap_dimensions.clear();
        self.finish_crop(false);
        self.finish_text_edit();
        self.status = format!("Moved selection to page {}.", target + 1);
    }

    fn document_drop(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        page: usize,
        paper: Rect,
        scale: f32,
    ) {
        let response = ui.interact(
            paper,
            ui.id().with(("page_drop", page)),
            egui::Sense::hover(),
        );
        if response.contains_pointer() && egui::DragAndDrop::has_payload_of_type::<u64>(ctx) {
            ui.painter().rect_stroke(
                paper,
                0.,
                egui::Stroke::new(2_f32, BLUE),
                egui::StrokeKind::Inside,
            );
        }
        let Some(asset) = response.dnd_release_payload::<u64>() else {
            return;
        };
        self.finish_crop(false);
        self.finish_text_edit();
        self.page = page;
        let point = ctx
            .pointer_latest_pos()
            .map(|p| [(p.x - paper.min.x) / scale, (p.y - paper.min.y) / scale]);
        self.selected = self.doc.pages[page]
            .objects
            .iter()
            .rev()
            .find(|o| {
                point.is_some_and(|p| {
                    if let ObjectKind::Image { asset_id, .. } = o.kind {
                        self.doc
                            .assets
                            .iter()
                            .find(|a| a.id == asset_id)
                            .and_then(|a| ImageGeometry::resolve(o, a))
                            .is_some_and(|g| g.contains(p))
                    } else {
                        false
                    }
                })
            })
            .map(|o| o.id);
        let replacing = self.selected.is_some();
        self.place_image(*asset);
        self.canvas_scroll_to = None;
        if !replacing {
            if let (Some(object), Some(p)) = (self.doc.pages[page].objects.last_mut(), point) {
                object.x = p[0] - object.width / 2.;
                object.y = p[1] - object.height / 2.;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drop_frame(
        app: &mut ZineApp,
        ctx: &egui::Context,
        pos: egui::Pos2,
        pressed: Option<bool>,
        asset: Option<u64>,
    ) {
        let mut events = vec![egui::Event::PointerMoved(pos)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 600.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(id) = asset {
                        egui::DragAndDrop::set_payload(ctx, id);
                    }
                    app.document_drop(
                        ui,
                        ctx,
                        0,
                        Rect::from_min_size(pos2(50., 50.), vec2(148., 210.)),
                        1.,
                    );
                });
            },
        );
    }

    #[test]
    fn dropping_image_centers_new_frame_and_replacement_keeps_frame() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.path = None;
        app.doc = Document::default();
        let asset_id = app.doc.id();
        app.doc.assets.push(Asset {
            id: asset_id,
            name: "test".into(),
            path: "media/test.png".into(),
            width: 1200,
            height: 800,
            folder: String::new(),
            tags: vec![],
        });
        let point = pos2(130., 160.);
        drop_frame(&mut app, &ctx, point, None, None);
        drop_frame(&mut app, &ctx, point, Some(true), Some(asset_id));
        drop_frame(&mut app, &ctx, point, Some(false), Some(asset_id));
        assert_eq!(app.doc.pages[0].objects.len(), 1);
        let object = &app.doc.pages[0].objects[0];
        assert!((object.x + object.width / 2. - 80.).abs() < 0.001);
        assert!((object.y + object.height / 2. - 110.).abs() < 0.001);
        let before = ImageGeometry::resolve(object, &app.doc.assets[0])
            .unwrap()
            .frame;
        drop_frame(&mut app, &ctx, point, Some(true), Some(asset_id));
        drop_frame(&mut app, &ctx, point, Some(false), Some(asset_id));
        assert_eq!(app.doc.pages[0].objects.len(), 1);
        assert_eq!(
            ImageGeometry::resolve(&app.doc.pages[0].objects[0], &app.doc.assets[0])
                .unwrap()
                .frame,
            before
        );
    }

    #[test]
    fn setup_and_edit_keep_the_same_global_paper_position() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.canvas_scroll = vec2(15., 120.);
        let mut positions = Vec::new();
        for mode in [Mode::Setup, Mode::Edit] {
            app.mode = mode;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1586., 992.))),
                    ..Default::default()
                },
                |ctx| {
                    app.top(ctx);
                    match mode {
                        Mode::Setup => app.setup(ctx),
                        _ => app.editor(ctx),
                    }
                },
            );
            let bg = app.doc.settings.background;
            let paper = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r)
                        if r.fill == Color32::from_rgb(bg[0], bg[1], bg[2])
                            && r.rect.height() > 200. =>
                    {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .min_by(|a, b| a.top().total_cmp(&b.top()))
                .unwrap();
            positions.push(paper);
        }
        assert_eq!(positions[0], positions[1]);
    }
    #[test]
    fn facing_layout_has_right_cover_and_left_back_cover() {
        let mut doc = Document::default();
        doc.pages.truncate(4);
        let (pages, _) = page_layout(&doc, 1.);
        assert_eq!(pages[0].1.min, pos2(LEFT + doc.settings.width, TOP));
        assert_eq!(pages[1].1.min, pos2(LEFT, TOP + doc.settings.height + GAP));
        assert_eq!(
            pages[2].1.min,
            pos2(LEFT + doc.settings.width, TOP + doc.settings.height + GAP)
        );
        assert_eq!(
            pages[3].1.min,
            pos2(LEFT, TOP + 2. * (doc.settings.height + GAP))
        );
    }
    #[test]
    fn layout_is_viewport_independent_and_single_pages_are_centered() {
        let mut doc = Document::default();
        doc.settings.facing = false;
        let (pages, _) = page_layout(&doc, 0.65 * 96. / 25.4);
        let scroll = vec2(23., 178.);
        let global_origin = pos2(320., 120.);
        let setup_positions: Vec<_> = pages
            .iter()
            .map(|(p, r)| (*p, r.translate(global_origin.to_vec2() - scroll)))
            .collect();
        let edit_positions: Vec<_> = page_layout(&doc, 0.65 * 96. / 25.4)
            .0
            .iter()
            .map(|(p, r)| (*p, r.translate(global_origin.to_vec2() - scroll)))
            .collect();
        assert_eq!(setup_positions, edit_positions);
        assert!((pages[0].1.left() - LEFT - pages[0].1.width() / 2.).abs() < 0.001);
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};

    fn frame(ctx: &egui::Context, app: &mut ZineApp, events: Vec<Event>) {
        frame_with_modifiers(ctx, app, events, Modifiers::NONE);
    }
    fn frame_with_modifiers(
        ctx: &egui::Context,
        app: &mut ZineApp,
        events: Vec<Event>,
        modifiers: Modifiers,
    ) {
        let before = app.doc.clone();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 600.))),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.document_view(ui, ctx));
            },
        );
        app.finish_tracking(before);
    }
    fn pointer(pos: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    fn space(pressed: bool) -> Event {
        Event::Key {
            key: egui::Key::Space,
            physical_key: Some(egui::Key::Space),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn hand_and_temporary_space_pan_both_axes_without_editing_document() {
        for temporary in [false, true] {
            let ctx = egui::Context::default();
            let mut app = ZineApp::new(&ctx);
            app.mode = Mode::Edit;
            app.path = None;
            app.canvas_scroll = vec2(100., 150.);
            app.tool = if temporary { Tool::Select } else { Tool::Hand };
            let original = app.doc.clone();
            let from = pos2(360., 280.);
            let to = pos2(310., 240.);
            let events = if temporary {
                vec![Event::PointerMoved(from), space(true)]
            } else {
                vec![Event::PointerMoved(from)]
            };
            frame(&ctx, &mut app, events);
            frame(&ctx, &mut app, vec![pointer(from, true)]);
            frame(&ctx, &mut app, vec![Event::PointerMoved(to)]);
            assert!(app.canvas_scroll.x > 130., "{:?}", app.canvas_scroll);
            assert!(app.canvas_scroll.y > 175., "{:?}", app.canvas_scroll);
            frame(&ctx, &mut app, vec![pointer(to, false)]);
            if temporary {
                frame(&ctx, &mut app, vec![space(false)]);
                assert!(app.tool == Tool::Select);
            }
            assert_eq!(app.doc, original);
        }
    }

    #[test]
    fn holding_space_grabs_and_pans_without_any_mouse_button() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.tool = Tool::Select;
        app.canvas_scroll = vec2(100., 150.);
        let original = app.doc.clone();
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos2(360., 280.))]);
        frame(&ctx, &mut app, vec![space(true)]);
        assert!(app.canvas_panning && app.pan_dragging);
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos2(310., 240.))]);
        assert!((app.canvas_scroll.x - 150.).abs() < 0.1);
        assert!((app.canvas_scroll.y - 190.).abs() < 0.1);
        frame(&ctx, &mut app, vec![space(false)]);
        assert!(!app.canvas_panning && !app.pan_dragging);
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos2(280., 210.))]);
        assert!((app.canvas_scroll - vec2(150., 190.)).length() < 0.1);
        assert_eq!(app.doc, original);
    }

    fn zoom_key(key: egui::Key, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }
    }

    #[test]
    fn control_zoom_keys_change_document_only_and_clamp() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.canvas_scroll = vec2(100., 150.);
        let chrome = ctx.zoom_factor();
        let original = app.doc.clone();
        let start = app.zoom;
        frame_with_modifiers(
            &ctx,
            &mut app,
            vec![zoom_key(egui::Key::Plus, true)],
            Modifiers::COMMAND,
        );
        assert!((app.zoom - start - 0.1).abs() < 0.0001);
        frame_with_modifiers(
            &ctx,
            &mut app,
            vec![
                zoom_key(egui::Key::Plus, false),
                zoom_key(egui::Key::Minus, true),
            ],
            Modifiers::COMMAND,
        );
        assert!((app.zoom - start).abs() < 0.0001);
        app.zoom = 3.;
        frame_with_modifiers(
            &ctx,
            &mut app,
            vec![zoom_key(egui::Key::Plus, true)],
            Modifiers::COMMAND,
        );
        assert_eq!(app.zoom, 3.);
        app.zoom = 0.1;
        frame_with_modifiers(
            &ctx,
            &mut app,
            vec![zoom_key(egui::Key::Minus, true)],
            Modifiers::COMMAND,
        );
        assert_eq!(app.zoom, 0.1);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(ctx.zoom_factor(), chrome);
        assert_eq!(app.doc, original);
    }

    #[test]
    fn control_wheel_zoom_preserves_document_point_under_cursor() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.canvas_scroll = vec2(100., 150.);
        let pointer = pos2(600., 280.);
        frame(&ctx, &mut app, vec![Event::PointerMoved(pointer)]);
        let old_zoom = app.zoom;
        let old_scroll = app.canvas_scroll;
        let old_paper = page_layout(&app.doc, old_zoom * 96. / 25.4).0[0].1;
        let anchor = pointer - pos2(8., 8.);
        let point_in_page = old_scroll + anchor - old_paper.min.to_vec2();
        frame_with_modifiers(
            &ctx,
            &mut app,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., 4.),
                modifiers: Modifiers::COMMAND,
            }],
            Modifiers::COMMAND,
        );
        assert!(app.zoom > old_zoom);
        let new_paper = page_layout(&app.doc, app.zoom * 96. / 25.4).0[0].1;
        let new_point_in_page = app.canvas_scroll + anchor - new_paper.min.to_vec2();
        assert!((new_point_in_page / app.zoom - point_in_page / old_zoom).length() < 0.1);
        assert_eq!(ctx.zoom_factor(), 1.);
    }

    #[test]
    fn space_does_not_pan_while_text_is_being_edited() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.tool = Tool::Select;
        app.editing_text = Some((0, 999));
        frame(
            &ctx,
            &mut app,
            vec![Event::PointerMoved(pos2(300., 250.)), space(true)],
        );
        assert!(!app.canvas_panning);
    }

    #[test]
    fn space_remains_input_for_a_focused_inspector_text_field() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.tool = Tool::Select;
        app.canvas_scroll = vec2(100., 150.);
        let mut value = String::new();
        for (index, events) in [vec![], vec![space(true), Event::Text(" ".into())]]
            .into_iter()
            .enumerate()
        {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 600.))),
                    events: [vec![Event::PointerMoved(pos2(500., 300.))], events].concat(),
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("inspector-input").show(ctx, |ui| {
                        let field = ui.text_edit_singleline(&mut value);
                        if index == 0 {
                            field.request_focus();
                        }
                    });
                    egui::CentralPanel::default().show(ctx, |ui| app.document_view(ui, ctx));
                },
            );
        }
        assert_eq!(value, " ");
        assert!(!app.canvas_panning);
        assert!((app.canvas_scroll - vec2(100., 150.)).length() < 0.1);
    }

    #[test]
    fn native_drag_transfers_shapes_images_text_and_groups_between_pages() {
        for kind in 0..4 {
            let ctx = egui::Context::default();
            let mut app = ZineApp::new(&ctx);
            app.doc = Document::default();
            app.doc.pages.truncate(3);
            app.doc.settings.width = 100.;
            app.doc.settings.height = 100.;
            app.doc.settings.facing = true;
            app.zoom = 25.4 / 96.;
            app.page = 1;
            app.mode = Mode::Edit;
            app.tool = Tool::Select;
            app.path = None;
            for page in &mut app.doc.pages {
                page.objects.clear();
            }
            let asset = app.doc.id();
            app.doc.assets.push(Asset {
                id: asset,
                name: "test".into(),
                path: "media/test.png".into(),
                width: 200,
                height: 200,
                folder: String::new(),
                tags: vec![],
            });
            let id = app.doc.id();
            let object_kind = match kind {
                1 => ObjectKind::Image {
                    asset_id: asset,
                    fit: ImageFit::Fill,
                    crop_x: 0.5,
                    crop_y: 0.5,
                    transform: Some(ImageTransform {
                        frame_rotation: 25.,
                        source: [20., 0., 0., 20., 0., 0.],
                    }),
                    stroke: None,
                    stroke_width: 0.3,
                },
                2 => ObjectKind::Text {
                    text: "Move this story".into(),
                    size: 10.,
                    color: [0; 3],
                    font: Default::default(),
                    alignment: Default::default(),
                    next_frame: None,
                    rotation: 25.,
                    underline: false,
                    box_style: Default::default(),
                    runs: Vec::new(),
                },
                _ => ObjectKind::Rectangle {
                    color: [12, 20, 30],
                    fill_enabled: true,
                    stroke: None,
                    stroke_width: 0.3,
                    rotation: 0.,
                },
            };
            app.doc.pages[1].objects.push(Object {
                id,
                group_id: if kind == 3 { Some(9999) } else { None },
                name: String::new(),
                locked: false,
                group_rotation: 0.,
                group_name: String::new(),
                x: 20.,
                y: 30.,
                width: 20.,
                height: 20.,
                kind: object_kind,
            });
            let companion = if kind == 3 {
                let mut copy = app.doc.pages[1].objects[0].clone();
                copy.id = app.doc.id();
                copy.y = 65.;
                let id = copy.id;
                app.doc.pages[1].objects.push(copy);
                Some(id)
            } else {
                None
            };
            let before = app.doc.clone();
            let from = pos2(98., 236.);
            let to = from + vec2(100., 0.);
            frame(&ctx, &mut app, vec![Event::PointerMoved(from)]);
            frame(&ctx, &mut app, vec![pointer(from, true)]);
            frame(&ctx, &mut app, vec![Event::PointerMoved(to)]);
            let dragged = app.doc.pages[1].objects[0].clone();
            frame(&ctx, &mut app, vec![pointer(to, false)]);
            assert!(app.doc.pages[1].objects.is_empty(), "kind {kind}");
            assert_eq!(app.page, 2);
            let moved = app.doc.pages[2]
                .objects
                .iter()
                .find(|o| o.id == id)
                .unwrap();
            assert!(
                (moved.x - (dragged.x - 100.)).abs() < 0.01,
                "kind {kind}: {}",
                moved.x
            );
            assert!(
                (moved.y - dragged.y).abs() < 0.01,
                "kind {kind}: {}",
                moved.y
            );
            if let Some(companion) = companion {
                assert!(app.doc.pages[2]
                    .objects
                    .iter()
                    .any(|o| o.id == companion && o.group_id == Some(9999)));
            }
            app.commit();
            app.undo();
            assert_eq!(app.doc, before);
        }
    }
    #[test]
    fn transfer_preserves_linked_story_ids_and_rotated_frame_geometry() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.doc = Document::default();
        app.doc.pages.truncate(3);
        app.page = 0;
        let root = app.doc.id();
        let continuation = app.doc.id();
        let text = |id, text: &str, next_frame| Object {
            id,
            group_id: Some(9999),
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 20.,
            y: 30.,
            width: 40.,
            height: 25.,
            kind: ObjectKind::Text {
                text: text.into(),
                size: 11.,
                color: [0; 3],
                font: Default::default(),
                alignment: Default::default(),
                next_frame,
                rotation: 32.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        };
        app.doc.pages[0]
            .objects
            .push(text(root, "Every word flows safely", Some(continuation)));
        app.doc.pages[2].objects.push(text(continuation, "", None));
        app.selected = Some(root);
        let before = app.doc.clone();
        app.transfer_selection(0, 1, vec2(-100., 200.));
        let moved = &app.doc.pages[1].objects[0];
        assert_eq!((moved.x, moved.y, moved.group_id), (-80., 230., Some(9999)));
        assert!(
            matches!(&moved.kind,ObjectKind::Text {next_frame:Some(id),rotation,..} if *id==continuation && *rotation==32.)
        );
        zine::typography::validate_links(&app.doc).unwrap();
        app.finish_tracking(before.clone());
        app.commit();
        app.undo();
        assert_eq!(app.doc, before);
    }
    #[test]
    fn space_touchpad_scroll_pans_right_beyond_original_canvas_border() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        let original = app.doc.clone();
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos2(300., 250.))]);
        frame(
            &ctx,
            &mut app,
            vec![
                space(true),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(80., 0.),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(app.canvas_padding.x > 0.);
        assert_eq!(app.canvas_scroll.x, 0.);
        assert_eq!(app.doc, original);
    }
    #[test]
    fn zoom_retains_anchor_when_document_has_been_panned_right_past_border() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.canvas_padding = vec2(1000., 200.);
        let pointer = pos2(600., 280.);
        frame(&ctx, &mut app, vec![Event::PointerMoved(pointer)]);
        let anchor = pointer - pos2(8., 8.);
        let old_zoom = app.zoom;
        let paper = page_layout(&app.doc, old_zoom * 96. / 25.4).0[0].1;
        let before =
            (app.canvas_scroll + anchor - app.canvas_padding - paper.min.to_vec2()) / old_zoom;
        frame_with_modifiers(
            &ctx,
            &mut app,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -4.),
                modifiers: Modifiers::COMMAND,
            }],
            Modifiers::COMMAND,
        );
        let paper = page_layout(&app.doc, app.zoom * 96. / 25.4).0[0].1;
        let after =
            (app.canvas_scroll + anchor - app.canvas_padding - paper.min.to_vec2()) / app.zoom;
        assert!((before - after).length() < 0.1, "{before:?} vs {after:?}");
    }
}
