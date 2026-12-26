//! Text-story connections live above artwork and use the frame's own transform.
use super::*;
use egui::{pos2, vec2, Pos2, Rect, Stroke};

#[derive(Clone, Copy)]
pub(super) struct FlowDrag {
    frame: u64,
    output: bool,
}

#[derive(Clone)]
struct FlowFrame {
    id: u64,
    page: usize,
    next: Option<u64>,
    incoming: bool,
    geometry: ImageGeometry,
    paper: Rect,
}

#[derive(Clone, Copy)]
struct Port {
    position: Pos2,
    direction: egui::Vec2,
    triangle: [Pos2; 3],
}

impl FlowFrame {
    fn port(&self, output: bool, scale: f32) -> Port {
        let g = self.geometry;
        let inset = (14. / scale).min(g.frame.height * 0.25);
        let center = if output {
            [g.frame.width, g.frame.height - inset]
        } else {
            [0., inset]
        };
        let screen = |point| {
            let p = g.world(point);
            self.paper.min + vec2(p[0], p[1]) * scale
        };
        let position = screen(center);
        let direction = (screen([center[0] + 1., center[1]]) - position).normalized();
        let triangle = [[-4.5, -4.5], [-4.5, 4.5], [4.5, 0.]]
            .map(|offset| screen([center[0] + offset[0] / scale, center[1] + offset[1] / scale]));
        Port {
            position,
            direction,
            triangle,
        }
    }
    fn available(&self, output: bool) -> bool {
        if output {
            self.next.is_none()
        } else {
            !self.incoming
        }
    }
}

fn connections(frames: &[FlowFrame], selected: &HashSet<u64>) -> Vec<(u64, u64)> {
    frames
        .iter()
        .filter_map(|frame| {
            frame
                .next
                .filter(|next| selected.contains(&frame.id) || selected.contains(next))
                .map(|next| (frame.id, next))
        })
        .collect()
}

fn can_link(frames: &[FlowFrame], source: u64, target: u64) -> bool {
    let find = |id| frames.iter().find(|frame| frame.id == id);
    if source == target
        || !find(source).is_some_and(|f| f.available(true))
        || !find(target).is_some_and(|f| f.available(false))
    {
        return false;
    }
    let mut next = Some(target);
    for _ in 0..=frames.len() {
        let Some(id) = next else { return true };
        if id == source {
            return false;
        }
        next = find(id).and_then(|frame| frame.next);
    }
    false
}

fn connection(painter: &egui::Painter, from: Port, to: Port, color: Color32) {
    let reach = (from.position.distance(to.position) * 0.35).clamp(20., 100.);
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [
            from.position,
            from.position + from.direction * reach,
            to.position - to.direction * reach,
            to.position,
        ],
        false,
        Color32::TRANSPARENT,
        Stroke::new(1.5_f32, color),
    ));
}

