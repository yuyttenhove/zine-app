use super::*;

#[derive(Clone, Copy)]
pub(super) enum Alignment {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy)]
pub(super) enum Arrangement {
    Back,
    Backward,
    Forward,
    Front,
}

impl ZineApp {
    pub(super) fn selected_ids(&self) -> HashSet<u64> {
        let objects = &self.doc.pages[self.page].objects;
        let Some(primary) = self
            .selected
            .and_then(|id| objects.iter().find(|o| o.id == id))
        else {
            return HashSet::new();
        };
        if self.selection.contains(&primary.id) {
            self.selection
                .iter()
                .copied()
                .filter(|id| objects.iter().any(|o| o.id == *id))
                .collect()
        } else {
            objects
                .iter()
                .filter(|o| {
                    o.id == primary.id
                        || primary.group_id.is_some() && o.group_id == primary.group_id
                })
                .map(|o| o.id)
                .collect()
        }
    }

    pub(super) fn select_object(&mut self, page: usize, id: u64, shift: bool, dragging: bool) {
        self.navigator_page = None;
        if self.page != page {
            self.selection.clear();
            self.selected = None;
        }
        self.page = page;
        let previous = self.selected_ids();
        let group = self.doc.pages[page]
            .objects
            .iter()
            .find(|o| o.id == id)
            .and_then(|o| o.group_id);
        let members: HashSet<_> = self.doc.pages[page]
            .objects
            .iter()
            .filter(|o| o.id == id || group.is_some() && o.group_id == group)
            .map(|o| o.id)
            .collect();
        self.selection = if dragging && previous.contains(&id) {
            previous
        } else if shift {
            let mut ids = previous;
            if ids.contains(&id) {
                ids.retain(|v| !members.contains(v));
            } else {
                ids.extend(members);
            }
            ids
        } else {
            members
        };
        self.selected = if self.selection.contains(&id) {
            Some(id)
        } else {
            self.selection.iter().copied().min()
        };
        if self.selected.is_some() {
            self.inspector_tab = InspectorTab::Element;
        }
    }

    pub(super) fn move_companions(&mut self, page: usize, dragged: u64, delta: egui::Vec2) {
        if self.selection_locked() {
            return;
        }
        let ids = self.selected_ids();
        for object in &mut self.doc.pages[page].objects {
            if object.id != dragged && ids.contains(&object.id) {
                object.x += delta.x;
                object.y += delta.y;
            }
        }
    }

    pub(super) fn arrange_selection(&mut self, arrangement: Arrangement) {
        if self.selection_locked() {
            self.status = "Unlock the selected elements before changing them.".into();
            return;
        }
        let ids = self.selected_ids();
        let objects = &mut self.doc.pages[self.page].objects;
        match arrangement {
            Arrangement::Back | Arrangement::Front => {
                let mut selected = Vec::new();
                let mut others = Vec::new();
                for object in std::mem::take(objects) {
                    if ids.contains(&object.id) {
                        selected.push(object);
                    } else {
                        others.push(object);
                    }
                }
                if matches!(arrangement, Arrangement::Back) {
                    selected.extend(others);
                    *objects = selected;
                } else {
                    others.extend(selected);
                    *objects = others;
                }
            }
            Arrangement::Backward => {
                for i in 1..objects.len() {
                    if ids.contains(&objects[i].id) && !ids.contains(&objects[i - 1].id) {
                        objects.swap(i, i - 1);
                    }
                }
            }
            Arrangement::Forward => {
                for i in (0..objects.len().saturating_sub(1)).rev() {
                    if ids.contains(&objects[i].id) && !ids.contains(&objects[i + 1].id) {
                        objects.swap(i, i + 1);
                    }
                }
            }
        }
    }

    pub(super) fn group_selection(&mut self) {
        if self.selection_locked() {
            self.status = "Unlock the selected elements before changing them.".into();
            return;
        }
        let ids = self.selected_ids();
        if ids.len() < 2 {
            return;
        }
        let group_id = self.doc.id();
        for object in &mut self.doc.pages[self.page].objects {
            if ids.contains(&object.id) {
                object.group_id = Some(group_id);
                object.group_rotation = 0.;
                object.group_name.clear();
            }
        }
        self.selection = ids;
        self.status = "Elements grouped. Shift-click to select more elements.".into();
    }

    pub(super) fn ungroup_selection(&mut self) {
        if self.selection_locked() {
            self.status = "Unlock the selected elements before changing them.".into();
            return;
        }
        let ids = self.selected_ids();
        for object in &mut self.doc.pages[self.page].objects {
            if ids.contains(&object.id) {
                object.group_id = None;
                object.group_rotation = 0.;
                object.group_name.clear();
            }
        }
        self.selection = ids;
        self.status = "Elements ungrouped.".into();
    }

