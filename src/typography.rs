//! Shared font metrics, wrapping, and portable linked text stories.
//!
//! Layout coordinates are millimeters. Text ranges are UTF-8 byte offsets into
//! the root frame's story; linked frames own their geometry and typography.
use crate::model::{Document, Object, ObjectKind, TextAlign, TextFont, TextRun, VerticalAlign};
use std::collections::{HashMap, HashSet};
use unicode_segmentation::UnicodeSegmentation;

/// Text and vector shapes use the center-based transform of image crop frames.
/// The synthetic source matrix is ignored when text geometry is written back.
pub fn text_geometry(object: &Object) -> Option<crate::image_geometry::ImageGeometry> {
    let rotation = match object.kind {
        ObjectKind::Text { rotation, .. }
        | ObjectKind::Rectangle { rotation, .. }
        | ObjectKind::Shape { rotation, .. } => rotation,
        _ => return None,
    };
    Some(crate::image_geometry::ImageGeometry {
        frame: crate::image_geometry::Frame {
            x: object.x,
            y: object.y,
            width: object.width,
            height: object.height,
            rotation,
        },
        source: [object.width, 0., 0., object.height, 0., 0.],
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub text: String,
    pub width: f32,
    pub x: f32,
    pub start: usize,
    pub end: usize,
    pub y: f32,
    pub baseline: f32,
    pub height: f32,
    pub spans: Vec<TextSpan>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    pub text: String,
    pub font: TextFont,
    pub size: f32,
    pub underline: bool,
    pub x: f32,
    pub width: f32,
    pub start: usize,
    pub end: usize,
    pub glyphs: Vec<crate::shaping::ShapedGlyph>,
    pub rtl: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub font: TextFont,
    pub size: f32,
    pub underline: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameLayout {
    pub story_id: u64,
    pub lines: Vec<TextLine>,
    pub start: usize,
    pub end: usize,
    /// Text remains after the final frame (standalone layout treats it as final).
    pub overflow: bool,
}
fn face(bytes: &[u8]) -> ttf_parser::Face<'_> {
    ttf_parser::Face::parse(bytes, 0).expect("Registered font is valid")
}
pub fn line_height(size: f32) -> f32 {
    size * 25.4 / 72. * 1.2
}
pub fn ascent(font: TextFont, size: f32) -> f32 {
    let bytes = font.bytes();
    let face = face(&bytes);
    face.ascender() as f32 * size * 25.4 / 72. / face.units_per_em() as f32
}
pub fn text_width(text: &str, font: TextFont, size: f32) -> f32 {
    let displayed = text.replace('\t', "    ").replace(['\r', '\n'], "");
    crate::shaping::shape_text(&displayed, font, size)
        .iter()
        .map(|glyph| glyph.advance)
        .sum()
}

/// Expand tabs while preserving the original byte position of every displayed byte.
fn display_text(source: &str, start: usize) -> (String, Vec<usize>) {
    let mut displayed = String::new();
    let mut source_positions = Vec::new();
    for (i, c) in source.char_indices() {
        let count = if c == '\t' { 4 } else { c.len_utf8() };
        source_positions.extend(std::iter::repeat_n(start + i, count));
        if c == '\t' {
            displayed.push_str("    ");
        } else {
            displayed.push(c);
        }
    }
    source_positions.push(start + source.len());
    (displayed, source_positions)
}

/// Shape a line in visual order while keeping each span's logical story range.
fn shaped_spans(
    text: &str,
    range: std::ops::Range<usize>,
    base: TextStyle,
    runs: &[TextRun],
) -> Vec<TextSpan> {
    let mut logical: Vec<(std::ops::Range<usize>, TextStyle)> = Vec::new();
    for (i, grapheme) in text[range.clone()].grapheme_indices(true) {
        let at = range.start + i;
        let style = style_at(base, runs, at);
        if let Some((bounds, last_style)) = logical.last_mut() {
            if *last_style == style {
                bounds.end = at + grapheme.len();
                continue;
            }
        }
        logical.push((at..at + grapheme.len(), style));
    }
    let mut result = Vec::new();
    let mut x = 0.;
    for (visual_range, rtl) in crate::shaping::visual_runs(text, range.clone()) {
        let mut pieces: Vec<_> = logical
            .iter()
            .filter_map(|(logical_range, style)| {
                let start = visual_range.start.max(logical_range.start);
                let end = visual_range.end.min(logical_range.end);
                (start < end).then_some((start..end, *style))
            })
            .collect();
        if rtl {
            pieces.reverse();
        }
        for (bounds, style) in pieces {
            let (displayed, _) = display_text(&text[bounds.clone()], bounds.start);
            let glyphs = crate::shaping::shape_with_context(
                &displayed,
                style.font,
                style.size,
                rtl,
                &text[range.start..bounds.start],
                &text[bounds.end..range.end],
            );
            let width = glyphs.iter().map(|glyph| glyph.advance).sum();
            result.push(TextSpan {
                text: displayed,
                font: style.font,
                size: style.size,
                underline: style.underline,
                x,
                width,
                start: bounds.start,
                end: bounds.end,
                glyphs,
                rtl,
            });
            x += width;
        }
    }
    result
}

/// Lay out the portion that fits in one frame, without discarding overflow.
/// Each line consumes an exact contiguous range, including spaces/newlines.
pub fn layout_frame(
    text: &str,
    font: TextFont,
    alignment: TextAlign,
    size: f32,
    width: f32,
    height: f32,
) -> FrameLayout {
    layout_rich_frame(
        text,
        0,
        TextStyle {
            font,
            size,
            underline: false,
        },
        &[],
        alignment,
        width,
        height,
    )
}
pub fn style_at(base: TextStyle, runs: &[TextRun], position: usize) -> TextStyle {
    let mut style = base;
    for run in runs
        .iter()
        .filter(|run| run.start <= position && position < run.end)
    {
        if let Some(font) = run.font {
            style.font = font;
        }
        if let Some(size) = run.size {
            style.size = size;
        }
        if let Some(underline) = run.underline {
            style.underline = underline;
        }
    }
    style
}
/// Runs override frame defaults while line ascent and height follow their tallest span.
pub fn layout_rich_frame(
    text: &str,
    offset: usize,
    base: TextStyle,
    runs: &[TextRun],
    alignment: TextAlign,
    width: f32,
    height: f32,
) -> FrameLayout {
    layout_rich_frame_aligned(
        text,
        offset,
        base,
        runs,
        alignment,
        VerticalAlign::Top,
        width,
        height,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn layout_rich_frame_aligned(
    text: &str,
    offset: usize,
    base: TextStyle,
    runs: &[TextRun],
    alignment: TextAlign,
    vertical: VerticalAlign,
    width: f32,
    height: f32,
) -> FrameLayout {
    let mut result = FrameLayout {
        start: offset,
        end: offset,
        ..Default::default()
    };
    if !base.size.is_finite()
        || base.size <= 0.
        || !width.is_finite()
        || width <= 0.
        || !height.is_finite()
    {
        result.overflow = offset < text.len();
        return result;
    }
    let mut font_data = HashMap::new();
    for font in std::iter::once(base.font).chain(runs.iter().filter_map(|run| run.font)) {
        font_data.entry(font).or_insert_with(|| font.bytes());
    }
    let faces: HashMap<_, _> = font_data
        .iter()
        .map(|(font, bytes)| (*font, face(bytes)))
        .collect();
    let font_ascent = |style: TextStyle| {
        let face = &faces[&style.font];
        face.ascender() as f32 * style.size * 25.4 / 72. / face.units_per_em() as f32
    };
    // Measure each paragraph once. Cluster advances are assigned to their first
    // grapheme for the greedy scan; chosen lines are reshaped at their boundaries.
    let mut advances: HashMap<usize, f32> = HashMap::new();
    let mut paragraph_start = offset;
    for paragraph in text[offset..].split_inclusive(['\r', '\n']) {
        let visible = paragraph.trim_end_matches(['\r', '\n']);
        let paragraph_end = paragraph_start + visible.len();
        let boundaries: Vec<_> = text[paragraph_start..paragraph_end]
            .grapheme_indices(true)
            .map(|(i, _)| paragraph_start + i)
            .collect();
        for span in shaped_spans(text, paragraph_start..paragraph_end, base, runs) {
            let (_, positions) = display_text(&text[span.start..span.end], span.start);
            for glyph in span.glyphs {
                let source = positions[glyph.cluster_start];
                let index = boundaries
                    .partition_point(|at| *at <= source)
                    .saturating_sub(1);
                if let Some(at) = boundaries.get(index) {
                    *advances.entry(*at).or_default() += glyph.advance;
                }
            }
        }
        paragraph_start += paragraph.len();
    }
    let mut cursor = offset;
    let mut y = 0.;
    while cursor < text.len() {
        let remaining = &text[cursor..];
        let mut end = 0;
        let mut break_at = None;
        let mut measured = 0.;
        for (i, grapheme) in remaining.grapheme_indices(true) {
            if grapheme.contains(['\n', '\r']) {
                end = i + grapheme.len();
                break;
            }
            let glyph_width = advances.get(&(cursor + i)).copied().unwrap_or(0.);
            if measured + glyph_width > width + 0.00001 && i > 0 {
                if let Some(boundary) = break_at {
                    end = boundary;
                }
                break;
            }
            measured += glyph_width;
            end = i + grapheme.len();
            if grapheme.chars().all(char::is_whitespace) {
                break_at = Some(end);
            }
        }
        if end == 0 {
            end = remaining.graphemes(true).next().unwrap().len();
        }
        let mut visible_len = remaining[..end].trim_end_matches(['\r', '\n']).len();
        let mut spans = shaped_spans(text, cursor..cursor + visible_len, base, runs);
        let mut line_width: f32 = spans.iter().map(|span| span.width).sum();
        // Joining and ligatures can change at a line boundary. Never commit a
        // line wider than its frame when a smaller whole grapheme can fit.
        while line_width > width + 0.00001 {
            let boundaries: Vec<_> = remaining[..visible_len].grapheme_indices(true).collect();
            if boundaries.len() <= 1 {
                break;
            }
            visible_len = boundaries.last().unwrap().0;
            end = visible_len;
            spans = shaped_spans(text, cursor..cursor + visible_len, base, runs);
            line_width = spans.iter().map(|span| span.width).sum();
        }
        let visible = &remaining[..visible_len];
        let mut line_height_mm = 0_f32;
        let mut line_ascent = 0_f32;
        for span in &spans {
            let style = TextStyle {
                font: span.font,
                size: span.size,
                underline: span.underline,
            };
            line_height_mm = line_height_mm.max(line_height(style.size));
            line_ascent = line_ascent.max(font_ascent(style));
        }
        if spans.is_empty() {
            let style = style_at(base, runs, cursor);
            line_height_mm = line_height(style.size);
            line_ascent = font_ascent(style);
        }
        if y + line_height_mm > height + 0.00001 {
            break;
        }
        let x = match alignment {
            TextAlign::Left => 0.,
            TextAlign::Center => (width - line_width) / 2.,
            TextAlign::Right => width - line_width,
        };
        result.lines.push(TextLine {
            text: visible.replace('\t', "    "),
            width: line_width,
            x,
            start: cursor,
            end: cursor + end,
            y,
            baseline: y + line_ascent,
            height: line_height_mm,
            spans,
        });
        cursor += end;
        y += line_height_mm;
    }
    result.end = cursor;
    result.overflow = cursor < text.len();
    if !result.overflow {
        let offset = match vertical {
            VerticalAlign::Top => 0.,
            VerticalAlign::Center => (height - y) / 2.,
            VerticalAlign::Bottom => height - y,
        }
        .max(0.);
        for line in &mut result.lines {
            line.y += offset;
            line.baseline += offset;
        }
    }
    result
}
/// Empty placeholders never become content; exhausted linked boxes stay blank.
pub fn empty_frame_hint(layout: &FrameLayout, story_length: usize) -> Option<&'static str> {
    if !layout.lines.is_empty() {
        None
    } else if layout.start < story_length {
        Some("Text too large")
    } else if story_length == 0 {
        Some("Click to add text")
    } else {
        None
    }
}
/// Crop a story's overrides to a new root range and rebase offsets.
pub fn slice_runs(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    runs.iter()
        .filter_map(|run| {
            let a = run.start.max(start);
            let b = run.end.min(end);
            (a < b).then(|| TextRun {
                start: a - start,
                end: b - start,
                ..run.clone()
            })
        })
        .collect()
}
/// Layer one override over a selection, splitting older overrides at its boundaries.
pub fn apply_run(runs: &mut Vec<TextRun>, patch: TextRun) {
    if patch.start >= patch.end {
        return;
    }
    let mut points = vec![patch.start, patch.end];
    for run in runs.iter() {
        points.extend([run.start, run.end]);
    }
    points.sort_unstable();
    points.dedup();
    let old = std::mem::take(runs);
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let mut merged = TextRun {
            start,
            end,
            ..Default::default()
        };
        for run in old
            .iter()
            .chain(std::iter::once(&patch))
            .filter(|run| run.start <= start && start < run.end)
        {
            if run.font.is_some() {
                merged.font = run.font;
            }
            if run.size.is_some() {
                merged.size = run.size;
            }
            if run.underline.is_some() {
                merged.underline = run.underline;
            }
        }
        if merged.font.is_some() || merged.size.is_some() || merged.underline.is_some() {
            if let Some(last) = runs.last_mut() {
                if last.end == start
                    && last.font == merged.font
                    && last.size == merged.size
                    && last.underline == merged.underline
                {
                    last.end = end;
                    continue;
                }
            }
            runs.push(merged);
        }
    }
}
/// Preserve UTF-8 ranges and inherited formatting across insertions/replacements.
pub fn replace_story_text(
    text: &mut String,
    runs: &mut Vec<TextRun>,
    range: std::ops::Range<usize>,
    replacement: &str,
) {
    let old = &text[range.clone()];
    let mut prefix = 0;
    for (a, b) in old.chars().zip(replacement.chars()) {
        if a != b {
            break;
        }
        prefix += a.len_utf8();
    }
    let mut suffix = 0;
    for (a, b) in old[prefix..]
        .chars()
        .rev()
        .zip(replacement[prefix..].chars().rev())
    {
        if a != b {
            break;
        }
        suffix += a.len_utf8();
    }
    let start = range.start + prefix;
    let end = range.end - suffix;
    let inserted = replacement.len() - prefix - suffix;
    let delta = inserted as isize - (end - start) as isize;
    let inherited = runs
        .iter()
        .rev()
        .find(|r| r.start <= start && start < r.end)
        .or_else(|| {
            runs.iter()
                .rev()
                .find(|r| r.start < start && start <= r.end)
        })
        .cloned();
    let old_runs = std::mem::take(runs);
    for run in old_runs {
        if run.start < start {
            let mut left = run.clone();
            left.end = left.end.min(start);
            if left.start < left.end {
                runs.push(left);
            }
        }
        if run.end > end {
            let mut right = run;
            right.start = right.start.max(end);
            right.start = (right.start as isize + delta) as usize;
            right.end = (right.end as isize + delta) as usize;
            if right.start < right.end {
                runs.push(right);
            }
        }
    }
    if inserted > 0 {
        if let Some(run) = inherited {
            apply_run(
                runs,
                TextRun {
                    start,
                    end: start + inserted,
                    ..run
                },
            );
        }
    }
    text.replace_range(range, replacement);
}

/// Validates the directed forest of text chains. Only a story root owns text.
pub fn validate_links(document: &Document) -> Result<(), String> {
    let objects: HashMap<u64, &Object> = document
        .pages
        .iter()
        .flat_map(|p| &p.objects)
        .map(|o| (o.id, o))
        .collect();
    let mut incoming = HashSet::new();
    let mut completed = HashSet::new();
    for object in objects.values() {
        if let ObjectKind::Text {
            next_frame: Some(next),
            ..
        } = object.kind
        {
            if !matches!(
                objects.get(&next).map(|o| &o.kind),
                Some(ObjectKind::Text { .. })
            ) {
                return Err("A text frame links to a missing or non-text frame".into());
            }
            if !incoming.insert(next) {
                return Err("A text frame cannot have multiple incoming links".into());
            }
        }
    }
    for object in objects.values() {
        if let ObjectKind::Text { text, runs, .. } = &object.kind {
            if incoming.contains(&object.id) && (!text.is_empty() || !runs.is_empty()) {
                return Err("Linked continuation frames must store text in the story root".into());
            }
            for run in runs {
                if run.start >= run.end
                    || run.end > text.len()
                    || !text.is_char_boundary(run.start)
                    || !text.is_char_boundary(run.end)
                    || run
                        .size
                        .is_some_and(|size| !size.is_finite() || size <= 0. || size > 200.)
                {
                    return Err("Text styling has invalid ranges or sizes".into());
                }
            }
            let mut visited = HashSet::new();
            let mut current = object.id;
            loop {
                if completed.contains(&current) {
                    break;
                }
                if !visited.insert(current) {
                    return Err("Text frame links cannot contain a cycle".into());
                }
                match objects.get(&current).map(|o| &o.kind) {
                    Some(ObjectKind::Text {
                        next_frame: Some(next),
                        ..
                    }) => current = *next,
                    _ => break,
                }
            }
            completed.extend(visited);
        }
    }
    Ok(())
}

pub fn layout_document(document: &Document) -> HashMap<u64, FrameLayout> {
    let _ = crate::fonts::register_document(document);
    let frames: HashMap<u64, &Object> = document
        .pages
        .iter()
        .flat_map(|p| &p.objects)
        .filter(|o| matches!(o.kind, ObjectKind::Text { .. }))
        .map(|o| (o.id, o))
        .collect();
    let incoming: HashSet<u64> = frames
        .values()
        .filter_map(|o| match o.kind {
            ObjectKind::Text { next_frame, .. } => next_frame,
            _ => None,
        })
        .collect();
    let mut result = HashMap::new();
    for root in frames.values().filter(|o| !incoming.contains(&o.id)) {
        let ObjectKind::Text { text, runs, .. } = &root.kind else {
            continue;
        };
        let mut id = root.id;
        let mut cursor = 0;
        let mut visited = HashSet::new();
        while let Some(frame) = frames.get(&id) {
            if !visited.insert(id) {
                break;
            }
            let ObjectKind::Text {
                size,
                font,
                alignment,
                vertical_alignment,
                next_frame,
                underline,
                ..
            } = frame.kind
            else {
                break;
            };
            let mut layout = layout_rich_frame_aligned(
                text,
                cursor,
                TextStyle {
                    font,
                    size,
                    underline,
                },
                runs,
                alignment,
                vertical_alignment,
                frame.width,
                frame.height,
            );
            layout.story_id = root.id;
            cursor = layout.end;
            layout.overflow &= next_frame.is_none();
            result.insert(id, layout);
            match next_frame {
                Some(next) => id = next,
                None => break,
            }
        }
    }
    result
}
fn object_mut(document: &mut Document, id: u64) -> Option<&mut Object> {
    document
        .pages
        .iter_mut()
        .flat_map(|p| &mut p.objects)
        .find(|o| o.id == id)
}
/// Append a root story (and its continuation frames) to an existing tail.
/// This is transactional: invalid links leave the document untouched.
pub fn link_frames(document: &mut Document, source: u64, target: u64) -> Result<(), String> {
    validate_links(document)?;
    let layouts = layout_document(document);
    let source_root = layouts
        .get(&source)
        .ok_or("Choose a source text frame")?
        .story_id;
    let target_layout = layouts.get(&target).ok_or("Choose a target text frame")?;
    if target_layout.story_id != target {
        return Err("The target already belongs to a text story".into());
    }
    if source_root == target {
        return Err("Text frame links cannot contain a cycle".into());
    }
    let mut updated = document.clone();
    let source_object = object_mut(&mut updated, source).unwrap();
    let ObjectKind::Text { next_frame, .. } = &mut source_object.kind else {
        unreachable!()
    };
    if next_frame.is_some() {
        return Err("Unlink the source's next frame first".into());
    }
    *next_frame = Some(target);
    let ObjectKind::Text {
        text: target_text,
        runs: target_runs,
        ..
    } = &mut object_mut(&mut updated, target).unwrap().kind
    else {
        unreachable!()
    };
    let tail = std::mem::take(target_text);
    let tail_runs = std::mem::take(target_runs);
    let ObjectKind::Text { text, runs, .. } =
        &mut object_mut(&mut updated, source_root).unwrap().kind
    else {
        unreachable!()
    };
    if !text.is_empty() && !tail.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let offset = text.len();
    text.push_str(&tail);
    runs.extend(tail_runs.into_iter().map(|run| TextRun {
        start: run.start + offset,
        end: run.end + offset,
        ..run
    }));
    validate_links(&updated)?;
    *document = updated;
    Ok(())
}
/// Detach the chain after this frame, splitting text at its current flow boundary.
pub fn unlink_after(document: &mut Document, source: u64) -> Result<(), String> {
    validate_links(document)?;
    let layouts = layout_document(document);
    let layout = layouts.get(&source).ok_or("Choose a text frame")?;
    let root = layout.story_id;
    let next = match object_mut(document, source).map(|o| &mut o.kind) {
        Some(ObjectKind::Text { next_frame, .. }) => {
            next_frame.take().ok_or("This frame has no next frame")?
        }
        _ => return Err("Choose a text frame".into()),
    };
    let boundary = layouts[&next].start;
    let ObjectKind::Text { text, runs, .. } = &mut object_mut(document, root).unwrap().kind else {
        unreachable!()
    };
    let tail_runs = slice_runs(runs, boundary, text.len());
    *runs = slice_runs(runs, 0, boundary);
    let tail = text.split_off(boundary);
    let ObjectKind::Text { text, runs, .. } = &mut object_mut(document, next).unwrap().kind else {
        unreachable!()
    };
    *text = tail;
    *runs = tail_runs;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn add_frame(
        doc: &mut Document,
        page: usize,
        text: &str,
        width: f32,
        lines: usize,
        font: TextFont,
    ) -> u64 {
        let id = doc.id();
        doc.pages[page].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 10.,
            y: 10.,
            width,
            height: line_height(12.) * lines as f32 + 0.001,
            kind: ObjectKind::Text {
                text: text.into(),
                size: 12.,
                color: [0; 3],
                font,
                alignment: TextAlign::Left,
                vertical_alignment: VerticalAlign::default(),
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        id
    }
    #[test]
    fn shaped_wraps_and_linked_flow_never_split_combining_or_emoji_graphemes() {
        let text = "a\u{301}👩‍👩‍👧‍👦z";
        let boundaries: HashSet<_> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let mut document = Document::default();
        let head = add_frame(&mut document, 0, text, 1., 1, TextFont::Sans);
        let second = add_frame(&mut document, 1, "", 1., 1, TextFont::Sans);
        let third = add_frame(&mut document, 2, "", 1., 1, TextFont::Sans);
        link_frames(&mut document, head, second).unwrap();
        link_frames(&mut document, second, third).unwrap();
        let layouts = layout_document(&document);
        assert_eq!(layouts[&head].end, "a\u{301}".len());
        assert_eq!(layouts[&second].end, "a\u{301}👩‍👩‍👧‍👦".len());
        assert_eq!(layouts[&third].end, text.len());
        for frame in layouts.values() {
            for line in &frame.lines {
                assert!(boundaries.contains(&line.start));
                assert!(boundaries.contains(&line.end));
            }
        }
    }

    #[test]
    fn bidi_orders_styled_spans_visually_without_reversing_story_ranges() {
        let text = "אבג דהו";
        let base = TextStyle {
            font: TextFont::Sans,
            size: 20.,
            underline: false,
        };
        let runs = vec![TextRun {
            start: 0,
            end: 6,
            font: Some(TextFont::SansBold),
            size: None,
            underline: None,
        }];
        let frame = layout_rich_frame(text, 0, base, &runs, TextAlign::Left, 100., 100.);
        assert_eq!(frame.lines.len(), 1);
        let line = &frame.lines[0];
        assert_eq!(line.text, text);
        assert_eq!(line.spans[0].start, 6);
        assert_eq!(line.spans[0].font, TextFont::Sans);
        assert_eq!(line.spans[1].start, 0);
        assert_eq!(line.spans[1].font, TextFont::SansBold);
        assert!(line.spans[0].x < line.spans[1].x);
        assert!(
            line.spans[1].glyphs.first().unwrap().cluster_start
                > line.spans[1].glyphs.last().unwrap().cluster_start
        );
        for span in &line.spans {
            for glyph in &span.glyphs {
                assert!(span.text.is_char_boundary(glyph.cluster_start));
                assert!(span.text.is_char_boundary(glyph.cluster_end));
            }
        }
        assert!(
            (line.width - line.spans.iter().map(|span| span.width).sum::<f32>()).abs() < 0.0001
        );
    }

    #[test]
    fn proportional_metrics_alignment_and_whitespace() {
        assert!(
            text_width("WWW", TextFont::Sans, 12.) > text_width("iii", TextFont::Sans, 12.) * 2.
        );
        assert_eq!(
            text_width("WWW", TextFont::Mono, 12.),
            text_width("iii", TextFont::Mono, 12.)
        );
        let text = "one  two\nthree";
        let frame = layout_frame(text, TextFont::Sans, TextAlign::Right, 12., 50., 50.);
        assert_eq!(frame.lines[0].text, "one  two");
        assert_eq!(frame.lines[0].end, 9);
        assert_eq!(frame.lines[1].start, 9);
        assert!((frame.lines[0].x + frame.lines[0].width - 50.).abs() < 0.001);
        assert_eq!(frame.end, text.len());
        assert!(!frame.overflow);
    }
    #[test]
    fn wraps_at_words_and_never_discards_utf8_or_spaces() {
        let text = "the  quick 🦊 jumps\r\nnew line";
        let mut cursor = 0;
        while cursor < text.len() {
            let frame = layout_frame(
                &text[cursor..],
                TextFont::Sans,
                TextAlign::Left,
                12.,
                14.,
                line_height(12.) + 0.001,
            );
            assert!(frame.end > 0);
            assert!(text.is_char_boundary(cursor + frame.end));
            cursor += frame.end;
        }
        assert_eq!(cursor, text.len());
        let frame = layout_frame(
            "word other",
            TextFont::Mono,
            TextAlign::Left,
            12.,
            text_width("word ot", TextFont::Mono, 12.),
            50.,
        );
        assert_eq!(frame.lines[0].text, "word ");
        assert_eq!(frame.lines[1].text, "other");
    }
    #[test]
    fn chains_across_pages_use_each_frames_typography_and_unlink_preserves_story() {
        let mut doc = Document::default();
        let text = "A long linked story with spaces and multiple lines continues here.";
        let first = add_frame(&mut doc, 0, text, 20., 1, TextFont::Mono);
        let second = add_frame(&mut doc, 1, "A second story.", 30., 2, TextFont::Sans);
        let third = add_frame(&mut doc, 2, "", 70., 8, TextFont::SansBold);
        link_frames(&mut doc, first, second).unwrap();
        link_frames(&mut doc, second, third).unwrap();
        doc.validate().unwrap();
        let layouts = layout_document(&doc);
        assert_eq!(layouts[&first].end, layouts[&second].start);
        assert_eq!(layouts[&second].end, layouts[&third].start);
        assert_eq!(layouts[&third].story_id, first);
        assert!(!layouts[&third].overflow);
        let before = match &object_mut(&mut doc, first).unwrap().kind {
            ObjectKind::Text { text, .. } => text.clone(),
            _ => unreachable!(),
        };
        let split = layouts[&second].start;
        unlink_after(&mut doc, first).unwrap();
        doc.validate().unwrap();
        let ObjectKind::Text { text: head, .. } = &object_mut(&mut doc, first).unwrap().kind else {
            unreachable!()
        };
        assert_eq!(head, &before[..split]);
        let ObjectKind::Text { text: tail, .. } = &object_mut(&mut doc, second).unwrap().kind
        else {
            unreachable!()
        };
        assert_eq!(tail, &before[split..]);
        assert_eq!(layout_document(&doc)[&third].story_id, second);
    }
    #[test]
    fn rejects_invalid_links_without_mutating_the_document() {
        let mut doc = Document::default();
        let first = add_frame(&mut doc, 0, "first", 20., 1, TextFont::Mono);
        let second = add_frame(&mut doc, 0, "second", 20., 1, TextFont::Mono);
        link_frames(&mut doc, first, second).unwrap();
        let saved = doc.clone();
        assert!(link_frames(&mut doc, second, first).is_err());
        assert_eq!(doc, saved);
        assert!(link_frames(&mut doc, first, 99999).is_err());
        assert_eq!(doc, saved);
        let ObjectKind::Text { next_frame, .. } = &mut object_mut(&mut doc, second).unwrap().kind
        else {
            unreachable!()
        };
        *next_frame = Some(first);
        assert!(doc.validate().is_err());
    }
    #[test]
    fn legacy_text_defaults_and_font_metadata_are_portable() {
        let legacy = serde_json::json!({"Text":{"text":"legacy", "size":12., "color":[0,0,0]}});
        let kind: ObjectKind = serde_json::from_value(legacy).unwrap();
        let ObjectKind::Text {
            font,
            alignment,
            next_frame,
            ..
        } = kind
        else {
            unreachable!()
        };
        assert_eq!(font, TextFont::Mono);
        assert_eq!(alignment, TextAlign::Left);
        assert_eq!(next_frame, None);
        for font in TextFont::ALL {
            assert!(ascent(font, 12.) > 0.);
            assert!(!font.pdf_name().is_empty());
        }
    }
    #[test]
    fn tab_expansion_preserves_story_byte_ranges_and_font_metrics() {
        for font in TextFont::ALL {
            let frame = layout_frame("a\tb", font, TextAlign::Center, 12., 50., 50.);
            assert_eq!(frame.lines[0].text, "a    b");
            assert_eq!(frame.lines[0].end, 3);
            assert!((frame.lines[0].width - text_width("a    b", font, 12.)).abs() < 0.001);
            assert!((text_width("\t", font, 12.) - text_width("    ", font, 12.)).abs() < 0.001);
            let bytes = font.bytes();
            let parsed = face(&bytes);
            for c in ' '..='~' {
                assert!(
                    parsed.glyph_index(c).is_some(),
                    "{} missing {c}",
                    font.label()
                );
            }
        }
    }
    #[test]
    fn linked_stories_roundtrip_with_identical_layout_and_font_choices() {
        let mut doc = Document::default();
        let first = add_frame(
            &mut doc,
            0,
            "A linked story\nwith a tab\tand overflow.",
            30.,
            1,
            TextFont::Sans,
        );
        let second = add_frame(&mut doc, 1, "Tail content", 50., 8, TextFont::SansBold);
        link_frames(&mut doc, first, second).unwrap();
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(layout_document(&restored), layout_document(&doc));
        assert_eq!(restored, doc);
    }
    #[test]
    fn text_rotation_roundtrips_and_legacy_defaults_and_validation() {
        let legacy = serde_json::json!({"Text":{"text":"legacy", "size":12., "color":[0,0,0]}});
        let ObjectKind::Text { rotation, .. } =
            serde_json::from_value::<ObjectKind>(legacy).unwrap()
        else {
            panic!()
        };
        assert_eq!(rotation, 0.);
        let mut doc = Document::default();
        let id = add_frame(&mut doc, 0, "Caption", 40., 3, TextFont::Sans);
        if let ObjectKind::Text { rotation, .. } = &mut object_mut(&mut doc, id).unwrap().kind {
            *rotation = 37.;
        }
        let layout = layout_document(&doc);
        let geometry = text_geometry(object_mut(&mut doc, id).unwrap()).unwrap();
        let point = [11., 4.];
        let roundtrip = geometry.local(geometry.world(point));
        assert!((point[0] - roundtrip[0]).abs() < 0.001 && (point[1] - roundtrip[1]).abs() < 0.001);
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(restored, doc);
        assert_eq!(layout_document(&restored), layout);
        if let ObjectKind::Text { rotation, .. } = &mut object_mut(&mut doc, id).unwrap().kind {
            *rotation = f32::NAN;
        }
        assert!(doc.validate().is_err());
    }
    #[test]
    fn mixed_ranges_wrap_flow_and_roundtrip_without_overwriting_frame_defaults() {
        let mut doc = Document::default();
        let text = "small BIG words continue in a second frame";
        let first = add_frame(&mut doc, 0, text, 24., 1, TextFont::Mono);
        let second = add_frame(&mut doc, 1, "", 60., 12, TextFont::Sans);
        if let ObjectKind::Text { runs, .. } = &mut object_mut(&mut doc, first).unwrap().kind {
            runs.push(TextRun {
                start: 6,
                end: 9,
                font: Some(TextFont::SansBoldItalic),
                size: Some(24.),
                underline: Some(true),
            });
        }
        link_frames(&mut doc, first, second).unwrap();
        let layouts = layout_document(&doc);
        assert_eq!(layouts[&first].end, layouts[&second].start);
        let spans = layouts[&second]
            .lines
            .iter()
            .flat_map(|line| &line.spans)
            .collect::<Vec<_>>();
        assert!(spans.iter().any(|span| span.text == "BIG"
            && span.font == TextFont::SansBoldItalic
            && span.size == 24.
            && span.underline));
        assert!(spans
            .iter()
            .any(|span| span.font == TextFont::Sans && !span.underline));
        assert!(layouts[&second]
            .lines
            .iter()
            .any(|line| line.height >= line_height(24.)));
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(layout_document(&restored), layouts);
        let root_runs = match &object_mut(&mut doc, first).unwrap().kind {
            ObjectKind::Text { runs, .. } => runs.clone(),
            _ => unreachable!(),
        };
        let split = layouts[&second].start;
        unlink_after(&mut doc, first).unwrap();
        doc.validate().unwrap();
        let ObjectKind::Text { runs, .. } = &object_mut(&mut doc, second).unwrap().kind else {
            panic!()
        };
        assert_eq!(*runs, slice_runs(&root_runs, split, text.len()));
    }
    #[test]
    fn style_edits_split_ranges_and_preserve_utf8_when_text_changes() {
        let mut text = "aa café zz".to_string();
        let mut runs = vec![TextRun {
            start: 3,
            end: 8,
            font: Some(TextFont::SansBold),
            size: None,
            underline: Some(true),
        }];
        replace_story_text(&mut text, &mut runs, 0..2, "A");
        assert_eq!(text, "A café zz");
        assert_eq!((runs[0].start, runs[0].end), (2, 7));
        replace_story_text(&mut text, &mut runs, 7..7, "!");
        assert_eq!(text, "A café! zz");
        assert_eq!(runs[0].end, 8);
        apply_run(
            &mut runs,
            TextRun {
                start: 2,
                end: 5,
                size: Some(20.),
                ..Default::default()
            },
        );
        let base = TextStyle {
            font: TextFont::Mono,
            size: 12.,
            underline: false,
        };
        assert_eq!(style_at(base, &runs, 3).size, 20.);
        assert_eq!(style_at(base, &runs, 6).size, 12.);
        assert!(style_at(base, &runs, 6).underline);
        replace_story_text(&mut text, &mut runs, 2..8, "");
        assert!(runs.is_empty());
        assert_eq!(text, "A  zz");
    }
    #[test]
    fn nonempty_text_that_cannot_fit_has_a_visual_only_size_hint() {
        let layout = layout_rich_frame(
            "too big",
            0,
            TextStyle {
                font: TextFont::Sans,
                size: 100.,
                underline: false,
            },
            &[],
            TextAlign::Left,
            20.,
            3.,
        );
        assert!(layout.lines.is_empty());
        assert!(layout.overflow);
        assert_eq!(empty_frame_hint(&layout, 7), Some("Text too large"));
        assert_eq!(
            empty_frame_hint(&FrameLayout::default(), 0),
            Some("Click to add text")
        );
        assert_eq!(
            empty_frame_hint(
                &FrameLayout {
                    start: 7,
                    ..Default::default()
                },
                7
            ),
            None
        );
    }
    #[test]
    fn invalid_style_ranges_and_missing_range_fonts_are_rejected() {
        let mut doc = Document::default();
        let id = add_frame(&mut doc, 0, "café", 40., 3, TextFont::Sans);
        if let ObjectKind::Text { runs, .. } = &mut object_mut(&mut doc, id).unwrap().kind {
            runs.push(TextRun {
                start: 4,
                end: 5,
                underline: Some(true),
                ..Default::default()
            });
        }
        assert!(doc.validate().is_err());
        if let ObjectKind::Text { runs, .. } = &mut object_mut(&mut doc, id).unwrap().kind {
            *runs = vec![TextRun {
                start: 0,
                end: 5,
                font: Some(TextFont::System(999)),
                ..Default::default()
            }];
        }
        assert!(doc.validate().is_err());
    }
}
