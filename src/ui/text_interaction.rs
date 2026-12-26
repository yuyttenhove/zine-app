//! Visual interaction for the shared shaped layout. The text buffer and the
//! egui TextEdit state remain logical Unicode; only geometry is visual.
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, Context, Event, Id, Key, Pos2, Rect, Stroke, Ui};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use zine::typography::FrameLayout;

#[derive(Clone, Debug)]
struct Cell {
    chars: Range<usize>,
    row: usize,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    rtl: bool,
    frame: u64,
}
#[derive(Clone, Copy, Debug)]
struct Stop {
    character: usize,
    row: usize,
    point: Pos2,
    height: f32,
    frame: u64,
}
#[derive(Clone, Default)]
struct VisualState {
    hint: Option<Stop>,
    dragging: bool,
    vertical_x: Option<f32>,
    composing: bool,
}
fn state_id(id: Id) -> Id {
    id.with("shaped-visual-state")
}

#[derive(Clone)]
struct Region {
    frame: u64,
    story: u64,
    rect: Rect,
    rotation: f32,
    clip: Rect,
    pass: u64,
}
fn region_id() -> Id {
    Id::new("linked-text-screen-regions")
}
pub(super) fn register_frame(ui: &Ui, frame: u64, story: u64, rect: Rect, rotation: f32) {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|data| {
        let mut regions = data
            .get_temp::<Vec<Region>>(region_id())
            .unwrap_or_default();
        regions.retain(|region| region.frame != frame && region.pass + 1 >= pass);
        regions.push(Region {
            frame,
            story,
            rect,
            rotation,
            clip: ui.clip_rect(),
            pass,
        });
        data.insert_temp(region_id(), regions);
    });
}
fn region_at(ctx: &Context, story: u64, point: Pos2) -> Option<Region> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| data.get_temp::<Vec<Region>>(region_id()))
        .unwrap_or_default()
        .into_iter()
        .rev()
        .find(|region| {
            region.story == story
                && region.pass + 1 >= pass
                && region.clip.contains(point)
                && contains(region.rect, region.rotation, point)
        })
}
pub(super) fn pointer_in_story(ctx: &Context, story: u64, point: Pos2) -> bool {
    region_at(ctx, story, point).is_some()
}