impl ZineApp {
    pub(super) fn draw_text_flow(
        &mut self,
        ui: &mut egui::Ui,
        pages: &[(usize, Rect)],
        scale: f32,
    ) {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.flow_drag = None;
        }
        let incoming: HashSet<_> = self
            .doc
            .pages
            .iter()
            .flat_map(|p| &p.objects)
            .filter_map(|o| match o.kind {
                ObjectKind::Text { next_frame, .. } => next_frame,
                _ => None,
            })
            .collect();
        let frames: Vec<_> = pages
            .iter()
            .flat_map(|(page, paper)| {
                self.doc.pages[*page].objects.iter().filter_map(|object| {
                    let ObjectKind::Text { next_frame, .. } = object.kind else {
                        return None;
                    };
                    Some(FlowFrame {
                        id: object.id,
                        page: *page,
                        next: next_frame,
                        incoming: incoming.contains(&object.id),
                        geometry: zine::typography::text_geometry(object).unwrap(),
                        paper: *paper,
                    })
                })
            })
            .collect();
        if self
            .flow_drag
            .is_some_and(|drag| !frames.iter().any(|f| f.id == drag.frame))
        {
            self.flow_drag = None;
        }
        let selected = self.selected_ids();
        let links = connections(&frames, &selected);
        let mut shown = selected;
        for &(from, to) in &links {
            shown.extend([from, to]);
            if let (Some(a), Some(b)) = (
                frames.iter().find(|f| f.id == from),
                frames.iter().find(|f| f.id == to),
            ) {
                connection(
                    ui.painter(),
                    a.port(true, scale),
                    b.port(false, scale),
                    BLUE,
                );
            }
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        for frame in &frames {
            if self.flow_drag.is_none() && !shown.contains(&frame.id) {
                continue;
            }
            for output in [false, true] {
                let port = frame.port(output, scale);
                let available = frame.available(output);
                let response = ui.interact(
                    Rect::from_center_size(port.position, vec2(15., 15.)),
                    ui.id().with(("text-flow-port", frame.id, output)),
                    if available {
                        egui::Sense::drag()
                    } else {
                        egui::Sense::hover()
                    },
                );
                let hot = response.hovered()
                    || self.flow_drag.is_some()
                        && pointer.is_some_and(|p| p.distance(port.position) <= 10.);
                let color = if hot { Color32::WHITE } else { BLUE };
                ui.painter().add(egui::Shape::convex_polygon(
                    port.triangle.to_vec(),
                    if available {
                        Color32::from_gray(37)
                    } else {
                        BLUE
                    },
                    Stroke::new(1.5_f32, color),
                ));
                if available {
                    if response.drag_started() {
                        self.finish_text_edit();
                        self.commit();
                        self.page = frame.page;
                        self.selected = Some(frame.id);
                        self.selection.clear();
                        self.object_drag = None;
                        self.flow_drag = Some(FlowDrag {
                            frame: frame.id,
                            output,
                        });
                    }
                    response
                        .on_hover_cursor(egui::CursorIcon::Crosshair)
                        .on_hover_text(if output {
                            "Drag to another text box’s input to continue the story"
                        } else {
                            "Drag to another text box’s output to receive its story"
                        });
                } else {
                    response.on_hover_text(if output {
                        "Text flows out to the next box"
                    } else {
                        "Text flows in from the previous box"
                    });
                }
            }
        }
        let Some(drag) = self.flow_drag else { return };
        let Some(frame) = frames.iter().find(|f| f.id == drag.frame) else {
            return;
        };
        let Some(pointer) = pointer else { return };
        let target = frames.iter().find(|f| {
            f.id != drag.frame
                && ui.clip_rect().contains(pointer)
                && f.port(!drag.output, scale).position.distance(pointer) <= 12.
        });
        let pair = target.map(|f| {
            if drag.output {
                (drag.frame, f.id)
            } else {
                (f.id, drag.frame)
            }
        });
        let valid = pair.is_some_and(|(source, target)| {
            !self.story_locked(source)
                && !self.story_locked(target)
                && can_link(&frames, source, target)
        });
        let fixed = frame.port(drag.output, scale);
        let moving = target.map(|f| f.port(!drag.output, scale)).unwrap_or(Port {
            position: pointer,
            direction: vec2(1., 0.),
            triangle: [pos2(0., 0.); 3],
        });
        let color = if valid {
            Color32::from_rgb(73, 203, 142)
        } else if target.is_some() {
            Color32::from_rgb(235, 105, 105)
        } else {
            BLUE
        };
        if drag.output {
            connection(ui.painter(), fixed, moving, color);
        } else {
            connection(ui.painter(), moving, fixed, color);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if ui.input(|i| i.pointer.primary_released()) {
            if let Some((source, target)) = pair.filter(|_| valid) {
                match zine::typography::link_frames(&mut self.doc, source, target) {
                    Ok(()) => {
                        self.status =
                            "Text boxes connected. Overflow continues into the next box.".into()
                    }
                    Err(error) => self.status = error,
                }
            } else {
                self.status =
                    "Connection cancelled. Drop on an available triangle on another text box."
                        .into();
            }
            self.flow_drag = None;
        } else if !ui.input(|i| i.pointer.primary_down()) {
            self.flow_drag = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(ctx: &egui::Context) -> (ZineApp, Vec<(usize, Rect)>, [u64; 2]) {
        let mut app = ZineApp::new(ctx);
        app.doc = Document::default();
        for page in &mut app.doc.pages {
            page.objects.clear();
        }
        app.mode = Mode::Edit;
        let a = app.insert_text_frame(0, Rect::from_min_size(pos2(20., 25.), vec2(90., 70.)));
        let b = app.insert_text_frame(1, Rect::from_min_size(pos2(25., 35.), vec2(80., 60.)));
        app.finish_text_edit();
        for (page, angle, text) in [(0, 27., "First story"), (1, -35., "Second story")] {
            if let ObjectKind::Text {
                rotation,
                text: value,
                ..
            } = &mut app.doc.pages[page].objects[0].kind
            {
                *rotation = angle;
                *value = text.into();
            }
        }
        app.page = 0;
        app.selected = Some(a);
        app.saved = app.doc.clone();
        let pages = vec![
            (0, Rect::from_min_size(pos2(40., 40.), vec2(400., 500.))),
            (1, Rect::from_min_size(pos2(480., 40.), vec2(400., 500.))),
        ];
        (app, pages, [a, b])
    }

    fn frame(app: &ZineApp, page: usize, paper: Rect) -> FlowFrame {
        let object = &app.doc.pages[page].objects[0];
        let ObjectKind::Text { next_frame, .. } = object.kind else {
            panic!()
        };
        FlowFrame {
            id: object.id,
            page,
            next: next_frame,
            incoming: false,
            geometry: zine::typography::text_geometry(object).unwrap(),
            paper,
        }
    }

    fn render(
        ctx: &egui::Context,
        app: &mut ZineApp,
        pages: &[(usize, Rect)],
        events: Vec<egui::Event>,
    ) {
        let before = app.doc.clone();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 750.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    for &(page, paper) in pages {
                        app.draw_objects(ui, ctx, page, paper, 2.);
                    }
                    app.draw_text_flow(ui, pages, 2.);
                });
            },
        );
        app.finish_tracking(before);
        if !ctx.input(|i| i.pointer.any_down()) {
            app.commit();
        }
    }

    fn button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    fn start_drag(
        ctx: &egui::Context,
        app: &mut ZineApp,
        pages: &[(usize, Rect)],
        from: Pos2,
        to: Pos2,
    ) {
        for _ in 0..2 {
            render(ctx, app, pages, vec![]);
        }
        render(
            ctx,
            app,
            pages,
            vec![egui::Event::PointerMoved(from), button(from, true)],
        );
        render(
            ctx,
            app,
            pages,
            vec![egui::Event::PointerMoved(from.lerp(to, 0.4))],
        );
        assert!(
            app.flow_drag.is_some(),
            "anchor must capture the drag above the artwork"
        );
        render(ctx, app, pages, vec![egui::Event::PointerMoved(to)]);
    }

    #[test]
    fn rotated_ports_follow_the_frame_and_point_into_and_out_of_its_edges() {
        let ctx = egui::Context::default();
        let (app, pages, _) = fixture(&ctx);
        let mut f = frame(&app, 0, pages[0].1);
        f.geometry.frame.rotation = 90.;
        for output in [false, true] {
            let port = f.port(output, 2.);
            let point = (port.position - f.paper.min) / 2.;
            let local = f.geometry.local([point.x, point.y]);
            assert!((local[0] - if output { 90. } else { 0. }).abs() < 0.001);
            assert!((local[1] - if output { 63. } else { 7. }).abs() < 0.001);
            assert!((port.direction - vec2(0., 1.)).length() < 0.001);
            let base = port.triangle[0].lerp(port.triangle[1], 0.5);
            assert!(((port.triangle[2] - base).normalized() - port.direction).length() < 0.001);
        }
    }

    #[test]
    fn only_immediate_incoming_and_outgoing_connections_are_shown() {
        let ctx = egui::Context::default();
        let (app, pages, _) = fixture(&ctx);
        let base = frame(&app, 0, pages[0].1);
        let frames: Vec<_> = (1..=4)
            .map(|id| FlowFrame {
                id,
                next: (id < 4).then_some(id + 1),
                ..base.clone()
            })
            .collect();
        assert_eq!(
            connections(&frames, &HashSet::from([2])),
            vec![(1, 2), (2, 3)]
        );
        assert_eq!(connections(&frames, &HashSet::from([1])), vec![(1, 2)]);
        assert!(connections(&frames, &HashSet::new()).is_empty());
        assert!(!can_link(&frames, 4, 1), "cycle");
        assert!(!can_link(&frames, 1, 4), "occupied output");
        assert!(!can_link(&frames, 4, 2), "occupied input");
    }

    #[test]
    fn dragging_either_port_direction_links_rotated_boxes_across_pages_and_is_undoable() {
        for reverse in [false, true] {
            let ctx = egui::Context::default();
            let (mut app, pages, [a, b]) = fixture(&ctx);
            let before = app.doc.clone();
            let output = frame(&app, 0, pages[0].1).port(true, 2.).position;
            let input = frame(&app, 1, pages[1].1).port(false, 2.).position;
            if reverse {
                app.page = 1;
                app.selected = Some(b);
            }
            let (from, to) = if reverse {
                (input, output)
            } else {
                (output, input)
            };
            start_drag(&ctx, &mut app, &pages, from, to);
            render(&ctx, &mut app, &pages, vec![button(to, false)]);
            assert!(app.flow_drag.is_none());
            assert!(
                matches!(app.doc.pages[0].objects[0].kind, ObjectKind::Text { next_frame: Some(id), .. } if id == b)
            );
            for page in 0..2 {
                let old = &before.pages[page].objects[0];
                let new = &app.doc.pages[page].objects[0];
                assert_eq!(
                    zine::typography::text_geometry(old),
                    zine::typography::text_geometry(new)
                );
            }
            let ObjectKind::Text { text, .. } = &app.doc.pages[0].objects[0].kind else {
                panic!()
            };
            assert_eq!(text, "First story\nSecond story");
            zine::typography::validate_links(&app.doc).unwrap();
            assert_eq!(app.doc.pages[0].objects[0].id, a);
            app.undo();
            assert_eq!(app.doc, before);
            app.redo();
            zine::typography::validate_links(&app.doc).unwrap();
        }
    }

    #[test]
    fn empty_drop_and_escape_cancel_without_changing_the_document() {
        for escape in [false, true] {
            let ctx = egui::Context::default();
            let (mut app, pages, _) = fixture(&ctx);
            let before = app.doc.clone();
            let from = frame(&app, 0, pages[0].1).port(true, 2.).position;
            let to = pos2(940., 650.);
            start_drag(&ctx, &mut app, &pages, from, to);
            if escape {
                render(
                    &ctx,
                    &mut app,
                    &pages,
                    vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                );
            }
            render(&ctx, &mut app, &pages, vec![button(to, false)]);
            assert!(app.flow_drag.is_none());
            assert_eq!(app.doc, before);
        }
    }
}