    pub(super) fn remove_objects(&mut self, ids: &HashSet<u64>) {
        if self
            .doc
            .pages
            .iter()
            .flat_map(|page| &page.objects)
            .any(|object| ids.contains(&object.id) && object.locked)
        {
            self.status = "Unlock the selected elements before deleting them.".into();
            return;
        }
        let frames: HashMap<u64, Object> = self
            .doc
            .pages
            .iter()
            .flat_map(|p| &p.objects)
            .filter(|o| matches!(o.kind, ObjectKind::Text { .. }))
            .map(|o| (o.id, o.clone()))
            .collect();
        let incoming: HashSet<u64> = frames
            .values()
            .filter_map(|o| match o.kind {
                ObjectKind::Text { next_frame, .. } => next_frame,
                _ => None,
            })
            .collect();
        let mut rewrites = HashMap::new();
        for root in frames.values().filter(|o| !incoming.contains(&o.id)) {
            let ObjectKind::Text {
                text: story,
                runs: story_runs,
                ..
            } = &root.kind
            else {
                continue;
            };
            let mut chain = Vec::new();
            let mut current = Some(root.id);
            let mut visited = HashSet::new();
            while let Some(id) = current {
                if !visited.insert(id) {
                    break;
                }
                let Some(frame) = frames.get(&id) else { break };
                if !ids.contains(&id) {
                    chain.push(id);
                }
                current = match frame.kind {
                    ObjectKind::Text { next_frame, .. } => next_frame,
                    _ => None,
                };
            }
            for (index, id) in chain.iter().enumerate() {
                rewrites.insert(
                    *id,
                    (
                        if index == 0 {
                            story.clone()
                        } else {
                            String::new()
                        },
                        chain.get(index + 1).copied(),
                        if index == 0 {
                            story_runs.clone()
                        } else {
                            Vec::new()
                        },
                    ),
                );
            }
        }
        for page in &mut self.doc.pages {
            page.objects.retain(|o| !ids.contains(&o.id));
            for object in &mut page.objects {
                if let Some((story, next, story_runs)) = rewrites.remove(&object.id) {
                    if let ObjectKind::Text {
                        text,
                        next_frame,
                        runs,
                        ..
                    } = &mut object.kind
                    {
                        *text = story;
                        *next_frame = next;
                        *runs = story_runs;
                    }
                }
            }
        }
    }

    pub(super) fn delete_selection(&mut self) {
        if self.selection_locked() {
            self.status = "Unlock the selected elements before deleting them.".into();
            return;
        }
        let ids = self.selected_ids();
        self.remove_objects(&ids);
        self.selected = None;
        self.selection.clear();
        self.finish_crop(false);
        self.finish_text_edit();
    }

    pub(super) fn clone_objects(&mut self, originals: &[Object]) -> Vec<Object> {
        let layouts = zine::typography::layout_document(&self.doc);
        let mut copies = originals.to_vec();
        let mut remap = HashMap::new();
        let mut groups = HashMap::new();
        for copy in &mut copies {
            let old = copy.id;
            copy.id = self.doc.id();
            remap.insert(old, copy.id);
            if let Some(group) = copy.group_id {
                copy.group_id = Some(*groups.entry(group).or_insert_with(|| self.doc.id()));
            }
        }
        let copied_incoming: HashSet<u64> = originals
            .iter()
            .filter_map(|o| match o.kind {
                ObjectKind::Text { next_frame, .. } => next_frame,
                _ => None,
            })
            .filter(|id| remap.contains_key(id))
            .collect();
        for (original, copy) in originals.iter().zip(&mut copies) {
            if let ObjectKind::Text {
                text,
                next_frame,
                runs,
                ..
            } = &mut copy.kind
            {
                *next_frame = next_frame.and_then(|id| remap.get(&id).copied());
                if copied_incoming.contains(&original.id) {
                    text.clear();
                    runs.clear();
                } else if let Some(layout) = layouts.get(&original.id) {
                    if let Some(Object {
                        kind:
                            ObjectKind::Text {
                                text: story,
                                runs: story_runs,
                                ..
                            },
                        ..
                    }) = self
                        .doc
                        .pages
                        .iter()
                        .flat_map(|p| &p.objects)
                        .find(|o| o.id == layout.story_id)
                    {
                        *text = story[layout.start..].to_string();
                        *runs = zine::typography::slice_runs(story_runs, layout.start, story.len());
                    }
                }
            }
        }
        copies
    }

    pub(super) fn duplicate_selection(&mut self) {
        let ids = self.selected_ids();
        let originals: Vec<_> = self.doc.pages[self.page]
            .objects
            .iter()
            .filter(|o| ids.contains(&o.id))
            .cloned()
            .collect();
        let mut copies = self.clone_objects(&originals);
        self.selection.clear();
        for copy in &mut copies {
            copy.x += 5.;
            copy.y += 5.;
            self.selection.insert(copy.id);
        }
        self.selected = copies.first().map(|o| o.id);
        self.doc.pages[self.page].objects.extend(copies);
    }

    pub(super) fn duplicate_page(&mut self, page: usize) {
        let mut duplicate = self.doc.pages[page].clone();
        duplicate.id = self.doc.id();
        duplicate.objects = self.clone_objects(&duplicate.objects);
        self.doc.pages.insert(page + 1, duplicate);
        self.page = page + 1;
        self.selected = None;
        self.selection.clear();
        self.canvas_scroll_to = Some(self.page);
    }

    pub(super) fn delete_page(&mut self, page: usize) {
        if self.doc.pages.len() <= 1 {
            return;
        }
        if self.doc.pages[page]
            .objects
            .iter()
            .any(|object| object.locked)
        {
            self.status = "Unlock this page's elements before deleting the page.".into();
            return;
        }
        let ids = self.doc.pages[page].objects.iter().map(|o| o.id).collect();
        self.remove_objects(&ids);
        self.doc.pages.remove(page);
        self.page = page.min(self.doc.pages.len() - 1);
        self.selected = None;
        self.selection.clear();
        self.canvas_scroll_to = Some(self.page);
    }