pub(super) struct VisualMap {
    cells: Vec<Cell>,
    stops: Vec<Stop>,
    character_count: usize,
    active_frame: u64,
}
impl VisualMap {
    pub(super) fn new(text: &str, layout: &FrameLayout, scale: f32, default_height: f32) -> Self {
        let mut cells = Vec::new();
        let mut stops = Vec::new();
        let char_at = |byte: usize| text[..byte.min(text.len())].chars().count();
        for (row, line) in layout.lines.iter().enumerate() {
            for span in &line.spans {
                let mut display_at = 0;
                let graphemes: Vec<_> = text[span.start..span.end]
                    .grapheme_indices(true)
                    .map(|(byte, grapheme)| {
                        let start = display_at;
                        display_at += if grapheme == "\t" { 4 } else { grapheme.len() };
                        (
                            span.start + byte..span.start + byte + grapheme.len(),
                            start..display_at,
                        )
                    })
                    .collect();
                let mut extents = vec![(f32::INFINITY, f32::NEG_INFINITY); graphemes.len()];
                let mut pen = 0.;
                let mut glyph_at = 0;
                while glyph_at < span.glyphs.len() {
                    let glyph = &span.glyphs[glyph_at];
                    let mut glyph_end = glyph_at + 1;
                    while glyph_end < span.glyphs.len()
                        && span.glyphs[glyph_end].cluster_start == glyph.cluster_start
                        && span.glyphs[glyph_end].cluster_end == glyph.cluster_end
                    {
                        glyph_end += 1;
                    }
                    let advance: f32 = span.glyphs[glyph_at..glyph_end]
                        .iter()
                        .map(|g| g.advance)
                        .sum();
                    let affected: Vec<_> = graphemes
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, displayed))| {
                            displayed.start < glyph.cluster_end
                                && displayed.end > glyph.cluster_start
                        })
                        .map(|(i, _)| i)
                        .collect();
                    let count = affected.len().max(1) as f32;
                    for (logical, index) in affected.iter().enumerate() {
                        let visual = if span.rtl {
                            affected.len() - 1 - logical
                        } else {
                            logical
                        } as f32;
                        extents[*index].0 = extents[*index].0.min(pen + advance * visual / count);
                        extents[*index].1 =
                            extents[*index].1.max(pen + advance * (visual + 1.) / count);
                    }
                    pen += advance;
                    glyph_at = glyph_end;
                }
                for ((source, _), (left, right)) in graphemes.into_iter().zip(extents) {
                    if !left.is_finite() || !right.is_finite() {
                        continue;
                    }
                    let cell = Cell {
                        chars: char_at(source.start)..char_at(source.end),
                        row,
                        left: (line.x + span.x + left) * scale,
                        right: (line.x + span.x + right) * scale,
                        top: line.y * scale,
                        bottom: (line.y + line.height) * scale,
                        rtl: span.rtl,
                        frame: 0,
                    };
                    let (begin, end) = if cell.rtl {
                        (cell.right, cell.left)
                    } else {
                        (cell.left, cell.right)
                    };
                    stops.push(Stop {
                        character: cell.chars.start,
                        row,
                        point: egui::pos2(begin, cell.top),
                        height: cell.bottom - cell.top,
                        frame: 0,
                    });
                    stops.push(Stop {
                        character: cell.chars.end,
                        row,
                        point: egui::pos2(end, cell.top),
                        height: cell.bottom - cell.top,
                        frame: 0,
                    });
                    cells.push(cell);
                }
            }
            if !stops.iter().any(|stop| stop.row == row) {
                stops.push(Stop {
                    character: char_at(line.start),
                    row,
                    point: egui::pos2(line.x * scale, line.y * scale),
                    height: line.height * scale,
                    frame: 0,
                });
            }
        }
        let character_count = text.chars().count();
        if text.is_empty()
            || text
                .get(layout.start..layout.end)
                .is_some_and(|part| part.ends_with(['\r', '\n']))
        {
            let row = layout.lines.len();
            let y = layout
                .lines
                .last()
                .map_or(0., |line| (line.y + line.height) * scale);
            let h = layout
                .lines
                .last()
                .map_or(default_height, |line| line.height * scale);
            stops.push(Stop {
                character: char_at(layout.end),
                row,
                point: egui::pos2(0., y),
                height: h,
                frame: 0,
            });
        }
        if stops.is_empty() {
            stops.push(Stop {
                character: char_at(layout.start),
                row: 0,
                point: Pos2::ZERO,
                height: default_height,
                frame: 0,
            });
        }
        stops.sort_by(|a, b| {
            a.row
                .cmp(&b.row)
                .then(a.point.x.total_cmp(&b.point.x))
                .then(a.character.cmp(&b.character))
        });
        stops.dedup_by(|a, b| {
            a.row == b.row && a.character == b.character && (a.point.x - b.point.x).abs() < 0.01
        });
        Self {
            cells,
            stops,
            character_count,
            active_frame: 0,
        }
    }
    pub(super) fn story(
        text: &str,
        frames: &[(u64, &FrameLayout)],
        active_frame: u64,
        scale: f32,
        default_height: f32,
    ) -> Self {
        let mut result = Self {
            cells: Vec::new(),
            stops: Vec::new(),
            character_count: text.chars().count(),
            active_frame,
        };
        let mut row_offset = 0;
        for (frame, layout) in frames {
            let mut map = Self::new(text, layout, scale, default_height);
            let rows = map.stops.iter().map(|stop| stop.row).max().unwrap_or(0) + 1;
            for cell in &mut map.cells {
                cell.frame = *frame;
                cell.row += row_offset;
            }
            for stop in &mut map.stops {
                stop.frame = *frame;
                stop.row += row_offset;
            }
            result.cells.extend(map.cells);
            result.stops.extend(map.stops);
            row_offset += rows;
        }
        if result.stops.is_empty() {
            return Self::new(text, &FrameLayout::default(), scale, default_height);
        }
        result
    }
    fn stop(&self, character: usize, hint: Option<Stop>) -> Stop {
        let character = character.min(self.character_count);
        let candidates: Vec<_> = self
            .stops
            .iter()
            .filter(|stop| stop.character == character)
            .collect();
        if let Some(hint) = hint {
            if let Some(stop) = candidates.iter().min_by(|a, b| {
                let distance = |stop: &&Stop| {
                    (stop.row.abs_diff(hint.row) as f32) * 100_000.
                        + (stop.point.x - hint.point.x).abs()
                };
                distance(a).total_cmp(&distance(b))
            }) {
                return **stop;
            }
        }
        candidates
            .iter()
            .find(|stop| stop.frame == self.active_frame)
            .copied()
            .or_else(|| candidates.first().copied())
            .map_or_else(
                || {
                    self.stops
                        .iter()
                        .min_by_key(|stop| stop.character.abs_diff(character))
                        .copied()
                        .unwrap()
                },
                |stop| *stop,
            )
    }
    fn hit(&self, point: Pos2) -> Stop {
        self.hit_frame(point, self.active_frame)
    }
    fn hit_frame(&self, point: Pos2, frame: u64) -> Stop {
        let row = self
            .stops
            .iter()
            .filter(|stop| stop.frame == frame)
            .min_by(|a, b| {
                let distance = |stop: &Stop| {
                    if point.y < stop.point.y {
                        stop.point.y - point.y
                    } else if point.y > stop.point.y + stop.height {
                        point.y - stop.point.y - stop.height
                    } else {
                        0.
                    }
                };
                distance(a).total_cmp(&distance(b))
            })
            .unwrap()
            .row;
        *self
            .stops
            .iter()
            .filter(|stop| stop.row == row && stop.frame == frame)
            .min_by(|a, b| {
                (a.point.x - point.x)
                    .abs()
                    .total_cmp(&(b.point.x - point.x).abs())
            })
            .unwrap()
    }
    fn horizontal(&self, current: Stop, right: bool, words: bool, text: &str) -> Stop {
        let index = self
            .stops
            .iter()
            .position(|stop| {
                stop.character == current.character
                    && stop.row == current.row
                    && (stop.point.x - current.point.x).abs() < 0.01
            })
            .unwrap_or(0);
        let boundaries: Vec<_> = text
            .split_word_bound_indices()
            .map(|(byte, _)| text[..byte].chars().count())
            .chain(std::iter::once(self.character_count))
            .collect();
        let mut next = index;
        loop {
            let candidate = if right {
                (next + 1).min(self.stops.len() - 1)
            } else {
                next.saturating_sub(1)
            };
            if candidate == next {
                break;
            }
            next = candidate;
            if !words || boundaries.contains(&self.stops[next].character) {
                break;
            }
        }
        self.stops[next]
    }
}

