use super::*;
use egui::{pos2, vec2, Pos2, Rect, Stroke, StrokeKind};

pub(super) struct MoveGesture {
    page: usize,
    id: u64,
    raw: egui::Vec2,
    applied: egui::Vec2,
    pub axis: Option<bool>,
}
impl ZineApp {
    pub(super) fn nudge_selection_with_keys(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Edit
            || self.tool != Tool::Select
            || self.editing_text.is_some()
            || self.crop.is_some()
            || ctx.wants_keyboard_input()
            || self.selection_locked()
        {
            return;
        }
        let (dx, dy) = ctx.input(|input| {
            let horizontal = i32::from(input.key_pressed(egui::Key::ArrowRight))
                - i32::from(input.key_pressed(egui::Key::ArrowLeft));
            let vertical = i32::from(input.key_pressed(egui::Key::ArrowDown))
                - i32::from(input.key_pressed(egui::Key::ArrowUp));
            (horizontal, vertical)
        });
        if dx == 0 && dy == 0 {
            return;
        }
        let ids = self.selected_ids();
        if ids.is_empty() {
            return;
        }
        // One typographic point is 1/72 inch.
        let step = 25.4 / 72.;
        for object in &mut self.doc.pages[self.page].objects {
            if ids.contains(&object.id) {
                object.x += dx as f32 * step;
                object.y += dy as f32 * step;
            }
        }
        self.document_revision = self.document_revision.wrapping_add(1);
    }