    pub(super) fn align_selection(&mut self, alignment: Alignment) {
        if self.selection_locked() {
            self.status = "Unlock the selected elements before changing them.".into();
            return;
        }
        let ids = self.selected_ids();
        if ids.len() < 2 {
            return;
        }
        let angle = self
            .selected_group_frame()
            .map_or(0., |geometry| geometry.frame.rotation);
        let boxes: Vec<_> = self.doc.pages[self.page]
            .objects
            .iter()
            .filter(|object| ids.contains(&object.id))
            .filter_map(|object| {
                let geometry = super::group_geometry::geometry(object, &self.doc.assets)?;
                let mut rect = egui::Rect::NOTHING;
                for point in geometry.frame_corners() {
                    rect.extend_with(
                        super::group_geometry::rotate(egui::vec2(point[0], point[1]), -angle)
                            .to_pos2(),
                    );
                }
                Some((object.id, rect))
            })
            .collect();
        let union = boxes
            .iter()
            .fold(egui::Rect::NOTHING, |r, (_, bounds)| r.union(*bounds));
        for object in &mut self.doc.pages[self.page].objects {
            let Some((_, rect)) = boxes.iter().find(|(id, _)| *id == object.id) else {
                continue;
            };
            let local_delta = match alignment {
                Alignment::Left => egui::vec2(union.left() - rect.left(), 0.),
                Alignment::Center => egui::vec2(union.center().x - rect.center().x, 0.),
                Alignment::Right => egui::vec2(union.right() - rect.right(), 0.),
                Alignment::Top => egui::vec2(0., union.top() - rect.top()),
                Alignment::Middle => egui::vec2(0., union.center().y - rect.center().y),
                Alignment::Bottom => egui::vec2(0., union.bottom() - rect.bottom()),
            };
            let delta = super::group_geometry::rotate(local_delta, angle);
            object.x += delta.x;
            object.y += delta.y;
        }
    }
}

impl ZineApp {
    pub(super) fn selection_locked(&self) -> bool {
        let ids = self.selected_ids();
        self.doc.pages[self.page]
            .objects
            .iter()
            .any(|object| ids.contains(&object.id) && object.locked)
    }

    pub(super) fn selected_group_frame(&self) -> Option<ImageGeometry> {
        let ids = self.selected_ids();
        if ids.len() < 2 {
            return None;
        }
        let objects: Vec<_> = self.doc.pages[self.page]
            .objects
            .iter()
            .filter(|object| ids.contains(&object.id))
            .collect();
        super::group_geometry::frame(&objects, &self.doc.assets)
    }

    /// Group dimensions are deliberately proportional: the member model has no
    /// shear, so arbitrary nonuniform scaling would distort rotated content.
    pub(super) fn transform_group(
        &mut self,
        page: usize,
        ids: &HashSet<u64>,
        before: zine::image_geometry::Frame,
        after: zine::image_geometry::Frame,
    ) -> bool {
        if before == after {
            return false;
        }
        if ids.len() < 2 || page >= self.doc.pages.len() {
            return false;
        }
        if self.doc.pages[page]
            .objects
            .iter()
            .filter(|object| ids.contains(&object.id))
            .count()
            != ids.len()
        {
            return false;
        }
        if self.doc.pages[page]
            .objects
            .iter()
            .any(|object| ids.contains(&object.id) && object.locked)
        {
            return false;
        }
        if ![before.width, before.height, after.width, after.height]
            .iter()
            .all(|n| n.is_finite() && *n > 0.)
            || ![
                before.x,
                before.y,
                before.rotation,
                after.x,
                after.y,
                after.rotation,
            ]
            .iter()
            .all(|n| n.is_finite())
        {
            return false;
        }
        let factor = after.width / before.width;
        if ((after.height / before.height) - factor).abs() > 0.0001 * factor.max(1.) {
            return false;
        }
        if self.doc.pages[page]
            .objects
            .iter()
            .filter(|object| ids.contains(&object.id))
            .any(|object| super::group_geometry::geometry(object, &self.doc.assets).is_none())
        {
            return false;
        }
        let mut patches: HashMap<u64, Vec<zine::model::TextRun>> = HashMap::new();
        if (factor - 1.).abs() > 0.000001 {
            let layouts = zine::typography::layout_document(&self.doc);
            for object in self.doc.pages[page]
                .objects
                .iter()
                .filter(|object| ids.contains(&object.id))
            {
                let ObjectKind::Text {
                    size,
                    font,
                    underline,
                    next_frame,
                    ..
                } = object.kind
                else {
                    continue;
                };
                let Some(layout) = layouts.get(&object.id) else {
                    continue;
                };
                let Some(Object {
                    kind:
                        ObjectKind::Text {
                            text: story, runs, ..
                        },
                    ..
                }) = self
                    .doc
                    .pages
                    .iter()
                    .flat_map(|p| &p.objects)
                    .find(|o| o.id == layout.story_id)
                else {
                    continue;
                };
                let end = if next_frame.is_none() {
                    story.len()
                } else {
                    layout.end
                };
                let start = layout.start;
                let mut boundaries = vec![start, end];
                for run in runs {
                    if run.start > start && run.start < end {
                        boundaries.push(run.start);
                    }
                    if run.end > start && run.end < end {
                        boundaries.push(run.end);
                    }
                }
                boundaries.sort_unstable();
                boundaries.dedup();
                let base = zine::typography::TextStyle {
                    font,
                    size,
                    underline,
                };
                for bounds in boundaries.windows(2).filter(|b| b[0] < b[1]) {
                    let style = zine::typography::style_at(base, runs, bounds[0]);
                    patches
                        .entry(layout.story_id)
                        .or_default()
                        .push(zine::model::TextRun {
                            start: bounds[0],
                            end: bounds[1],
                            font: None,
                            size: Some(style.size * factor),
                            underline: None,
                        });
                }
            }
        }
        let assets = &self.doc.assets;
        for object in &mut self.doc.pages[page].objects {
            if ids.contains(&object.id) {
                super::group_geometry::transform(object, assets, before, after);
            }
        }
        for object in self.doc.pages.iter_mut().flat_map(|page| &mut page.objects) {
            if let Some(patches) = patches.remove(&object.id) {
                if let ObjectKind::Text { runs, .. } = &mut object.kind {
                    for patch in patches {
                        zine::typography::apply_run(runs, patch);
                    }
                }
            }
        }
        true
    }

