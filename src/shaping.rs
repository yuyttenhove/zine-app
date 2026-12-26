//! Shared OpenType shaping and Unicode visual ordering. Positions are millimeters.
use crate::model::TextFont;
use std::ops::Range;
use unicode_script::{Script, UnicodeScript};

#[derive(Clone, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u16,
    /// UTF-8 byte range in the displayed span, shared by every glyph in a cluster.
    pub cluster_start: usize,
    pub cluster_end: usize,
    pub x: f32,
    /// Positive upwards from the baseline.
    pub y: f32,
    pub advance: f32,
}

/// Visual runs for a line, keeping its containing paragraph's base direction.
/// The result is ordered left to right and ranges remain logical UTF-8 offsets.
pub(crate) fn visual_runs(text: &str, range: Range<usize>) -> Vec<(Range<usize>, bool)> {
    if range.is_empty() {
        return Vec::new();
    }
    let paragraph_start = text[..range.start].rfind(['\r', '\n']).map_or(0, |i| i + 1);
    let paragraph_end = text[range.end..]
        .find(['\r', '\n'])
        .map_or(text.len(), |i| range.end + i);
    let paragraph = &text[paragraph_start..paragraph_end];
    let bidi = unicode_bidi::BidiInfo::new(paragraph, None);
    let Some(info) = bidi.paragraphs.first() else {
        return Vec::new();
    };
    let (levels, runs) = bidi.visual_runs(
        info,
        range.start - paragraph_start..range.end - paragraph_start,
    );
    runs.into_iter()
        .map(|run| {
            let rtl = levels[run.start].is_rtl();
            (run.start + paragraph_start..run.end + paragraph_start, rtl)
        })
        .collect()
}

/// Whether the first paragraph has a right-to-left base direction. Embedded
/// Latin or numeric runs may still be left to right inside such a paragraph.
pub fn is_rtl(text: &str) -> bool {
    unicode_bidi::BidiInfo::new(text, None)
        .paragraphs
        .first()
        .is_some_and(|paragraph| paragraph.level.is_rtl())
}

fn strong_script(script: Script) -> bool {
    !matches!(script, Script::Common | Script::Inherited | Script::Unknown)
}

/// Shape a run whose bidirectional level has already been resolved. Script changes
/// are shaped separately; common punctuation and inherited marks follow their base.
pub fn shape_direction(text: &str, font: TextFont, size: f32, rtl: bool) -> Vec<ShapedGlyph> {
    shape_with_context(text, font, size, rtl, "", "")
}

/// Keep contextual joining across style boundaries without painting neighboring
/// text. Context should stay within the same line/paragraph.
pub fn shape_with_context(
    text: &str,
    font: TextFont,
    size: f32,
    rtl: bool,
    before: &str,
    after: &str,
) -> Vec<ShapedGlyph> {
    if text.is_empty() || !size.is_finite() || size <= 0. {
        return Vec::new();
    }
    let bytes = font.bytes();
    let Some(face) = rustybuzz::Face::from_slice(&bytes, 0) else {
        return Vec::new();
    };
    shape_face(text, &face, size, rtl, before, after)
}

fn shape_face(
    text: &str,
    face: &rustybuzz::Face<'_>,
    size: f32,
    rtl: bool,
    before: &str,
    after: &str,
) -> Vec<ShapedGlyph> {
    let scale = size * 25.4 / 72. / face.units_per_em() as f32;
    let first_script = text.chars().map(|c| c.script()).find(|s| strong_script(*s));
    let mut current = first_script.unwrap_or(Script::Common);
    let mut start = 0;
    let mut script_runs = Vec::new();
    for (i, c) in text.char_indices() {
        let script = c.script();
        if strong_script(script) && script != current {
            if i > start {
                script_runs.push((start..i, current));
            }
            start = i;
            current = script;
        }
    }
    script_runs.push((start..text.len(), current));
    if rtl {
        script_runs.reverse();
    }
    let mut glyphs = Vec::new();
    let mut x = 0.;
    for (range, script) in script_runs {
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(&text[range.clone()]);
        buffer.set_pre_context(&format!("{before}{}", &text[..range.start]));
        buffer.set_post_context(&format!("{}{after}", &text[range.end..]));
        buffer.set_direction(if rtl {
            rustybuzz::Direction::RightToLeft
        } else {
            rustybuzz::Direction::LeftToRight
        });
        let tag = ttf_parser::Tag::from_bytes(script.short_name().as_bytes().try_into().unwrap());
        if let Some(script) = rustybuzz::Script::from_iso15924_tag(tag) {
            buffer.set_script(script);
        }
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(face, &[], buffer);
        let mut boundaries: Vec<_> = shaped
            .glyph_infos()
            .iter()
            .map(|info| info.cluster as usize)
            .collect();
        boundaries.push(range.len());
        boundaries.sort_unstable();
        boundaries.dedup();
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let cluster = info.cluster as usize;
            let end = boundaries[boundaries.partition_point(|at| *at <= cluster)];
            glyphs.push(ShapedGlyph {
                glyph_id: info.glyph_id as u16,
                cluster_start: range.start + cluster,
                cluster_end: range.start + end,
                x: x + pos.x_offset as f32 * scale,
                y: pos.y_offset as f32 * scale,
                advance: pos.x_advance as f32 * scale,
            });
            x += pos.x_advance as f32 * scale;
        }
    }
    glyphs
}