    fn move_delta(
        &mut self,
        ctx: &egui::Context,
        page: usize,
        id: u64,
        delta: egui::Vec2,
        started: bool,
    ) -> egui::Vec2 {
        if started
            || !self
                .move_gesture
                .as_ref()
                .is_some_and(|g| g.page == page && g.id == id)
        {
            self.move_gesture = Some(MoveGesture {
                page,
                id,
                raw: egui::Vec2::ZERO,
                applied: egui::Vec2::ZERO,
                axis: None,
            });
        }
        let gesture = self.move_gesture.as_mut().unwrap();
        gesture.raw += delta;
        let mut desired = gesture.raw;
        if ctx.input(|i| i.modifiers.shift) {
            // Follow the dominant direction of the whole drag. Turning the
            // pointer far enough toward the other axis switches the constraint
            // and projects the accumulated movement onto the new axis.
            let horizontal = gesture.raw.x.abs() >= gesture.raw.y.abs();
            gesture.axis = Some(horizontal);
            if horizontal {
                desired.y = 0.;
            } else {
                desired.x = 0.;
            }
        } else {
            gesture.axis = None;
        }
        let change = desired - gesture.applied;
        gesture.applied = desired;
        change
    }
    pub(super) fn draw_objects(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        page: usize,
        paper: Rect,
        scale: f32,
    ) {
        let interactive = self.mode == Mode::Edit
            && !self.canvas_panning
            && !matches!(
                self.tool,
                Tool::Text | Tool::Rectangle | Tool::Ellipse | Tool::Line
            );
        let preview = super::type_controls::preview_document(ctx, &self.doc);
        let (text_layouts, story_lengths) = match (&preview, super::type_controls::preview_key(ctx))
        {
            (Some(preview), Some(key)) => {
                self.layout_cache
                    .get_preview(preview, self.document_revision, key)
            }
            _ => self
                .layout_cache
                .get_with_lengths(&self.doc, self.document_revision),
        };
        let rendering_doc = preview.as_ref().unwrap_or(&self.doc);
        let objects = rendering_doc.pages[page].objects.clone();
        let p = ui.painter().with_clip_rect(
            paper
                .expand(self.doc.settings.bleed * scale)
                .intersect(ui.clip_rect()),
        );
        // Artwork is page-clipped; editing controls belong to the pasteboard.
        let overlay = ui.painter().with_clip_rect(ui.clip_rect());
        for (index, o) in objects.into_iter().enumerate() {
            let interactive = interactive && !o.locked;
            let p = if self.object_drag.is_some_and(|(source, _)| source == page)
                && self.selected_ids().contains(&o.id)
            {
                ui.painter().with_clip_rect(ui.clip_rect())
            } else {
                p.clone()
            };
            let rect = Rect::from_min_size(
                paper.min + vec2(o.x, o.y) * scale,
                vec2(o.width, o.height) * scale,
            );
            if let ObjectKind::Image {
                asset_id,
                stroke,
                stroke_width,
                ..
            } = o.kind
            {
                let Some(asset) = self.doc.assets.iter().find(|a| a.id == asset_id) else {
                    continue;
                };
                let Some(mut g) = ImageGeometry::resolve(&o, asset) else {
                    continue;
                };
                if let Some(texture) = self.texture(ctx, asset_id) {
                    paint_image(&p, &texture, &g, paper, scale, true, Color32::WHITE);
                } else {
                    let r = bounds(g.frame_corners().map(|v| screen(v, paper, scale)));
                    p.rect_filled(r, 0., Color32::from_gray(46));
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Loading preview…",
                        egui::FontId::proportional(12.),
                        MUTED,
                    );
                }
                paint_image_stroke(&p, &g, paper, scale, stroke, stroke_width);
                if !interactive {
                    continue;
                }
                if self
                    .crop
                    .as_ref()
                    .is_some_and(|c| c.page == page && c.id == o.id)
                {
                    continue;
                }
                let corners = g.frame_corners().map(|v| screen(v, paper, scale));
                let response = ui.interact(
                    bounds(corners).intersect(p.clip_rect()),
                    ui.id().with(("object", o.id)),
                    egui::Sense::click_and_drag(),
                );
                let inside = ctx
                    .pointer_latest_pos()
                    .is_some_and(|pos| g.contains(page_point(pos, paper, scale)));
                if self.tool == Tool::Cut {
                    if response.clicked() && inside {
                        self.cut_object(ctx, page, o.id);
                        return;
                    }
                    continue;
                }
                if response.is_pointer_button_down_on()
                    && ctx.input(|i| i.pointer.primary_pressed())
                {
                    self.drag_start = if inside { Some(o.clone()) } else { None };
                }
                let valid_drag = self
                    .drag_start
                    .as_ref()
                    .is_some_and(|start| start.id == o.id);
                if response.clicked() && inside || response.drag_started() && valid_drag {
                    self.select_object(
                        page,
                        o.id,
                        ctx.input(|i| i.modifiers.shift),
                        response.drag_started(),
                    );
                    self.crop = None;
                    self.finish_text_edit();
                }
                if response.drag_started() && valid_drag {
                    self.object_drag = Some((page, o.id));
                }
                if response.double_clicked() && inside {
                    self.start_crop();
                }
                if response.dragged() && self.drag_start.as_ref().is_some_and(|o2| o2.id == o.id) {
                    let d = self.move_delta(
                        ctx,
                        page,
                        o.id,
                        response.drag_delta() / scale,
                        response.drag_started(),
                    );
                    g.frame.x += d.x;
                    g.frame.y += d.y;
                    self.move_companions(page, o.id, d);
                }

                if response.dragged() && valid_drag
                    || g != ImageGeometry::resolve(
                        &o,
                        &self
                            .doc
                            .assets
                            .iter()
                            .find(|a| a.id == asset_id)
                            .unwrap()
                            .clone(),
                    )
                    .unwrap()
                {
                    g.write(&mut self.doc.pages[page].objects[index]);
                    if response.dragged()
                        && self
                            .drag_start
                            .as_ref()
                            .is_some_and(|start| start.id == o.id)
                    {
                        self.snap_selection(page, o.id);
                    }
                }
                continue;
            }
            if matches!(o.kind, ObjectKind::Text { .. }) {
                // Frame appearance stays visible under the inline text editor.
                paint_rectangle(&p, &o, paper, scale);
                if let Some(layout) = text_layouts.get(&o.id) {
                    let rotation = zine::typography::text_geometry(&o).unwrap().frame.rotation;
                    super::text_edit::register_frame(
                        ui,
                        o.id,
                        layout.story_id,
                        rect,
                        rotation,
                        scale,
                    );
                }
                if self.mode == Mode::Edit {
                    if let Some(message) = text_layouts.get(&o.id).and_then(|layout| {
                        layout
                            .lines
                            .iter()
                            .flat_map(|line| &line.spans)
                            .find_map(export::missing_glyph_message)
                    }) {
                        let geometry = zine::typography::text_geometry(&o).unwrap();
                        let corner = screen(geometry.frame_corners()[0], paper, scale);
                        let badge = Rect::from_center_size(corner + vec2(-9., -9.), vec2(18., 18.));
                        overlay.rect_filled(badge, 4., Color32::from_rgb(180, 65, 50));
                        overlay.text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            "!",
                            egui::FontId::proportional(14.),
                            Color32::WHITE,
                        );
                        ui.interact(
                            badge,
                            egui::Id::new(("missing-glyph", page, o.id)),
                            egui::Sense::hover(),
                        )
                        .on_hover_text(message);
                    }
                }
            }
            let editing = interactive
                && self.tool != Tool::Cut
                && self.text_on_canvas(ui, page, index, rect, scale);
            if !editing {
                match &o.kind {
                    ObjectKind::Rectangle { .. } | ObjectKind::Shape { .. } => {
                        paint_rectangle(&p, &o, paper, scale);
                    }
                    ObjectKind::Text { color, .. } => {
                        if let Some(layout) = text_layouts.get(&o.id) {
                            let geometry = zine::typography::text_geometry(&o).unwrap();
                            let story_length =
                                story_lengths.get(&layout.story_id).copied().unwrap_or(0);
                            if self.mode == Mode::Edit {
                                if let Some(hint) =
                                    zine::typography::empty_frame_hint(layout, story_length)
                                {
                                    let hint = p.layout_no_wrap(
                                        hint.into(),
                                        egui::FontId::proportional(12.),
                                        MUTED,
                                    );
                                    paint_text_line(
                                        &p,
                                        hint,
                                        &geometry,
                                        [0., 0.],
                                        paper,
                                        scale,
                                        MUTED,
                                    );
                                }
                            }
                            for line in &layout.lines {
                                for span in &line.spans {
                                    let color = Color32::from_rgb(color[0], color[1], color[2]);
                                    super::shaped_text::paint_span(
                                        &p,
                                        ctx,
                                        span,
                                        &geometry,
                                        [line.x + span.x, line.baseline],
                                        paper,
                                        scale,
                                        color,
                                    );
                                }
                            }
                            if let Some((active_page, active_id)) = self
                                .editing_text
                                .filter(|(_, active_id)| *active_id != o.id)
                            {
                                if text_layouts
                                    .get(&active_id)
                                    .is_some_and(|active| active.story_id == layout.story_id)
                                {
                                    if let Some(source) = self
                                        .doc
                                        .pages
                                        .iter()
                                        .flat_map(|page| &page.objects)
                                        .find_map(|object| {
                                            if object.id == layout.story_id {
                                                if let ObjectKind::Text { text, .. } = &object.kind
                                                {
                                                    return Some(text.as_str());
                                                }
                                            }
                                            None
                                        })
                                    {
                                        let clip = ui.clip_rect();
                                        ui.set_clip_rect(p.clip_rect());
                                        super::text_edit::paint_frame_selection(
                                            ui,
                                            layout,
                                            source,
                                            super::text_edit::editor_id(active_page, active_id),
                                            rect,
                                            geometry.frame.rotation,
                                            scale,
                                        );
                                        ui.set_clip_rect(clip);
                                    }
                                }
                            }
                            if interactive && layout.overflow {
                                p.rect_filled(
                                    Rect::from_center_size(
                                        rect.right_bottom() - vec2(4., 4.),
                                        vec2(8., 8.),
                                    ),
                                    0.,
                                    Color32::from_rgb(204, 93, 76),
                                );
                            }
                        }
                    }
                    _ => {}
                }
                if !interactive {
                    continue;
                }
                let text_geometry = zine::typography::text_geometry(&o);
                let line = matches!(
                    o.kind,
                    ObjectKind::Shape {
                        shape: zine::model::ShapeKind::Line,
                        ..
                    }
                );
                let interaction_rect = text_geometry
                    .as_ref()
                    .map(|g| bounds(g.frame_corners().map(|v| screen(v, paper, scale))))
                    .unwrap_or(rect)
                    .expand(if line { 5. } else { 0. });
                let inside = ctx.pointer_latest_pos().is_some_and(|point| {
                    text_geometry
                        .as_ref()
                        .map(|g| {
                            let local = g.local(page_point(point, paper, scale));
                            if line {
                                local[0] >= -5. / scale
                                    && local[0] <= g.frame.width + 5. / scale
                                    && (local[1] - g.frame.height / 2.).abs() <= 5. / scale
                            } else {
                                g.contains(page_point(point, paper, scale))
                            }
                        })
                        .unwrap_or(rect.contains(point))
                });
                let response = ui.interact(
                    interaction_rect.intersect(p.clip_rect()),
                    ui.id().with(("object", o.id)),
                    egui::Sense::click_and_drag(),
                );
                if self.tool == Tool::Cut {
                    if response.clicked() && inside {
                        self.cut_object(ctx, page, o.id);
                        return;
                    }
                    continue;
                }
                if response.is_pointer_button_down_on()
                    && ctx.input(|i| i.pointer.primary_pressed())
                    && inside
                {
                    self.drag_start = Some(o.clone());
                }
                let initiated_inside = self
                    .drag_start
                    .as_ref()
                    .is_some_and(|start| start.id == o.id);
                if (response.clicked() && inside) || (response.drag_started() && initiated_inside) {
                    self.select_object(
                        page,
                        o.id,
                        ctx.input(|i| i.modifiers.shift),
                        response.drag_started(),
                    );
                    self.finish_crop(false);
                }
                if response.drag_started()
                    && self
                        .drag_start
                        .as_ref()
                        .is_some_and(|start| start.id == o.id)
                {
                    self.object_drag = Some((page, o.id));
                }
                if response.double_clicked() && inside && matches!(o.kind, ObjectKind::Text { .. })
                {
                    self.begin_text_edit(page, o.id);
                }
                if response.drag_started() && inside {
                    self.drag_start = Some(o.clone());
                }
                if response.dragged()
                    && self
                        .drag_start
                        .as_ref()
                        .is_some_and(|start| start.id == o.id)
                {
                    let d = self.move_delta(
                        ctx,
                        page,
                        o.id,
                        response.drag_delta() / scale,
                        response.drag_started(),
                    );
                    let object = &mut self.doc.pages[page].objects[index];
                    object.x += d.x;
                    object.y += d.y;
                    self.move_companions(page, o.id, d);
                    self.snap_selection(page, o.id);
                }
            }
        }
        if interactive && self.page == page && self.crop.is_none() {
            self.selection_controls(ui, &overlay, page, paper, scale);
        }
        if interactive && self.page == page && self.selected_ids().len() > 1 {
            self.group_controls(ui, &overlay, page, paper, scale);
        }
        if interactive && self.crop.is_none() {
            self.paint_hover_frames(&overlay, page, paper, scale);
        }
    }

    fn paint_hover_frames(&self, p: &egui::Painter, page: usize, paper: Rect, scale: f32) {
        if let Some(id) = self.hovered_element {
            if let Some(object) = self.doc.pages[page]
                .objects
                .iter()
                .find(|object| object.id == id)
            {
                if let Some(geometry) = super::group_geometry::geometry(object, &self.doc.assets) {
                    paint_hover_frame(p, geometry.frame_corners().map(|v| screen(v, paper, scale)));
                }
            }
        }
        if let Some((group_page, group_id)) = self.hovered_group {
            if group_page == page {
                let members: Vec<_> = self.doc.pages[page]
                    .objects
                    .iter()
                    .filter(|object| object.group_id == Some(group_id))
                    .collect();
                if let Some(geometry) = super::group_geometry::frame(&members, &self.doc.assets) {
                    paint_hover_frame(p, geometry.frame_corners().map(|v| screen(v, paper, scale)));
                }
            }
        }
    }

    fn selection_controls(
        &mut self,
        ui: &mut egui::Ui,
        p: &egui::Painter,
        page: usize,
        paper: Rect,
        scale: f32,
    ) {
        let ids = self.selected_ids();
        let objects: Vec<_> = self.doc.pages[page]
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| ids.contains(&o.id))
            .map(|(i, o)| (i, o.clone()))
            .collect();
        for (index, object) in objects {
            let image = if let ObjectKind::Image { asset_id, .. } = object.kind {
                self.doc
                    .assets
                    .iter()
                    .find(|a| a.id == asset_id)
                    .and_then(|a| ImageGeometry::resolve(&object, a))
            } else {
                None
            };
            let Some(mut g) = image.or_else(|| zine::typography::text_geometry(&object)) else {
                continue;
            };
            let corners = g.frame_corners().map(|v| screen(v, paper, scale));
            let line = matches!(
                object.kind,
                ObjectKind::Shape {
                    shape: ShapeKind::Line,
                    ..
                }
            );
            if line {
                line_outline(
                    p,
                    [
                        screen(g.world([0., g.frame.height / 2.]), paper, scale),
                        screen(g.world([g.frame.width, g.frame.height / 2.]), paper, scale),
                    ],
                    SELECTION,
                );
            } else {
                frame_outline(p, corners, SELECTION);
            }
            if ids.len() == 1
                && !self.selection_locked()
                && self.editing_text != Some((page, object.id))
            {
                let before = g;
                if line {
                    self.line_handles(ui, p, object.id, &mut g, paper, scale);
                } else {
                    self.frame_handles(
                        ui,
                        p,
                        object.id,
                        &mut g,
                        paper,
                        scale,
                        false,
                        image.is_some(),
                    );
                }
                Self::rotation_handle(ui, p, object.id, &mut g, paper, scale, false);
                if g == before {
                    continue;
                }
                let target = &mut self.doc.pages[page].objects[index];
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
    }
    pub(super) fn draw_crop_overlay(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        page: usize,
        paper: Rect,
        scale: f32,
    ) {
        let Some(session) = &self.crop else { return };
        let id = session.id;
        let Some(index) = self.doc.pages[page].objects.iter().position(|o| o.id == id) else {
            self.crop = None;
            return;
        };
        let object = self.doc.pages[page].objects[index].clone();
        let ObjectKind::Image {
            asset_id,
            stroke,
            stroke_width,
            ..
        } = object.kind
        else {
            return;
        };
        let Some(asset) = self.doc.assets.iter().find(|a| a.id == asset_id) else {
            return;
        };
        let mut g = ImageGeometry::resolve(&object, asset).unwrap();
        let before_geometry = g;
        let p = ui.painter().clone();
        if let Some(texture) = self.texture(ctx, asset_id) {
            paint_image(
                &p,
                &texture,
                &g,
                paper,
                scale,
                false,
                Color32::from_gray(82),
            );
            paint_image(&p, &texture, &g, paper, scale, true, Color32::WHITE);
        }
        paint_image_stroke(&p, &g, paper, scale, stroke, stroke_width);
        let source = g.image_corners().map(|v| screen(v, paper, scale));
        let body = ui
            .interact(
                bounds(source).intersect(ui.clip_rect()),
                ui.id().with(("crop-source", id)),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Grab);
        if body.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_pressed()) {
            self.drag_start = if ctx
                .pointer_latest_pos()
                .is_some_and(|pos| g.source_contains(page_point(pos, paper, scale)))
            {
                Some(object.clone())
            } else {
                None
            };
        }
        if body.dragged() && self.drag_start.as_ref().is_some_and(|o| o.id == id) {
            let d = local_delta(&g, body.drag_delta() / scale);
            g.translate_source(d[0], d[1]);
        }
        frame_outline(&p, source, SELECTION);
        let source_local = g.source_corners();
        for (i, pos) in source.into_iter().enumerate() {
            paint_handle(&p, pos, SELECTION, 7.);
            let response = ui
                .interact(
                    Rect::from_center_size(pos, vec2(14., 14.)),
                    ui.id().with(("source-scale", id, i)),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(corner_cursor(source, i));
            if response.dragged() {
                let anchor = source_local[(i + 2) % 4];
                let vector = vec2(
                    source_local[i][0] - anchor[0],
                    source_local[i][1] - anchor[1],
                );
                let delta = local_delta(&g, response.drag_delta() / scale);
                if ui.input(|input| input.modifiers.shift) {
                    scale_source_free(&mut g, i, vec2(delta[0], delta[1]));
                } else {
                    let factor = (1.
                        + vec2(delta[0], delta[1]).dot(vector) / vector.length_sq().max(0.01))
                    .clamp(0.05, 20.);
                    g.scale_source(factor, anchor);
                }
            }
        }
        Self::rotation_handle(ui, &p, id, &mut g, paper, scale, true);
        let frame = g.frame_corners().map(|v| screen(v, paper, scale));
        for fraction in [1. / 3., 2. / 3.] {
            for (a, b) in [
                (
                    [g.frame.width * fraction, 0.],
                    [g.frame.width * fraction, g.frame.height],
                ),
                (
                    [0., g.frame.height * fraction],
                    [g.frame.width, g.frame.height * fraction],
                ),
            ] {
                p.line_segment(
                    [
                        screen(g.world(a), paper, scale),
                        screen(g.world(b), paper, scale),
                    ],
                    Stroke::new(1_f32, Color32::from_white_alpha(150)),
                );
            }
        }
        frame_outline(&p, frame, Color32::WHITE);
        self.frame_handles(ui, &p, id, &mut g, paper, scale, true, false);
        if g != before_geometry {
            g.write(&mut self.doc.pages[page].objects[index]);
        }
    }
    #[allow(clippy::too_many_arguments)] // Shared frame interaction also distinguishes image aspect constraints.
    fn frame_handles(
        &mut self,
        ui: &mut egui::Ui,
        p: &egui::Painter,
        id: u64,
        g: &mut ImageGeometry,
        paper: Rect,
        scale: f32,
        crop: bool,
        preserve_corner_aspect: bool,
    ) {
        let ellipse = self.doc.pages[self.page].objects.iter().any(|object| {
            object.id == id
                && matches!(
                    object.kind,
                    ObjectKind::Shape {
                        shape: ShapeKind::Ellipse,
                        ..
                    }
                )
        });
        let corners = g.frame_corners().map(|v| screen(v, paper, scale));
        for (h, pos) in handles(corners).into_iter().enumerate() {
            let color = if crop { Color32::WHITE } else { SELECTION };
            paint_handle(p, pos, color, if crop { 8. } else { 6. });
            let response = ui
                .interact(
                    Rect::from_center_size(pos, vec2(14., 14.)),
                    ui.id().with(("frame-resize", id, h)),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(rotated_handle_cursor(h, g.frame.rotation));
            let state_id = ui.id().with(("raw-resize", id, h));
            if response.drag_started() {
                ui.ctx().data_mut(|data| data.insert_temp(state_id, *g));
            }
            if response.dragged() {
                let mut raw = ui
                    .ctx()
                    .data(|data| data.get_temp::<ImageGeometry>(state_id))
                    .unwrap_or(*g);
                let d = local_delta(&raw, response.drag_delta() / scale);
                let preserve_aspect = (ellipse || preserve_corner_aspect && h % 2 == 0)
                    && !ui.input(|i| i.modifiers.shift);
                let rect = if preserve_aspect {
                    proportional_rect(raw.frame.width, raw.frame.height, h, vec2(d[0], d[1]))
                } else {
                    resized_rect(raw.frame.width, raw.frame.height, h, vec2(d[0], d[1]))
                };
                raw.resize_frame(rect, !crop);
                ui.ctx().data_mut(|data| data.insert_temp(state_id, raw));
                *g = raw;
                let mut delta = self.resize_snap_delta(g, h);
                if preserve_aspect {
                    let corners = g.frame_corners();
                    let points = handles(corners.map(|p| pos2(p[0], p[1])));
                    let vector = points[h] - points[(h + 4) % 8];
                    let fx = (delta.x.abs() > 0.00001 && vector.x.abs() > 0.00001)
                        .then(|| delta.x / vector.x);
                    let fy = (delta.y.abs() > 0.00001 && vector.y.abs() > 0.00001)
                        .then(|| delta.y / vector.y);
                    let factor = match (fx, fy) {
                        (Some(a), Some(b)) => {
                            if a.abs() < b.abs() {
                                a
                            } else {
                                b
                            }
                        }
                        (Some(a), None) | (None, Some(a)) => a,
                        _ => 0.,
                    };
                    delta = vector * factor;
                }
                let local = local_delta(g, delta);
                let rect = if preserve_aspect {
                    proportional_rect(g.frame.width, g.frame.height, h, vec2(local[0], local[1]))
                } else {
                    resized_rect(g.frame.width, g.frame.height, h, vec2(local[0], local[1]))
                };
                g.resize_frame(rect, !crop);
                self.validate_resize_guides(g, h);
            }
            if response.drag_stopped() {
                ui.ctx()
                    .data_mut(|data| data.remove::<ImageGeometry>(state_id));
            }
        }
    }
    fn line_handles(
        &mut self,
        ui: &mut egui::Ui,
        p: &egui::Painter,
        id: u64,
        g: &mut ImageGeometry,
        paper: Rect,
        scale: f32,
    ) {
        let mut endpoints = [
            g.world([0., g.frame.height / 2.]),
            g.world([g.frame.width, g.frame.height / 2.]),
        ];
        for endpoint in 0..2 {
            let pos = screen(endpoints[endpoint], paper, scale);
            paint_handle(p, pos, BLUE, 7.);
            let response = ui
                .interact(
                    Rect::from_center_size(pos, vec2(14., 14.)),
                    ui.id().with(("line-endpoint", id, endpoint)),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Crosshair);
            let state = ui.id().with(("line-endpoints-raw", id, endpoint));
            if response.drag_started() {
                ui.ctx().data_mut(|d| d.insert_temp(state, endpoints));
            }
            if response.dragged() {
                let mut raw = ui
                    .ctx()
                    .data(|d| d.get_temp::<[[f32; 2]; 2]>(state))
                    .unwrap_or(endpoints);
                let delta = response.drag_delta() / scale;
                raw[endpoint][0] += delta.x;
                raw[endpoint][1] += delta.y;
                ui.ctx().data_mut(|d| d.insert_temp(state, raw));
                set_line_endpoints(g, raw);
                let snap = self.resize_snap_delta(g, if endpoint == 0 { 7 } else { 3 });
                raw[endpoint][0] += snap.x;
                raw[endpoint][1] += snap.y;
                set_line_endpoints(g, raw);
                self.validate_resize_guides(g, if endpoint == 0 { 7 } else { 3 });
                endpoints = raw;
            }
            if response.drag_stopped() {
                ui.ctx().data_mut(|d| d.remove::<[[f32; 2]; 2]>(state));
            }
        }
        let pivot = screen(
            g.world([g.frame.width / 2., g.frame.height / 2.]),
            paper,
            scale,
        );
        paint_handle(p, pivot, BLUE, 5.);
    }

    fn rotation_handle(
        ui: &mut egui::Ui,
        p: &egui::Painter,
        id: u64,
        g: &mut ImageGeometry,
        paper: Rect,
        scale: f32,
        source: bool,
    ) {
        let corners = if source {
            g.image_corners()
        } else {
            g.frame_corners()
        }
        .map(|v| screen(v, paper, scale));
        let center = (corners[0].to_vec2() + corners[2].to_vec2()) / 2.;
        let top = (corners[0].to_vec2() + corners[1].to_vec2()) / 2.;
        let direction = (top - center).normalized();
        let knob = (top + direction * 25.).to_pos2();
        p.line_segment([top.to_pos2(), knob], Stroke::new(1_f32, BLUE));
        p.circle_filled(knob, 4., Color32::from_gray(245));
        p.circle_stroke(knob, 4., Stroke::new(1_f32, BLUE));
        let response = ui
            .interact(
                Rect::from_center_size(knob, vec2(16., 16.)),
                ui.id().with(("rotate", id, source)),
                egui::Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if response.dragged() {
            if let Some(current) = response.interact_pointer_pos() {
                let previous = current - response.drag_delta();
                let a = current.to_vec2() - center;
                let b = previous.to_vec2() - center;
                let delta = (a.y.atan2(a.x) - b.y.atan2(b.x)).to_degrees();
                let delta = (delta + 180.).rem_euclid(360.) - 180.;
                let state = ui.id().with(("rotation-raw", id, source));
                let current_angle = if source {
                    g.source[1].atan2(g.source[0]).to_degrees()
                } else {
                    g.frame.rotation
                };
                let raw = ui.ctx().data_mut(|data| {
                    let previous = if response.drag_started() {
                        current_angle
                    } else {
                        data.get_temp::<f32>(state).unwrap_or(current_angle)
                    };
                    let raw = previous + delta;
                    data.insert_temp(state, raw);
                    raw
                });
                let angle = constrained_angle(raw, ui.input(|i| i.modifiers.ctrl));
                if source {
                    let c = g.source_corners();
                    g.rotate_source(
                        angle - current_angle,
                        [(c[0][0] + c[2][0]) / 2., (c[0][1] + c[2][1]) / 2.],
                    );
                } else {
                    g.frame.rotation = (angle + 180.).rem_euclid(360.) - 180.;
                }
            }
        }
    }
}
pub(super) fn constrained_angle(angle: f32, ctrl: bool) -> f32 {
    if ctrl {
        (angle / 5.).round() * 5.
    } else {
        angle
    }
}
const SELECTION: Color32 = Color32::from_rgb(126, 194, 255);
const HOVER_FRAME: Color32 = Color32::from_rgb(232, 182, 91);

fn proportional_rect(w: f32, h: f32, handle: usize, delta: egui::Vec2) -> [f32; 4] {
    if handle % 2 == 1 {
        let factor = match handle {
            1 => 1. - delta.y / h,
            3 => 1. + delta.x / w,
            5 => 1. + delta.y / h,
            _ => 1. - delta.x / w,
        }
        .max((1. / w).max(1. / h));
        let width = w * factor;
        let height = h * factor;
        return match handle {
            1 => [(w - width) / 2., h - height, width, height],
            3 => [0., (h - height) / 2., width, height],
            5 => [(w - width) / 2., 0., width, height],
            _ => [w - width, (h - height) / 2., width, height],
        };
    }
    let left = [0, 6].contains(&handle);
    let top = [0, 2].contains(&handle);
    let diagonal = vec2(if left { -w } else { w }, if top { -h } else { h });
    let factor = (1. + delta.dot(diagonal) / diagonal.length_sq()).max((1. / w).max(1. / h));
    let (width, height) = (w * factor, h * factor);
    [
        if left { w - width } else { 0. },
        if top { h - height } else { 0. },
        width,
        height,
    ]
}

/// Scale in the backing image's own axes, including a rotated backing image.
fn scale_source_free(g: &mut ImageGeometry, corner: usize, delta: egui::Vec2) {
    let u = vec2(g.source[0], g.source[1]);
    let v = vec2(g.source[2], g.source[3]);
    let determinant = u.x * v.y - u.y * v.x;
    if determinant.abs() < 0.0001 {
        return;
    }
    let du = (delta.x * v.y - delta.y * v.x) / determinant;
    let dv = (u.x * delta.y - u.y * delta.x) / determinant;
    let anchor_uv = match corner {
        0 => [1., 1.],
        1 => [0., 1.],
        2 => [0., 0.],
        _ => [1., 0.],
    };
    let anchor = g.source_corners()[(corner + 2) % 4];
    let sx = (1. + du * if anchor_uv[0] == 1. { -1. } else { 1. }).clamp(0.05, 20.);
    let sy = (1. + dv * if anchor_uv[1] == 1. { -1. } else { 1. }).clamp(0.05, 20.);
    g.source[0] *= sx;
    g.source[1] *= sx;
    g.source[2] *= sy;
    g.source[3] *= sy;
    g.source[4] = anchor[0] - g.source[0] * anchor_uv[0] - g.source[2] * anchor_uv[1];
    g.source[5] = anchor[1] - g.source[1] * anchor_uv[0] - g.source[3] * anchor_uv[1];
}

fn local_delta(g: &ImageGeometry, d: egui::Vec2) -> [f32; 2] {
    let a = g.local([0., 0.]);
    let b = g.local([d.x, d.y]);
    [b[0] - a[0], b[1] - a[1]]
}
fn resized_rect(w: f32, h: f32, handle: usize, d: egui::Vec2) -> [f32; 4] {
    let mut left = 0.;
    let mut top = 0.;
    let mut right = w;
    let mut bottom = h;
    if [0, 6, 7].contains(&handle) {
        left = d.x.min(w - 1.);
    }
    if [0, 1, 2].contains(&handle) {
        top = d.y.min(h - 1.);
    }
    if [2, 3, 4].contains(&handle) {
        right = (w + d.x).max(1.);
    }
    if [4, 5, 6].contains(&handle) {
        bottom = (h + d.y).max(1.);
    }
    [left, top, right - left, bottom - top]
}

fn set_line_endpoints(g: &mut ImageGeometry, endpoints: [[f32; 2]; 2]) {
    let direction = vec2(
        endpoints[1][0] - endpoints[0][0],
        endpoints[1][1] - endpoints[0][1],
    );
    g.frame.width = direction.length().max(0.5);
    g.frame.rotation = direction.y.atan2(direction.x).to_degrees();
    g.frame.x = (endpoints[0][0] + endpoints[1][0] - g.frame.width) / 2.;
    g.frame.y = (endpoints[0][1] + endpoints[1][1] - g.frame.height) / 2.;
}
fn rotated_handle_cursor(h: usize, rotation: f32) -> egui::CursorIcon {
    let angle = match h {
        0 | 4 => 45.,
        2 | 6 => 135.,
        1 | 5 => 90.,
        _ => 0.,
    };
    angle_cursor(angle + rotation)
}
fn angle_cursor(angle: f32) -> egui::CursorIcon {
    match ((angle.rem_euclid(180.) / 45.).round() as usize) % 4 {
        0 => egui::CursorIcon::ResizeHorizontal,
        1 => egui::CursorIcon::ResizeNwSe,
        2 => egui::CursorIcon::ResizeVertical,
        _ => egui::CursorIcon::ResizeNeSw,
    }
}
fn corner_cursor(corners: [Pos2; 4], index: usize) -> egui::CursorIcon {
    let a = (corners[index] - corners[(index + 3) % 4]).normalized();
    let b = (corners[index] - corners[(index + 1) % 4]).normalized();
    let outward = a + b;
    angle_cursor(outward.y.atan2(outward.x).to_degrees())
}
fn handles(q: [Pos2; 4]) -> [Pos2; 8] {
    [
        q[0],
        q[0] + (q[1] - q[0]) / 2.,
        q[1],
        q[1] + (q[2] - q[1]) / 2.,
        q[2],
        q[2] + (q[3] - q[2]) / 2.,
        q[3],
        q[3] + (q[0] - q[3]) / 2.,
    ]
}
fn line_outline(p: &egui::Painter, endpoints: [Pos2; 2], color: Color32) {
    p.add(egui::Shape::line(
        endpoints.to_vec(),
        Stroke::new(3.5_f32, Color32::from_black_alpha(180)),
    ));
    p.add(egui::Shape::line(
        endpoints.to_vec(),
        Stroke::new(1.5_f32, color),
    ));
}
fn paint_hover_frame(p: &egui::Painter, corners: [Pos2; 4]) {
    let center = pos2(
        corners.iter().map(|point| point.x).sum::<f32>() / 4.,
        corners.iter().map(|point| point.y).sum::<f32>() / 4.,
    );
    let expanded = corners.map(|corner| {
        let delta = corner - center;
        let length = delta.length();
        if length > 0.5 {
            center + delta * ((length + 4.) / length)
        } else {
            corner
        }
    });
    p.add(egui::Shape::convex_polygon(
        expanded.to_vec(),
        Color32::from_rgba_unmultiplied(232, 182, 91, 22),
        Stroke::NONE,
    ));
    p.add(egui::Shape::closed_line(
        expanded.to_vec(),
        Stroke::new(4_f32, Color32::from_black_alpha(145)),
    ));
    for index in 0..4 {
        hover_dashed_line(p, expanded[index], expanded[(index + 1) % 4], HOVER_FRAME);
    }
}

fn hover_dashed_line(p: &egui::Painter, a: Pos2, b: Pos2, color: Color32) {
    let delta = b - a;
    let length = delta.length();
    if length <= 0.1 {
        return;
    }
    let direction = delta / length;
    let mut offset = 0.;
    while offset < length {
        p.line_segment(
            [
                a + direction * offset,
                a + direction * (offset + 7.).min(length),
            ],
            Stroke::new(2_f32, color),
        );
        offset += 12.;
    }
}
fn frame_outline(p: &egui::Painter, q: [Pos2; 4], color: Color32) {
    p.add(egui::Shape::closed_line(
        q.to_vec(),
        Stroke::new(3.5_f32, Color32::from_black_alpha(180)),
    ));
    p.add(egui::Shape::closed_line(
        q.to_vec(),
        Stroke::new(1.5_f32, color),
    ));
}
fn paint_handle(p: &egui::Painter, pos: Pos2, color: Color32, size: f32) {
    let r = Rect::from_center_size(pos, vec2(size, size));
    p.rect_filled(r, 0., Color32::from_gray(250));
    p.rect_stroke(r, 0., Stroke::new(1_f32, color), StrokeKind::Inside);
}
fn bounds(q: [Pos2; 4]) -> Rect {
    Rect::from_points(&q)
}
fn screen(point: [f32; 2], paper: Rect, scale: f32) -> Pos2 {
    paper.min + vec2(point[0], point[1]) * scale
}
fn page_point(p: Pos2, paper: Rect, scale: f32) -> [f32; 2] {
    [(p.x - paper.min.x) / scale, (p.y - paper.min.y) / scale]
}

#[derive(Clone, Copy)]
struct ImageVertex {
    p: [f32; 2],
    uv: Pos2,
}
/// Clip UV-bearing vertices in crop-local space before applying rotation. Native
/// rectangular scissoring cannot clip a rotated crop; this polygon path can.
pub(super) fn paint_image_stroke(
    p: &egui::Painter,
    g: &ImageGeometry,
    paper: Rect,
    scale: f32,
    stroke: Option<[u8; 3]>,
    stroke_width: f32,
) {
    let Some(rgb) = stroke else {
        return;
    };
    let corners = g.frame_corners().map(|v| screen(v, paper, scale));
    p.add(egui::Shape::closed_line(
        corners.to_vec(),
        Stroke::new(
            stroke_width * scale,
            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
        ),
    ));
}

pub(super) fn paint_image(
    p: &egui::Painter,
    texture: &egui::TextureHandle,
    g: &ImageGeometry,
    paper: Rect,
    scale: f32,
    clipped: bool,
    tint: Color32,
) {
    let uv = [pos2(0., 0.), pos2(1., 0.), pos2(1., 1.), pos2(0., 1.)];
    let mut polygon: Vec<_> = g
        .source_corners()
        .into_iter()
        .zip(uv)
        .map(|(p, uv)| ImageVertex { p, uv })
        .collect();
    if clipped {
        for (axis, bound, keep_less) in [
            (0, 0., false),
            (0, g.frame.width, true),
            (1, 0., false),
            (1, g.frame.height, true),
        ] {
            polygon = clip_polygon(&polygon, axis, bound, keep_less);
        }
    }
    if polygon.len() < 3 {
        return;
    }
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for v in polygon {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: screen(g.world(v.p), paper, scale),
            uv: v.uv,
            color: tint,
        });
    }
    for i in 1..mesh.vertices.len() - 1 {
        mesh.indices
            .extend_from_slice(&[0, i as u32, (i + 1) as u32]);
    }
    p.add(egui::Shape::mesh(mesh));
}
/// Clip the font's texel-coordinate meshes before rotation, retaining a normal
/// TextShape so egui can normalize the final font atlas UVs during tessellation.
fn paint_text_line(
    painter: &egui::Painter,
    mut galley: std::sync::Arc<egui::Galley>,
    geometry: &ImageGeometry,
    local: [f32; 2],
    paper: Rect,
    scale: f32,
    color: Color32,
) {
    let text = std::sync::Arc::make_mut(&mut galley);
    let mut total_bounds = Rect::NOTHING;
    for row in &mut text.rows {
        let original = &row.visuals.mesh;
        let mut mesh = egui::Mesh::with_texture(original.texture_id);
        for triangle in original.indices.as_chunks::<3>().0 {
            let mut polygon: Vec<_> = triangle
                .iter()
                .map(|index| {
                    let vertex = original.vertices[*index as usize];
                    ImageVertex {
                        p: [vertex.pos.x, vertex.pos.y],
                        uv: vertex.uv,
                    }
                })
                .collect();
            for (axis, bound, keep_less) in [
                (0, -local[0] * scale, false),
                (0, (geometry.frame.width - local[0]) * scale, true),
                (1, -local[1] * scale, false),
                (1, (geometry.frame.height - local[1]) * scale, true),
            ] {
                polygon = clip_polygon(&polygon, axis, bound, keep_less);
            }
            if polygon.len() < 3 {
                continue;
            }
            let base = mesh.vertices.len() as u32;
            for vertex in &polygon {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: pos2(vertex.p[0], vertex.p[1]),
                    uv: vertex.uv,
                    color,
                });
            }
            for i in 1..polygon.len() - 1 {
                mesh.indices
                    .extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
            }
        }
        let mesh_bounds =
            Rect::from_points(&mesh.vertices.iter().map(|v| v.pos).collect::<Vec<_>>());
        row.visuals.mesh = mesh;
        row.visuals.mesh_bounds = mesh_bounds;
        row.visuals.glyph_index_start = 0;
        row.visuals.glyph_vertex_range = 0..row.visuals.mesh.vertices.len();
        total_bounds = total_bounds.union(mesh_bounds);
    }
    text.mesh_bounds = total_bounds;
    text.num_vertices = text
        .rows
        .iter()
        .map(|r| r.visuals.mesh.vertices.len())
        .sum();
    text.num_indices = text.rows.iter().map(|r| r.visuals.mesh.indices.len()).sum();
    painter.add(
        egui::epaint::TextShape::new(screen(geometry.world(local), paper, scale), galley, color)
            .with_angle(geometry.frame.rotation.to_radians()),
    );
}
fn clip_polygon(
    input: &[ImageVertex],
    axis: usize,
    bound: f32,
    keep_less: bool,
) -> Vec<ImageVertex> {
    let mut output = Vec::new();
    let Some(mut previous) = input.last().copied() else {
        return output;
    };
    let inside = |v: ImageVertex| {
        if keep_less {
            v.p[axis] <= bound
        } else {
            v.p[axis] >= bound
        }
    };
    for current in input.iter().copied() {
        let a = inside(previous);
        let b = inside(current);
        if a != b {
            let t = (bound - previous.p[axis]) / (current.p[axis] - previous.p[axis]);
            output.push(ImageVertex {
                p: [
                    previous.p[0] + (current.p[0] - previous.p[0]) * t,
                    previous.p[1] + (current.p[1] - previous.p[1]) * t,
                ],
                uv: previous.uv + (current.uv - previous.uv) * t,
            });
        }
        if b {
            output.push(current);
        }
        previous = current;
    }
    output
}