    pub(super) fn group_controls(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        page: usize,
        paper: egui::Rect,
        scale: f32,
    ) {
        if page != self.page {
            return;
        }
        let Some(mut geometry) = self.selected_group_frame() else {
            return;
        };
        let ids = self.selected_ids();
        let primary = self.selected.unwrap_or_default();
        let to_screen = |point: [f32; 2]| paper.min + egui::vec2(point[0], point[1]) * scale;
        let color = if self.selection_locked() {
            Color32::from_gray(155)
        } else {
            Color32::from_rgb(126, 194, 255)
        };
        let corners = geometry.frame_corners().map(to_screen);
        for i in 0..4 {
            painter.line_segment(
                [corners[i], corners[(i + 1) % 4]],
                egui::Stroke::new(1_f32, color),
            );
        }
        if self.selection_locked() {
            return;
        }
        for (corner, point) in corners.into_iter().enumerate() {
            painter.rect_filled(
                egui::Rect::from_center_size(point, egui::vec2(7., 7.)),
                0.,
                color,
            );
            let outward = corners[corner] - corners[(corner + 2) % 4];
            let cursor = match ((outward.y.atan2(outward.x).to_degrees().rem_euclid(180.) / 45.)
                .round() as usize)
                % 4
            {
                0 => egui::CursorIcon::ResizeHorizontal,
                1 => egui::CursorIcon::ResizeNwSe,
                2 => egui::CursorIcon::ResizeVertical,
                _ => egui::CursorIcon::ResizeNeSw,
            };
            let response = ui
                .interact(
                    egui::Rect::from_center_size(point, egui::vec2(15., 15.)),
                    ui.id().with(("group-resize", primary, corner)),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(cursor)
                .on_hover_text("Scale group proportionally");
            let state_id = ui.id().with(("raw-group-resize", primary, corner));
            if response.drag_started() {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(state_id, geometry));
            }
            if response.dragged() && !ui.input(|input| input.pointer.primary_pressed()) {
                let mut raw = ui
                    .ctx()
                    .data(|data| data.get_temp::<ImageGeometry>(state_id))
                    .unwrap_or(geometry);
                let points = raw.frame_corners();
                let vector = egui::vec2(
                    points[corner][0] - points[(corner + 2) % 4][0],
                    points[corner][1] - points[(corner + 2) % 4][1],
                );
                let factor = (1.
                    + (response.drag_delta() / scale).dot(vector) / vector.length_sq().max(0.0001))
                .clamp(0.05, 20.);
                scale_group_frame(&mut raw, corner, factor);
                ui.ctx().data_mut(|data| data.insert_temp(state_id, raw));
                let mut snapped = raw;
                let delta = self.resize_snap_delta(&snapped, corner * 2);
                let points = snapped.frame_corners();
                let vector = egui::vec2(
                    points[corner][0] - points[(corner + 2) % 4][0],
                    points[corner][1] - points[(corner + 2) % 4][1],
                );
                let fx = (delta.x.abs() > 0.00001 && vector.x.abs() > 0.00001)
                    .then(|| delta.x / vector.x);
                let fy = (delta.y.abs() > 0.00001 && vector.y.abs() > 0.00001)
                    .then(|| delta.y / vector.y);
                let correction = match (fx, fy) {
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
                scale_group_frame(&mut snapped, corner, (1. + correction).max(0.01));
                if self.transform_group(page, &ids, geometry.frame, snapped.frame) {
                    geometry = snapped;
                }
                self.validate_resize_guides(&geometry, corner * 2);
            }
            if response.drag_stopped() {
                ui.ctx()
                    .data_mut(|data| data.remove::<ImageGeometry>(state_id));
            }
        }
        let top = to_screen(geometry.world([geometry.frame.width / 2., 0.]));
        let center =
            to_screen(geometry.world([geometry.frame.width / 2., geometry.frame.height / 2.]));
        let knob = top + (top - center).normalized() * 25.;
        painter.line_segment([top, knob], egui::Stroke::new(1_f32, color));
        painter.circle_filled(knob, 4., Color32::from_gray(245));
        painter.circle_stroke(knob, 4., egui::Stroke::new(1_f32, color));
        let response = ui
            .interact(
                egui::Rect::from_center_size(knob, egui::vec2(17., 17.)),
                ui.id().with(("group-rotate", primary)),
                egui::Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text("Rotate group · Ctrl snaps to 5°");
        if response.dragged() && !ui.input(|input| input.pointer.primary_pressed()) {
            if let Some(pointer) = response.interact_pointer_pos() {
                let a = pointer - center;
                let b = pointer - response.drag_delta() - center;
                let delta = super::group_geometry::normalized_angle(
                    (a.y.atan2(a.x) - b.y.atan2(b.x)).to_degrees(),
                );
                let state = ui.id().with(("group-rotation-raw", primary));
                let raw = ui.ctx().data_mut(|data| {
                    let old = if response.drag_started() {
                        geometry.frame.rotation
                    } else {
                        data.get_temp::<f32>(state)
                            .unwrap_or(geometry.frame.rotation)
                    };
                    let raw = old + delta;
                    data.insert_temp(state, raw);
                    raw
                });
                let mut after = geometry.frame;
                after.rotation =
                    super::objects::constrained_angle(raw, ui.input(|input| input.modifiers.ctrl));
                self.transform_group(page, &ids, geometry.frame, after);
            }
        }
    }
}

fn scale_group_frame(geometry: &mut ImageGeometry, corner: usize, factor: f32) {
    let width = geometry.frame.width;
    let height = geometry.frame.height;
    let opposite = [[0., 0.], [width, 0.], [width, height], [0., height]][(corner + 2) % 4];
    let anchor = geometry.world(opposite);
    let center_offset = super::group_geometry::rotate(
        egui::vec2(width / 2. - opposite[0], height / 2. - opposite[1]) * factor,
        geometry.frame.rotation,
    );
    geometry.frame.width *= factor;
    geometry.frame.height *= factor;
    geometry.frame.x = anchor[0] + center_offset.x - geometry.frame.width / 2.;
    geometry.frame.y = anchor[1] + center_offset.y - geometry.frame.height / 2.;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> ZineApp {
        let mut app = ZineApp::new(&egui::Context::default());
        app.doc = Document::default();
        app.doc.pages.truncate(1);
        app.page = 0;
        app.selected = None;
        app.selection.clear();
        for (x, y, w, h) in [
            (10., 20., 20., 30.),
            (60., 80., 40., 10.),
            (110., 120., 15., 20.),
        ] {
            let id = app.doc.id();
            app.doc.pages[0].objects.push(Object {
                id,
                group_id: None,
                name: String::new(),
                locked: false,
                group_rotation: 0.,
                group_name: String::new(),
                x,
                y,
                width: w,
                height: h,
                kind: ObjectKind::Rectangle {
                    color: [0, 0, 0],
                    fill_enabled: true,
                    stroke: None,
                    stroke_width: 0.3,
                    rotation: 0.,
                },
            });
        }
        app
    }

    #[test]
    fn grouping_selects_and_moves_all_members_then_ungroups() {
        let mut app = fixture();
        let a = app.doc.pages[0].objects[0].id;
        let b = app.doc.pages[0].objects[1].id;
        app.select_object(0, a, false, false);
        app.select_object(0, b, true, false);
        assert_eq!(app.selected_ids().len(), 2);
        app.group_selection();
        let group = app.doc.pages[0].objects[0].group_id;
        assert!(group.is_some());
        assert_eq!(group, app.doc.pages[0].objects[1].group_id);
        app.selected = None;
        app.select_object(0, a, false, false);
        assert_eq!(app.selected_ids().len(), 2);
        app.move_companions(0, a, egui::vec2(4., 7.));
        assert_eq!(
            (app.doc.pages[0].objects[1].x, app.doc.pages[0].objects[1].y),
            (64., 87.)
        );
        assert_eq!(app.doc.pages[0].objects[2].x, 110.);
        app.ungroup_selection();
        app.select_object(0, a, false, false);
        assert_eq!(app.selected_ids().len(), 1);
    }

    #[test]
    fn six_alignment_actions_use_selection_bounds_and_preserve_sizes() {
        for alignment in [
            Alignment::Left,
            Alignment::Center,
            Alignment::Right,
            Alignment::Top,
            Alignment::Middle,
            Alignment::Bottom,
        ] {
            let mut app = fixture();
            let a = app.doc.pages[0].objects[0].id;
            let b = app.doc.pages[0].objects[1].id;
            app.select_object(0, a, false, false);
            app.select_object(0, b, true, false);
            app.align_selection(alignment);
            let a = &app.doc.pages[0].objects[0];
            let b = &app.doc.pages[0].objects[1];
            match alignment {
                Alignment::Left => assert_eq!(a.x, b.x),
                Alignment::Center => assert_eq!(a.x + a.width / 2., b.x + b.width / 2.),
                Alignment::Right => assert_eq!(a.x + a.width, b.x + b.width),
                Alignment::Top => assert_eq!(a.y, b.y),
                Alignment::Middle => assert_eq!(a.y + a.height / 2., b.y + b.height / 2.),
                Alignment::Bottom => assert_eq!(a.y + a.height, b.y + b.height),
            }
            assert_eq!((a.width, a.height, b.width, b.height), (20., 30., 40., 10.));
            assert_eq!(app.doc.pages[0].objects[2].x, 110.);
        }
    }

    #[test]
    fn duplicate_group_is_independent_and_delete_removes_whole_selection() {
        let mut app = fixture();
        let a = app.doc.pages[0].objects[0].id;
        let b = app.doc.pages[0].objects[1].id;
        app.select_object(0, a, false, false);
        app.select_object(0, b, true, false);
        app.group_selection();
        let before = app.doc.clone();
        app.duplicate_selection();
        assert_eq!(app.doc.pages[0].objects.len(), 5);
        let copies = &app.doc.pages[0].objects[3..];
        assert_eq!(copies[0].group_id, copies[1].group_id);
        assert_ne!(copies[0].group_id, before.pages[0].objects[0].group_id);
        assert_eq!(copies[0].x, 15.);
        app.delete_selection();
        assert_eq!(app.doc.pages, before.pages);
        let json = serde_json::to_string(&app.doc).unwrap();
        assert_eq!(serde_json::from_str::<Document>(&json).unwrap(), app.doc);
        let mut legacy = serde_json::to_value(&app.doc).unwrap();
        legacy["pages"][0]["objects"][0]
            .as_object_mut()
            .unwrap()
            .remove("group_id");
        assert!(
            serde_json::from_value::<Document>(legacy).unwrap().pages[0].objects[0]
                .group_id
                .is_none()
        );
    }
    fn add_text(app: &mut ZineApp, page: usize, text: &str) -> u64 {
        let id = app.doc.id();
        app.doc.pages[page].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 0.,
            y: 0.,
            width: 20.,
            height: 5.,
            kind: ObjectKind::Text {
                text: text.into(),
                size: 10.,
                color: [0, 0, 0],
                font: Default::default(),
                alignment: Default::default(),
                vertical_alignment: Default::default(),
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        id
    }
    fn link(app: &mut ZineApp, from: u64, to: u64) {
        if let ObjectKind::Text { next_frame, .. } = &mut app
            .doc
            .pages
            .iter_mut()
            .flat_map(|p| &mut p.objects)
            .find(|o| o.id == from)
            .unwrap()
            .kind
        {
            *next_frame = Some(to);
        }
    }
    #[test]
    fn deleting_story_root_transfers_text_and_middle_deletion_bypasses_link() {
        let mut app = fixture();
        app.doc.add_page();
        let a = add_text(
            &mut app,
            0,
            "A long story crosses several linked frames and keeps every word.",
        );
        let b = add_text(&mut app, 0, "");
        let c = add_text(&mut app, 1, "");
        link(&mut app, a, b);
        link(&mut app, b, c);
        app.remove_objects(&HashSet::from([b]));
        assert!(
            matches!(app.doc.pages[0].objects.last().unwrap().kind,ObjectKind::Text {next_frame:Some(id),..} if id==c)
        );
        app.remove_objects(&HashSet::from([a]));
        assert!(
            matches!(&app.doc.pages[1].objects[0].kind,ObjectKind::Text {text,next_frame:None,..} if text.starts_with("A long story"))
        );
        zine::typography::validate_links(&app.doc).unwrap();
    }
    #[test]
    fn copied_continuation_detaches_remaining_story_and_page_links_are_remapped() {
        let mut app = fixture();
        app.doc.add_page();
        let a = add_text(
            &mut app,
            0,
            "A long story crosses several linked frames and keeps every word.",
        );
        let b = add_text(&mut app, 1, "");
        let c = add_text(&mut app, 1, "");
        link(&mut app, a, b);
        link(&mut app, b, c);
        let layouts = zine::typography::layout_document(&app.doc);
        let start = layouts[&b].start;
        let original = app.doc.pages[1].objects[0].clone();
        let copies = app.clone_objects(&[original]);
        assert!(
            matches!(&copies[0].kind,ObjectKind::Text {text,next_frame:None,..} if text==&"A long story crosses several linked frames and keeps every word."[start..])
        );
        app.duplicate_page(1);
        let copied = &app.doc.pages[2].objects;
        assert!(
            matches!(&copied[0].kind,ObjectKind::Text {text,next_frame:Some(id),..} if !text.is_empty() && *id==copied[1].id)
        );
        zine::typography::validate_links(&app.doc).unwrap();
        app.delete_page(0);
        zine::typography::validate_links(&app.doc).unwrap();
        assert!(
            matches!(&app.doc.pages[0].objects[0].kind,ObjectKind::Text {text,..} if text.starts_with("A long story"))
        );
    }
    #[test]
    fn group_changes_participate_in_undo_and_redo() {
        let mut app = fixture();
        let a = app.doc.pages[0].objects[0].id;
        let b = app.doc.pages[0].objects[1].id;
        app.select_object(0, a, false, false);
        app.select_object(0, b, true, false);
        let before = app.doc.clone();
        app.group_selection();
        app.finish_tracking(before);
        app.commit();
        assert!(app.doc.pages[0].objects[0].group_id.is_some());
        app.undo();
        assert!(app.doc.pages[0].objects[0].group_id.is_none());
        app.redo();
        assert!(app.doc.pages[0].objects[0].group_id.is_some());
    }
    #[test]
    fn arrange_selection_preserves_members_order() {
        let mut app = fixture();
        let ids: Vec<_> = app.doc.pages[0].objects.iter().map(|o| o.id).collect();
        app.select_object(0, ids[0], false, false);
        app.select_object(0, ids[1], true, false);
        app.arrange_selection(Arrangement::Forward);
        assert_eq!(
            app.doc.pages[0]
                .objects
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>(),
            [ids[2], ids[0], ids[1]]
        );
        app.arrange_selection(Arrangement::Backward);
        assert_eq!(
            app.doc.pages[0]
                .objects
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>(),
            ids
        );
        app.arrange_selection(Arrangement::Front);
        assert_eq!(app.doc.pages[0].objects[0].id, ids[2]);
        app.arrange_selection(Arrangement::Back);
        assert_eq!(
            app.doc.pages[0]
                .objects
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>(),
            ids
        );
    }
    #[test]
    fn native_shift_click_and_group_drag_moves_both_elements() {
        let ctx = egui::Context::default();
        let mut app = fixture();
        app.mode = Mode::Edit;
        let a = app.doc.pages[0].objects[0].id;
        let b = app.doc.pages[0].objects[1].id;
        fn frame(
            ctx: &egui::Context,
            app: &mut ZineApp,
            pos: egui::Pos2,
            pressed: Option<bool>,
            shift: bool,
        ) {
            let modifiers = egui::Modifiers {
                shift,
                ..Default::default()
            };
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600., 500.),
                    )),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.draw_objects(
                            ui,
                            ctx,
                            0,
                            egui::Rect::from_min_size(egui::pos2(50., 50.), egui::vec2(400., 400.)),
                            1.,
                        )
                    });
                },
            );
        }
        let p = egui::pos2(70., 85.);
        frame(&ctx, &mut app, p, None, false);
        frame(&ctx, &mut app, p, Some(true), false);
        frame(&ctx, &mut app, p, Some(false), false);
        let q = egui::pos2(130., 135.);
        frame(&ctx, &mut app, q, Some(true), true);
        frame(&ctx, &mut app, q, Some(false), true);
        assert_eq!(app.selected_ids(), HashSet::from([a, b]));
        app.group_selection();
        frame(&ctx, &mut app, p, Some(true), false);
        frame(&ctx, &mut app, p + egui::vec2(30., 9.), None, false);
        frame(&ctx, &mut app, p + egui::vec2(30., 9.), Some(false), false);
        assert_eq!(
            (app.doc.pages[0].objects[0].x, app.doc.pages[0].objects[0].y),
            (40., 29.)
        );
        assert_eq!(
            (app.doc.pages[0].objects[1].x, app.doc.pages[0].objects[1].y),
            (90., 89.)
        );
        assert_eq!(app.doc.pages[0].objects[2].x, 110.);
    }
}

