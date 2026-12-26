//! In-place text editing uses the document string as egui's text buffer. The
//! widget's stable identity preserves its cursor/selection between canvas frames.
use super::{ObjectKind, Tool, ZineApp};
use egui::{Color32, Id, Rect, TextEdit, Ui, UiBuilder};
#[path = "text_interaction.rs"]
mod interaction;

#[derive(Clone, Copy)]
struct EditorStyle<'a> {
    base: zine::typography::TextStyle,
    runs: &'a [zine::model::TextRun],
    offset: usize,
    scale: f32,
    alignment: egui::Align,
    color: Color32,
}
fn editor_layout(
    ui: &Ui,
    text: &str,
    width: f32,
    style: &EditorStyle<'_>,
) -> std::sync::Arc<egui::Galley> {
    let EditorStyle {
        base,
        runs,
        offset,
        scale,
        alignment,
        color,
    } = *style;
    let mut job = egui::text::LayoutJob {
        text: text.into(),
        halign: alignment,
        ..Default::default()
    };
    job.wrap.max_width = width;
    let mut ranges = vec![0, text.len()];
    for run in runs {
        if run.start > offset && run.start < offset + text.len() {
            ranges.push(run.start - offset);
        }
        if run.end > offset && run.end < offset + text.len() {
            ranges.push(run.end - offset);
        }
    }
    ranges.sort_unstable();
    ranges.dedup();
    for bounds in ranges.windows(2) {
        let style = zine::typography::style_at(base, runs, offset + bounds[0]);
        let mut format = egui::TextFormat {
            font_id: super::type_controls::ready_document_font(
                ui.ctx(),
                style.font,
                (style.size * 25.4 / 72. * scale).max(1.),
            ),
            color,
            line_height: Some(zine::typography::line_height(style.size) * scale),
            ..Default::default()
        };
        if style.underline {
            format.underline =
                egui::Stroke::new((style.size * 25.4 / 72. * scale * 0.06).max(0.5), color);
        }
        job.sections.push(egui::text::LayoutSection {
            leading_space: 0.,
            byte_range: bounds[0]..bounds[1],
            format,
        });
    }
    let source_job = job.clone();
    let mut galley = ui.fonts(|fonts| fonts.layout_job(job));
    // TextEdit places its galley at the frame's upper-left. Egui aligns row
    // coordinates around zero, so move the anchor into the frame while keeping
    // glyph/caret coordinates and the original source text in agreement.
    let source_offset = offset;
    let anchor = alignment.to_factor() * width;
    let offset = egui::vec2(anchor, 0.);
    let galley_mut = std::sync::Arc::make_mut(&mut galley);
    for row in &mut galley_mut.rows {
        row.rect = row.rect.translate(offset);
        for glyph in &mut row.glyphs {
            glyph.pos += offset;
        }
        row.visuals.mesh_bounds = row.visuals.mesh_bounds.translate(offset);
        for vertex in &mut row.visuals.mesh.vertices {
            vertex.pos += offset;
        }
    }
    galley_mut.mesh_bounds = galley_mut.mesh_bounds.translate(offset);
    galley_mut.rect.min.x = 0.;
    galley_mut.rect.max.x = width;
    if !text.is_empty() {
        // Keep the original logical buffer for editing, but use the shared
        // shaped line boundaries. Glyphs are painted from positioned outlines
        // below; egui remains responsible for the logical selection/caret.
        let current_runs =
            zine::typography::slice_runs(runs, source_offset, source_offset + text.len());
        let align = match alignment {
            egui::Align::Center => zine::model::TextAlign::Center,
            egui::Align::Max => zine::model::TextAlign::Right,
            _ => zine::model::TextAlign::Left,
        };
        let shared = zine::typography::layout_rich_frame(
            text,
            0,
            base,
            &current_runs,
            align,
            width / scale,
            1_000_000.,
        );
        let mut rows = Vec::new();
        for line in &shared.lines {
            let source = text[line.start..line.end].trim_end_matches('\n');
            let mut row_job = source_job.clone();
            row_job.text = source.into();
            row_job.halign = egui::Align::LEFT;
            row_job.wrap.max_width = f32::INFINITY;
            row_job.sections = source_job
                .sections
                .iter()
                .filter_map(|section| {
                    let start = section.byte_range.start.max(line.start);
                    let end = section.byte_range.end.min(line.start + source.len());
                    (start < end).then(|| egui::text::LayoutSection {
                        byte_range: start - line.start..end - line.start,
                        ..section.clone()
                    })
                })
                .collect();
            let template = ui.fonts(|fonts| fonts.layout_job(row_job));
            let Some(mut row) = template.rows.first().cloned() else {
                continue;
            };
            let delta = egui::vec2(line.x * scale, line.y * scale);
            for glyph in &mut row.glyphs {
                glyph.pos += delta;
                glyph.pos.y = line.baseline * scale;
            }
            for ((byte, _), glyph) in source.char_indices().zip(&mut row.glyphs) {
                let at = line.start + byte;
                let Some(span) = line
                    .spans
                    .iter()
                    .find(|span| span.start <= at && at < span.end)
                else {
                    continue;
                };
                if zine::shaping::is_rtl(&span.text) {
                    continue;
                }
                let displayed = text[span.start..at].replace('\t', "    ").len();
                let cluster: Vec<_> = span
                    .glyphs
                    .iter()
                    .filter(|g| g.cluster_start <= displayed && displayed < g.cluster_end)
                    .collect();
                let Some(first) = cluster.first() else {
                    continue;
                };
                let cluster_text = &span.text[first.cluster_start..first.cluster_end];
                let count = cluster_text.chars().count().max(1) as f32;
                let before = span.text[first.cluster_start..displayed].chars().count() as f32;
                let left = cluster
                    .iter()
                    .filter(|g| g.advance > 0.)
                    .map(|g| g.x)
                    .reduce(f32::min)
                    .unwrap_or(first.x);
                let advance: f32 = cluster.iter().map(|g| g.advance).sum();
                glyph.pos.x = (line.x + span.x + left + advance * before / count) * scale;
                glyph.advance_width = advance / count * scale;
            }
            row.rect = Rect::from_min_size(
                egui::pos2(line.x * scale, line.y * scale),
                egui::vec2(line.width * scale, line.height * scale),
            );
            row.ends_with_newline = text[line.start..line.end].ends_with('\n');
            row.visuals = Default::default();
            rows.push(row);
        }
        if text.ends_with('\n') {
            if let Some(mut row) = rows.last().cloned() {
                row.glyphs.clear();
                row.rect = row.rect.translate(egui::vec2(0., row.rect.height()));
                row.ends_with_newline = false;
                rows.push(row);
            }
        }
        galley_mut.rows = rows;
        galley_mut.rect.max.y = galley_mut.rows.last().map_or(0., |r| r.rect.bottom());
        galley_mut.mesh_bounds = Rect::NOTHING;
        galley_mut.num_vertices = 0;
        galley_mut.num_indices = 0;
    }
    galley
}

