//! PDF/X-4 construction and a deliberately bounded audit of Zine's generated subset.
//! Passing these checks is not independent ISO certification; see docs/pdfx.md.
use chrono::{SecondsFormat, Utc};
use lopdf::{content::Content, Dictionary, Document as Pdf, Object, Stream};
use quick_xml::{events::Event, name::ResolveResult, reader::NsReader};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

const PDFX: &str = "http://www.npes.org/pdfx/ns/id/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const MM: &str = "http://ns.adobe.com/xap/1.0/mm/";
const PDF_NS: &str = "http://ns.adobe.com/pdf/1.3/";
const DC: &str = "http://purl.org/dc/elements/1.1/";

pub(crate) struct Metadata {
    pub packet: Vec<u8>,
    pub date: String,
    pub document_id: [u8; 16],
}
fn xml(text: &str) -> Result<String, String> {
    if text.chars().any(|c| !matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')) {
        return Err("The document title contains characters unsupported by XML metadata.".into());
    }
    Ok(quick_xml::escape::escape(text).into_owned())
}
pub(crate) fn metadata(title: &str, producer: &str) -> Result<Metadata, String> {
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|e| format!("Cannot create PDF identifiers: {e}"))?;
    let doc = uuid::Builder::from_random_bytes(random[..16].try_into().unwrap()).into_uuid();
    let instance = uuid::Builder::from_random_bytes(random[16..].try_into().unwrap()).into_uuid();
    let now = Utc::now();
    let date = now.format("D:%Y%m%d%H%M%SZ").to_string();
    let iso = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let title = xml(if title.trim().is_empty() {
        "Untitled"
    } else {
        title
    })?;
    let producer = xml(producer)?;
    let packet = format!(r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfxid="{PDFX}" xmlns:xmp="{XMP}" xmlns:xmpMM="{MM}" xmlns:pdf="{PDF_NS}" xmlns:dc="{DC}">
<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>
<xmp:CreateDate>{iso}</xmp:CreateDate><xmp:ModifyDate>{iso}</xmp:ModifyDate><xmp:MetadataDate>{iso}</xmp:MetadataDate>
<xmp:CreatorTool>Zine</xmp:CreatorTool>
<xmpMM:DocumentID>uuid:{doc}</xmpMM:DocumentID><xmpMM:InstanceID>uuid:{instance}</xmpMM:InstanceID>
<xmpMM:VersionID>1</xmpMM:VersionID><xmpMM:RenditionClass>default</xmpMM:RenditionClass>
<pdf:Producer>{producer}</pdf:Producer><pdf:Trapped>False</pdf:Trapped>
<dc:format>application/pdf</dc:format><dc:title><rdf:Alt><rdf:li xml:lang="x-default">{title}</rdf:li></rdf:Alt></dc:title>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end="w"?>"#).into_bytes();
    Ok(Metadata {
        packet,
        date,
        document_id: *doc.as_bytes(),
    })
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}
#[derive(Debug, Serialize)]
pub struct Report {
    pub target: String,
    pub scope: String,
    pub passed: bool,
    pub independently_certified: bool,
    pub pages: usize,
    pub checks: Vec<Check>,
}
impl Report {
    fn add(&mut self, name: &str, result: Result<(), String>) {
        self.checks.push(Check {
            name: name.into(),
            passed: result.is_ok(),
            detail: result.err().unwrap_or_else(|| "Passed".into()),
        });
        self.passed = self.checks.iter().all(|c| c.passed);
    }
    pub fn ensure_passed(&self) -> Result<(), String> {
        if self.passed {
            Ok(())
        } else {
            Err(format!(
                "PDF/X-4 built-in checks failed: {}",
                self.checks
                    .iter()
                    .filter(|c| !c.passed)
                    .map(|c| format!("{}: {}", c.name, c.detail))
                    .collect::<Vec<_>>()
                    .join("; ")
            ))
        }
    }
}
fn require(condition: bool, message: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}
fn get<'a>(dict: &'a Dictionary, key: &[u8]) -> Result<&'a Object, String> {
    dict.get(key)
        .map_err(|e| format!("Missing {}: {e}", String::from_utf8_lossy(key)))
}
fn resolved<'a>(pdf: &'a Pdf, object: &'a Object) -> Result<&'a Object, String> {
    pdf.dereference(object)
        .map(|(_, o)| o)
        .map_err(|e| e.to_string())
}
fn dict<'a>(pdf: &'a Pdf, object: &'a Object) -> Result<&'a Dictionary, String> {
    resolved(pdf, object)?.as_dict().map_err(|e| e.to_string())
}
fn stream<'a>(pdf: &'a Pdf, object: &'a Object) -> Result<&'a Stream, String> {
    resolved(pdf, object)?
        .as_stream()
        .map_err(|e| e.to_string())
}
fn name(object: &Object, expected: &[u8]) -> bool {
    object.as_name().is_ok_and(|v| v == expected)
}
fn text(object: &Object) -> Result<String, String> {
    let bytes = object.as_str().map_err(|e| e.to_string())?;
    if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        require(bytes.len() % 2 == 0, "Invalid Unicode PDF string")?;
        String::from_utf16(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|e| e.to_string())
    } else {
        String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())
    }
}
type Properties = BTreeMap<(String, String), String>;
fn properties(bytes: &[u8]) -> Result<Properties, String> {
    let input = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let mut reader = NsReader::from_str(input);
    let mut stack: Vec<(String, String, String)> = Vec::new();
    let mut result = BTreeMap::new();
    loop {
        let (ns, event) = reader.read_resolved_event().map_err(|e| e.to_string())?;
        match event {
            Event::Start(element) => {
                let ns = match ns {
                    ResolveResult::Bound(ns) => String::from_utf8_lossy(ns.as_ref()).into_owned(),
                    _ => String::new(),
                };
                stack.push((
                    ns,
                    String::from_utf8_lossy(element.local_name().as_ref()).into_owned(),
                    String::new(),
                ));
                require(stack.len() <= 32, "Excessive metadata nesting")?;
            }
            Event::Text(value) => {
                if let Some((_, _, text)) = stack.last_mut() {
                    text.push_str(&value.decode().map_err(|e| e.to_string())?);
                }
            }
            Event::GeneralRef(reference) => {
                let value = reference.decode().map_err(|e| e.to_string())?;
                let entity = format!("&{value};");
                let value = quick_xml::escape::unescape(&entity).map_err(|e| e.to_string())?;
                if let Some((_, _, text)) = stack.last_mut() {
                    text.push_str(&value);
                }
            }
            Event::End(_) => {
                let (ns, local, value) = stack.pop().ok_or("Unbalanced metadata")?;
                if let Some((_, _, parent)) = stack.last_mut() {
                    parent.push_str(&value);
                }
                result.insert((ns, local), value.trim().into());
            }
            Event::DocType(_) => return Err("DTD metadata is outside the generated subset".into()),
            Event::Eof => {
                require(stack.is_empty(), "Incomplete metadata")?;
                break;
            }
            _ => {}
        }
    }
    Ok(result)
}
fn property<'a>(props: &'a Properties, namespace: &str, key: &str) -> Result<&'a str, String> {
    props
        .get(&(namespace.into(), key.into()))
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing XMP {key}"))
}
fn metadata_check(pdf: &Pdf) -> Result<(), String> {
    let catalog = pdf.catalog().map_err(|e| e.to_string())?;
    let metadata = stream(pdf, get(catalog, b"Metadata")?)?;
    require(
        name(get(&metadata.dict, b"Type")?, b"Metadata")
            && name(get(&metadata.dict, b"Subtype")?, b"XML"),
        "Expected catalog XML metadata",
    )?;
    require(
        !metadata.dict.has(b"Filter"),
        "PDF/X metadata must be unfiltered",
    )?;
    let props = properties(&metadata.content)?;
    require(
        property(&props, PDFX, "GTS_PDFXVersion")? == "PDF/X-4",
        "Wrong PDF/X identification",
    )?;
    require(
        property(&props, MM, "VersionID")? == "1"
            && property(&props, MM, "RenditionClass")? == "default",
        "Missing rendition/version identifiers",
    )?;
    let document_id = property(&props, MM, "DocumentID")?
        .strip_prefix("uuid:")
        .ok_or("Invalid DocumentID")?;
    let instance_id = property(&props, MM, "InstanceID")?
        .strip_prefix("uuid:")
        .ok_or("Invalid InstanceID")?;
    let document_id = uuid::Uuid::parse_str(document_id).map_err(|e| e.to_string())?;
    uuid::Uuid::parse_str(instance_id).map_err(|e| e.to_string())?;
    let ids = get(&pdf.trailer, b"ID")?
        .as_array()
        .map_err(|e| e.to_string())?;
    require(ids.len() == 2, "Expected two trailer IDs")?;
    require(
        ids[0].as_str().ok() == Some(document_id.as_bytes().as_slice())
            && ids[1].as_str().ok() == ids[0].as_str().ok(),
        "Initial trailer IDs must match and identify the XMP document",
    )?;
    let info = dict(pdf, get(&pdf.trailer, b"Info")?)?;
    for (key, ns, prop) in [
        (b"Title".as_slice(), DC, "title"),
        (b"Producer", PDF_NS, "Producer"),
        (b"Creator", XMP, "CreatorTool"),
        (b"GTS_PDFXVersion", PDFX, "GTS_PDFXVersion"),
    ] {
        require(
            text(get(info, key)?)?.trim() == property(&props, ns, prop)?,
            "Info and XMP properties differ",
        )?;
    }
    require(
        name(get(info, b"Trapped")?, b"False") && property(&props, PDF_NS, "Trapped")? == "False",
        "Missing explicit not-trapped declaration",
    )?;
    let created = chrono::DateTime::parse_from_rfc3339(property(&props, XMP, "CreateDate")?)
        .map_err(|e| e.to_string())?;
    for key in ["ModifyDate", "MetadataDate"] {
        require(
            property(&props, XMP, key)? == property(&props, XMP, "CreateDate")?,
            "Metadata dates differ",
        )?;
    }
    let expected_date = created.format("D:%Y%m%d%H%M%SZ").to_string();
    for key in [b"CreationDate".as_slice(), b"ModDate"] {
        require(
            text(get(info, key)?)? == expected_date,
            "Info and XMP dates differ",
        )?;
    }
    Ok(())
}
fn output_check(pdf: &Pdf) -> Result<(), String> {
    let catalog = pdf.catalog().map_err(|e| e.to_string())?;
    let intents = get(catalog, b"OutputIntents")?
        .as_array()
        .map_err(|e| e.to_string())?;
    require(intents.len() == 1, "Expected one embedded output intent")?;
    let intent = dict(pdf, &intents[0])?;
    require(
        name(get(intent, b"S")?, b"GTS_PDFX"),
        "Expected PDF/X output intent",
    )?;
    require(
        !text(get(intent, b"OutputConditionIdentifier")?)?
            .trim()
            .is_empty(),
        "Missing output condition",
    )?;
    let profile = stream(pdf, get(intent, b"DestOutputProfile")?)?;
    require(
        get(&profile.dict, b"N")?.as_i64().ok() == Some(4),
        "Expected CMYK output profile",
    )?;
    let bytes = profile.get_plain_content().map_err(|e| e.to_string())?;
    crate::color::validate_cmyk_profile(&bytes)?;
    require(
        matches!(bytes.get(8), Some(2 | 4)),
        "Only ICC v2/v4 supported in this PDF/X subset",
    )
}
fn page_box(pdf: &Pdf, page: &Dictionary, key: &[u8]) -> Result<[f32; 4], String> {
    let values = resolved(pdf, get(page, key)?)?
        .as_array()
        .map_err(|e| e.to_string())?;
    require(values.len() == 4, "Invalid page box")?;
    let mut result = [0.; 4];
    for (slot, value) in result.iter_mut().zip(values) {
        *slot = value.as_float().map_err(|e| e.to_string())?;
    }
    require(
        result.iter().all(|v| v.is_finite()) && result[2] > result[0] && result[3] > result[1],
        "Empty/nonfinite page box",
    )?;
    Ok(result)
}
fn page_check(pdf: &Pdf) -> Result<(), String> {
    require(!pdf.get_pages().is_empty(), "No pages")?;
    for page in pdf.get_pages().values() {
        let page = pdf.get_dictionary(*page).map_err(|e| e.to_string())?;
        let media = page_box(pdf, page, b"MediaBox")?;
        let bleed = page_box(pdf, page, b"BleedBox")?;
        let trim = page_box(pdf, page, b"TrimBox")?;
        require(!page.has(b"ArtBox"), "Both TrimBox and ArtBox specified")?;
        require(
            media.iter().all(|v| (0. ..=14_400.).contains(v)),
            "Page exceeds supported PDF 1.6 coordinate range",
        )?;
        for (outer, inner) in [(media, bleed), (bleed, trim)] {
            require(
                outer[0] <= inner[0]
                    && outer[1] <= inner[1]
                    && outer[2] >= inner[2]
                    && outer[3] >= inner[3],
                "Media/Bleed/Trim containment invalid",
            )?;
        }
        let group = dict(pdf, get(page, b"Group")?)?;
        require(
            name(get(group, b"S")?, b"Transparency") && name(get(group, b"CS")?, b"DeviceCMYK"),
            "Expected CMYK transparency blend space",
        )?;
    }
    Ok(())
}
fn forbidden(object: &Object, depth: usize) -> Result<(), String> {
    require(depth < 40, "Excessive object nesting")?;
    match object {
        Object::Dictionary(d) => {
            for key in [
                b"Encrypt".as_slice(),
                b"AcroForm",
                b"OpenAction",
                b"AA",
                b"AF",
                b"EmbeddedFiles",
                b"Annots",
                b"OPI",
                b"Alternates",
                b"TR",
                b"TR2",
                b"OCProperties",
                b"GTS_PDFXConformance",
            ] {
                require(
                    !d.has(key),
                    &format!(
                        "{} is outside generated PDF/X subset",
                        String::from_utf8_lossy(key)
                    ),
                )?;
            }
            for (_, value) in d {
                forbidden(value, depth + 1)?;
            }
        }
        Object::Stream(s) => {
            require(!s.dict.has(b"F"), "External stream data is prohibited")?;
            if let Ok(filter) = s.dict.get(b"Filter") {
                require(
                    name(filter, b"FlateDecode"),
                    "Stream compression is outside generated Flate subset",
                )?;
            }
            forbidden(&Object::Dictionary(s.dict.clone()), depth + 1)?;
        }
        Object::Array(array) => {
            for value in array {
                forbidden(value, depth + 1)?;
            }
        }
        Object::Real(value) => require(value.is_finite(), "Nonfinite PDF number")?,
        _ => {}
    }
    Ok(())
}
/// Validate Zine's two supported font representations. Type0 fonts address
/// shaped glyphs through custom CIDs; legacy ASCII PDFs retain simple fonts.
fn font_check(pdf: &Pdf, font: &Dictionary) -> Result<Option<usize>, String> {
    let composite = name(get(font, b"Subtype")?, b"Type0");
    let descendant = if composite {
        require(
            name(get(font, b"Encoding")?, b"Identity-H"),
            "Unknown composite font encoding",
        )?;
        let descendants = get(font, b"DescendantFonts")?
            .as_array()
            .map_err(|e| e.to_string())?;
        require(descendants.len() == 1, "Expected one CID font descendant")?;
        let descendant = dict(pdf, &descendants[0])?;
        require(
            name(get(descendant, b"Subtype")?, b"CIDFontType2"),
            "Unsupported CID font outlines",
        )?;
        require(
            get(descendant, b"BaseFont")?.as_name().ok() == get(font, b"BaseFont")?.as_name().ok(),
            "Composite font names differ",
        )?;
        let system = dict(pdf, get(descendant, b"CIDSystemInfo")?)?;
        require(
            text(get(system, b"Registry")?)? == "Adobe"
                && text(get(system, b"Ordering")?)? == "Identity"
                && get(system, b"Supplement")?.as_i64().ok() == Some(0),
            "Unknown CID system",
        )?;
        descendant
    } else {
        require(
            name(get(font, b"Subtype")?, b"TrueType"),
            "Unsupported simple font type",
        )?;
        font
    };
    let descriptor = dict(pdf, get(descendant, b"FontDescriptor")?)?;
    require(
        name(get(descriptor, b"Type")?, b"FontDescriptor"),
        "Invalid font descriptor",
    )?;
    require(
        get(descriptor, b"FontName")?.as_name().ok() == get(font, b"BaseFont")?.as_name().ok(),
        "Embedded font descriptor name differs",
    )?;
    let flags = get(descriptor, b"Flags")?
        .as_i64()
        .map_err(|e| e.to_string())?;
    require(
        (flags & 4 != 0) != (flags & 32 != 0),
        "Font must identify exactly one symbolic/nonsymbolic encoding",
    )?;
    let font_file = stream(pdf, get(descriptor, b"FontFile2")?)?;
    let data = font_file.get_plain_content().map_err(|e| e.to_string())?;
    require(
        get(&font_file.dict, b"Length1")?.as_i64().ok() == Some(data.len() as i64),
        "Embedded font length differs",
    )?;
    let face =
        ttf_parser::Face::parse(&data, 0).map_err(|e| format!("Invalid embedded font: {e}"))?;
    require(
        face.tables().glyf.is_some(),
        "Unsupported embedded font outlines",
    )?;
    require(
        (flags & 64 != 0) == face.is_italic(),
        "Embedded font italic flag differs",
    )?;
    let unicode = stream(pdf, get(font, b"ToUnicode")?)?
        .get_plain_content()
        .map_err(|e| e.to_string())?;
    require(!unicode.is_empty(), "Empty character mapping")?;
    if !composite {
        return Ok(None);
    }
    let map = stream(pdf, get(descendant, b"CIDToGIDMap")?)?
        .get_plain_content()
        .map_err(|e| e.to_string())?;
    require(
        map.len() >= 2 && map.len() <= 131_072 && map.len() % 2 == 0 && map[..2] == [0, 0],
        "Invalid CID-to-glyph map",
    )?;
    let glyphs: Vec<_> = map
        .as_chunks::<2>()
        .0
        .iter()
        .map(|code| u16::from_be_bytes([code[0], code[1]]))
        .collect();
    require(
        glyphs.iter().all(|gid| *gid < face.number_of_glyphs()),
        "CID refers to an absent font glyph",
    )?;
    let widths = get(descendant, b"W")?
        .as_array()
        .map_err(|e| e.to_string())?;
    require(
        widths.len() == 2 && widths[0].as_i64().ok() == Some(1),
        "Expected dense used-CID widths",
    )?;
    let widths = widths[1].as_array().map_err(|e| e.to_string())?;
    require(
        widths.len() + 1 == glyphs.len(),
        "CID widths do not cover the glyph map",
    )?;
    require(
        get(descendant, b"DW")?.as_i64().ok() == Some(0),
        "Unexpected default CID width",
    )?;
    for (width, glyph) in widths.iter().zip(glyphs.iter().skip(1)) {
        let expected = face
            .glyph_hor_advance(ttf_parser::GlyphId(*glyph))
            .unwrap_or(0) as f32
            * 1000.
            / face.units_per_em() as f32;
        require(
            width
                .as_float()
                .is_ok_and(|width| width.is_finite() && (width - expected).abs() <= 0.01),
            "CID width differs from embedded glyph metrics",
        )?;
    }
    unicode_cmap_check(&unicode, glyphs.len() - 1)?;
    Ok(Some(glyphs.len() - 1))
}
fn unicode_cmap_check(bytes: &[u8], max_cid: usize) -> Result<(), String> {
    let source = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    require(
        source.contains("/CMapType 2 def") && source.contains("<0000> <FFFF>"),
        "Unsupported Unicode CMap",
    )?;
    let mut remaining = 0;
    let mut in_block = false;
    let mut seen = std::collections::HashSet::new();
    for line in source.lines() {
        let tokens: Vec<_> = line.split_whitespace().collect();
        if tokens.get(1) == Some(&"beginbfchar") {
            require(
                !in_block && tokens.len() == 2,
                "Nested Unicode mapping block",
            )?;
            remaining = tokens[0].parse::<usize>().map_err(|e| e.to_string())?;
            require(
                (1..=100).contains(&remaining),
                "Invalid Unicode mapping block size",
            )?;
            in_block = true;
        } else if tokens.first() == Some(&"endbfchar") {
            require(
                in_block && remaining == 0,
                "Incomplete Unicode mapping block",
            )?;
            in_block = false;
        } else if in_block {
            require(
                remaining > 0 && tokens.len() == 2,
                "Invalid Unicode mapping pair",
            )?;
            let code = tokens[0]
                .strip_prefix('<')
                .and_then(|code| code.strip_suffix('>'))
                .ok_or("Invalid Unicode source code")?;
            require(
                code.len() == 4,
                "Unicode source code must address a two-byte CID",
            )?;
            let cid = usize::from_str_radix(code, 16).map_err(|e| e.to_string())?;
            require(
                cid > 0 && cid <= max_cid && seen.insert(cid),
                "Invalid or repeated Unicode CID",
            )?;
            let target = tokens[1]
                .strip_prefix('<')
                .and_then(|code| code.strip_suffix('>'))
                .ok_or("Invalid Unicode destination")?;
            require(
                !target.is_empty() && target.len() % 4 == 0 && target.is_ascii(),
                "Invalid UTF-16 mapping",
            )?;
            let units: Result<Vec<_>, _> = target
                .as_bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|unit| u16::from_str_radix(std::str::from_utf8(unit).unwrap(), 16))
                .collect();
            String::from_utf16(&units.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            remaining -= 1;
        }
    }
    require(
        !in_block && (max_cid == 0 || !seen.is_empty()),
        "Incomplete Unicode CMap",
    )
}
fn resource_check(pdf: &Pdf) -> Result<(), String> {
    for page_id in pdf.get_pages().values() {
        let page = pdf.get_dictionary(*page_id).map_err(|e| e.to_string())?;
        let resources = dict(pdf, get(page, b"Resources")?)?;
        let fonts = dict(pdf, get(resources, b"Font")?)?;
        let spaces = dict(pdf, get(resources, b"ColorSpace")?)?;
        let color = get(spaces, b"CS1")?.as_array().map_err(|e| e.to_string())?;
        require(
            color.len() == 2 && name(&color[0], b"ICCBased"),
            "Missing ICC vector color space",
        )?;
        let profile = stream(pdf, &color[1])?;
        require(
            get(&profile.dict, b"N")?.as_i64().ok() == Some(4),
            "Vector profile is not CMYK",
        )?;
        let intents = get(pdf.catalog().map_err(|e| e.to_string())?, b"OutputIntents")?
            .as_array()
            .map_err(|e| e.to_string())?;
        let intent = dict(pdf, intents.first().ok_or("Missing output intent")?)?;
        let destination = stream(pdf, get(intent, b"DestOutputProfile")?)?;
        require(
            profile.get_plain_content().map_err(|e| e.to_string())?
                == destination.get_plain_content().map_err(|e| e.to_string())?,
            "Vector and output profiles differ",
        )?;
        let xobjects = dict(pdf, get(resources, b"XObject")?)?;
        let mut font_codes = std::collections::HashMap::new();
        for (resource, font) in fonts {
            font_codes.insert(resource.clone(), font_check(pdf, dict(pdf, font)?)?);
        }
        let content = Content::decode(&pdf.get_page_content(*page_id).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut graphics = 0;
        let mut text_depth = 0;
        let mut marked_depth = 0;
        let mut current_font = None;
        for operation in content.operations {
            let allowed = [
                "q", "Q", "cm", "re", "f", "cs", "scn", "CS", "SCN", "w", "m", "l", "c", "h", "B",
                "S", "n", "W", "Do", "BT", "Tf", "Tm", "Tj", "ET", "BDC", "EMC",
            ];
            require(
                allowed.contains(&operation.operator.as_str()),
                &format!(
                    "Operator {} is outside generated CMYK subset",
                    operation.operator
                ),
            )?;
            for operand in &operation.operands {
                forbidden(operand, 0)?;
            }
            let expected = match operation.operator.as_str() {
                "cm" | "Tm" | "c" => 6,
                "re" | "scn" | "SCN" => 4,
                "m" | "l" | "Tf" | "BDC" => 2,
                "cs" | "CS" | "w" | "Do" | "Tj" => 1,
                _ => 0,
            };
            require(
                operation.operands.len() == expected,
                "Invalid content operand count",
            )?;
            match operation.operator.as_str() {
                "cs" | "CS" => require(
                    name(&operation.operands[0], b"CS1"),
                    "Unknown vector color resource",
                )?,
                "scn" | "SCN" => {
                    for value in &operation.operands {
                        require(
                            value.as_float().is_ok_and(|v| (0. ..=1.).contains(&v)),
                            "Invalid CMYK channel",
                        )?;
                    }
                }
                "Tf" => {
                    let key = operation.operands[0].as_name().map_err(|e| e.to_string())?;
                    require(fonts.has(key), "Undefined font resource")?;
                    current_font = Some(key.to_vec());
                }
                "Tj" => {
                    require(text_depth == 1, "Text outside a text object")?;
                    let key = current_font.as_ref().ok_or("Text has no selected font")?;
                    let code = operation.operands[0].as_str().map_err(|e| e.to_string())?;
                    if let Some(max_cid) = font_codes[key] {
                        require(
                            code.len() % 2 == 0
                                && code.as_chunks::<2>().0.iter().all(|code| {
                                    let cid = u16::from_be_bytes([code[0], code[1]]) as usize;
                                    cid > 0 && cid <= max_cid
                                }),
                            "Text refers to an undefined font CID",
                        )?;
                    }
                }
                "BDC" => {
                    require(
                        name(&operation.operands[0], b"Span"),
                        "Unknown marked-content tag",
                    )?;
                    let properties = operation.operands[1].as_dict().map_err(|e| e.to_string())?;
                    require(
                        properties.len() == 1,
                        "Unexpected marked-content properties",
                    )?;
                    let actual = get(properties, b"ActualText")?;
                    require(
                        actual
                            .as_str()
                            .is_ok_and(|text| text.starts_with(&[0xfe, 0xff])),
                        "ActualText must use UTF-16",
                    )?;
                    text(actual)?;
                    marked_depth += 1;
                    require(marked_depth == 1, "Nested text replacement content")?;
                }
                "EMC" => {
                    marked_depth -= 1;
                    require(marked_depth == 0, "Unbalanced marked content")?;
                }
                "Do" => {
                    let key = operation.operands[0].as_name().map_err(|e| e.to_string())?;
                    require(xobjects.has(key), "Undefined image resource")?;
                }
                "q" => graphics += 1,
                "Q" => {
                    graphics -= 1;
                    require(graphics >= 0, "Unbalanced graphics state")?;
                }
                "BT" => {
                    text_depth += 1;
                    require(text_depth == 1, "Nested text object")?;
                }
                "ET" => {
                    text_depth -= 1;
                    require(text_depth == 0, "Unbalanced text object")?;
                }
                _ => {}
            }
        }
        require(
            graphics == 0 && text_depth == 0 && marked_depth == 0,
            "Unclosed page state",
        )?;
    }
    // Color-bearing rasters must carry an embedded CMYK profile; grayscale is
    // allowed only for the alpha masks actually referenced by those rasters.
    let masks: Vec<_> = pdf
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .filter_map(|s| {
            s.dict
                .get(b"SMask")
                .ok()
                .and_then(|o| o.as_reference().ok())
        })
        .collect();
    for (id, object) in &pdf.objects {
        if let Ok(image) = object.as_stream() {
            if image.dict.get(b"Subtype").is_ok_and(|o| name(o, b"Image")) {
                let color = get(&image.dict, b"ColorSpace")?;
                if masks.contains(id) {
                    require(name(color, b"DeviceGray"), "Alpha mask must be grayscale")?;
                } else {
                    let color = color.as_array().map_err(|e| e.to_string())?;
                    require(
                        color.len() == 2 && name(&color[0], b"ICCBased"),
                        "Expected ICC image color space",
                    )?;
                    let profile = stream(pdf, &color[1])?;
                    require(
                        get(&profile.dict, b"N")?.as_i64().ok() == Some(4),
                        "Image profile is not CMYK",
                    )?;
                }
            }
        }
    }
    Ok(())
}

pub fn audit(pdf: &Pdf) -> Report {
    let mut report = Report {
        target: "PDF/X-4 (ISO 15930-7:2010)".into(),
        scope: "Zine generated-subset checks; independent PDF/X preflight not performed".into(),
        passed: true,
        independently_certified: false,
        pages: pdf.get_pages().len(),
        checks: vec![],
    };
    report.add("PDF 1.6", require(pdf.version == "1.6", "Expected PDF 1.6"));
    report.add("Metadata and file identity", metadata_check(pdf));
    report.add("Embedded CMYK output intent", output_check(pdf));
    report.add("Page boxes and transparency", page_check(pdf));
    report.add(
        "Self-contained printable content",
        (|| {
            forbidden(&Object::Dictionary(pdf.trailer.clone()), 0)?;
            for object in pdf.objects.values() {
                forbidden(object, 0)?;
            }
            Ok(())
        })(),
    );
    report.add("Embedded fonts, images and content", resource_check(pdf));
    report
}
pub fn audit_file(path: &Path) -> Result<Report, String> {
    let pdf = Pdf::load(path).map_err(|e| format!("Cannot parse PDF for built-in checks: {e}"))?;
    Ok(audit(&pdf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{export::export_pdf, model::*, storage::save_project};
    use lopdf::Object;
    fn fixture(directory: &Path) -> (Document, std::path::PathBuf) {
        let mut document = Document {
            title: "A & B <print> — café".into(),
            ..Document::default()
        };
        document.pages.truncate(2);
        document.settings.print.mode = PrintColorMode::PdfX4;
        let asset = document.id();
        image::RgbaImage::from_pixel(24, 16, image::Rgba([190, 80, 35, 128]))
            .save(directory.join("alpha.png"))
            .unwrap();
        document.assets.push(Asset {
            id: asset,
            name: "Transparent photo".into(),
            path: "alpha.png".into(),
            width: 24,
            height: 16,
            folder: String::new(),
            tags: vec![],
        });
        let id = document.id();
        document.pages[0].objects.push(crate::model::Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: -3.,
            y: -3.,
            width: 90.,
            height: 60.,
            kind: ObjectKind::Image {
                asset_id: asset,
                fit: ImageFit::Fill,
                crop_x: 0.5,
                crop_y: 0.5,
                transform: None,
                stroke: None,
                stroke_width: 0.3,
            },
        });
        let id = document.id();
        document.pages[1].objects.push(crate::model::Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 12.,
            y: 12.,
            width: 100.,
            height: 30.,
            kind: ObjectKind::Text {
                text: "Embedded italic text".into(),
                size: 12.,
                color: [20; 3],
                font: TextFont::MonoItalic,
                alignment: TextAlign::Left,
                next_frame: None,
                rotation: 13.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        let id = document.id();
        document.pages[1].objects.push(crate::model::Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 20.,
            y: 60.,
            width: 80.,
            height: 40.,
            kind: ObjectKind::Shape {
                shape: ShapeKind::Ellipse,
                color: [120, 150, 155],
                fill_enabled: true,
                stroke: Some([10; 3]),
                stroke_width: 1.,
                rotation: 25.,
            },
        });
        let project = directory.join("Print.zine");
        save_project(&project, &document).unwrap();
        (document, project)
    }
    fn export_fixture(directory: &Path) -> (Document, Pdf) {
        let (document, project) = fixture(directory);
        let output = directory.join("Print.pdf");
        export_pdf(&document, &project, &output).unwrap();
        (document, Pdf::load(output).unwrap())
    }
    #[test]
    fn unicode_mapping_audit_checks_surrogates_cids_and_mapping_blocks() {
        let valid = b"/CMapType 2 def\n<0000> <FFFF>\n2 beginbfchar\n<0001> <00660069>\n<0002> <D83DDE00>\nendbfchar\n";
        unicode_cmap_check(valid, 2).unwrap();
        assert!(unicode_cmap_check(valid, 1).is_err());
        for invalid in [
            String::from_utf8(valid.to_vec())
                .unwrap()
                .replace("D83DDE00", "D83D"),
            String::from_utf8(valid.to_vec())
                .unwrap()
                .replace("<0002>", "<0001>"),
            String::from_utf8(valid.to_vec())
                .unwrap()
                .replace("2 beginbfchar", "3 beginbfchar"),
            String::from_utf8(valid.to_vec())
                .unwrap()
                .replace("endbfchar", ""),
        ] {
            assert!(unicode_cmap_check(invalid.as_bytes(), 2).is_err());
        }
    }
    #[test]
    fn marked_content_requires_balanced_utf16_actual_text() {
        use lopdf::content::Operation;
        let directory = tempfile::tempdir().unwrap();
        let (_, valid) = export_fixture(directory.path());
        for fault in 0..4 {
            let mut pdf = valid.clone();
            let page = pdf.get_pages()[&1];
            let id = get(pdf.get_dictionary(page).unwrap(), b"Contents")
                .unwrap()
                .as_reference()
                .unwrap();
            let mut content = Content::decode(&pdf.get_page_content(page).unwrap()).unwrap();
            let actual = if fault == 1 {
                Object::string_literal("ASCII")
            } else {
                Object::string_literal(vec![0xfe, 0xff, 0, b'A'])
            };
            if fault != 2 {
                content.operations.push(Operation::new(
                    "BDC",
                    vec![
                        Object::Name(b"Span".to_vec()),
                        lopdf::dictionary! { "ActualText" => actual }.into(),
                    ],
                ));
            }
            if fault != 3 {
                content.operations.push(Operation::new("EMC", vec![]));
            }
            pdf.objects.insert(
                id,
                Stream::new(Dictionary::new(), content.encode().unwrap()).into(),
            );
            assert_eq!(audit(&pdf).passed, fault == 0, "fault {fault}");
        }
    }
    #[test]
    fn pdfx4_reopens_with_unfiltered_metadata_transparency_and_consistent_identity() {
        let directory = tempfile::tempdir().unwrap();
        let (document, pdf) = export_fixture(directory.path());
        let report = audit(&pdf);
        assert!(report.passed, "{report:?}");
        assert!(!report.independently_certified);
        assert_eq!(report.pages, 2);
        let catalog = pdf.catalog().unwrap();
        let metadata = stream(&pdf, get(catalog, b"Metadata").unwrap()).unwrap();
        assert!(!metadata.dict.has(b"Filter"));
        let props = properties(&metadata.content).unwrap();
        assert_eq!(property(&props, DC, "title").unwrap(), document.title);
        assert_eq!(
            property(&props, PDFX, "GTS_PDFXVersion").unwrap(),
            "PDF/X-4"
        );
        assert!(pdf
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .any(|s| s.dict.has(b"SMask")));
        let descriptor = pdf
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .find(|d| d.get(b"Type").is_ok_and(|o| name(o, b"FontDescriptor")))
            .unwrap();
        assert_ne!(get(descriptor, b"Flags").unwrap().as_i64().unwrap() & 64, 0);
        let restored: Document =
            serde_json::from_slice(&std::fs::read(directory.path().join("Print.zine")).unwrap())
                .unwrap();
        assert_eq!(restored.settings.print.mode, PrintColorMode::PdfX4);
    }
    #[test]
    fn audit_rejects_tampered_metadata_profile_group_boxes_fonts_and_rgb_content() {
        let directory = tempfile::tempdir().unwrap();
        let (_, valid) = export_fixture(directory.path());
        for fault in 0..7 {
            let mut pdf = valid.clone();
            match fault {
                0 => {
                    let info = get(&pdf.trailer, b"Info").unwrap().as_reference().unwrap();
                    pdf.get_dictionary_mut(info)
                        .unwrap()
                        .set("Title", "Changed after export");
                }
                1 => {
                    let catalog = get(&pdf.trailer, b"Root").unwrap().as_reference().unwrap();
                    pdf.get_dictionary_mut(catalog)
                        .unwrap()
                        .remove(b"OutputIntents");
                }
                2 => {
                    let page = pdf.get_pages()[&1];
                    pdf.get_dictionary_mut(page).unwrap().set(
                        "Group",
                        lopdf::dictionary! {"S" => "Transparency", "CS" => "DeviceRGB"},
                    );
                }
                3 => {
                    let page = pdf.get_pages()[&1];
                    pdf.get_dictionary_mut(page).unwrap().set(
                        "TrimBox",
                        vec![
                            Object::Integer(-100),
                            Object::Integer(0),
                            Object::Integer(900),
                            Object::Integer(900),
                        ],
                    );
                }
                4 => {
                    let id = *pdf
                        .objects
                        .iter()
                        .find(|(_, o)| o.as_dict().is_ok_and(|d| d.has(b"FontFile2")))
                        .unwrap()
                        .0;
                    pdf.get_dictionary_mut(id).unwrap().remove(b"FontFile2");
                }
                5 => {
                    let page = pdf.get_pages()[&1];
                    let content = get(pdf.get_dictionary(page).unwrap(), b"Contents")
                        .unwrap()
                        .as_reference()
                        .unwrap();
                    pdf.objects.insert(
                        content,
                        Stream::new(Dictionary::new(), b"1 0 0 rg\n".to_vec()).into(),
                    );
                }
                _ => {
                    pdf.trailer.set("Encrypt", lopdf::dictionary! {});
                }
            }
            assert!(!audit(&pdf).passed, "fault {fault} was missed");
        }
    }
    #[test]
    fn audit_rejects_tampered_cid_maps_widths_flags_and_unicode_text() {
        let directory = tempfile::tempdir().unwrap();
        let (_, valid) = export_fixture(directory.path());
        for fault in 0..6 {
            let mut pdf = valid.clone();
            let font_id = *pdf
                .objects
                .iter()
                .find(|(_, object)| {
                    object.as_dict().is_ok_and(|font| {
                        font.get(b"Subtype")
                            .is_ok_and(|subtype| name(subtype, b"Type0"))
                    })
                })
                .unwrap()
                .0;
            let font = pdf.get_dictionary(font_id).unwrap();
            let descendant_id = font.get(b"DescendantFonts").unwrap().as_array().unwrap()[0]
                .as_reference()
                .unwrap();
            let unicode_id = font.get(b"ToUnicode").unwrap().as_reference().unwrap();
            let descendant = pdf.get_dictionary(descendant_id).unwrap();
            let map_id = descendant
                .get(b"CIDToGIDMap")
                .unwrap()
                .as_reference()
                .unwrap();
            let descriptor_id = descendant
                .get(b"FontDescriptor")
                .unwrap()
                .as_reference()
                .unwrap();
            match fault {
                0 => {
                    pdf.objects
                        .insert(map_id, Stream::new(Dictionary::new(), vec![0]).into());
                }
                1 => {
                    let descendant = pdf.get_dictionary_mut(descendant_id).unwrap();
                    let mut widths = descendant.get(b"W").unwrap().as_array().unwrap().clone();
                    let mut values = widths[1].as_array().unwrap().clone();
                    values[0] = Object::Real(values[0].as_float().unwrap() + 1.);
                    widths[1] = values.into();
                    descendant.set("W", widths);
                }
                2 => {
                    pdf.get_dictionary_mut(descriptor_id)
                        .unwrap()
                        .set("Flags", 0);
                }
                3 => {
                    let invalid = b"/CMapType 2 def\n<0000> <FFFF>\n1 beginbfchar\n<0001> <D83D>\nendbfchar\n";
                    pdf.objects.insert(
                        unicode_id,
                        Stream::new(Dictionary::new(), invalid.to_vec()).into(),
                    );
                }
                4 => {
                    let mut map = pdf
                        .get_object(map_id)
                        .unwrap()
                        .as_stream()
                        .unwrap()
                        .get_plain_content()
                        .unwrap();
                    map[2..4].copy_from_slice(&u16::MAX.to_be_bytes());
                    pdf.objects
                        .insert(map_id, Stream::new(Dictionary::new(), map).into());
                }
                _ => {
                    pdf.get_dictionary_mut(descendant_id)
                        .unwrap()
                        .set("Subtype", "CIDFontType0");
                }
            }
            assert!(!audit(&pdf).passed, "fault {fault} was missed");
        }
    }
    #[test]
    fn invalid_pdfx_inputs_preserve_existing_output_and_review_is_not_mislabeled() {
        let directory = tempfile::tempdir().unwrap();
        let (mut document, project) = fixture(directory.path());
        let output = directory.path().join("existing.pdf");
        std::fs::write(&output, b"previous proof").unwrap();
        document.title = "Invalid\0title".into();
        assert!(export_pdf(&document, &project, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"previous proof");
        document.title = "Valid title".into();
        document.settings.bleed = 6000.;
        assert!(export_pdf(&document, &project, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"previous proof");
        document.settings.bleed = 3.;
        document.settings.print.mode = PrintColorMode::Cmyk;
        export_pdf(&document, &project, &output).unwrap();
        let pdf = Pdf::load(output).unwrap();
        assert_eq!(pdf.version, "1.5");
        assert!(!pdf.catalog().unwrap().has(b"Metadata"));
        assert!(!audit(&pdf).passed);
    }
}