fn rotate(point: Pos2, rect: Rect, degrees: f32) -> Pos2 {
    let (s, c) = degrees.to_radians().sin_cos();
    let delta = point - rect.center();
    rect.center() + egui::vec2(c * delta.x - s * delta.y, s * delta.x + c * delta.y)
}
pub(super) fn frame_bounds(rect: Rect, rotation: f32) -> Rect {
    Rect::from_points(
        &[
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]
        .map(|point| rotate(point, rect, rotation)),
    )
}
pub(super) fn contains(rect: Rect, rotation: f32, point: Pos2) -> bool {
    rect.contains(rotate(point, rect, -rotation))
}
fn local(rect: Rect, rotation: f32, point: Pos2) -> Pos2 {
    rotate(point, rect, -rotation) - rect.min.to_vec2()
}
fn screen(rect: Rect, rotation: f32, point: Pos2) -> Pos2 {
    rotate(rect.min + point.to_vec2(), rect, rotation)
}
fn byte_at(text: &str, character: usize) -> usize {
    text.char_indices()
        .nth(character)
        .map_or(text.len(), |(byte, _)| byte)
}
fn cursor(character: usize) -> CCursor {
    CCursor::new(character)
}
fn grapheme_bounds(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(byte, _)| text[..byte].chars().count())
        .chain(std::iter::once(text.chars().count()))
        .collect()
}