pub(super) fn paint_rectangle(p: &egui::Painter, object: &Object, paper: Rect, scale: f32) {
    let (color, fill_enabled, stroke, stroke_width) = match object.kind {
        ObjectKind::Text { box_style, .. } => (
            box_style.fill,
            box_style.fill_enabled,
            box_style.stroke,
            box_style.stroke_width,
        ),
        ObjectKind::Rectangle {
            color,
            fill_enabled,
            stroke,
            stroke_width,
            ..
        }
        | ObjectKind::Shape {
            color,
            fill_enabled,
            stroke,
            stroke_width,
            ..
        } => (color, fill_enabled, stroke, stroke_width),
        _ => return,
    };
    let g = zine::typography::text_geometry(object).unwrap();
    let corners = g.frame_corners().map(|point| screen(point, paper, scale));
    let fill = if fill_enabled {
        Color32::from_rgb(color[0], color[1], color[2])
    } else {
        Color32::TRANSPARENT
    };
    let stroke = stroke
        .map(|rgb| {
            Stroke::new(
                stroke_width * scale,
                Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
            )
        })
        .unwrap_or(Stroke::NONE);
    match object.kind {
        ObjectKind::Shape {
            shape: zine::model::ShapeKind::Ellipse,
            ..
        } => {
            let radius = object.width.max(object.height) * scale / 2.;
            // Subpixel curve error remains small as the document zoom changes.
            let segments = ((radius * 3.).sqrt() * 4.).ceil().clamp(32., 512.) as usize;
            let points = (0..segments)
                .map(|i| {
                    let angle = i as f32 * std::f32::consts::TAU / segments as f32;
                    screen(
                        g.world([
                            object.width * (1. + angle.cos()) / 2.,
                            object.height * (1. + angle.sin()) / 2.,
                        ]),
                        paper,
                        scale,
                    )
                })
                .collect();
            p.add(egui::Shape::convex_polygon(points, fill, stroke));
        }
        ObjectKind::Shape {
            shape: zine::model::ShapeKind::Line,
            ..
        } => {
            p.line_segment(
                [
                    screen(g.world([0., object.height / 2.]), paper, scale),
                    screen(g.world([object.width, object.height / 2.]), paper, scale),
                ],
                stroke,
            );
        }
        _ => {
            p.add(egui::Shape::convex_polygon(corners.to_vec(), fill, stroke));
        }
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;

    #[test]
    fn resize_cursors_follow_rotated_frame_axes() {
        use egui::CursorIcon::*;
        assert_eq!(rotated_handle_cursor(3, 0.), ResizeHorizontal);
        assert_eq!(rotated_handle_cursor(3, 90.), ResizeVertical);
        assert_eq!(rotated_handle_cursor(1, 90.), ResizeHorizontal);
        assert_eq!(rotated_handle_cursor(0, 90.), ResizeNeSw);
        assert_eq!(rotated_handle_cursor(2, 90.), ResizeNwSe);
        assert_eq!(rotated_handle_cursor(0, 180.), ResizeNwSe);
        assert_eq!(rotated_handle_cursor(3, -45.), ResizeNeSw);
    }

    #[test]
    fn crop_source_cursors_follow_rotated_and_mirrored_artwork() {
        let source = [pos2(0., 0.), pos2(200., 0.), pos2(200., 20.), pos2(0., 20.)];
        assert_eq!(corner_cursor(source, 0), egui::CursorIcon::ResizeNwSe);
        let rotated = source.map(|point| pos2(-point.y, point.x));
        assert_eq!(corner_cursor(rotated, 0), egui::CursorIcon::ResizeNeSw);
        let mirrored = source.map(|point| pos2(-point.x, point.y));
        assert_eq!(corner_cursor(mirrored, 0), egui::CursorIcon::ResizeNeSw);
    }
}

#[cfg(test)]
mod constrained_move_tests {
    use super::*;

    #[test]
    fn arrow_keys_nudge_selected_elements_by_one_point() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.mode = Mode::Edit;
        app.add_object(Tool::Rectangle);
        app.tool = Tool::Select;
        let id = app.selected.unwrap();
        let before = (app.doc.pages[0].objects[0].x, app.doc.pages[0].objects[0].y);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| app.nudge_selection_with_keys(ctx),
        );
        let object = app.doc.pages[0]
            .objects
            .iter()
            .find(|object| object.id == id)
            .unwrap();
        assert!((object.x - before.0 - 25.4 / 72.).abs() < 0.0001);
        assert_eq!(object.y, before.1);
    }

    #[test]
    fn shift_drag_switches_axis_when_pointer_turns() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let step = |app: &mut ZineApp, delta: egui::Vec2, started: bool| {
            let mut result = egui::Vec2::ZERO;
            let _ = ctx.run(
                egui::RawInput {
                    modifiers: egui::Modifiers::SHIFT,
                    ..Default::default()
                },
                |ctx| result = app.move_delta(ctx, 0, 1, delta, started),
            );
            result
        };
        assert_eq!(
            step(&mut app, egui::vec2(12., 2.), true),
            egui::vec2(12., 0.)
        );
        assert_eq!(
            step(&mut app, egui::vec2(-4., 20.), false),
            egui::vec2(-12., 22.)
        );
        assert_eq!(app.move_gesture.as_ref().unwrap().axis, Some(false));
        assert_eq!(
            step(&mut app, egui::vec2(30., -2.), false),
            egui::vec2(38., -22.)
        );
        assert_eq!(app.move_gesture.as_ref().unwrap().axis, Some(true));
    }
}
