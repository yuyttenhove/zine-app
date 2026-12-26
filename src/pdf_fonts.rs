//! Unicode CID fonts for shaped TrueType text in exported PDFs.
//!
//! CIDs identify both an outline and its source Unicode cluster: a contextual
//! glyph or ligature can therefore retain its text without pretending that a
//! glyph ID is a Unicode character. Logical line ActualText is emitted by the
//! page writer; ToUnicode remains useful to readers that ignore marked content.
use crate::{
    model::TextFont,
    typography::{FrameLayout, TextSpan},
};
use lopdf::{dictionary, Document as Pdf, Object, ObjectId, Stream};
use std::collections::{BTreeSet, HashMap, HashSet};

type GlyphKey = (u16, String);

pub struct GlyphFont {
    pub resource: String,
    pub object_id: ObjectId,
    cids: HashMap<GlyphKey, u16>,
}
impl GlyphFont {
    /// A two-byte Identity-H code for each glyph, in the span's visual order.
    pub fn encoded_glyphs(&self, span: &TextSpan) -> Result<Vec<[u8; 2]>, String> {
        keys(span)?
            .into_iter()
            .map(|key| {
                self.cids
                    .get(&key)
                    .map(|cid| cid.to_be_bytes())
                    .ok_or_else(|| "A shaped glyph was not included in its PDF font.".into())
            })
            .collect()
    }
}
fn resource(font: TextFont) -> String {
    match font {
        TextFont::Mono => "F1".into(),
        TextFont::Sans => "F2".into(),
        TextFont::SansBold => "F3".into(),
        TextFont::System(id) => format!("FS{id}"),
        _ => font.bundled_postscript().replace('-', ""),
    }
}
fn keys(span: &TextSpan) -> Result<Vec<GlyphKey>, String> {
    let mut seen = HashSet::new();
    span.glyphs
        .iter()
        .map(|glyph| {
            let cluster = span
                .text
                .get(glyph.cluster_start..glyph.cluster_end)
                .ok_or("A shaped glyph has an invalid Unicode cluster.")?;
            let text = if seen.insert((glyph.cluster_start, glyph.cluster_end)) {
                cluster
            } else {
                ""
            };
            Ok((glyph.glyph_id, text.into()))
        })
        .collect()
}
/// Embed only faces used by visible layout spans; full fonts preserve layout and
/// collections have already been extracted into licensed standalone faces.
pub fn embed_fonts(
    pdf: &mut Pdf,
    layouts: &HashMap<u64, FrameLayout>,
) -> Result<HashMap<TextFont, GlyphFont>, String> {
    let mut used: HashMap<TextFont, BTreeSet<GlyphKey>> = HashMap::new();
    for span in layouts
        .values()
        .flat_map(|frame| &frame.lines)
        .flat_map(|line| &line.spans)
    {
        used.entry(span.font).or_default().extend(keys(span)?);
    }
    let mut faces: Vec<_> = used.into_iter().collect();
    faces.sort_by_key(|(font, _)| resource(*font));
    faces
        .into_iter()
        .map(|(font, glyphs)| {
            let embedded = embed_face(pdf, font, glyphs)?;
            Ok((font, embedded))
        })
        .collect()
}
fn embed_face(
    pdf: &mut Pdf,
    font: TextFont,
    keys: BTreeSet<GlyphKey>,
) -> Result<GlyphFont, String> {
    if keys.len() > u16::MAX as usize {
        return Err("A PDF font exceeds the 65,535 distinct glyph-cluster limit.".into());
    }
    let data = font.bytes();
    let face = ttf_parser::Face::parse(&data, 0)
        .map_err(|error| format!("Cannot read selected print font: {error}"))?;
    if face.tables().glyf.is_none() {
        return Err("The selected print font does not use supported TrueType outlines.".into());
    }
    let em = face.units_per_em() as f32;
    let metric = |value: i16| Object::Real(value as f32 * 1000. / em);
    let name = font.pdf_name();
    let bbox = face.global_bounding_box();
    let font_file = pdf.add_object(Stream::new(
        dictionary! { "Length1" => data.len() as i64 },
        data.to_vec(),
    ));
    let descriptor = pdf.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => name.clone(),
        // Identity-H addresses glyphs outside a simple Latin encoding.
        "Flags" => 4 | if face.is_monospaced() { 1 } else { 0 } | if face.is_italic() { 64 } else { 0 },
        "FontBBox" => vec![metric(bbox.x_min), metric(bbox.y_min), metric(bbox.x_max), metric(bbox.y_max)],
        "ItalicAngle" => face.italic_angle(), "Ascent" => metric(face.ascender()), "Descent" => metric(face.descender()),
        "CapHeight" => metric(face.capital_height().unwrap_or(face.ascender())),
        "StemV" => 80, "MissingWidth" => 0, "FontFile2" => font_file
    });
    let mut cids = HashMap::new();
    let mut gids = vec![0, 0]; // CID 0 remains .notdef.
    let mut widths = Vec::new();
    let mut unicode = Vec::new();
    for (index, key) in keys.into_iter().enumerate() {
        let cid = (index + 1) as u16;
        let glyph = ttf_parser::GlyphId(key.0);
        if key.0 >= face.number_of_glyphs() {
            return Err("A shaped glyph is outside the embedded font's glyph set.".into());
        }
        gids.extend_from_slice(&key.0.to_be_bytes());
        widths.push(Object::Real(
            face.glyph_hor_advance(glyph).unwrap_or(0) as f32 * 1000. / em,
        ));
        if !key.1.is_empty() {
            unicode.push((cid, key.1.clone()));
        }
        cids.insert(key, cid);
    }
    let cid_map = pdf.add_object(Stream::new(lopdf::Dictionary::new(), gids));
    let unicode_map = pdf.add_object(Stream::new(
        lopdf::Dictionary::new(),
        to_unicode(&unicode).into_bytes(),
    ));
    let descendant = pdf.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name.clone(),
        "CIDSystemInfo" => dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 },
        "FontDescriptor" => descriptor, "CIDToGIDMap" => cid_map, "DW" => 0,
        "W" => vec![Object::Integer(1), Object::Array(widths)]
    });
    let object_id = pdf.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name,
        "Encoding" => "Identity-H", "DescendantFonts" => vec![Object::Reference(descendant)], "ToUnicode" => unicode_map
    });
    Ok(GlyphFont {
        resource: resource(font),
        object_id,
        cids,
    })
}
fn to_unicode(mappings: &[(u16, String)]) -> String {
    use std::fmt::Write;
    let mut map = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /ZineUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    for chunk in mappings.chunks(100) {
        writeln!(map, "{} beginbfchar", chunk.len()).unwrap();
        for (cid, text) in chunk {
            write!(map, "<{cid:04X}> <").unwrap();
            for unit in text.encode_utf16() {
                write!(map, "{unit:04X}").unwrap();
            }
            map.push_str(">\n");
        }
        map.push_str("endbfchar\n");
    }
    map.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shaped_span() -> TextSpan {
        let bytes = TextFont::Sans.bytes();
        let face = ttf_parser::Face::parse(&bytes, 0).unwrap();
        let glyph = |character, start, end| crate::shaping::ShapedGlyph {
            glyph_id: face
                .glyph_index(character)
                .unwrap_or(ttf_parser::GlyphId(0))
                .0,
            cluster_start: start,
            cluster_end: end,
            x: 0.,
            y: 0.,
            advance: 1.,
        };
        TextSpan {
            rtl: false,
            text: "ffié😀".into(),
            font: TextFont::Sans,
            size: 12.,
            underline: false,
            x: 0.,
            width: 4.,
            start: 0,
            end: 9,
            // Two outlines share the same source cluster: only its first glyph
            // receives the source text in ToUnicode.
            glyphs: vec![
                glyph('f', 0, 3),
                glyph('i', 0, 3),
                glyph('é', 3, 5),
                glyph('😀', 5, 9),
            ],
        }
    }
    #[test]
    fn cid_font_keeps_glyph_ids_widths_and_unicode_clusters_distinct() {
        let span = shaped_span();
        let mut pdf = Pdf::with_version("1.6");
        let embedded = embed_face(
            &mut pdf,
            span.font,
            keys(&span).unwrap().into_iter().collect(),
        )
        .unwrap();
        assert_eq!(embedded.resource, "F2");
        let codes = embedded.encoded_glyphs(&span).unwrap();
        assert_eq!(codes.len(), span.glyphs.len());
        let font = pdf.get_dictionary(embedded.object_id).unwrap();
        assert_eq!(font.get(b"Subtype").unwrap().as_name().unwrap(), b"Type0");
        let descendant = font.get(b"DescendantFonts").unwrap().as_array().unwrap()[0]
            .as_reference()
            .unwrap();
        let descendant = pdf.get_dictionary(descendant).unwrap();
        let gid_map = pdf
            .get_object(
                descendant
                    .get(b"CIDToGIDMap")
                    .unwrap()
                    .as_reference()
                    .unwrap(),
            )
            .unwrap()
            .as_stream()
            .unwrap()
            .get_plain_content()
            .unwrap();
        for (code, glyph) in codes.iter().zip(&span.glyphs) {
            let cid = u16::from_be_bytes(*code) as usize;
            assert_eq!(
                u16::from_be_bytes(gid_map[cid * 2..cid * 2 + 2].try_into().unwrap()),
                glyph.glyph_id
            );
        }
        let unicode = pdf
            .get_object(font.get(b"ToUnicode").unwrap().as_reference().unwrap())
            .unwrap()
            .as_stream()
            .unwrap()
            .get_plain_content()
            .unwrap();
        let unicode = String::from_utf8(unicode).unwrap();
        assert!(unicode.contains("006600660069"));
        assert!(unicode.contains("00E9"));
        assert!(unicode.contains("D83DDE00"));
        assert_eq!(unicode.matches("006600660069").count(), 1);
        let repeated = codes[1];
        assert!(!unicode.contains(&format!("<{:04X}> <", u16::from_be_bytes(repeated))));
    }
    #[test]
    fn a_reused_outline_has_distinct_cids_for_distinct_source_clusters() {
        let mut span = shaped_span();
        span.text = "fi".into();
        span.glyphs.truncate(2);
        span.glyphs[0].cluster_start = 0;
        span.glyphs[0].cluster_end = 1;
        span.glyphs[1].glyph_id = span.glyphs[0].glyph_id;
        span.glyphs[1].cluster_start = 1;
        span.glyphs[1].cluster_end = 2;
        let mut pdf = Pdf::with_version("1.6");
        let embedded = embed_face(
            &mut pdf,
            span.font,
            keys(&span).unwrap().into_iter().collect(),
        )
        .unwrap();
        let codes = embedded.encoded_glyphs(&span).unwrap();
        assert_ne!(codes[0], codes[1]);
        span.glyphs[0].cluster_end = 99;
        assert!(embedded.encoded_glyphs(&span).is_err());
    }
    #[test]
    fn collects_every_visible_shaped_face_under_stable_resource_names() {
        let layouts = HashMap::from([
            (
                1,
                crate::typography::layout_frame(
                    "café Кириллица",
                    TextFont::Sans,
                    crate::model::TextAlign::Left,
                    12.,
                    100.,
                    40.,
                ),
            ),
            (
                2,
                crate::typography::layout_frame(
                    "another face",
                    TextFont::MonoItalic,
                    crate::model::TextAlign::Left,
                    12.,
                    100.,
                    40.,
                ),
            ),
        ]);
        let mut pdf = Pdf::with_version("1.6");
        let fonts = embed_fonts(&mut pdf, &layouts).unwrap();
        assert_eq!(fonts.len(), 2);
        assert_eq!(fonts[&TextFont::Sans].resource, "F2");
        assert_eq!(
            fonts[&TextFont::MonoItalic].resource,
            "LiberationMonoItalic"
        );
        for span in layouts
            .values()
            .flat_map(|frame| &frame.lines)
            .flat_map(|line| &line.spans)
        {
            assert_eq!(
                fonts[&span.font].encoded_glyphs(span).unwrap().len(),
                span.glyphs.len()
            );
        }
    }
    #[test]
    fn unicode_cmap_encodes_clusters_and_surrogate_pairs_in_bounded_blocks() {
        let mut mappings: Vec<_> = (1..=201).map(|cid| (cid, "fi".into())).collect();
        mappings[0].1 = "é😀".into();
        let map = to_unicode(&mappings);
        assert!(map.contains("<0001> <00E9D83DDE00>"));
        assert!(map.contains("<0002> <00660069>"));
        assert_eq!(map.matches("100 beginbfchar").count(), 2);
        assert_eq!(map.matches("1 beginbfchar").count(), 1);
    }
}