/// Set visual pointer/navigation selections before delegating text insertion,
/// undo/redo and native IME composition to egui's logical text engine.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    ui: &Ui,
    id: Id,
    story: u64,
    text: &str,
    map: &VisualMap,
    rect: Rect,
    rotation: f32,
) -> egui::PointerState {
    let ctx = ui.ctx();
    let mut visual = ctx
        .data(|data| data.get_temp::<VisualState>(state_id(id)))
        .unwrap_or_default();
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let mut range = state
        .cursor
        .char_range()
        .unwrap_or_else(|| CCursorRange::one(cursor(text.chars().count())));
    let (pointer, modifiers, events) =
        ui.input(|input| (input.pointer.clone(), input.modifiers, input.events.clone()));
    if let Some(point) = pointer.interact_pos() {
        let region = region_at(ctx, story, point);
        let inside =
            region.is_some() || (contains(rect, rotation, point) && ui.clip_rect().contains(point));
        let hit = |point| {
            if let Some(region) = &region {
                map.hit_frame(local(region.rect, region.rotation, point), region.frame)
            } else {
                map.hit(local(rect, rotation, point))
            }
        };
        if inside {
            ctx.set_cursor_icon(egui::CursorIcon::Text);
        }
        if pointer.primary_pressed() && inside {
            let stop = hit(point);
            range.primary = cursor(stop.character);
            if !modifiers.shift {
                range.secondary = range.primary;
            }
            visual.hint = Some(stop);
            visual.dragging = true;
            visual.vertical_x = None;
            ctx.memory_mut(|memory| memory.request_focus(id));
        } else if visual.dragging && pointer.primary_down() {
            let stop = hit(point);
            range.primary = cursor(stop.character);
            visual.hint = Some(stop);
        }
        if inside && pointer.button_double_clicked(egui::PointerButton::Primary) {
            let at = byte_at(text, hit(point).character);
            if let Some((start, word)) = text
                .split_word_bound_indices()
                .find(|(start, word)| *start <= at && at < *start + word.len())
            {
                range = CCursorRange::two(
                    cursor(text[..start].chars().count()),
                    cursor(text[..start + word.len()].chars().count()),
                );
            }
        }
        if inside && pointer.button_triple_clicked(egui::PointerButton::Primary) {
            let stop = hit(point);
            let chars: Vec<_> = map
                .cells
                .iter()
                .filter(|cell| cell.row == stop.row)
                .map(|cell| cell.chars.clone())
                .collect();
            if let (Some(first), Some(last)) = (
                chars.iter().map(|range| range.start).min(),
                chars.iter().map(|range| range.end).max(),
            ) {
                range = CCursorRange::two(cursor(first), cursor(last));
            }
        }
    }
    if !pointer.primary_down() {
        visual.dragging = false;
    }
    let focused = ctx.memory(|memory| memory.has_focus(id));
    let mut consumed = Vec::new();
    if focused {
        for (event_index, event) in events.iter().enumerate() {
            if let Event::Ime(ime) = event {
                match ime {
                    egui::ImeEvent::Enabled | egui::ImeEvent::Preedit(_) => visual.composing = true,
                    egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                        visual.composing = false
                    }
                }
            }
            let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if visual.composing {
                continue;
            }
            let current = map.stop(range.primary.index, visual.hint);
            let words = modifiers.ctrl || modifiers.alt;
            let next = match key {
                Key::ArrowLeft | Key::ArrowRight => {
                    visual.vertical_x = None;
                    Some(map.horizontal(current, *key == Key::ArrowRight, words, text))
                }
                Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown => {
                    let x = *visual.vertical_x.get_or_insert(current.point.x);
                    let distance = if matches!(key, Key::PageUp | Key::PageDown) {
                        (rect.height() / current.height).floor().max(1.) as usize
                    } else {
                        1
                    };
                    let row = if matches!(key, Key::ArrowUp | Key::PageUp) {
                        current.row.saturating_sub(distance)
                    } else {
                        (current.row + distance).min(map.stops.last().unwrap().row)
                    };
                    map.stops
                        .iter()
                        .filter(|stop| stop.row == row)
                        .min_by(|a, b| (a.point.x - x).abs().total_cmp(&(b.point.x - x).abs()))
                        .copied()
                }
                Key::Home | Key::End => {
                    visual.vertical_x = None;
                    if modifiers.ctrl || modifiers.mac_cmd {
                        Some(map.stop(
                            if *key == Key::Home {
                                0
                            } else {
                                map.character_count
                            },
                            None,
                        ))
                    } else {
                        let row: Vec<_> = map
                            .stops
                            .iter()
                            .filter(|stop| stop.row == current.row)
                            .collect();
                        if *key == Key::Home {
                            row.first().copied().copied()
                        } else {
                            row.last().copied().copied()
                        }
                    }
                }
                Key::Backspace | Key::Delete => {
                    let boundaries = grapheme_bounds(text);
                    if range.primary.index == range.secondary.index && !words {
                        let at = range.primary.index;
                        let target = if *key == Key::Backspace {
                            boundaries
                                .iter()
                                .copied()
                                .rfind(|value| *value < at)
                                .unwrap_or(0)
                        } else {
                            boundaries
                                .iter()
                                .copied()
                                .find(|value| *value > at)
                                .unwrap_or(map.character_count)
                        };
                        range.secondary = cursor(target);
                    } else if range.primary.index != range.secondary.index {
                        let low = range.primary.index.min(range.secondary.index);
                        let high = range.primary.index.max(range.secondary.index);
                        range = CCursorRange::two(
                            cursor(
                                boundaries
                                    .iter()
                                    .copied()
                                    .rfind(|at| *at <= low)
                                    .unwrap_or(0),
                            ),
                            cursor(
                                boundaries
                                    .iter()
                                    .copied()
                                    .find(|at| *at >= high)
                                    .unwrap_or(map.character_count),
                            ),
                        );
                    }
                    visual.hint = None;
                    None
                }
                _ => None,
            };
            if let Some(stop) = next {
                range.primary = cursor(stop.character);
                if !modifiers.shift {
                    range.secondary = range.primary;
                }
                visual.hint = Some(stop);
                consumed.push(event_index);
            }
        }
    }
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
    ctx.data_mut(|data| data.insert_temp(state_id(id), visual));
    ctx.input_mut(|input| {
        let mut index = 0;
        input.events.retain(|_| {
            let keep = !consumed.contains(&index);
            index += 1;
            keep
        });
        std::mem::take(&mut input.pointer)
    })
}