fn logical_engine_layout(
    ui: &Ui,
    text: &str,
    width: f32,
    style: &EditorStyle<'_>,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.into(),
        super::type_controls::ready_document_font(
            ui.ctx(),
            style.base.font,
            style.base.size * 25.4 / 72. * style.scale,
        ),
        style.color,
        width,
    );
    job.halign = style.alignment;
    let mut galley = ui.fonts(|fonts| fonts.layout_job(job));
    let inner = std::sync::Arc::make_mut(&mut galley);
    for row in &mut inner.rows {
        row.visuals = Default::default();
    }
    inner.mesh_bounds = Rect::NOTHING;
    inner.num_vertices = 0;
    inner.num_indices = 0;
    galley
}

pub(super) fn global_selection(ctx: &egui::Context, id: Id) -> Option<egui::text::CCursorRange> {
    TextEdit::load_state(ctx, id)?.cursor.char_range()
}

pub(super) fn editor_id(page: usize, object: u64) -> Id {
    Id::new(("document-text", page, object))
}

pub(super) fn register_frame(
    ui: &Ui,
    frame: u64,
    story: u64,
    rect: Rect,
    rotation: f32,
    _scale: f32,
) {
    interaction::register_frame(ui, frame, story, rect, rotation);
}

/// Draw the active story's logical selection in a resting linked frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_frame_selection(
    ui: &Ui,
    layout: &zine::typography::FrameLayout,
    source: &str,
    active_editor: Id,
    rect: Rect,
    rotation: f32,
    scale: f32,
) {
    let Some(selection) = global_selection(ui.ctx(), active_editor) else {
        return;
    };
    interaction::paint_selection(
        ui,
        &interaction::VisualMap::new(source, layout, scale, 12.),
        selection,
        rect,
        rotation,
        ui.clip_rect(),
    );
}

