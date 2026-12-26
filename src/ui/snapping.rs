//! Physical-unit move snapping, with a retained unsnapped position per gesture.
use super::*;
use egui::{pos2, vec2, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SnapOptions {
    pub page: bool,
    pub edges: bool,
    pub centers: bool,
    pub equidistant: bool,
}
impl Default for SnapOptions {
    fn default() -> Self {
        Self {
            page: true,
            edges: false,
            centers: false,
            equidistant: false,
        }
    }
}
impl SnapOptions {
    pub(super) fn any(self) -> bool {
        self.page || self.edges || self.centers || self.equidistant
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SnapKind {
    Page,
    Edges,
    Centers,
    Equidistant,
}
impl SnapKind {
    pub(super) fn color(self) -> Color32 {
        match self {
            Self::Page => Color32::from_rgb(86, 178, 255),
            Self::Edges => Color32::from_rgb(229, 115, 203),
            Self::Centers => Color32::from_rgb(73, 203, 142),
            Self::Equidistant => Color32::from_rgb(245, 174, 66),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) struct SnapGuide {
    pub page: usize,
    pub vertical: bool,
    pub position: f32,
    pub kind: SnapKind,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct SnapDimension {
    pub page: usize,
    pub horizontal: bool,
    pub start: f32,
    pub end: f32,
    pub cross: f32,
}
#[derive(Clone, Copy, Debug)]
struct GapSnap {
    target: f32,
    gaps: [[f32; 2]; 2],
    cross: f32,
}
/// Build both extensions symmetrically from adjacent neighbors, plus placements
/// between them. Proof segments retain the exact two equal empty distances.
fn equal_gap_candidates(selection: Rect, others: &[Rect], horizontal: bool) -> Vec<GapSnap> {
    let axis = |r: Rect| {
        if horizontal {
            (r.left(), r.right(), r.top(), r.bottom())
        } else {
            (r.top(), r.bottom(), r.left(), r.right())
        }
    };
    let (start, end, cross_start, cross_end) = axis(selection);
    let size = end - start;
    let mut row: Vec<_> = others
        .iter()
        .copied()
        .map(axis)
        .filter(|r| r.3 >= cross_start && r.2 <= cross_end)
        .collect();
    row.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut result = Vec::new();
    for (index, pair) in row.windows(2).enumerate() {
        let a = pair[0];
        let b = pair[1];
        let gap = b.0 - a.1;
        let cross_low = cross_start.max(a.2).max(b.2);
        let cross_high = cross_end.min(a.3).min(b.3);
        if gap < 0. || cross_low > cross_high {
            continue;
        }
        let cross = (cross_low + cross_high) / 2.;
        let mut add = |target: f32, gaps: [[f32; 2]; 2]| {
            let occupied = row
                .iter()
                .any(|r| r.0 < target + size - 0.001 && r.1 > target + 0.001);
            let blocked = row.iter().enumerate().any(|(i, r)| {
                i != index
                    && i != index + 1
                    && gaps
                        .iter()
                        .any(|g| r.0 < g[1] - 0.001 && r.1 > g[0] + 0.001)
            });
            if !occupied && !blocked {
                result.push(GapSnap {
                    target,
                    gaps,
                    cross,
                });
            }
        };
        if gap >= size {
            let target = (a.1 + b.0 - size) / 2.;
            add(target, [[a.1, target], [target + size, b.0]]);
        }
        let before = a.0 - gap - size;
        add(before, [[before + size, a.0], [a.1, b.0]]);
        let after = b.1 + gap;
        add(after, [[a.1, b.0], [b.1, after]]);
    }
    result
}
#[cfg(test)]
fn equal_gap_targets(selection: Rect, others: &[Rect], horizontal: bool) -> Vec<f32> {
    equal_gap_candidates(selection, others, horizontal)
        .iter()
        .map(|candidate| candidate.target)
        .collect()
}
fn best_typed(
    candidates: impl IntoIterator<Item = (Option<(f32, f32)>, SnapKind)>,
) -> Option<(f32, f32, SnapKind)> {
    candidates
        .into_iter()
        .filter_map(|(hit, kind)| hit.map(|(delta, position)| (delta, position, kind)))
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

fn bounds(points: [[f32; 2]; 4]) -> Rect {
    points.into_iter().fold(Rect::NOTHING, |r, p| {
        r.union(Rect::from_min_max(pos2(p[0], p[1]), pos2(p[0], p[1])))
    })
}
fn closest(anchors: &[f32], targets: &[f32], threshold: f32) -> Option<(f32, f32)> {
    anchors
        .iter()
        .flat_map(|anchor| targets.iter().map(move |target| (target - anchor, *target)))
        .filter(|(distance, _)| distance.abs() <= threshold)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}
impl ZineApp {
    pub(super) fn refresh_gesture_lifetime(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.primary_down()) {
            self.snap_state = None;
            self.move_gesture = None;
            self.snap_guides.clear();
            self.snap_dimensions.clear();
        }
    }
    pub(super) fn object_bounds(&self, object: &Object) -> Rect {
        if let ObjectKind::Image { asset_id, .. } = object.kind {
            if let Some(g) = self
                .doc
                .assets
                .iter()
                .find(|a| a.id == asset_id)
                .and_then(|a| ImageGeometry::resolve(object, a))
            {
                return bounds(g.frame_corners());
            }
        }
        if let Some(g) = zine::typography::text_geometry(object) {
            return bounds(g.frame_corners());
        }
        Rect::from_min_size(pos2(object.x, object.y), vec2(object.width, object.height))
    }
    pub(super) fn snap_selection(&mut self, page: usize, dragged: u64) {
        let ids = self.selected_ids();
        if page != self.page || !ids.contains(&dragged) {
            return;
        }
        // Remove the previous visual correction; accumulate actual pointer motion,
        // so small pointer deltas can escape the snap threshold instead of sticking.
        if let Some((old_page, old_id, correction)) = self.snap_state {
            if old_page == page && old_id == dragged {
                for object in &mut self.doc.pages[page].objects {
                    if ids.contains(&object.id) {
                        object.x -= correction.x;
                        object.y -= correction.y;
                    }
                }
            }
        }
        let selected = self.doc.pages[page]
            .objects
            .iter()
            .filter(|o| ids.contains(&o.id))
            .fold(Rect::NOTHING, |r, o| r.union(self.object_bounds(o)));
        let s = &self.doc.settings;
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
        let page_xs = if self.snap_options.page {
            vec![
                -s.bleed,
                0.,
                left,
                s.width / 2.,
                s.width - right,
                s.width,
                s.width + s.bleed,
            ]
        } else {
            Vec::new()
        };
        let page_ys = if self.snap_options.page {
            vec![
                -s.bleed,
                0.,
                s.margin_top,
                s.height / 2.,
                s.height - s.margin_bottom,
                s.height,
                s.height + s.bleed,
            ]
        } else {
            Vec::new()
        };
        let others: Vec<_> = self.doc.pages[page]
            .objects
            .iter()
            .filter(|object| !ids.contains(&object.id))
            .map(|object| self.object_bounds(object))
            .collect();
        let mut edge_xs = Vec::new();
        let mut edge_ys = Vec::new();
        let mut center_xs = Vec::new();
        let mut center_ys = Vec::new();
        for rect in &others {
            if self.snap_options.edges {
                edge_xs.extend([rect.left(), rect.right()]);
                edge_ys.extend([rect.top(), rect.bottom()]);
            }
            if self.snap_options.centers {
                center_xs.push(rect.center().x);
                center_ys.push(rect.center().y);
            }
        }
        let equal_xs = if self.snap_options.equidistant {
            equal_gap_candidates(selected, &others, true)
        } else {
            Vec::new()
        };
        let equal_ys = if self.snap_options.equidistant {
            equal_gap_candidates(selected, &others, false)
        } else {
            Vec::new()
        };
        let threshold = 6. / (96. / 25.4 * self.zoom).max(0.01);
        let mut x = best_typed([
            (
                closest(
                    &[selected.left(), selected.center().x, selected.right()],
                    &page_xs,
                    threshold,
                ),
                SnapKind::Page,
            ),
            (
                closest(&[selected.left(), selected.right()], &edge_xs, threshold),
                SnapKind::Edges,
            ),
            (
                closest(&[selected.center().x], &center_xs, threshold),
                SnapKind::Centers,
            ),
            (
                closest(
                    &[selected.left()],
                    &equal_xs.iter().map(|c| c.target).collect::<Vec<_>>(),
                    threshold,
                ),
                SnapKind::Equidistant,
            ),
        ]);
        let mut y = best_typed([
            (
                closest(
                    &[selected.top(), selected.center().y, selected.bottom()],
                    &page_ys,
                    threshold,
                ),
                SnapKind::Page,
            ),
            (
                closest(&[selected.top(), selected.bottom()], &edge_ys, threshold),
                SnapKind::Edges,
            ),
            (
                closest(&[selected.center().y], &center_ys, threshold),
                SnapKind::Centers,
            ),
            (
                closest(
                    &[selected.top()],
                    &equal_ys.iter().map(|c| c.target).collect::<Vec<_>>(),
                    threshold,
                ),
                SnapKind::Equidistant,
            ),
        ]);
        if let Some(axis) = self.move_gesture.as_ref().and_then(|g| g.axis) {
            if axis {
                y = None;
            } else {
                x = None;
            }
        }
        let correction = vec2(x.map_or(0., |v| v.0), y.map_or(0., |v| v.0));
        for object in &mut self.doc.pages[page].objects {
            if ids.contains(&object.id) {
                object.x += correction.x;
                object.y += correction.y;
            }
        }
        self.snap_state = self
            .snap_options
            .any()
            .then_some((page, dragged, correction));
        self.snap_guides.retain(|guide| guide.page != page);
        self.snap_dimensions
            .retain(|dimension| dimension.page != page);
        for (vertical, hit, candidates) in [(true, x, &equal_xs), (false, y, &equal_ys)] {
            if let Some((_, position, kind)) = hit {
                if kind == SnapKind::Equidistant {
                    if let Some(candidate) = candidates
                        .iter()
                        .find(|c| (c.target - position).abs() < 0.001)
                    {
                        for gap in candidate.gaps {
                            self.snap_dimensions.push(SnapDimension {
                                page,
                                horizontal: vertical,
                                start: gap[0],
                                end: gap[1],
                                cross: candidate.cross
                                    + if vertical { correction.y } else { correction.x },
                            });
                        }
                    }
                } else {
                    self.snap_guides.push(SnapGuide {
                        page,
                        vertical,
                        position,
                        kind,
                    });
                }
            }
        }
    }

    pub(super) fn resize_snap_delta(
        &mut self,
        geometry: &ImageGeometry,
        handle: usize,
    ) -> egui::Vec2 {
        if !self.snap_options.any() {
            return egui::Vec2::ZERO;
        }
        let f = &geometry.frame;
        let local = match handle {
            0 => [0., 0.],
            1 => [f.width / 2., 0.],
            2 => [f.width, 0.],
            3 => [f.width, f.height / 2.],
            4 => [f.width, f.height],
            5 => [f.width / 2., f.height],
            6 => [0., f.height],
            _ => [0., f.height / 2.],
        };
        let point = geometry.world(local);
        let center = geometry.world([f.width / 2., f.height / 2.]);
        let threshold = 6. / (96. / 25.4 * self.zoom).max(0.01);
        let settings = &self.doc.settings;
        let left_page = settings.facing && self.page % 2 == 1;
        let (left, right) = if left_page {
            (settings.margin_outside, settings.margin_inside)
        } else {
            (settings.margin_inside, settings.margin_outside)
        };
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        if self.snap_options.page {
            xs.extend([
                -settings.bleed,
                0.,
                left,
                settings.width / 2.,
                settings.width - right,
                settings.width,
                settings.width + settings.bleed,
            ]);
            ys.extend([
                -settings.bleed,
                0.,
                settings.margin_top,
                settings.height / 2.,
                settings.height - settings.margin_bottom,
                settings.height,
                settings.height + settings.bleed,
            ]);
        }
        let page_xs = xs;
        let page_ys = ys;
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let ids = self.selected_ids();
        let others: Vec<_> = self.doc.pages[self.page]
            .objects
            .iter()
            .filter(|o| !ids.contains(&o.id))
            .map(|o| self.object_bounds(o))
            .collect();
        let mut center_x = Vec::new();
        let mut center_y = Vec::new();
        for rect in &others {
            if self.snap_options.edges {
                xs.extend([rect.left(), rect.right()]);
                ys.extend([rect.top(), rect.bottom()]);
            }
            if self.snap_options.centers {
                center_x.push(rect.center().x);
                center_y.push(rect.center().y);
            }
        }
        let edge_xs = xs;
        let edge_ys = ys;
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        if self.snap_options.equidistant {
            let selected = bounds(geometry.frame_corners());
            let row: Vec<_> = others
                .iter()
                .filter(|r| r.bottom() > selected.top() && r.top() < selected.bottom())
                .collect();
            if let (Some(left), Some(right)) = (
                row.iter()
                    .filter(|r| r.right() <= selected.left())
                    .max_by(|a, b| a.right().total_cmp(&b.right())),
                row.iter()
                    .filter(|r| r.left() >= selected.right())
                    .min_by(|a, b| a.left().total_cmp(&b.left())),
            ) {
                if [2, 3, 4].contains(&handle) {
                    xs.push(right.left() - (selected.left() - left.right()));
                }
                if [0, 6, 7].contains(&handle) {
                    xs.push(left.right() + (right.left() - selected.right()));
                }
            }
            let column: Vec<_> = others
                .iter()
                .filter(|r| r.right() > selected.left() && r.left() < selected.right())
                .collect();
            if let (Some(top), Some(bottom)) = (
                column
                    .iter()
                    .filter(|r| r.bottom() <= selected.top())
                    .max_by(|a, b| a.bottom().total_cmp(&b.bottom())),
                column
                    .iter()
                    .filter(|r| r.top() >= selected.bottom())
                    .min_by(|a, b| a.top().total_cmp(&b.top())),
            ) {
                if [4, 5, 6].contains(&handle) {
                    ys.push(bottom.top() - (selected.top() - top.bottom()));
                }
                if [0, 1, 2].contains(&handle) {
                    ys.push(top.bottom() + (bottom.top() - selected.bottom()));
                }
            }
        }
        let center_snap = |value: f32, targets: &[f32]| {
            closest(&[value], targets, threshold / 2.).map(|(d, t)| (2. * d, t))
        };
        let x = best_typed([
            (closest(&[point[0]], &page_xs, threshold), SnapKind::Page),
            (closest(&[point[0]], &edge_xs, threshold), SnapKind::Edges),
            (center_snap(center[0], &center_x), SnapKind::Centers),
            (closest(&[point[0]], &xs, threshold), SnapKind::Equidistant),
        ]);
        let y = best_typed([
            (closest(&[point[1]], &page_ys, threshold), SnapKind::Page),
            (closest(&[point[1]], &edge_ys, threshold), SnapKind::Edges),
            (center_snap(center[1], &center_y), SnapKind::Centers),
            (closest(&[point[1]], &ys, threshold), SnapKind::Equidistant),
        ]);
        self.snap_guides.retain(|guide| guide.page != self.page);
        self.snap_dimensions
            .retain(|dimension| dimension.page != self.page);
        for (vertical, hit) in [(true, x), (false, y)] {
            if let Some((_, position, kind)) = hit {
                self.snap_guides.push(SnapGuide {
                    page: self.page,
                    vertical,
                    position,
                    kind,
                });
            }
        }
        vec2(x.map_or(0., |p| p.0), y.map_or(0., |p| p.0))
    }

    pub(super) fn validate_resize_guides(&mut self, geometry: &ImageGeometry, handle: usize) {
        let f = &geometry.frame;
        let local = match handle {
            0 => [0., 0.],
            1 => [f.width / 2., 0.],
            2 => [f.width, 0.],
            3 => [f.width, f.height / 2.],
            4 => [f.width, f.height],
            5 => [f.width / 2., f.height],
            6 => [0., f.height],
            _ => [0., f.height / 2.],
        };
        let point = geometry.world(local);
        let center = geometry.world([f.width / 2., f.height / 2.]);
        let rect = bounds(geometry.frame_corners());
        let ids = self.selected_ids();
        let others: Vec<_> = self.doc.pages[self.page]
            .objects
            .iter()
            .filter(|o| !ids.contains(&o.id))
            .map(|o| self.object_bounds(o))
            .collect();
        self.snap_dimensions.retain(|d| d.page != self.page);
        for horizontal in [true, false] {
            if !self.snap_guides.iter().any(|g| {
                g.page == self.page && g.vertical == horizontal && g.kind == SnapKind::Equidistant
            }) {
                continue;
            }
            let axis = |r: Rect| {
                if horizontal {
                    (r.left(), r.right(), r.top(), r.bottom())
                } else {
                    (r.top(), r.bottom(), r.left(), r.right())
                }
            };
            let (start, end, cross_start, cross_end) = axis(rect);
            let row: Vec<_> = others
                .iter()
                .copied()
                .map(axis)
                .filter(|r| r.3 >= cross_start && r.2 <= cross_end)
                .collect();
            let left = row
                .iter()
                .filter(|r| r.1 <= start + 0.001)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let right = row
                .iter()
                .filter(|r| r.0 >= end - 0.001)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let (Some(a), Some(b)) = (left, right) {
                if ((start - a.1) - (b.0 - end)).abs() < 0.05 {
                    let cross = (cross_start.max(a.2).max(b.2) + cross_end.min(a.3).min(b.3)) / 2.;
                    for (start, end) in [(a.1, start), (end, b.0)] {
                        self.snap_dimensions.push(SnapDimension {
                            page: self.page,
                            horizontal,
                            start,
                            end,
                            cross,
                        });
                    }
                }
            }
        }
        self.snap_guides.retain(|g| {
            if g.page != self.page {
                return true;
            }
            if g.kind == SnapKind::Equidistant {
                return false;
            }
            let axis = if g.vertical { 0 } else { 1 };
            let coordinate = if g.kind == SnapKind::Centers {
                center[axis]
            } else {
                point[axis]
            };
            (coordinate - g.position).abs() < 0.05
        });
    }

    pub(super) fn draw_snap_guides(&self, ui: &egui::Ui, page: usize, paper: Rect, scale: f32) {
        let p = ui.painter().with_clip_rect(ui.clip_rect());
        let bleed = self.doc.settings.bleed * scale;
        for guide in self.snap_guides.iter().filter(|guide| guide.page == page) {
            let points = if guide.vertical {
                let x = paper.left() + guide.position * scale;
                [
                    pos2(x, paper.top() - bleed),
                    pos2(x, paper.bottom() + bleed),
                ]
            } else {
                let y = paper.top() + guide.position * scale;
                [
                    pos2(paper.left() - bleed, y),
                    pos2(paper.right() + bleed, y),
                ]
            };
            p.line_segment(points, egui::Stroke::new(1_f32, guide.kind.color()));
        }
        for dimension in self.snap_dimensions.iter().filter(|d| d.page == page) {
            let point = |v: f32| {
                if dimension.horizontal {
                    paper.min + vec2(v, dimension.cross) * scale
                } else {
                    paper.min + vec2(dimension.cross, v) * scale
                }
            };
            let from = point(dimension.start);
            let to = point(dimension.end);
            let cross = if dimension.horizontal {
                vec2(0., 4.)
            } else {
                vec2(4., 0.)
            };
            let color = SnapKind::Equidistant.color();
            let stroke = egui::Stroke::new(1.5_f32, color);
            p.line_segment([from, to], stroke);
            p.line_segment([from - cross, from + cross], stroke);
            p.line_segment([to - cross, to + cross], stroke);
            let center = from + (to - from) / 2.;
            let label = format!("{:.1} mm", dimension.end - dimension.start);
            let galley = p.layout_no_wrap(label, egui::FontId::proportional(11.), color);
            let offset = if dimension.horizontal {
                vec2(-galley.size().x / 2., -galley.size().y - 4.)
            } else {
                vec2(6., -galley.size().y / 2.)
            };
            let rect = Rect::from_min_size(center + offset, galley.size()).expand(2.);
            p.rect_filled(rect, 2., Color32::from_black_alpha(210));
            p.galley(center + offset, galley, color);
        }
    }

    pub(super) fn page_background_controls(&mut self, ui: &mut egui::Ui, page: usize) {
        ui.separator();
        ui.strong("Page background");
        let mut color = self.doc.pages[page]
            .background
            .unwrap_or(self.doc.settings.background);
        ui.horizontal(|ui| {
            ui.label("Color");
            if self
                .colors
                .picker(ui, &mut color, colors::Target::Page(page))
            {
                self.doc.pages[page].background = Some(color);
            }
        });
        if ui
            .add_enabled(
                self.doc.pages[page].background.is_some(),
                egui::Button::new("Reset to document default"),
            )
            .clicked()
        {
            self.doc.pages[page].background = None;
        }
        ui.label(
            egui::RichText::new("Fills this page, including its bleed.")
                .small()
                .color(MUTED),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> ZineApp {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.doc.pages.truncate(2);
        for p in &mut app.doc.pages {
            p.objects.clear();
        }
        app.page = 0;
        app.zoom = 1.;
        app
    }
    fn rectangle(app: &mut ZineApp, page: usize, x: f32, y: f32) -> u64 {
        let id = app.doc.id();
        app.doc.pages[page].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x,
            y,
            width: 10.,
            height: 10.,
            kind: ObjectKind::Rectangle {
                color: [54, 95, 140],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.,
            },
        });
        id
    }
    #[test]
    fn move_snaps_to_margin_and_escapes_with_small_pointer_steps() {
        let mut app = fixture();
        let id = rectangle(&mut app, 0, 14.2, 42.3);
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].x - 15.).abs() < 0.001);
        assert!(app
            .snap_guides
            .iter()
            .any(|g| g.vertical && g.position == 15.));
        for _ in 0..12 {
            app.doc.pages[0].objects[0].x += 0.4;
            app.snap_selection(0, id);
        }
        assert!((app.doc.pages[0].objects[0].x - 19.).abs() < 0.001);
    }
    #[test]
    fn snaps_group_to_other_element_edge_without_distorting_offsets() {
        let mut app = fixture();
        app.snap_options = SnapOptions {
            page: false,
            edges: true,
            centers: false,
            equidistant: false,
        };
        let a = rectangle(&mut app, 0, 33.2, 42.3);
        let b = rectangle(&mut app, 0, 52.2, 42.3);
        rectangle(&mut app, 0, 63., 80.);
        app.selected = Some(a);
        app.selection.extend([a, b]);
        app.snap_selection(0, a);
        let objects = &app.doc.pages[0].objects;
        assert!((objects[1].x + objects[1].width - 63.).abs() < 0.001);
        assert!((objects[1].x - objects[0].x - 19.).abs() < 0.001);
    }
    #[test]
    fn trim_bleed_and_mirrored_margin_are_snap_targets() {
        let mut app = fixture();
        let id = rectangle(&mut app, 0, -2.6, -2.6);
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert_eq!(
            (app.doc.pages[0].objects[0].x, app.doc.pages[0].objects[0].y),
            (-3., -3.)
        );
        app.snap_state = None;
        app.doc.pages[0].objects[0].x = 138.8;
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].x + 10. - 148.).abs() < 0.001);
        let id = rectangle(&mut app, 1, 11.4, 42.3);
        app.page = 1;
        app.selected = Some(id);
        app.selection.clear();
        app.snap_state = None;
        app.snap_selection(1, id);
        assert!((app.doc.pages[1].objects[0].x - 12.).abs() < 0.001);
    }
    #[test]
    fn default_snaps_only_to_page_not_other_elements() {
        let mut app = fixture();
        assert_eq!(app.snap_options, SnapOptions::default());
        let id = rectangle(&mut app, 0, 33.2, 42.3);
        rectangle(&mut app, 0, 44., 42.3);
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].x - 33.2).abs() < 0.001);
        assert!(app.snap_guides.is_empty());
    }

    #[test]
    fn centers_can_be_enabled_independently_of_edges_and_page() {
        let mut app = fixture();
        app.snap_options = SnapOptions {
            page: false,
            edges: false,
            centers: true,
            equidistant: false,
        };
        let id = rectangle(&mut app, 0, 34.2, 42.3);
        rectangle(&mut app, 0, 30., 80.);
        app.doc.pages[0].objects[1].width = 20.;
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].x - 35.).abs() < 0.001);
        assert!(app
            .snap_guides
            .iter()
            .any(|g| g.vertical && g.position == 40.));
    }

    #[test]
    fn equal_spacing_snaps_between_or_after_existing_elements() {
        for (start, other, expected) in [(49.2, 80., 50.), (79.2, 50., 80.)] {
            let mut app = fixture();
            app.snap_options = SnapOptions {
                page: false,
                edges: false,
                centers: false,
                equidistant: true,
            };
            let id = rectangle(&mut app, 0, start, 42.3);
            rectangle(&mut app, 0, 20., 42.3);
            rectangle(&mut app, 0, other, 42.3);
            app.selected = Some(id);
            app.snap_selection(0, id);
            assert!((app.doc.pages[0].objects[0].x - expected).abs() < 0.001);
        }
        // Vertical equal gaps use the same physical geometry.
        let mut app = fixture();
        app.snap_options = SnapOptions {
            page: false,
            edges: false,
            centers: false,
            equidistant: true,
        };
        let id = rectangle(&mut app, 0, 42.3, 49.2);
        rectangle(&mut app, 0, 42.3, 20.);
        rectangle(&mut app, 0, 42.3, 80.);
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].y - 50.).abs() < 0.001);
    }

    #[test]
    fn equal_spacing_uses_neighbors_and_rejects_occupied_or_blocked_targets() {
        let rect = |x, width| Rect::from_min_size(pos2(x, 42.), vec2(width, 10.));
        let targets = equal_gap_targets(
            rect(49.2, 10.),
            &[rect(20., 10.), rect(50., 10.), rect(80., 10.)],
            true,
        );
        assert!(targets.contains(&35.) && targets.contains(&65.));
        assert!(
            !targets.contains(&50.),
            "cannot place on the intermediate neighbor"
        );
        assert!(
            !targets.contains(&80.),
            "cannot extend through the next occupied neighbor"
        );
        let blocked_gap = equal_gap_targets(
            rect(79.2, 10.),
            &[rect(20., 10.), rect(50., 10.), rect(70., 5.)],
            true,
        );
        assert!(
            !blocked_gap.contains(&80.),
            "an intervening element invalidates the extension even if its final bounds are clear"
        );
    }

    #[test]
    fn disabling_all_targets_removes_old_visual_correction_and_guides() {
        let mut app = fixture();
        let id = rectangle(&mut app, 0, 14.2, 42.3);
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].x - 15.).abs() < 0.001);
        app.snap_options.page = false;
        app.snap_selection(0, id);
        assert!((app.doc.pages[0].objects[0].x - 14.2).abs() < 0.001);
        assert!(app.snap_state.is_none());
        assert!(app.snap_guides.is_empty());
    }

    #[test]
    fn per_page_background_roundtrips_and_legacy_pages_follow_default() {
        let mut app = fixture();
        app.doc.pages[0].background = Some([16, 56, 86]);
        let saved = serde_json::to_string(&app.doc).unwrap();
        let restored: Document = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored, app.doc);
        let mut json = serde_json::to_value(&app.doc).unwrap();
        for page in json["pages"].as_array_mut().unwrap() {
            page.as_object_mut().unwrap().remove("background");
        }
        let legacy: Document = serde_json::from_value(json).unwrap();
        assert!(legacy.pages.iter().all(|p| p.background.is_none()));
        app.doc.pages[0].background = None;
        assert_eq!(
            app.doc.pages[0]
                .background
                .unwrap_or(app.doc.settings.background),
            app.doc.settings.background
        );
    }
    #[test]
    fn resizing_respects_independent_edge_center_and_equal_gap_options() {
        let mut app = fixture();
        let moving = rectangle(&mut app, 0, 20., 80.);
        app.selected = Some(moving);
        rectangle(&mut app, 0, 0., 80.);
        rectangle(&mut app, 0, 50., 80.);
        let mut geometry = zine::typography::text_geometry(&app.doc.pages[0].objects[0]).unwrap();
        geometry.frame.width = 29.;
        app.snap_options = SnapOptions {
            page: false,
            edges: true,
            centers: false,
            equidistant: false,
        };
        assert!((app.resize_snap_delta(&geometry, 3).x - 1.).abs() < 0.001);
        geometry.frame.width = 19.;
        app.snap_options = SnapOptions {
            page: false,
            edges: false,
            centers: false,
            equidistant: true,
        };
        assert!((app.resize_snap_delta(&geometry, 3).x - 1.).abs() < 0.001);
        app.snap_options = SnapOptions {
            page: false,
            edges: false,
            centers: false,
            equidistant: false,
        };
        assert_eq!(app.resize_snap_delta(&geometry, 3), egui::Vec2::ZERO);
        app.doc.pages[0].objects[2].x = 25.;
        geometry.frame.width = 19.;
        app.snap_options.centers = true;
        assert!((app.resize_snap_delta(&geometry, 3).x - 1.).abs() < 0.001);
    }
    #[test]
    fn equal_spacing_extends_symmetrically_to_all_four_ends_with_equal_distance_proofs() {
        for horizontal in [false, true] {
            for before in [false, true] {
                let mut app = fixture();
                app.snap_options = SnapOptions {
                    page: false,
                    edges: false,
                    centers: false,
                    equidistant: true,
                };
                let target = if before { 20. } else { 80. };
                let references = if before { [50., 80.] } else { [20., 50.] };
                let (x, y) = if horizontal {
                    (target - 0.8, 42.3)
                } else {
                    (42.3, target - 0.8)
                };
                let id = rectangle(&mut app, 0, x, y);
                app.selected = Some(id);
                for coordinate in references {
                    let (x, y) = if horizontal {
                        (coordinate, 42.3)
                    } else {
                        (42.3, coordinate)
                    };
                    rectangle(&mut app, 0, x, y);
                }
                app.snap_selection(0, id);
                let object = &app.doc.pages[0].objects[0];
                assert!((if horizontal { object.x } else { object.y } - target).abs() < 0.001);
                assert_eq!(app.snap_dimensions.len(), 2);
                let dimensions = &app.snap_dimensions;
                assert!(
                    ((dimensions[0].end - dimensions[0].start)
                        - (dimensions[1].end - dimensions[1].start))
                        .abs()
                        < 0.001
                );
                assert!(dimensions.iter().all(|d| d.horizontal == horizontal));
            }
        }
    }
    #[test]
    fn guide_colors_are_distinct_and_stationary_held_gestures_keep_their_guides() {
        let colors: std::collections::HashSet<_> = [
            SnapKind::Page,
            SnapKind::Edges,
            SnapKind::Centers,
            SnapKind::Equidistant,
        ]
        .map(SnapKind::color)
        .into_iter()
        .collect();
        assert_eq!(colors.len(), 4);
        let mut app = fixture();
        let id = rectangle(&mut app, 0, 14.2, 42.3);
        app.selected = Some(id);
        app.snap_selection(0, id);
        assert_eq!(app.snap_guides[0].kind, SnapKind::Page);
        let ctx = egui::Context::default();
        let point = pos2(100., 100.);
        for events in [
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            vec![],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| app.refresh_gesture_lifetime(ctx),
            );
            assert!(!app.snap_guides.is_empty());
        }
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| app.refresh_gesture_lifetime(ctx),
        );
        assert!(app.snap_guides.is_empty());
    }
}