#[cfg(test)]
mod transform_tests {
    use super::*;
    use egui::{pos2, vec2};

    fn fixture() -> (egui::Context, ZineApp) {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.doc = Document::default();
        app.page = 0;
        app.mode = Mode::Edit;
        let asset_id = app.doc.id();
        app.doc.assets.push(Asset::new(
            asset_id,
            "Landscape",
            "test.assets/originals/photo.jpg",
            1200,
            600,
        ));
        let kinds = [
            ObjectKind::Image {
                asset_id,
                fit: ImageFit::Fill,
                crop_x: 0.3,
                crop_y: 0.6,
                transform: None,
                stroke: None,
                stroke_width: 0.3,
            },
            ObjectKind::Text {
                text: "Styled text scales with its frame".into(),
                size: 12.,
                color: [15, 25, 35],
                font: TextFont::Sans,
                alignment: TextAlign::Left,
                vertical_alignment: Default::default(),
                next_frame: None,
                rotation: -13.,
                underline: true,
                runs: vec![TextRun {
                    start: 0,
                    end: 6,
                    font: Some(TextFont::SansBold),
                    size: Some(18.),
                    underline: None,
                }],
                box_style: zine::model::TextBoxStyle {
                    fill_enabled: true,
                    fill: [200, 210, 220],
                    stroke: Some([10, 20, 30]),
                    stroke_width: 0.5,
                },
            },
            ObjectKind::Shape {
                shape: ShapeKind::Ellipse,
                color: [50, 70, 90],
                fill_enabled: true,
                stroke: Some([10, 20, 30]),
                stroke_width: 0.7,
                rotation: 28.,
            },
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let id = app.doc.id();
            app.doc.pages[0].objects.push(Object {
                id,
                group_id: None,
                name: String::new(),
                locked: false,
                group_rotation: 0.,
                group_name: String::new(),
                x: 30. + i as f32 * 65.,
                y: 40. + i as f32 * 50.,
                width: 55.,
                height: 38.,
                kind,
            });
        }
        let asset = &app.doc.assets[0];
        let image = &mut app.doc.pages[0].objects[0];
        let mut geometry = ImageGeometry::resolve(image, asset).unwrap();
        geometry.frame.rotation = 17.;
        geometry.rotate_source(11., [image.width / 2., image.height / 2.]);
        geometry.write(image);
        app.selected = Some(app.doc.pages[0].objects[0].id);
        app.selection = app.doc.pages[0]
            .objects
            .iter()
            .map(|object| object.id)
            .collect();
        app.group_selection();
        (ctx, app)
    }

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.003, "{a} != {b}");
    }

    #[test]
    fn mixed_group_similarity_bakes_into_frames_image_crop_typography_and_strokes_then_ungroups() {
        let (_, mut app) = fixture();
        let before_doc = app.doc.clone();
        let before = app.selected_group_frame().unwrap().frame;
        let mut after = before;
        let factor = 1.6;
        after.width *= factor;
        after.height *= factor;
        after.x = before.x + before.width / 2. + 11. - after.width / 2.;
        after.y = before.y + before.height / 2. - 7. - after.height / 2.;
        after.rotation = 37.;
        let ids = app.selected_ids();
        assert!(app.transform_group(0, &ids, before, after));
        let world_transform = |point: [f32; 2]| {
            let offset = vec2(
                point[0] - before.x - before.width / 2.,
                point[1] - before.y - before.height / 2.,
            );
            let rotated = super::super::group_geometry::rotate(offset, 37.) * factor;
            [
                after.x + after.width / 2. + rotated.x,
                after.y + after.height / 2. + rotated.y,
            ]
        };
        for (old, new) in before_doc.pages[0]
            .objects
            .iter()
            .zip(&app.doc.pages[0].objects)
        {
            let old_geometry =
                super::super::group_geometry::geometry(old, &before_doc.assets).unwrap();
            let new_geometry =
                super::super::group_geometry::geometry(new, &app.doc.assets).unwrap();
            for (old, new) in old_geometry
                .frame_corners()
                .into_iter()
                .zip(new_geometry.frame_corners())
            {
                let expected = world_transform(old);
                close(new[0], expected[0]);
                close(new[1], expected[1]);
            }
            if matches!(old.kind, ObjectKind::Image { .. }) {
                for (old, new) in old_geometry
                    .image_corners()
                    .into_iter()
                    .zip(new_geometry.image_corners())
                {
                    let expected = world_transform(old);
                    close(new[0], expected[0]);
                    close(new[1], expected[1]);
                }
            }
        }
        let ObjectKind::Text {
            size,
            runs,
            box_style,
            ..
        } = &app.doc.pages[0].objects[1].kind
        else {
            panic!()
        };
        close(*size, 12. * factor);
        close(box_style.stroke_width, 0.5 * factor);
        let styled = zine::typography::style_at(
            zine::typography::TextStyle {
                font: TextFont::Sans,
                size: *size,
                underline: true,
            },
            runs,
            0,
        );
        close(styled.size, 18. * factor);
        assert_eq!(styled.font, TextFont::SansBold);
        let plain = zine::typography::style_at(
            zine::typography::TextStyle {
                font: TextFont::Sans,
                size: *size,
                underline: true,
            },
            runs,
            10,
        );
        close(plain.size, 12. * factor);
        let ObjectKind::Shape { stroke_width, .. } = app.doc.pages[0].objects[2].kind else {
            panic!()
        };
        close(stroke_width, 0.7 * factor);
        let actual = app.selected_group_frame().unwrap().frame;
        close(actual.width, after.width);
        close(actual.height, after.height);
        close(actual.rotation, 37.);
        app.doc.validate().unwrap();
        let persisted: Document =
            serde_json::from_slice(&serde_json::to_vec(&app.doc).unwrap()).unwrap();
        assert_eq!(persisted, app.doc);
        let artwork = app.doc.clone();
        app.ungroup_selection();
        for (old, new) in artwork.pages[0]
            .objects
            .iter()
            .zip(&app.doc.pages[0].objects)
        {
            assert_eq!(old.kind, new.kind);
            close(old.x, new.x);
            close(old.y, new.y);
            close(old.width, new.width);
            close(old.height, new.height);
            assert!(new.group_id.is_none());
        }
    }

    #[test]
    fn alignment_uses_rotated_group_axes_and_locked_group_rejects_mutations() {
        let (_, mut app) = fixture();
        let before = app.selected_group_frame().unwrap().frame;
        let mut after = before;
        after.rotation = 63.;
        assert!(app.transform_group(0, &app.selected_ids(), before, after));
        app.align_selection(Alignment::Left);
        let mut edges = Vec::new();
        for object in &app.doc.pages[0].objects {
            let geometry = super::super::group_geometry::geometry(object, &app.doc.assets).unwrap();
            let left = geometry
                .frame_corners()
                .map(|point| super::super::group_geometry::rotate(vec2(point[0], point[1]), -63.).x)
                .into_iter()
                .fold(f32::INFINITY, f32::min);
            edges.push(left);
        }
        for edge in &edges[1..] {
            close(*edge, edges[0]);
        }
        app.doc.pages[0].objects[1].locked = true;
        let original = app.doc.clone();
        assert!(app.selection_locked());
        let before = app.selected_group_frame().unwrap().frame;
        let mut after = before;
        after.rotation += 10.;
        assert!(!app.transform_group(0, &app.selected_ids(), before, after));
        app.align_selection(Alignment::Bottom);
        app.arrange_selection(Arrangement::Front);
        app.group_selection();
        app.ungroup_selection();
        app.delete_selection();
        app.move_companions(0, app.selected.unwrap(), vec2(20., 30.));
        assert_eq!(app.doc, original);
    }

    #[test]
    fn scaling_a_continuation_changes_only_its_story_range_and_keeps_upstream_frame_style() {
        let (_, mut app) = fixture();
        let selected_text = app.doc.pages[0].objects[1].id;
        let mut root = app.doc.pages[0].objects[1].clone();
        root.id = app.doc.id();
        root.group_id = None;
        root.group_name.clear();
        root.x = 5.;
        root.y = 5.;
        root.width = 42.;
        root.height = 9.;
        if let ObjectKind::Text {
            text,
            runs,
            size,
            rotation,
            ..
        } = &mut root.kind
        {
            *text = "First line before the selected continuation; ".into();
            runs.clear();
            *size = 10.;
            *rotation = 0.;
        }
        let root_id = root.id;
        app.doc.pages[0].objects.push(root);
        zine::typography::link_frames(&mut app.doc, root_id, selected_text).unwrap();
        let layouts = zine::typography::layout_document(&app.doc);
        let start = layouts[&selected_text].start;
        assert!(start > 0);
        let root_before = app.doc.pages[0].objects.last().unwrap().clone();
        let geometry = app.selected_group_frame().unwrap();
        let mut after = geometry.frame;
        after.width *= 2.;
        after.height *= 2.;
        assert!(app.transform_group(0, &app.selected_ids(), geometry.frame, after));
        let root_after = app.doc.pages[0].objects.last().unwrap();
        close(root_before.x, root_after.x);
        close(root_before.width, root_after.width);
        let ObjectKind::Text {
            size,
            runs,
            font,
            underline,
            ..
        } = &root_after.kind
        else {
            panic!()
        };
        close(*size, 10.);
        let base = zine::typography::TextStyle {
            font: *font,
            size: *size,
            underline: *underline,
        };
        close(zine::typography::style_at(base, runs, 0).size, 10.);
        let ObjectKind::Text {
            size: selected_size,
            ..
        } = app.doc.pages[0].objects[1].kind
        else {
            panic!()
        };
        assert!(
            zine::typography::style_at(base, runs, start).size >= selected_size,
            "scaled continuation range must follow its own frame style, not its root's size"
        );
        app.doc.validate().unwrap();
    }

    fn frame(ctx: &egui::Context, app: &mut ZineApp, events: Vec<egui::Event>) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(800., 700.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let painter = ui.painter().clone();
                    app.group_controls(
                        ui,
                        &painter,
                        0,
                        egui::Rect::from_min_size(pos2(40., 40.), vec2(650., 600.)),
                        2.,
                    );
                });
            },
        );
    }
    fn drag(ctx: &egui::Context, app: &mut ZineApp, from: egui::Pos2, to: egui::Pos2) {
        frame(ctx, app, vec![]);
        frame(ctx, app, vec![]);
        frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        frame(ctx, app, vec![egui::Event::PointerMoved(to)]);
        frame(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
    }
    #[test]
    fn group_handles_scale_the_entire_selection_proportionally_and_rotate_it() {
        let (ctx, mut app) = fixture();
        app.snap_options = super::super::snapping::SnapOptions {
            page: false,
            edges: false,
            centers: false,
            equidistant: false,
        };
        let before = app.selected_group_frame().unwrap();
        let corner = before.frame_corners()[2];
        let from = pos2(40. + corner[0] * 2., 40. + corner[1] * 2.);
        drag(&ctx, &mut app, from, from + vec2(45., 30.));
        let resized = app.selected_group_frame().unwrap();
        assert!(resized.frame.width > before.frame.width);
        close(
            resized.frame.width / resized.frame.height,
            before.frame.width / before.frame.height,
        );
        let top = resized.world([resized.frame.width / 2., 0.]);
        let center = resized.world([resized.frame.width / 2., resized.frame.height / 2.]);
        let center = pos2(40. + center[0] * 2., 40. + center[1] * 2.);
        let top = pos2(40. + top[0] * 2., 40. + top[1] * 2.);
        let knob = top + (top - center).normalized() * 25.;
        let target = center + super::super::group_geometry::rotate(knob - center, 90.);
        drag(&ctx, &mut app, knob, target);
        close(app.selected_group_frame().unwrap().frame.rotation, 90.);
    }
}