impl ZineApp {
    pub(super) fn apply_text_transfer(&mut self, ctx: &egui::Context) {
        if let Some((pass, target_page, target, cursor)) = self.text_transfer {
            if pass < ctx.cumulative_pass_nr() {
                self.text_transfer = None;
                self.begin_text_edit(target_page, target);
                let target_id = editor_id(target_page, target);
                let transferred = ctx.data_mut(|data| {
                    data.remove_temp::<egui::text_edit::TextEditState>(Id::new(
                        "global-story-transfer-state",
                    ))
                });
                let mut state = transferred
                    .unwrap_or_else(|| TextEdit::load_state(ctx, target_id).unwrap_or_default());
                if state.cursor.char_range().is_none() {
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(
                            egui::text::CCursor::new(cursor),
                        )));
                }
                interaction::apply_transfer(ctx, target_id);
                state.store(ctx, target_id);
                ctx.request_repaint();
            }
        }
    }
    pub(super) fn begin_text_edit(&mut self, page: usize, id: u64) {
        if self.story_locked(id) {
            self.status = "Unlock the linked text frames before editing this story.".into();
            return;
        }
        self.navigator_page = None;
        self.text_transfer = None;
        let is_text = self
            .doc
            .pages
            .get(page)
            .and_then(|page| page.objects.iter().find(|object| object.id == id))
            .is_some_and(|object| matches!(object.kind, ObjectKind::Text { .. }));
        if !is_text {
            return;
        }
        if self.page != page {
            self.canvas_scroll_to = Some(page);
        }
        self.page = page;
        self.selected = Some(id);
        self.tool = Tool::Select;
        self.editing_text = Some((page, id));
        self.text_focus_pending = true;
    }

    pub(super) fn finish_text_edit(&mut self) {
        self.editing_text = None;
        self.text_focus_pending = false;
        self.text_transfer = None;
    }

    /// Returns true while an editor is drawn, allowing normal text painting and
    /// object dragging to be skipped for this frame, including the exit frame.
    pub(super) fn text_on_canvas(
        &mut self,
        ui: &mut Ui,
        page: usize,
        index: usize,
        rect: Rect,
        scale: f32,
    ) -> bool {
        self.apply_text_transfer(ui.ctx());
        if self
            .doc
            .pages
            .get(page)
            .and_then(|p| p.objects.get(index))
            .is_none_or(|object| self.editing_text != Some((page, object.id)))
        {
            return false;
        }
        let preview = super::type_controls::preview_document(ui.ctx(), &self.doc);
        let rendering_doc = preview.as_ref().unwrap_or(&self.doc);
        let Some(object) = rendering_doc
            .pages
            .get(page)
            .and_then(|page| page.objects.get(index))
            .cloned()
        else {
            return false;
        };
        if self.editing_text != Some((page, object.id)) {
            return false;
        }
        let ObjectKind::Text {
            size,
            color,
            font,
            alignment,
            rotation,
            underline,
            ..
        } = object.kind
        else {
            self.finish_text_edit();
            return false;
        };
        let layouts = match &preview {
            Some(preview) => std::sync::Arc::new(zine::typography::layout_document(preview)),
            None => self.layout_cache.get(&self.doc, self.document_revision),
        };
        let Some(layout) = layouts.get(&object.id) else {
            return false;
        };
        let root = layout.story_id;
        // Empty continuation frames can share source offsets. Traverse actual
        // links rather than depending on HashMap iteration for these ties.
        let mut chain_order = std::collections::HashMap::new();
        let mut current = Some(root);
        while let Some(id) = current {
            if chain_order.contains_key(&id) {
                break;
            }
            chain_order.insert(id, chain_order.len());
            current = self
                .doc
                .pages
                .iter()
                .flat_map(|p| &p.objects)
                .find_map(|o| {
                    if o.id == id {
                        if let ObjectKind::Text { next_frame, .. } = o.kind {
                            return Some(next_frame);
                        }
                    }
                    None
                })
                .flatten();
        }
        let source = rendering_doc
            .pages
            .iter()
            .flat_map(|p| &p.objects)
            .find_map(|o| {
                if o.id == root {
                    if let ObjectKind::Text { text, .. } = &o.kind {
                        return Some(text.clone());
                    }
                }
                None
            })
            .unwrap_or_default();
        let rich_runs = rendering_doc
            .pages
            .iter()
            .flat_map(|p| &p.objects)
            .find_map(|o| {
                if o.id == root {
                    if let ObjectKind::Text { runs, .. } = &o.kind {
                        Some(runs.clone())
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .unwrap_or_default();
        let start = 0;
        let end = source.len();
        let mut buffer = source[start..end].to_string();
        let id = editor_id(page, object.id);
        let initial_focus = std::mem::take(&mut self.text_focus_pending);
        if initial_focus {
            ui.memory_mut(|m| m.request_focus(id));
            if TextEdit::load_state(ui.ctx(), id).is_none() {
                let mut state = egui::text_edit::TextEditState::default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(source[..layout.end].chars().count()),
                    )));
                state.store(ui.ctx(), id);
            }
        }
        let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        // Shaped glyphs, selection cells and carets are clipped in frame-local
        // coordinates before rotation. The screen clip is the document viewport.
        child.set_clip_rect(interaction::frame_bounds(rect, rotation).intersect(ui.clip_rect()));
        child.style_mut().visuals.selection.bg_fill = Color32::TRANSPARENT;
        child.style_mut().visuals.text_cursor.stroke = egui::Stroke::NONE;
        child.style_mut().visuals.text_cursor.preview = false;
        let document_font = super::type_controls::ready_document_font(
            ui.ctx(),
            font,
            (size * 25.4 / 72. * scale).max(1.),
        );
        let document_alignment = super::type_controls::text_align(alignment);
        let document_color = Color32::from_rgb(color[0], color[1], color[2]);
        let editor_style = EditorStyle {
            base: zine::typography::TextStyle {
                font,
                size,
                underline,
            },
            runs: &rich_runs,
            offset: start,
            scale,
            alignment: document_alignment,
            color: document_color,
        };
        let original_buffer = buffer.clone();
        let mut layouter = |ui: &Ui, value: &str, width: f32| {
            // TextEdit lays out its changed buffer before committing the edit.
            // Rebase range boundaries first so deleting UTF-8 cannot leave a
            // section boundary in the middle of a character for this pass.
            let mut current = original_buffer.clone();
            let mut current_runs = zine::typography::slice_runs(&rich_runs, start, end);
            let length = current.len();
            zine::typography::replace_story_text(&mut current, &mut current_runs, 0..length, value);
            let layout_fn = if layouts
                .values()
                .filter(|frame| frame.story_id == root)
                .count()
                > 1
            {
                logical_engine_layout
            } else {
                editor_layout
            };
            layout_fn(
                ui,
                value,
                width,
                &EditorStyle {
                    runs: &current_runs,
                    offset: 0,
                    ..editor_style
                },
            )
        };
        let mut frame_order: Vec<_> = layouts
            .iter()
            .filter(|(_, frame)| frame.story_id == root)
            .map(|(id, frame)| (*id, frame))
            .collect();
        frame_order.sort_by_key(|(id, _)| chain_order.get(id).copied().unwrap_or(usize::MAX));
        let before_map = interaction::VisualMap::story(
            &buffer,
            &frame_order,
            object.id,
            scale,
            zine::typography::line_height(size) * scale,
        );
        register_frame(ui, object.id, root, rect, rotation, scale);
        let pointer = interaction::prepare(ui, id, root, &buffer, &before_map, rect, rotation);
        let output = TextEdit::multiline(&mut buffer)
            .id(id)
            .font(document_font.clone())
            .layouter(&mut layouter)
            .hint_text("Type your text…")
            .text_color(document_color)
            .frame(false)
            .margin(0.)
            .desired_width(rect.width())
            .desired_rows(1)
            .min_size(rect.size())
            .show(&mut child);
        interaction::restore_pointer(ui.ctx(), pointer);
        if output.response.changed() {
            if let Some(ObjectKind::Text { text, runs, .. }) = self
                .doc
                .pages
                .iter_mut()
                .flat_map(|page| &mut page.objects)
                .find(|object| object.id == root)
                .map(|object| &mut object.kind)
            {
                zine::typography::replace_story_text(text, runs, 0..end, &buffer);
            }
        }
        let updated_layouts = if output.response.changed() {
            std::sync::Arc::new(zine::typography::layout_document(&self.doc))
        } else {
            layouts.clone()
        };
        if !buffer.is_empty() {
            let mut current = original_buffer.clone();
            let mut current_runs = zine::typography::slice_runs(&rich_runs, start, end);
            let length = current.len();
            zine::typography::replace_story_text(
                &mut current,
                &mut current_runs,
                0..length,
                &buffer,
            );
            let shaped = &updated_layouts[&object.id];
            let geometry = zine::image_geometry::ImageGeometry {
                frame: zine::image_geometry::Frame {
                    x: 0.,
                    y: 0.,
                    width: rect.width() / scale,
                    height: rect.height() / scale,
                    rotation,
                },
                source: [1., 0., 0., 1., 0., 0.],
            };
            let paper = Rect::from_min_size(rect.min, rect.size());
            let painter = child.painter().with_clip_rect(ui.clip_rect());
            for line in &shaped.lines {
                for span in &line.spans {
                    super::shaped_text::paint_span(
                        &painter,
                        ui.ctx(),
                        span,
                        &geometry,
                        [line.x + span.x, line.baseline],
                        paper,
                        scale,
                        document_color,
                    );
                }
            }
        }
        let mut frame_order: Vec<_> = updated_layouts
            .iter()
            .filter(|(_, frame)| frame.story_id == root)
            .map(|(id, frame)| (*id, frame))
            .collect();
        frame_order.sort_by_key(|(id, _)| chain_order.get(id).copied().unwrap_or(usize::MAX));
        let current_map = interaction::VisualMap::story(
            &buffer,
            &frame_order,
            object.id,
            scale,
            zine::typography::line_height(size) * scale,
        );
        interaction::paint(
            ui,
            id,
            &buffer,
            &current_map,
            rect,
            rotation,
            ui.clip_rect(),
        );
        let desired = interaction::desired_frame(ui.ctx(), id);
        let primary = output
            .state
            .cursor
            .char_range()
            .map(|range| range.primary.index)
            .unwrap_or(0);
        let global = buffer
            .char_indices()
            .nth(primary)
            .map_or(buffer.len(), |(byte, _)| byte);
        let target = if output.response.changed() {
            frame_order
                .iter()
                .find(|(_, frame)| {
                    global >= frame.start && (global < frame.end || frame.end == buffer.len())
                })
                .map(|(id, _)| *id)
        } else {
            desired
        };
        if let Some(target) = target.filter(|target| *target != object.id) {
            if let Some(target_page) = self
                .doc
                .pages
                .iter()
                .position(|page| page.objects.iter().any(|object| object.id == target))
            {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(Id::new("global-story-transfer-state"), output.state.clone())
                });
                interaction::save_transfer(ui.ctx(), id);
                self.text_transfer =
                    Some((ui.ctx().cumulative_pass_nr(), target_page, target, primary));
                self.editing_text = None;
                ui.ctx().request_repaint();
                return true;
            }
        }
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let (pressed, pointer) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
        let outside = pressed
            && pointer.is_some_and(|p| {
                !interaction::contains(rect, rotation, p)
                    && !interaction::pointer_in_story(ui.ctx(), root, p)
                    && ui.clip_rect().contains(p)
            });
        let (popup_open, focused) = ui.memory(|memory| (memory.any_popup_open(), memory.focused()));
        let unrelated_focus = ui.input(|input| input.focused)
            && !output.response.has_focus()
            && !popup_open
            && focused.is_some_and(|focus| !super::type_controls::is_format_focus(ui.ctx(), focus));
        if escape || (!initial_focus && (outside || unrelated_focus)) {
            output.response.surrender_focus();
            self.finish_text_edit();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shaped_editor_keeps_logical_unicode_source_and_shared_wrap_boundaries() {
        let ctx = egui::Context::default();
        super::super::theme::configure(&ctx);
        let source = "Café a\u{301} and Ελληνικά\nאבג 123 ABC\n";
        let base = zine::typography::TextStyle {
            font: zine::model::TextFont::Sans,
            size: 14.,
            underline: false,
        };
        let expected = zine::typography::layout_rich_frame(
            source,
            0,
            base,
            &[],
            zine::model::TextAlign::Left,
            35.,
            1000.,
        );
        let mut actual = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                actual = Some(editor_layout(
                    ui,
                    source,
                    70.,
                    &EditorStyle {
                        base,
                        runs: &[],
                        offset: 0,
                        scale: 2.,
                        alignment: egui::Align::LEFT,
                        color: Color32::BLACK,
                    },
                ));
            });
        });
        let galley = actual.unwrap();
        assert_eq!(galley.job.text, source);
        assert_eq!(
            galley.rows.len(),
            expected.lines.len() + 1,
            "trailing newline keeps an editable final row"
        );
        assert_eq!(
            galley
                .rows
                .iter()
                .map(|row| row.char_count_including_newline())
                .sum::<usize>(),
            source.chars().count()
        );
        for (row, line) in galley.rows.iter().zip(&expected.lines) {
            assert!((row.rect.width() - line.width * 2.).abs() < 0.001);
            assert!((row.rect.top() - line.y * 2.).abs() < 0.001);
            assert_eq!(
                row.text(),
                source[line.start..line.end].trim_end_matches('\n')
            );
            assert!(
                row.visuals.mesh.is_empty(),
                "positioned outlines replace egui's unshaped text"
            );
        }
    }

    #[test]
    fn ltr_editor_caret_positions_follow_shaped_cluster_advances() {
        let ctx = egui::Context::default();
        super::super::theme::configure(&ctx);
        let source = "AV café a\u{301}";
        let font = zine::model::TextFont::Sans;
        let size = 20.;
        let shaped = zine::typography::layout_frame(
            source,
            font,
            zine::model::TextAlign::Left,
            size,
            100.,
            100.,
        );
        let mut actual = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                actual = Some(editor_layout(
                    ui,
                    source,
                    200.,
                    &EditorStyle {
                        base: zine::typography::TextStyle {
                            font,
                            size,
                            underline: false,
                        },
                        runs: &[],
                        offset: 0,
                        scale: 2.,
                        alignment: egui::Align::LEFT,
                        color: Color32::BLACK,
                    },
                ));
            });
        });
        let galley = actual.unwrap();
        let row = &galley.rows[0];
        let span = &shaped.lines[0].spans[0];
        for ((at, _), glyph) in source.char_indices().zip(&row.glyphs) {
            let cluster = span
                .glyphs
                .iter()
                .find(|g| g.cluster_start == at && g.advance > 0.);
            if let Some(cluster) = cluster {
                assert!((glyph.pos.x - cluster.x * 2.).abs() < 0.001);
            }
        }
        assert_eq!(row.glyphs.len(), source.chars().count());
    }
    use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, RawInput};

    fn fixture() -> (egui::Context, ZineApp, u64) {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.doc.pages[0].objects.clear();
        let id = app.doc.id();
        app.doc.pages[0].objects.push(zine::model::Object {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id,
            x: 10.,
            y: 10.,
            width: 40.,
            height: 20.,
            kind: ObjectKind::Text {
                text: String::new(),
                size: 14.,
                color: [15, 20, 25],
                font: Default::default(),
                alignment: Default::default(),
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        (ctx, app, id)
    }
    fn bounds() -> Rect {
        Rect::from_min_size(pos2(40., 40.), vec2(140., 50.))
    }
    fn frame(ctx: &egui::Context, app: &mut ZineApp, events: Vec<Event>) -> egui::FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(400., 300.))),
                events,
                ..Default::default()
            },
            |ctx| {
                app.apply_text_transfer(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let page = app.page;
                    let index = app
                        .editing_text
                        .and_then(|(_, id)| {
                            app.doc.pages[page].objects.iter().position(|o| o.id == id)
                        })
                        .unwrap_or(0);
                    app.text_on_canvas(ui, page, index, bounds(), 2.);
                    ui.put(
                        Rect::from_min_size(pos2(220., 40.), vec2(80., 30.)),
                        egui::Button::new("Outside"),
                    );
                });
            },
        )
    }
    fn text(app: &ZineApp) -> &str {
        let ObjectKind::Text { text, .. } = &app.doc.pages[0].objects[0].kind else {
            panic!()
        };
        text
    }
    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }
    #[test]
    fn visual_rtl_arrows_and_grapheme_delete_preserve_logical_unicode() {
        let (ctx, mut app, id) = fixture();
        if let ObjectKind::Text { text, font, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = "אבג".into();
            *font = zine::model::TextFont::Sans;
        }
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        let widget = editor_id(0, id);
        let mut state = TextEdit::load_state(&ctx, widget).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(0),
            )));
        state.store(&ctx, widget);
        frame(&ctx, &mut app, vec![key(Key::ArrowLeft)]);
        assert_eq!(
            TextEdit::load_state(&ctx, widget)
                .unwrap()
                .cursor
                .char_range()
                .unwrap()
                .primary
                .index,
            1
        );
        frame(&ctx, &mut app, vec![Event::Text("!".into())]);
        assert_eq!(text(&app), "א!בג");
        if let ObjectKind::Text { text, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = "a\u{301}👩‍👩‍👧‍👦".into();
        }
        let mut state = TextEdit::load_state(&ctx, widget).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(9),
            )));
        state.store(&ctx, widget);
        frame(&ctx, &mut app, vec![key(Key::Backspace)]);
        assert_eq!(text(&app), "a\u{301}");
        frame(&ctx, &mut app, vec![key(Key::Backspace)]);
        assert_eq!(text(&app), "");
    }

    #[test]
    fn ime_preedit_replaces_composition_and_commits_unicode_in_rotated_frame() {
        let (ctx, mut app, id) = fixture();
        if let ObjectKind::Text { rotation, .. } = &mut app.doc.pages[0].objects[0].kind {
            *rotation = 90.;
        }
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        frame(
            &ctx,
            &mut app,
            vec![
                Event::Ime(egui::ImeEvent::Enabled),
                Event::Ime(egui::ImeEvent::Preedit("に".into())),
            ],
        );
        assert_eq!(text(&app), "に");
        frame(
            &ctx,
            &mut app,
            vec![Event::Ime(egui::ImeEvent::Preedit("日本".into()))],
        );
        assert_eq!(text(&app), "日本");
        let output = frame(
            &ctx,
            &mut app,
            vec![Event::Ime(egui::ImeEvent::Commit("日本語".into()))],
        );
        assert_eq!(text(&app), "日本語");
        let ime = output.platform_output.ime.unwrap();
        assert!(
            ime.cursor_rect.width() > ime.cursor_rect.height(),
            "90 degree caret should be horizontal"
        );
        assert!(
            ime.rect.height() > ime.rect.width(),
            "IME bounds should rotate with the frame"
        );
        app.doc.validate().unwrap();
    }

    #[test]
    fn deleting_utf8_before_a_styled_range_rebases_editor_sections_before_layout() {
        let (ctx, mut app, id) = fixture();
        if let ObjectKind::Text { text, runs, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = "aéz".into();
            runs.push(zine::model::TextRun {
                start: 1,
                end: 3,
                font: Some(zine::model::TextFont::SansBold),
                ..Default::default()
            });
        }
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        let widget = editor_id(0, id);
        let mut state = TextEdit::load_state(&ctx, widget).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(1),
            )));
        state.store(&ctx, widget);
        frame(&ctx, &mut app, vec![key(Key::Backspace)]);
        assert_eq!(text(&app), "éz");
        let ObjectKind::Text { runs, .. } = &app.doc.pages[0].objects[0].kind else {
            panic!()
        };
        assert_eq!((runs[0].start, runs[0].end), (0, 2));
        app.doc.validate().unwrap();
    }
    #[test]
    fn clicking_a_formatting_panel_preserves_the_inline_editor_and_selection() {
        let (ctx, mut app, id) = fixture();
        if let ObjectKind::Text { text, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = "select these words".into();
        }
        app.begin_text_edit(0, id);
        let draw = |ctx: &egui::Context, app: &mut ZineApp, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(500., 300.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::right("formatting-test")
                        .exact_width(200.)
                        .show(ctx, |ui| app.text_style_controls(ui, false));
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.text_on_canvas(ui, 0, 0, bounds(), 2.);
                    });
                },
            );
        };
        draw(&ctx, &mut app, vec![]);
        let widget = editor_id(0, id);
        let mut state = TextEdit::load_state(&ctx, widget).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(6),
            )));
        state.store(&ctx, widget);
        let point = pos2(480., 220.);
        for pressed in [true, false] {
            draw(
                &ctx,
                &mut app,
                vec![
                    Event::PointerMoved(point),
                    Event::PointerButton {
                        pos: point,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert_eq!(app.editing_text, Some((0, id)));
        let state = TextEdit::load_state(&ctx, widget).unwrap();
        let [start, end] = state.cursor.char_range().unwrap().sorted();
        assert_eq!((start.index, end.index), (0, 6));
    }
    #[test]
    fn keyboard_size_entry_keeps_control_focus_and_the_original_text_selection() {
        let (ctx, mut app, id) = fixture();
        if let ObjectKind::Text { text, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = "select these words".into();
        }
        app.begin_text_edit(0, id);
        let draw = |ctx: &egui::Context, app: &mut ZineApp, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(500., 300.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::right("size-entry-test")
                        .exact_width(200.)
                        .show(ctx, |ui| app.text_style_controls(ui, false));
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.text_on_canvas(ui, 0, 0, bounds(), 2.);
                    });
                },
            );
        };
        draw(&ctx, &mut app, vec![]);
        let widget = editor_id(0, id);
        let mut state = TextEdit::load_state(&ctx, widget).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(6),
            )));
        state.store(&ctx, widget);
        let size_id = ctx
            .data(|data| data.get_temp::<Id>(Id::new("test-format-size-id")))
            .unwrap();
        ctx.memory_mut(|memory| memory.request_focus(size_id));
        draw(&ctx, &mut app, vec![]);
        draw(
            &ctx,
            &mut app,
            vec![
                Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers {
                        command: true,
                        ctrl: true,
                        ..Default::default()
                    },
                },
                Event::Text("24".into()),
            ],
        );
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(size_id));
        assert_eq!(app.editing_text, Some((0, id)));
        assert_eq!(text(&app), "select these words");
        let state = TextEdit::load_state(&ctx, widget).unwrap();
        let [start, end] = state.cursor.char_range().unwrap().sorted();
        assert_eq!((start.index, end.index), (0, 6));
        let ObjectKind::Text {
            font,
            size,
            underline,
            runs,
            ..
        } = &app.doc.pages[0].objects[0].kind
        else {
            panic!()
        };
        let selected = zine::typography::style_at(
            zine::typography::TextStyle {
                font: *font,
                size: *size,
                underline: *underline,
            },
            runs,
            2,
        );
        assert_eq!(selected.size, 24.);
    }
    #[test]
    fn begin_and_type_edits_document_buffer_without_losing_cursor() {
        let (ctx, mut app, id) = fixture();
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("A story".into())]);
        frame(&ctx, &mut app, vec![key(Key::ArrowLeft)]);
        frame(&ctx, &mut app, vec![Event::Text("!".into())]);
        assert_eq!(text(&app), "A stor!y");
        assert_eq!(app.editing_text, Some((0, id)));
        assert_eq!(app.selected, Some(id));
        assert!(app.tool == Tool::Select);
    }
    #[test]
    fn multiline_unicode_is_saved_and_escape_commits() {
        let (ctx, mut app, id) = fixture();
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        frame(
            &ctx,
            &mut app,
            vec![Event::Text("Été 海".into()), key(Key::Enter)],
        );
        frame(&ctx, &mut app, vec![Event::Text("Second line".into())]);
        frame(&ctx, &mut app, vec![key(Key::Escape)]);
        assert_eq!(text(&app), "Été 海\nSecond line");
        assert_eq!(app.editing_text, None);
        frame(&ctx, &mut app, vec![Event::Text("ignored".into())]);
        assert_eq!(text(&app), "Été 海\nSecond line");
        let saved: zine::model::Document =
            serde_json::from_str(&serde_json::to_string(&app.doc).unwrap()).unwrap();
        assert_eq!(saved, app.doc);
    }
    #[test]
    fn outside_pointer_press_commits_and_exits() {
        let (ctx, mut app, id) = fixture();
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("Caption".into())]);
        frame(
            &ctx,
            &mut app,
            vec![
                Event::PointerMoved(pos2(250., 50.)),
                Event::PointerButton {
                    pos: pos2(250., 50.),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.editing_text, None);
        assert_eq!(text(&app), "Caption");
    }
    #[test]
    fn keyboard_focus_transfer_keeps_changes_and_exits() {
        let (ctx, mut app, id) = fixture();
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("Keep this".into())]);
        ctx.memory_mut(|memory| memory.request_focus(Id::new("another-control")));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.editing_text, None);
        assert_eq!(text(&app), "Keep this");
    }
    #[test]
    fn text_paint_is_clipped_to_its_document_frame() {
        let (ctx, mut app, id) = fixture();
        app.begin_text_edit(0, id);
        frame(&ctx, &mut app, vec![]);
        let output = frame(
            &ctx,
            &mut app,
            vec![Event::Text(
                "Long text\nspanning\nmore\nlines\nthan fit".into(),
            )],
        );
        let text_shapes: Vec<_> = output.shapes.iter().filter(|shape| {
            matches!(&shape.shape, egui::epaint::Shape::Text(text) if text.pos.x < 200.)
        }).collect();
        assert!(!text_shapes.is_empty());
        assert!(text_shapes
            .iter()
            .all(|shape| bounds().contains_rect(shape.clip_rect)));
    }
    #[test]
    fn editing_a_continuation_keeps_its_page_style_and_stores_changes_in_story() {
        let (ctx, mut app, root) = fixture();
        let ObjectKind::Text {
            text: root_text, ..
        } = &mut app.doc.pages[0].objects[0].kind
        else {
            unreachable!()
        };
        *root_text = "A linked story".into();
        let mut continuation = app.doc.pages[0].objects[0].clone();
        let target = app.doc.id();
        continuation.id = target;
        let ObjectKind::Text {
            text: continuation_text,
            ..
        } = &mut continuation.kind
        else {
            unreachable!()
        };
        continuation_text.clear();
        app.doc.pages[1].objects.push(continuation);
        zine::typography::link_frames(&mut app.doc, root, target).unwrap();
        app.page = 1;
        // The native double-click handler invokes this same entry point.
        app.begin_text_edit(1, target);
        assert_eq!(app.editing_text, Some((1, target)));
        assert_eq!(app.selected, Some(target));
        assert_eq!(app.page, 1);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("!".into())]);
        assert!(text(&app).contains('!'));
        let ObjectKind::Text {
            text: target_text, ..
        } = &app.doc.pages[1].objects[0].kind
        else {
            unreachable!()
        };
        assert!(target_text.is_empty());
        app.doc.validate().unwrap();
    }
    #[test]
    fn editor_uses_selected_font_and_alignment_without_mutating_document() {
        use zine::model::{TextAlign, TextFont};
        for font in TextFont::ALL {
            for alignment in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
                let (ctx, mut app, id) = fixture();
                let ObjectKind::Text {
                    text,
                    font: chosen_font,
                    alignment: chosen_alignment,
                    ..
                } = &mut app.doc.pages[0].objects[0].kind
                else {
                    unreachable!()
                };
                *text = "Caption".into();
                *chosen_font = font;
                *chosen_alignment = alignment;
                let original = app.doc.clone();
                app.begin_text_edit(0, id);
                frame(&ctx, &mut app, vec![]);
                let output = frame(&ctx, &mut app, vec![]);
                let shape = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::epaint::Shape::Text(t) if t.galley.job.text == "Caption" => Some(t),
                        _ => None,
                    })
                    .expect("Caption should be painted");
                assert_eq!(
                    shape.galley.job.halign,
                    super::super::type_controls::text_align(alignment)
                );
                assert_eq!(
                    shape.galley.job.sections[0].format.font_id.family,
                    super::super::type_controls::document_font(font, 14.).family
                );
                assert_eq!(app.doc, original);
            }
        }
    }
    #[test]
    fn multiline_editor_rows_align_inside_frame_and_keep_original_cursor_text() {
        use zine::model::{TextAlign, TextFont};
        for alignment in [TextAlign::Center, TextAlign::Right] {
            let (ctx, mut app, id) = fixture();
            let ObjectKind::Text {
                text: value,
                font,
                alignment: chosen,
                ..
            } = &mut app.doc.pages[0].objects[0].kind
            else {
                unreachable!()
            };
            *value = "Long first line\ni\tt".into();
            *font = TextFont::Sans;
            *chosen = alignment;
            app.begin_text_edit(0, id);
            frame(&ctx, &mut app, vec![]);
            let output = frame(&ctx, &mut app, vec![]);
            let galley = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t)
                        if t.galley.job.text == "Long first line\ni\tt" =>
                    {
                        Some(&t.galley)
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(galley.job.text, text(&app));
            assert!(galley.rows.len() >= 2);
            let anchor = if alignment == TextAlign::Center {
                bounds().width() / 2.
            } else {
                bounds().width()
            };
            for row in &galley.rows {
                let position = if alignment == TextAlign::Center {
                    row.rect.center().x
                } else {
                    row.rect.right()
                };
                assert!((position - anchor).abs() <= 1.);
            }
            assert_eq!(
                galley.job.sections[0].format.line_height,
                Some(zine::typography::line_height(14.) * 2.)
            );
            let before = text(&app).chars().count();
            frame(
                &ctx,
                &mut app,
                vec![key(Key::ArrowLeft), Event::Text("!".into())],
            );
            assert_eq!(text(&app).chars().count(), before + 1);
            assert!(text(&app).contains('\t'));
        }
    }
    #[test]
    fn overflow_continues_into_next_box_without_changing_either_style_or_position() {
        let (ctx, mut app, root) = fixture();
        app.doc.pages[0].objects[0].width = 13.;
        app.doc.pages[0].objects[0].height = zine::typography::line_height(14.) + 0.001;
        let mut next = app.doc.pages[0].objects[0].clone();
        next.id = app.doc.id();
        next.x = 81.;
        next.y = 62.;
        next.width = 50.;
        next.height = 50.;
        if let ObjectKind::Text {
            font,
            size,
            alignment,
            rotation,
            ..
        } = &mut next.kind
        {
            *font = zine::model::TextFont::SansBold;
            *size = 22.;
            *alignment = zine::model::TextAlign::Right;
            *rotation = 15.;
        }
        let target = next.id;
        let expected = next.clone();
        app.doc.pages[1].objects.push(next);
        zine::typography::link_frames(&mut app.doc, root, target).unwrap();
        app.begin_text_edit(0, root);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("abcdefghij".into())]);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.editing_text, Some((1, target)));
        assert_eq!(app.doc.pages[1].objects[0], expected);
        let layouts = zine::typography::layout_document(&app.doc);
        assert_eq!(layouts[&root].lines[0].text, "abcd");
        assert_eq!(layouts[&target].lines[0].text, "efghij");
        assert_eq!(text(&app), "abcdefghij");
        app.doc.validate().unwrap();
    }
    #[test]
    fn linked_box_keeps_input_focus_until_it_actually_overflows() {
        let (ctx, mut app, root) = fixture();
        let mut next = app.doc.pages[0].objects[0].clone();
        next.id = app.doc.id();
        let target = next.id;
        app.doc.pages[1].objects.push(next);
        zine::typography::link_frames(&mut app.doc, root, target).unwrap();
        app.begin_text_edit(0, root);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("Fits".into())]);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.editing_text, Some((0, root)));
        assert!(app.text_transfer.is_none());
    }
    #[test]
    fn linked_global_selection_copies_unicode_and_undo_survives_frame_transfer() {
        let (ctx, mut app, root) = fixture();
        app.doc.pages[0].objects[0].width = 13.;
        app.doc.pages[0].objects[0].height = 7.;
        let story = "ab\u{301}cdefghijklmnop";
        if let ObjectKind::Text { text, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = story.into();
        }
        let mut next = app.doc.pages[0].objects[0].clone();
        next.id = app.doc.id();
        next.width = 60.;
        next.height = 40.;
        if let ObjectKind::Text { text, rotation, .. } = &mut next.kind {
            text.clear();
            *rotation = 35.;
        }
        let target = next.id;
        app.doc.pages[1].objects.push(next);
        zine::typography::link_frames(&mut app.doc, root, target).unwrap();
        app.begin_text_edit(0, root);
        frame(&ctx, &mut app, vec![]);
        let id = editor_id(0, root);
        let mut state = TextEdit::load_state(&ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(story.chars().count()),
            )));
        state.store(&ctx, id);
        let copied = frame(&ctx, &mut app, vec![Event::Copy]);
        assert!(copied
            .platform_output
            .commands
            .iter()
            .any(|command| matches!(command,egui::OutputCommand::CopyText(value)if value==story)));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.editing_text, Some((1, target)));
        frame(&ctx, &mut app, vec![Event::Text("Q".into())]);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(text(&app), "Q");
        let undo = Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Z),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command: true,
                ctrl: true,
                ..Default::default()
            },
        };
        frame(&ctx, &mut app, vec![undo]);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(text(&app), story);
        app.doc.validate().unwrap();
    }
}