pub(super) fn save_transfer(ctx: &Context, id: Id) {
    if let Some(state) = ctx.data(|data| data.get_temp::<VisualState>(state_id(id))) {
        ctx.data_mut(|data| data.insert_temp(Id::new("global-story-visual-transfer"), state));
    }
}
pub(super) fn apply_transfer(ctx: &Context, id: Id) {
    if let Some(state) = ctx
        .data_mut(|data| data.remove_temp::<VisualState>(Id::new("global-story-visual-transfer")))
    {
        ctx.data_mut(|data| data.insert_temp(state_id(id), state));
    }
}

pub(super) fn desired_frame(ctx: &Context, id: Id) -> Option<u64> {
    ctx.data(|data| data.get_temp::<VisualState>(state_id(id)))
        .and_then(|state| state.hint)
        .map(|stop| stop.frame)
}

pub(super) fn restore_pointer(ctx: &Context, pointer: egui::PointerState) {
    ctx.input_mut(|input| input.pointer = pointer);
}

pub(super) fn paint_selection(
    ui: &Ui,
    map: &VisualMap,
    range: CCursorRange,
    rect: Rect,
    rotation: f32,
    clip: Rect,
) {
    let start = range.primary.index.min(range.secondary.index);
    let end = range.primary.index.max(range.secondary.index);
    let painter = ui.painter().with_clip_rect(clip);
    for cell in &map.cells {
        if cell.frame == map.active_frame && cell.chars.start < end && cell.chars.end > start {
            let selected = Rect::from_min_max(
                egui::pos2(cell.left, cell.top),
                egui::pos2(cell.right, cell.bottom),
            )
            .intersect(Rect::from_min_size(Pos2::ZERO, rect.size()));
            if selected.is_positive() {
                let points = [
                    selected.left_top(),
                    selected.right_top(),
                    selected.right_bottom(),
                    selected.left_bottom(),
                ]
                .map(|point| screen(rect, rotation, point));
                painter.add(egui::Shape::convex_polygon(
                    points.to_vec(),
                    Color32::from_rgba_unmultiplied(55, 123, 207, 75),
                    Stroke::NONE,
                ));
            }
        }
    }
}