/// Shape logical text into visual glyph order. Cluster ranges refer to the exact
/// supplied string; callers expand tabs before shaping when desired.
pub fn shape_text(text: &str, font: TextFont, size: f32) -> Vec<ShapedGlyph> {
    let mut result = Vec::new();
    let mut x = 0.;
    let mut start = 0;
    for paragraph in text.split_inclusive(['\r', '\n']) {
        let visible = paragraph.trim_end_matches(['\r', '\n']);
        for (range, rtl) in visual_runs(text, start..start + visible.len()) {
            let mut glyphs = shape_direction(&text[range.clone()], font, size, rtl);
            let width: f32 = glyphs.iter().map(|g| g.advance).sum();
            for glyph in &mut glyphs {
                glyph.x += x;
                glyph.cluster_start += range.start;
                glyph.cluster_end += range.start;
            }
            result.extend(glyphs);
            x += width;
        }
        start += paragraph.len();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Add a synthetic standard ff ligature to a bundled test face, avoiding
    /// dependencies on fonts installed on the developer's desktop.
    fn ligature_test_font() -> Vec<u8> {
        let source = TextFont::Sans.bytes();
        let face = ttf_parser::Face::parse(&source, 0).unwrap();
        let f = face.glyph_index('f').unwrap().0;
        let replacement = face.glyph_index('W').unwrap().0;
        let mut gsub = Vec::new();
        let mut words = |values: &[u16]| {
            for value in values {
                gsub.extend(value.to_be_bytes());
            }
        };
        words(&[1, 0, 10, 30, 44]);
        // ScriptList: DFLT -> default LangSys -> feature zero.
        words(&[1, 0x4446, 0x4C54, 8, 4, 0, 0, 0xFFFF, 1, 0]);
        // FeatureList: liga -> lookup zero.
        words(&[1, 0x6C69, 0x6761, 8, 0, 1, 0]);
        // LookupList: type4 ligature lookup, format1, one ff rule.
        words(&[
            1,
            4,
            4,
            0,
            1,
            8,
            1,
            18,
            1,
            8,
            1,
            4,
            replacement,
            2,
            f,
            1,
            1,
            f,
        ]);
        let count = u16::from_be_bytes(source[4..6].try_into().unwrap()) as usize;
        let mut tables = Vec::new();
        for i in 0..count {
            let entry = &source[12 + i * 16..28 + i * 16];
            if &entry[..4] == b"GSUB" {
                continue;
            }
            let offset = u32::from_be_bytes(entry[8..12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(entry[12..16].try_into().unwrap()) as usize;
            tables.push((entry[..4].to_vec(), source[offset..offset + len].to_vec()));
        }
        tables.push((b"GSUB".to_vec(), gsub));
        tables.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = vec![0; 12 + tables.len() * 16];
        out[..4].copy_from_slice(&source[..4]);
        out[4..6].copy_from_slice(&(tables.len() as u16).to_be_bytes());
        for (i, (tag, data)) in tables.iter().enumerate() {
            let offset = out.len();
            let entry = &mut out[12 + i * 16..28 + i * 16];
            entry[..4].copy_from_slice(tag);
            entry[8..12].copy_from_slice(&(offset as u32).to_be_bytes());
            entry[12..16].copy_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend(data);
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        }
        out
    }

    #[test]
    fn shaping_joins_ligatures_and_keeps_combining_clusters() {
        let bytes = ligature_test_font();
        let face = rustybuzz::Face::from_slice(&bytes, 0).unwrap();
        let ligature = shape_face("ff", &face, 20., false, "", "");
        assert_eq!(ligature.len(), 1);
        assert_eq!(ligature[0].cluster_start, 0);
        assert_eq!(ligature[0].cluster_end, 2);
        let combining = shape_text("a\u{301}", TextFont::Sans, 20.);
        assert!(combining
            .iter()
            .all(|g| g.cluster_start == 0 && g.cluster_end == 3));
    }

    #[test]
    fn rtl_visual_order_retains_logical_clusters() {
        // Hebrew is covered by the bundled font; Arabic coverage depends on the
        // selected face and is exercised by the installed-font integration test.
        let text = "אבג";
        let glyphs = shape_text(text, TextFont::Sans, 20.);
        assert!(glyphs.first().unwrap().cluster_start > glyphs.last().unwrap().cluster_start);
        assert!(glyphs.iter().all(|g| g.glyph_id != 0));
        let mixed = "abc אבג 123";
        let runs = visual_runs(mixed, 0..mixed.len());
        assert!(runs.iter().any(|(_, rtl)| *rtl));
        assert!(runs.iter().any(|(_, rtl)| !rtl));
        let glyphs = shape_text(mixed, TextFont::Sans, 20.);
        assert!(glyphs.windows(2).all(|pair| pair[0].x <= pair[1].x));
    }

    #[test]
    fn continuation_lines_keep_paragraph_direction() {
        let text = "אבג\nabc";
        let runs = visual_runs(text, 7..10);
        assert!(runs.iter().all(|(_, rtl)| !rtl));
        let text = "אבג 123 456";
        let runs = visual_runs(text, 7..text.len());
        assert!(runs.iter().any(|(_, rtl)| !rtl));
    }
}