/// Paint disjoint visual selection cells and the active visual caret. IME keeps
/// its native logical preedit lifecycle; candidate geometry follows the rotated caret.
pub(super) fn paint(
    ui: &Ui,
    id: Id,
    text: &str,
    map: &VisualMap,
    rect: Rect,
    rotation: f32,
    clip: Rect,
) {
    let ctx = ui.ctx();
    let Some(state) = egui::TextEdit::load_state(ctx, id) else {
        return;
    };
    let Some(range) = state.cursor.char_range() else {
        return;
    };
    let mut visual = ctx
        .data(|data| data.get_temp::<VisualState>(state_id(id)))
        .unwrap_or_default();
    let focused = ctx.memory(|memory| memory.has_focus(id));
    paint_selection(ui, map, range, rect, rotation, clip);
    let painter = ui.painter().with_clip_rect(clip);
    let stop = map.stop(range.primary.index, visual.hint);
    visual.hint = Some(stop);
    if focused && stop.frame == map.active_frame {
        let top = screen(rect, rotation, stop.point);
        let bottom = screen(rect, rotation, stop.point + egui::vec2(0., stop.height));
        if stop.point.y < rect.height() {
            painter.line_segment(
                [top, bottom],
                Stroke::new(1.5_f32, Color32::from_rgb(73, 154, 255)),
            );
        }
        let cursor_rect = Rect::from_two_pos(top, bottom).expand(1.);
        ctx.output_mut(|output| {
            if let Some(ime) = output.ime.as_mut() {
                ime.rect = Rect::from_points(&[
                    screen(rect, rotation, Pos2::ZERO),
                    screen(rect, rotation, egui::pos2(rect.width(), 0.)),
                    screen(rect, rotation, rect.size().to_pos2()),
                    screen(rect, rotation, egui::pos2(0., rect.height())),
                ]);
                ime.cursor_rect = cursor_rect;
            }
        });
    }
    let _ = text;
    ctx.data_mut(|data| data.insert_temp(state_id(id), visual));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn map(text: &str) -> VisualMap {
        let layout = zine::typography::layout_frame(
            text,
            zine::model::TextFont::Sans,
            zine::model::TextAlign::Left,
            14.,
            80.,
            100.,
        );
        VisualMap::new(text, &layout, 2., 12.)
    }
    #[test]
    fn rtl_carets_and_pointer_hits_follow_visual_order_instead_of_source_order() {
        let map = map("אבג");
        let start = map.stop(0, None);
        let end = map.stop(3, None);
        assert!(start.point.x > end.point.x);
        let left = map.horizontal(start, false, false, "אבג");
        assert_eq!(left.character, 1);
        assert_eq!(map.hit(start.point).character, 0);
        assert_eq!(map.hit(end.point).character, 3);
    }
    #[test]
    fn mixed_direction_selections_have_separate_cells_and_dual_boundary_carets() {
        let text = "abc אבג 123";
        let map = map(text);
        let boundaries: Vec<_> = map
            .stops
            .iter()
            .filter(|stop| stop.character == 4)
            .collect();
        assert!(boundaries.len() >= 2);
        assert!((boundaries[0].point.x - boundaries[1].point.x).abs() > 1.);
        let cells: Vec<_> = map
            .cells
            .iter()
            .filter(|cell| cell.chars.start >= 4 && cell.chars.end <= 7)
            .collect();
        assert_eq!(cells.len(), 3);
        assert!(cells.iter().all(|cell| cell.rtl));
        assert!(cells[0].left > cells[2].left);
    }
    #[test]
    fn grapheme_carets_never_land_inside_combining_or_zwj_sequences() {
        let text = "a\u{301}👩‍👩‍👧‍👦x";
        let map = map(text);
        let allowed = grapheme_bounds(text);
        assert!(map
            .stops
            .iter()
            .all(|stop| allowed.contains(&stop.character)));
        assert_eq!(allowed, vec![0, 2, 9, 10]);
    }
    #[test]
    fn rotated_pointer_coordinates_roundtrip_at_ninety_and_arbitrary_angles() {
        let rect = Rect::from_min_size(egui::pos2(40., 70.), egui::vec2(180., 60.));
        for angle in [90., -90., 33., 180.] {
            let at = egui::pos2(17., 8.);
            let screen_point = screen(rect, angle, at);
            assert!(contains(rect, angle, screen_point));
            assert!(local(rect, angle, screen_point).distance(at) < 0.001);
        }
    }
}
