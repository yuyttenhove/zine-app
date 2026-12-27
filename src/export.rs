//! Profile-driven PDF export. See docs/export-notes.md for print limitations.
use crate::color::ColorPipeline;
use crate::image_geometry::ImageGeometry;
use crate::model::{Document, ObjectKind, PrintColorMode};
use crate::storage::asset_path;
use lopdf::{
    content::{Content, Operation},
    dictionary, Document as Pdf, Object, Stream,
};
use std::{collections::HashMap, path::Path};

const PT: f32 = 72.0 / 25.4;
fn op(name: &str, values: Vec<Object>) -> Operation {
    Operation::new(name, values)
}
fn nums(values: &[f32]) -> Vec<Object> {
    values.iter().map(|v| Object::Real(*v)).collect()
}
fn pdf_string(text: &str) -> Object {
    if text.is_ascii() {
        Object::string_literal(text)
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        Object::string_literal(bytes)
    }
}
fn paint_color(ops: &mut Vec<Operation>, pipeline: &ColorPipeline, rgb: [u8; 3]) {
    if pipeline.is_cmyk() {
        ops.push(op("cs", vec![Object::Name(b"CS1".to_vec())]));
        ops.push(op("scn", nums(&pipeline.color(rgb))));
    } else {
        ops.push(op("rg", nums(&pipeline.color(rgb))));
    }
}

fn validate(doc: &Document) -> Result<(), String> {
    crate::fonts::validate_document(doc)?;
    crate::fonts::register_document(doc)?;
    crate::typography::validate_links(doc)?;
    let s = &doc.settings;
    if doc.pages.is_empty() {
        return Err("The document has no pages.".into());
    }
    if !s.width.is_finite()
        || !s.height.is_finite()
        || s.width <= 0.0
        || s.height <= 0.0
        || !s.bleed.is_finite()
        || s.bleed < 0.0
    {
        return Err("Page dimensions must be positive and bleed must be nonnegative.".into());
    }
    for (index, page) in doc.pages.iter().enumerate() {
        for object in &page.objects {
            if ![object.x, object.y, object.width, object.height]
                .iter()
                .all(|v| v.is_finite())
                || object.width <= 0.0
                || object.height <= 0.0
            {
                return Err(format!(
                    "Page {}, object {} has invalid geometry.",
                    index + 1,
                    object.id
                ));
            }
            if let ObjectKind::Image { asset_id, .. } = object.kind {
                if let Some(asset) = doc.assets.iter().find(|asset| asset.id == asset_id) {
                    let geometry = ImageGeometry::resolve(object, asset).ok_or_else(|| {
                        format!("Object {} has invalid image geometry.", object.id)
                    })?;
                    if geometry
                        .frame_corners()
                        .iter()
                        .chain(geometry.image_corners().iter())
                        .flatten()
                        .any(|v| !v.is_finite())
                        || image_pdf_matrix(&geometry, s.bleed * PT, (s.height + 2. * s.bleed) * PT)
                            .iter()
                            .any(|v| !v.is_finite())
                    {
                        return Err(format!(
                            "Object {} has overflowing image geometry.",
                            object.id
                        ));
                    }
                }
            }
            match &object.kind {
                ObjectKind::Text {
                    text,
                    size,
                    font,
                    rotation,
                    box_style,
                    ..
                } => {
                    if !box_style.stroke_width.is_finite()
                        || box_style.stroke_width < 0.
                        || !(box_style.stroke_width * PT).is_finite()
                    {
                        return Err(format!(
                            "Object {} has an invalid text-frame stroke width.",
                            object.id
                        ));
                    }
                    if !size.is_finite()
                        || *size <= 0.0
                        || !crate::typography::line_height(*size).is_finite()
                        || !crate::typography::ascent(*font, *size).is_finite()
                    {
                        return Err(format!("Object {} has an invalid font size.", object.id));
                    }
                    if !rotation.is_finite()
                        || crate::typography::text_geometry(object)
                            .unwrap()
                            .frame_corners()
                            .iter()
                            .flatten()
                            .any(|v| !(*v * PT).is_finite())
                    {
                        return Err(format!(
                            "Object {} has invalid text rotation or overflowing geometry.",
                            object.id
                        ));
                    }
                    if text
                        .chars()
                        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
                    {
                        return Err(format!(
                            "Page {}, text {} contains unsupported control characters.",
                            index + 1,
                            object.id
                        ));
                    }
                }
                ObjectKind::Rectangle {
                    stroke_width,
                    rotation,
                    ..
                }
                | ObjectKind::Shape {
                    stroke_width,
                    rotation,
                    ..
                } if !stroke_width.is_finite()
                    || *stroke_width < 0.
                    || !rotation.is_finite()
                    || crate::typography::text_geometry(object)
                        .unwrap()
                        .frame_corners()
                        .iter()
                        .flatten()
                        .any(|v| !(*v * PT).is_finite()) =>
                {
                    return Err(format!(
                        "Object {} has invalid rectangle appearance or geometry.",
                        object.id
                    ));
                }
                ObjectKind::Image {
                    transform: Some(transform),
                    ..
                } if !transform.frame_rotation.is_finite()
                    || !transform.source.iter().all(|v| v.is_finite())
                    || transform.source[0] as f64 * transform.source[3] as f64
                        - transform.source[1] as f64 * transform.source[2] as f64
                        == 0. =>
                {
                    return Err(format!(
                        "Object {} has an invalid image transform.",
                        object.id
                    ))
                }
                ObjectKind::Image { stroke_width, .. }
                    if !stroke_width.is_finite()
                        || *stroke_width < 0.
                        || !(*stroke_width * PT).is_finite() =>
                {
                    return Err(format!(
                        "Object {} has an invalid image-frame stroke width.",
                        object.id
                    ))
                }
                ObjectKind::Image { crop_x, crop_y, .. }
                    if !crop_x.is_finite()
                        || !crop_y.is_finite()
                        || !(0.0..=1.0).contains(crop_x)
                        || !(0.0..=1.0).contains(crop_y) =>
                {
                    return Err(format!("Object {} has an invalid crop.", object.id))
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Human-readable checks; warnings do not prevent export except invalid/missing content.
/// Actionable diagnostics shared by canvas warnings and print preflight.
pub fn missing_glyph_message(span: &crate::typography::TextSpan) -> Option<String> {
    let mut characters = Vec::new();
    for glyph in span.glyphs.iter().filter(|glyph| glyph.glyph_id == 0) {
        if let Some(cluster) = span.text.get(glyph.cluster_start..glyph.cluster_end) {
            for ch in cluster.chars() {
                let label = format!("{ch} (U+{:04X})", ch as u32);
                if !characters.contains(&label) {
                    characters.push(label);
                }
            }
        }
    }
    if characters.is_empty() {
        return None;
    }
    Some(format!(
        "Font {} is missing {}. Choose a font that supports these characters.",
        crate::fonts::family(span.font),
        characters.join(", ")
    ))
}

pub fn preflight(doc: &Document, project_path: Option<&Path>) -> Vec<String> {
    let text_layouts = crate::typography::layout_document(doc);
    let mut warnings = vec![match doc.settings.print.mode {
        PrintColorMode::Rgb => "Review PDF: sRGB-assumed RGB content, embedded selected fonts. Not PDF/X.".into(),
        PrintColorMode::PdfX4 => "PDF/X-4: CMYK, embedded fonts/profile, retained transparency and built-in file checks. Independent PDF/X preflight is required before claiming certification.".into(),
        PrintColorMode::Cmyk => "CMYK print PDF: relative-colorimetric ICC conversion with black-point compensation; embedded font and output profile. Input colors assume sRGB. Confirm the paper/profile with your printer. Not PDF/X certified.".into(),
    }];
    if let Err(error) = ColorPipeline::new(&doc.settings.print) {
        warnings.push(error);
    }
    if let Err(error) = validate(doc) {
        warnings.push(error);
    }
    for (index, page) in doc.pages.iter().enumerate() {
        for object in &page.objects {
            if let Some(layout) = text_layouts.get(&object.id) {
                for message in layout
                    .lines
                    .iter()
                    .flat_map(|line| &line.spans)
                    .filter_map(missing_glyph_message)
                {
                    warnings.push(format!(
                        "Page {}, text #{}: {message}",
                        index + 1,
                        object.id
                    ));
                }
            }
            match &object.kind {
                ObjectKind::Image { asset_id, .. } => {
                    if let Some(asset) = doc.assets.iter().find(|a| a.id == *asset_id) {
                        if let Some(path) = project_path {
                            if !asset_path(path, asset).is_file() {
                                warnings.push(format!(
                                    "Page {}: missing image {}.",
                                    index + 1,
                                    asset.name
                                ));
                            }
                        } else {
                            warnings.push("Save the project before exporting its images.".into());
                        }
                        let Some(geometry) = ImageGeometry::resolve(object, asset) else {
                            warnings.push(format!(
                                "Page {}, {}: invalid image geometry.",
                                index + 1,
                                asset.name
                            ));
                            continue;
                        };
                        let vector = crate::vector::is_svg(Path::new(&asset.path));
                        if vector && doc.settings.print.mode != PrintColorMode::Rgb {
                            warnings.push(format!("Page {}, {}: SVG is rasterized at 300 ppi (longest side capped at 8000 pixels) for profile-based CMYK/PDF/X output; RGB export preserves vector paths.",index+1,asset.name));
                        }
                        let ppi = geometry.effective_ppi(asset);
                        if !vector && ppi < 300.0 {
                            warnings.push(format!(
                                "Page {}, {}: effective resolution {:.0} ppi (below 300).",
                                index + 1,
                                asset.name,
                                ppi
                            ));
                        }
                    } else {
                        warnings.push(format!("Page {}: unknown image {}.", index + 1, asset_id));
                    }
                    if doc.settings.bleed > 0.0
                        && (object.x.abs() < 0.01
                            || object.y.abs() < 0.01
                            || (object.x + object.width - doc.settings.width).abs() < 0.01
                            || (object.y + object.height - doc.settings.height).abs() < 0.01)
                    {
                        warnings.push(format!("Page {}, image {} touches trim: extend its frame into bleed if it should print edge-to-edge.", index + 1, object.id));
                    }
                }
                ObjectKind::Text { .. }
                    if text_layouts
                        .get(&object.id)
                        .is_some_and(|layout| layout.overflow) =>
                {
                    warnings.push(format!(
                        "Page {}, text {} overflows its frame; export clips the excess.",
                        index + 1,
                        object.id
                    ));
                }
                _ => {}
            }
        }
    }
    warnings
}

/// PDF image coordinates have their origin at the lower left, whereas the shared
/// source affine uses top-left UV coordinates. Compose that flip with the frame
/// rotation, then the page's millimeter-to-point/y-flip transform.
fn image_pdf_matrix(geometry: &ImageGeometry, bleed: f32, page_height: f32) -> [f32; 6] {
    let [a, b, c, d, tx, ty] = geometry.source;
    let point = |p: [f32; 2]| {
        let p = geometry.world(p);
        [bleed + p[0] * PT, page_height - bleed - p[1] * PT]
    };
    let origin = point([tx + c, ty + d]);
    let u = point([tx + c + a, ty + d + b]);
    let v = point([tx, ty]);
    [
        u[0] - origin[0],
        u[1] - origin[1],
        v[0] - origin[0],
        v[1] - origin[1],
        origin[0],
        origin[1],
    ]
}

fn import_svg_form(pdf: &mut Pdf, path: &Path) -> Result<lopdf::ObjectId, String> {
    let mut source =
        Pdf::load_mem(&crate::vector::to_pdf(path)?).map_err(|error| error.to_string())?;
    source.renumber_objects_with(pdf.max_id + 1);
    let page = *source
        .get_pages()
        .values()
        .next()
        .ok_or("SVG PDF has no page")?;
    let page_dict = source
        .get_dictionary(page)
        .map_err(|error| error.to_string())?;
    let resources = page_dict
        .get(b"Resources")
        .cloned()
        .map_err(|_| "SVG PDF has no resources")?;
    let media = page_dict
        .get(b"MediaBox")
        .and_then(Object::as_array)
        .map_err(|error| error.to_string())?;
    let number = |value: &Object| match value {
        Object::Integer(value) => Ok(*value as f32),
        Object::Real(value) => Ok(*value),
        _ => Err("Invalid SVG media box"),
    };
    let x = number(&media[0])?;
    let y = number(&media[1])?;
    let w = number(&media[2])? - x;
    let h = number(&media[3])? - y;
    if w <= 0. || h <= 0. {
        return Err("Invalid SVG PDF dimensions".into());
    }
    let content = source
        .get_page_content(page)
        .map_err(|error| error.to_string())?;
    fn collect(
        value: &Object,
        source: &Pdf,
        objects: &mut std::collections::BTreeMap<lopdf::ObjectId, Object>,
    ) -> Result<(), String> {
        match value {
            Object::Reference(id) => {
                if !objects.contains_key(id) {
                    let value = source
                        .get_object(*id)
                        .map_err(|error| error.to_string())?
                        .clone();
                    objects.insert(*id, value.clone());
                    collect(&value, source, objects)?;
                }
            }
            Object::Dictionary(dict) => {
                for (_, value) in dict.iter() {
                    collect(value, source, objects)?
                }
            }
            Object::Stream(stream) => {
                for (_, value) in stream.dict.iter() {
                    collect(value, source, objects)?
                }
            }
            Object::Array(array) => {
                for value in array {
                    collect(value, source, objects)?
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut imported = std::collections::BTreeMap::new();
    collect(&resources, &source, &mut imported)?;
    let group = page_dict.get(b"Group").ok().cloned();
    if let Some(group) = &group {
        collect(group, &source, &mut imported)?;
    }
    pdf.max_id = pdf.max_id.max(source.max_id);
    pdf.objects.extend(imported);
    let mut stream = Content {
        operations: vec![
            op("q", vec![]),
            op("cm", nums(&[1. / w, 0., 0., 1. / h, -x / w, -y / h])),
        ],
    }
    .encode()
    .map_err(|error| error.to_string())?;
    stream.extend_from_slice(b"\n");
    stream.extend(content);
    stream.extend_from_slice(b"\nQ\n");
    let mut dict = dictionary! {"Type"=>"XObject","Subtype"=>"Form","FormType"=>1,"BBox"=>nums(&[0.,0.,1.,1.]),"Resources"=>resources};
    if let Some(group) = group {
        dict.set("Group", group);
    }
    Ok(pdf.add_object(Stream::new(dict, stream)))
}
fn svg_print_dimensions(doc: &Document, asset: &crate::model::Asset) -> (u32, u32) {
    let factor = doc
        .pages
        .iter()
        .flat_map(|page| &page.objects)
        .filter(
            |object| matches!(object.kind,ObjectKind::Image {asset_id,..} if asset_id==asset.id),
        )
        .filter_map(|object| ImageGeometry::resolve(object, asset))
        .map(|geometry| {
            let [a, b, c, d, _, _] = geometry.source;
            (a.hypot(b) * 300. / 25.4 / asset.width.max(1) as f32)
                .max(c.hypot(d) * 300. / 25.4 / asset.height.max(1) as f32)
        })
        .fold(0., f32::max)
        .min(8000. / asset.width.max(asset.height).max(1) as f32);
    (
        (asset.width as f32 * factor).ceil().max(1.) as u32,
        (asset.height as f32 * factor).ceil().max(1.) as u32,
    )
}

/// Export individual pages in reading order, retaining the full source raster dimensions.
pub fn export_pdf(doc: &Document, project_path: &Path, output: &Path) -> Result<(), String> {
    export_pdf_cancellable(
        doc,
        project_path,
        output,
        &crate::cancellation::CancellationToken::default(),
    )
}
/// Cancellation is checked between pages, media operations, encoder writes, and
/// immediately before the final atomic commit. Existing output survives any error.
pub fn export_pdf_cancellable(
    doc: &Document,
    project_path: &Path,
    output: &Path,
    cancellation: &crate::cancellation::CancellationToken,
) -> Result<(), String> {
    export_pdf_with_progress(doc, project_path, output, cancellation, |_, _| {})
}
/// Page progress is emitted after each composed page, before serialization/commit.
pub fn export_pdf_with_progress(
    doc: &Document,
    project_path: &Path,
    output: &Path,
    cancellation: &crate::cancellation::CancellationToken,
    mut progress: impl FnMut(usize, usize),
) -> Result<(), String> {
    cancellation.check()?;
    validate(doc)?;
    // Fail on a missing/unusable print profile before touching any destination.
    let pipeline = ColorPipeline::new(&doc.settings.print)?;
    let normalized = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let destination = normalized(output);
    if destination == normalized(project_path)
        || doc
            .assets
            .iter()
            .any(|asset| destination == normalized(&asset_path(project_path, asset)))
    {
        return Err(
            "Choose a PDF destination separate from the project and its original images.".into(),
        );
    }
    let pdfx = doc.settings.print.mode == PrintColorMode::PdfX4;
    if pdfx {
        let width = (doc.settings.width + 2. * doc.settings.bleed) * PT;
        let height = (doc.settings.height + 2. * doc.settings.bleed) * PT;
        if !width.is_finite() || !height.is_finite() || width > 14_400. || height > 14_400. {
            return Err(
                "PDF/X-4 page including bleed must fit within 14,400 PDF points per side.".into(),
            );
        }
    }
    let mut pdf = Pdf::with_version(if pdfx { "1.6" } else { "1.5" });
    let pages_id = pdf.new_object_id();
    let mut font_resources = lopdf::Dictionary::new();
    cancellation.check()?;
    let text_layouts = crate::typography::layout_document(doc);
    cancellation.check()?;
    for (id, layout) in &text_layouts {
        if let Some(message) = layout
            .lines
            .iter()
            .flat_map(|line| &line.spans)
            .find_map(missing_glyph_message)
        {
            return Err(format!("Text box #{id}: {message}"));
        }
    }
    cancellation.check()?;
    let glyph_fonts = crate::pdf_fonts::embed_fonts(&mut pdf, &text_layouts)?;
    for font in glyph_fonts.values() {
        font_resources.set(font.resource.clone(), font.object_id);
    }
    let profile_id = pipeline.profile_bytes.as_ref().map(|bytes| pdf.add_object(Stream::new(
        dictionary! { "N" => 4, "Alternate" => "DeviceCMYK", "Range" => nums(&[0.,1.,0.,1.,0.,1.,0.,1.]) }, bytes.clone())));
    let cmyk_space = profile_id.map(|id| {
        Object::Array(vec![
            Object::Name(b"ICCBased".to_vec()),
            Object::Reference(id),
        ])
    });
    let mut images = HashMap::new();
    for page in &doc.pages {
        cancellation.check()?;
        for object in &page.objects {
            cancellation.check()?;
            if let ObjectKind::Image { asset_id, .. } = object.kind {
                if images.contains_key(&asset_id) {
                    continue;
                }
                let asset = doc
                    .assets
                    .iter()
                    .find(|a| a.id == asset_id)
                    .ok_or_else(|| format!("Image {} is missing from the catalog.", asset_id))?;
                let path = asset_path(project_path, asset);
                let vector = crate::vector::is_svg(&path);
                if vector && !pipeline.is_cmyk() {
                    let id = import_svg_form(&mut pdf, &path)?;
                    images.insert(asset_id, (id, asset.width, asset.height));
                    continue;
                }
                let pixels = if vector {
                    let (width, height) = svg_print_dimensions(doc, asset);
                    crate::vector::render(&path, width, height)?
                } else {
                    image::open(&path)
                        .map_err(|error| format!("Cannot read image {}: {error}", asset.name))?
                        .into_rgba8()
                };
                let (w, h) = pixels.dimensions();
                let mut rgb = Vec::with_capacity(w as usize * h as usize);
                let mut alpha = Vec::with_capacity(w as usize * h as usize);
                for (index, pixel) in pixels.pixels().enumerate() {
                    if index % 16_384 == 0 {
                        cancellation.check()?;
                    }
                    rgb.push([pixel[0], pixel[1], pixel[2]]);
                    alpha.push(pixel[3]);
                }
                let mut dict = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => cmyk_space.clone().unwrap_or_else(|| Object::Name(b"DeviceRGB".to_vec())), "BitsPerComponent" => 8, "Intent" => "RelativeColorimetric" };
                if alpha.iter().any(|a| *a != 255) {
                    let mask = pdf.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 }, alpha));
                    dict.set("SMask", mask);
                }
                let id = pdf.add_object(Stream::new(dict, pipeline.pixels(&rgb)));
                images.insert(asset_id, (id, w, h));
            }
        }
    }
    let s = &doc.settings;
    let b = s.bleed * PT;
    let pw = (s.width + 2.0 * s.bleed) * PT;
    let ph = (s.height + 2.0 * s.bleed) * PT;
    let mut kids = Vec::new();
    for page in &doc.pages {
        cancellation.check()?;
        let mut ops = Vec::new();
        paint_color(&mut ops, &pipeline, page.background.unwrap_or(s.background));
        ops.push(op("re", nums(&[0.0, 0.0, pw, ph])));
        ops.push(op("f", vec![]));
        let mut xobjects = lopdf::Dictionary::new();
        for object in &page.objects {
            cancellation.check()?;
            let x = b + object.x * PT;
            let y = ph - b - (object.y + object.height) * PT;
            let w = object.width * PT;
            let h = object.height * PT;
            ops.push(op("q", vec![]));
            if let ObjectKind::Text { rotation, .. }
            | ObjectKind::Rectangle { rotation, .. }
            | ObjectKind::Shape { rotation, .. } = object.kind
            {
                if rotation != 0. {
                    let (sine, cosine) = rotation.to_radians().sin_cos();
                    let cx = x + w / 2.;
                    let cy = y + h / 2.;
                    ops.push(op(
                        "cm",
                        nums(&[
                            cosine,
                            -sine,
                            sine,
                            cosine,
                            cx - cosine * cx - sine * cy,
                            cy + sine * cx - cosine * cy,
                        ]),
                    ));
                }
            }
            if let ObjectKind::Text { box_style, .. } = object.kind {
                // Paint the frame before installing the text-only clip, so the
                // centered outline remains visible outside the glyph bounds.
                if box_style.fill_enabled {
                    paint_color(&mut ops, &pipeline, box_style.fill);
                }
                if let Some(rgb) = box_style.stroke {
                    if pipeline.is_cmyk() {
                        ops.push(op("CS", vec![Object::Name(b"CS1".to_vec())]));
                        ops.push(op("SCN", nums(&pipeline.color(rgb))));
                    } else {
                        ops.push(op("RG", nums(&pipeline.color(rgb))));
                    }
                    ops.push(op("w", nums(&[box_style.stroke_width * PT])));
                }
                if box_style.fill_enabled || box_style.stroke.is_some() {
                    ops.push(op("re", nums(&[x, y, w, h])));
                    ops.push(op(
                        if box_style.fill_enabled {
                            if box_style.stroke.is_some() {
                                "B"
                            } else {
                                "f"
                            }
                        } else {
                            "S"
                        },
                        vec![],
                    ));
                }
                ops.push(op("re", nums(&[x, y, w, h])));
                ops.push(op("W", vec![]));
                ops.push(op("n", vec![]));
            }
            match &object.kind {
                ObjectKind::Rectangle {
                    color: rgb,
                    fill_enabled,
                    stroke,
                    stroke_width,
                    ..
                }
                | ObjectKind::Shape {
                    color: rgb,
                    fill_enabled,
                    stroke,
                    stroke_width,
                    ..
                } => {
                    let line = matches!(
                        object.kind,
                        ObjectKind::Shape {
                            shape: crate::model::ShapeKind::Line,
                            ..
                        }
                    );
                    let fill_enabled = *fill_enabled && !line;
                    if fill_enabled {
                        paint_color(&mut ops, &pipeline, *rgb);
                    }
                    if let Some(rgb) = stroke {
                        if pipeline.is_cmyk() {
                            ops.push(op("CS", vec![Object::Name(b"CS1".to_vec())]));
                            ops.push(op("SCN", nums(&pipeline.color(*rgb))));
                        } else {
                            ops.push(op("RG", nums(&pipeline.color(*rgb))));
                        }
                        ops.push(op("w", nums(&[*stroke_width * PT])));
                    }
                    match object.kind {
                        ObjectKind::Shape {
                            shape: crate::model::ShapeKind::Ellipse,
                            ..
                        } => {
                            let cx = x + w / 2.;
                            let cy = y + h / 2.;
                            let kx = w / 2. * 0.552_284_8;
                            let ky = h / 2. * 0.552_284_8;
                            ops.push(op("m", nums(&[x + w, cy])));
                            for curve in [
                                [x + w, cy + ky, cx + kx, y + h, cx, y + h],
                                [cx - kx, y + h, x, cy + ky, x, cy],
                                [x, cy - ky, cx - kx, y, cx, y],
                                [cx + kx, y, x + w, cy - ky, x + w, cy],
                            ] {
                                ops.push(op("c", nums(&curve)));
                            }
                            ops.push(op("h", vec![]));
                        }
                        ObjectKind::Shape {
                            shape: crate::model::ShapeKind::Line,
                            ..
                        } => {
                            ops.push(op("m", nums(&[x, y + h / 2.])));
                            ops.push(op("l", nums(&[x + w, y + h / 2.])));
                        }
                        _ => ops.push(op("re", nums(&[x, y, w, h]))),
                    }
                    ops.push(op(
                        if fill_enabled {
                            if stroke.is_some() {
                                "B"
                            } else {
                                "f"
                            }
                        } else if stroke.is_some() {
                            "S"
                        } else {
                            "n"
                        },
                        vec![],
                    ));
                }
                ObjectKind::Image {
                    asset_id,
                    stroke,
                    stroke_width,
                    ..
                } => {
                    let (id, _, _) = images[asset_id];
                    let asset = doc
                        .assets
                        .iter()
                        .find(|asset| asset.id == *asset_id)
                        .unwrap();
                    let geometry = ImageGeometry::resolve(object, asset)
                        .ok_or_else(|| format!("Image {} has invalid geometry.", object.id))?;
                    let corners = geometry.frame_corners();
                    if corners.iter().flatten().any(|v| !v.is_finite()) {
                        return Err(format!("Image {} has invalid geometry.", object.id));
                    }
                    if let Some(rgb) = stroke {
                        if pipeline.is_cmyk() {
                            ops.push(op("CS", vec![Object::Name(b"CS1".to_vec())]));
                            ops.push(op("SCN", nums(&pipeline.color(*rgb))));
                        } else {
                            ops.push(op("RG", nums(&pipeline.color(*rgb))));
                        }
                        ops.push(op("w", nums(&[*stroke_width * PT])));
                        for (i, corner) in corners.iter().enumerate() {
                            ops.push(op(
                                if i == 0 { "m" } else { "l" },
                                nums(&[b + corner[0] * PT, ph - b - corner[1] * PT]),
                            ));
                        }
                        ops.push(op("h", vec![]));
                        ops.push(op("S", vec![]));
                    }
                    for (i, corner) in corners.iter().enumerate() {
                        ops.push(op(
                            if i == 0 { "m" } else { "l" },
                            nums(&[b + corner[0] * PT, ph - b - corner[1] * PT]),
                        ));
                    }
                    ops.push(op("h", vec![]));
                    ops.push(op("W", vec![]));
                    ops.push(op("n", vec![]));
                    let matrix = image_pdf_matrix(&geometry, b, ph);
                    if matrix.iter().any(|v| !v.is_finite()) {
                        return Err(format!("Image {} has invalid image transform.", object.id));
                    }
                    let name = format!("Im{asset_id}");
                    xobjects.set(name.clone(), id);
                    ops.push(op("cm", nums(&matrix)));
                    ops.push(op("Do", vec![Object::Name(name.into_bytes())]));
                }
                ObjectKind::Text { color: rgb, .. } => {
                    paint_color(&mut ops, &pipeline, *rgb);
                    ops.push(op("BT", vec![]));
                    let mut underlines = Vec::new();
                    let mut active_font = None;
                    for line in &text_layouts[&object.id].lines {
                        let mut logical_text = vec![0xFE, 0xFF];
                        logical_text.extend(line.text.encode_utf16().flat_map(u16::to_be_bytes));
                        ops.push(op("BDC", vec![Object::Name(b"Span".to_vec()), Object::Dictionary(dictionary! {
                            "ActualText" => Object::String(logical_text, lopdf::StringFormat::Hexadecimal)
                        })]));
                        for span in &line.spans {
                            if active_font != Some((span.font, span.size)) {
                                ops.push(op(
                                    "Tf",
                                    vec![
                                        Object::Name(
                                            glyph_fonts[&span.font].resource.as_bytes().to_vec(),
                                        ),
                                        Object::Real(span.size),
                                    ],
                                ));
                                active_font = Some((span.font, span.size));
                            }
                            let codes = glyph_fonts[&span.font].encoded_glyphs(span)?;
                            for (glyph, code) in span.glyphs.iter().zip(codes) {
                                let sx = x + (line.x + span.x + glyph.x) * PT;
                                let baseline = y + h - line.baseline * PT + glyph.y * PT;
                                ops.push(op("Tm", nums(&[1., 0., 0., 1., sx, baseline])));
                                ops.push(op(
                                    "Tj",
                                    vec![Object::String(
                                        code.to_vec(),
                                        lopdf::StringFormat::Hexadecimal,
                                    )],
                                ));
                            }
                            if span.underline {
                                underlines.push([
                                    x + (line.x + span.x) * PT,
                                    y + h - line.baseline * PT - span.size * 0.12,
                                    span.width * PT,
                                    (span.size * 0.05).max(0.3),
                                ]);
                            }
                        }
                        ops.push(op("EMC", vec![]));
                    }
                    ops.push(op("ET", vec![]));
                    for line in underlines {
                        ops.push(op("re", nums(&line)));
                        ops.push(op("f", vec![]));
                    }
                }
            }
            ops.push(op("Q", vec![]));
        }
        let bytes = Content { operations: ops }
            .encode()
            .map_err(|e| e.to_string())?;
        let content_id = pdf.add_object(Stream::new(lopdf::Dictionary::new(), bytes));
        let mut resources = dictionary! { "Font" => font_resources.clone(), "XObject" => xobjects };
        if let Some(space) = &cmyk_space {
            resources.set("ColorSpace", dictionary! { "CS1" => space.clone() });
        }
        let mut page_dictionary = dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => nums(&[0.0,0.0,pw,ph]), "BleedBox" => nums(&[0.0,0.0,pw,ph]),
            "TrimBox" => nums(&[b,b,b+s.width*PT,b+s.height*PT]),
            "Resources" => resources,
            "Contents" => content_id
        };
        if pdfx {
            page_dictionary.set("Group", dictionary! { "Type" => "Group", "S" => "Transparency", "CS" => "DeviceCMYK", "I" => true, "K" => false });
        }
        let page_id = pdf.add_object(page_dictionary);
        kids.push(Object::Reference(page_id));
        progress(kids.len(), doc.pages.len());
        cancellation.check()?;
    }
    pdf.objects.insert(
        pages_id,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => doc.pages.len() as i64 }.into(),
    );
    let mut catalog_dict = dictionary! { "Type" => "Catalog", "Pages" => pages_id };
    if let Some(profile) = profile_id {
        let name = pipeline.profile_name.as_deref().unwrap_or("Custom CMYK");
        let intent = pdf.add_object(dictionary! {
            "Type" => "OutputIntent", "S" => "GTS_PDFX",
            "OutputConditionIdentifier" => pdf_string(name),
            "Info" => pdf_string(name), "DestOutputProfile" => profile
        });
        catalog_dict.set("OutputIntents", vec![Object::Reference(intent)]);
    }
    let producer = if pdfx {
        "Zine - PDF/X-4 export"
    } else if pipeline.is_cmyk() {
        "Zine - ICC CMYK print export"
    } else {
        "Zine - RGB review export"
    };
    let title = if pdfx && doc.title.trim().is_empty() {
        "Untitled"
    } else {
        &doc.title
    };
    let mut info_dict = dictionary! { "Title" => pdf_string(title), "Producer" => Object::string_literal(producer) };
    if pdfx {
        let metadata = crate::pdfx::metadata(title, producer)?;
        let packet = pdf.add_object(
            Stream::new(
                dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
                metadata.packet,
            )
            .with_compression(false),
        );
        catalog_dict.set("Metadata", packet);
        info_dict.set("GTS_PDFXVersion", Object::string_literal("PDF/X-4"));
        info_dict.set("Trapped", Object::Name(b"False".to_vec()));
        info_dict.set("Creator", Object::string_literal("Zine"));
        info_dict.set(
            "CreationDate",
            Object::string_literal(metadata.date.clone()),
        );
        info_dict.set("ModDate", Object::string_literal(metadata.date));
        pdf.trailer.set(
            "ID",
            vec![
                Object::String(
                    metadata.document_id.to_vec(),
                    lopdf::StringFormat::Hexadecimal,
                ),
                Object::String(
                    metadata.document_id.to_vec(),
                    lopdf::StringFormat::Hexadecimal,
                ),
            ],
        );
    }
    let catalog = pdf.add_object(catalog_dict);
    let info = pdf.add_object(info_dict);
    pdf.trailer.set("Root", catalog);
    pdf.trailer.set("Info", info);
    cancellation.check()?;
    pdf.compress();
    cancellation.check()?;
    // Finish into a sibling temporary file first: encoding or disk-write failures
    // must not truncate an existing PDF. Rename failure also preserves it.
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = parent.join(format!(".zine-export-{}-{stamp}.tmp", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| format!("Cannot create PDF output: {e}"))?;
        cancellation.check()?;
        pdf.save_to(&mut crate::cancellation::CancelWriter {
            writer: &mut file,
            token: cancellation,
        })
        .map_err(|e| format!("Cannot write PDF: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Cannot finish PDF: {e}"))?;
        drop(file);
        if pdfx {
            // Reopen the serialized file rather than trusting its in-memory graph.
            // A failed check never replaces the existing destination.
            crate::pdfx::audit_file(&temp)?.ensure_passed()?;
        }
        cancellation.check()?;
        std::fs::rename(&temp, output)
            .map_err(|e| format!("Cannot replace PDF destination: {e}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Asset, ImageFit, ImageTransform, Object as Frame, TextFont};
    fn logical_lines(operations: &[Operation]) -> Vec<String> {
        operations
            .iter()
            .filter(|op| op.operator == "BDC")
            .map(|op| {
                assert_eq!(op.operands[0].as_name().unwrap(), b"Span");
                let bytes = op.operands[1]
                    .as_dict()
                    .unwrap()
                    .get(b"ActualText")
                    .unwrap()
                    .as_str()
                    .unwrap();
                assert_eq!(&bytes[..2], &[0xfe, 0xff]);
                assert_eq!(bytes.len() % 2, 0);
                let units: Vec<_> = bytes[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|unit| u16::from_be_bytes(*unit))
                    .collect();
                String::from_utf16(&units).unwrap()
            })
            .collect()
    }
    fn first_glyph_positions(operations: &[Operation]) -> Vec<[f32; 2]> {
        let mut positions = Vec::new();
        let mut next = false;
        for op in operations {
            if op.operator == "BDC" {
                next = true;
            }
            if next && op.operator == "Tm" {
                positions.push([
                    op.operands[4].as_float().unwrap(),
                    op.operands[5].as_float().unwrap(),
                ]);
                next = false;
            }
        }
        positions
    }

    #[test]
    fn text_frame_fill_and_stroke_are_rotated_vectors_outside_the_text_clip_in_all_outputs() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [
            PrintColorMode::Rgb,
            PrintColorMode::Cmyk,
            PrintColorMode::PdfX4,
        ] {
            for (fill, stroke) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut doc = example();
                doc.next_id = 102;
                doc.settings.print.mode = mode;
                let ObjectKind::Text {
                    box_style,
                    rotation,
                    ..
                } = &mut doc.pages[1].objects[0].kind
                else {
                    panic!()
                };
                *box_style = crate::model::TextBoxStyle {
                    fill_enabled: fill,
                    fill: [240, 200, 80],
                    stroke: stroke.then_some([10, 30, 190]),
                    stroke_width: 1.2,
                };
                *rotation = 27.;
                let path = dir.path().join("text-frame.pdf");
                export_pdf(&doc, &dir.path().join("source.zine"), &path).unwrap();
                let pdf = Pdf::load(&path).unwrap();
                let ops = Content::decode(&pdf.get_page_content(pdf.get_pages()[&2]).unwrap())
                    .unwrap()
                    .operations;
                let clip = ops.iter().position(|o| o.operator == "W").unwrap();
                assert!(ops[..clip].iter().any(|o| o.operator == "cm"));
                if fill || stroke {
                    let operator = if fill {
                        if stroke {
                            "B"
                        } else {
                            "f"
                        }
                    } else {
                        "S"
                    };
                    assert_eq!(
                        ops[clip - 2].operator,
                        operator,
                        "frame painted before glyph clip"
                    );
                    if stroke {
                        assert!(ops[..clip].iter().any(|o| o.operator
                            == if mode == PrintColorMode::Rgb {
                                "RG"
                            } else {
                                "SCN"
                            }));
                        assert!(ops[..clip].iter().any(|o| o.operator == "w"
                            && (o.operands[0].as_float().unwrap() - 1.2 * PT).abs() < 0.001));
                    }
                } else {
                    assert!(!ops.iter().any(|o| o.operator == "B" || o.operator == "S"));
                    assert_eq!(
                        ops.iter().filter(|o| o.operator == "f").count(),
                        1,
                        "legacy frame is transparent"
                    );
                }
                assert!(ops[clip..].iter().any(|o| o.operator == "Tj"));
                if mode == PrintColorMode::PdfX4 {
                    assert!(crate::pdfx::audit_file(&path).unwrap().passed);
                }
            }
        }
    }
    fn example() -> Document {
        let mut doc = Document::default();
        doc.pages.truncate(2);
        doc.pages[0].objects.push(Frame {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id: 100,
            x: -3.0,
            y: 10.0,
            width: 30.0,
            height: 20.0,
            kind: ObjectKind::Rectangle {
                color: [210, 50, 20],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.,
            },
        });
        doc.pages[1].objects.push(Frame {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id: 101,
            x: 10.0,
            y: 15.0,
            width: 50.0,
            height: 20.0,
            kind: ObjectKind::Text {
                text: "A zine caption".into(),
                size: 12.0,
                color: [20; 3],
                font: Default::default(),
                alignment: Default::default(),
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        doc
    }
    #[test]
    fn ellipse_and_line_export_as_rotatable_vectors_with_independent_colors() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [PrintColorMode::Rgb, PrintColorMode::Cmyk] {
            for shape in [
                crate::model::ShapeKind::Ellipse,
                crate::model::ShapeKind::Line,
            ] {
                let mut doc = example();
                doc.settings.print.mode = mode;
                doc.pages[0].objects[0].kind = ObjectKind::Shape {
                    shape,
                    color: [230, 120, 25],
                    fill_enabled: true,
                    stroke: Some([10, 30, 190]),
                    stroke_width: 1.2,
                    rotation: 32.,
                };
                let path = dir.path().join("shape.pdf");
                export_pdf(&doc, &dir.path().join("shape.zine"), &path).unwrap();
                let pdf = Pdf::load(&path).unwrap();
                let content =
                    Content::decode(&pdf.get_page_content(pdf.get_pages()[&1]).unwrap()).unwrap();
                let ops = content.operations;
                assert!(ops.iter().any(|o| o.operator == "cm"));
                assert!(ops.iter().any(|o| o.operator
                    == if mode == PrintColorMode::Rgb {
                        "RG"
                    } else {
                        "SCN"
                    }));
                if shape == crate::model::ShapeKind::Ellipse {
                    assert_eq!(ops.iter().filter(|o| o.operator == "c").count(), 4);
                    assert!(ops.iter().any(|o| o.operator == "B"));
                } else {
                    assert!(ops.iter().any(|o| o.operator == "l"));
                    assert!(ops.iter().any(|o| o.operator == "S"));
                    assert!(!ops.iter().any(|o| o.operator == "B"));
                }
                assert!(!ops.iter().any(|o| o.operator == "W"));
            }
        }
    }

    #[test]
    fn rectangle_exports_rotation_and_independent_fill_and_stroke() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rectangle.pdf");
        let mut doc = example();
        doc.pages[0].objects[0].kind = ObjectKind::Rectangle {
            color: [200, 10, 20],
            fill_enabled: false,
            stroke: Some([10, 30, 190]),
            stroke_width: 1.2,
            rotation: 32.,
        };
        export_pdf(&doc, &dir.path().join("test.zine"), &path).unwrap();
        let pdf = Pdf::load(&path).unwrap();
        let page = pdf.get_pages()[&1];
        let content = Content::decode(&pdf.get_page_content(page).unwrap()).unwrap();
        assert!(content.operations.iter().any(|o| o.operator == "cm"));
        assert!(content.operations.iter().any(|o| o.operator == "RG"));
        assert!(content.operations.iter().any(|o| o.operator == "S"));
        assert!(content
            .operations
            .iter()
            .any(|o| o.operator == "w"
                && (o.operands[0].as_float().unwrap() - 1.2 * PT).abs() < 0.001));
        assert!(!content.operations.iter().any(|o| o.operator == "W"));
        doc.pages[0].objects[0].kind = ObjectKind::Rectangle {
            color: [200, 10, 20],
            fill_enabled: true,
            stroke: Some([10, 30, 190]),
            stroke_width: 0.5,
            rotation: 0.,
        };
        export_pdf(&doc, &dir.path().join("test.zine"), &path).unwrap();
        let pdf = Pdf::load(path).unwrap();
        let content = Content::decode(&pdf.get_page_content(pdf.get_pages()[&1]).unwrap()).unwrap();
        assert!(content.operations.iter().any(|o| o.operator == "B"));
    }
    #[test]
    fn rich_text_embeds_range_faces_preserves_baselines_and_exports_underlines() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("rich.pdf");
        let mut doc = Document::default();
        doc.pages.truncate(1);
        doc.settings.print.mode = PrintColorMode::PdfX4;
        let id = doc.id();
        doc.pages[0].objects.push(Frame {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 10.,
            y: 10.,
            width: 100.,
            height: 30.,
            kind: ObjectKind::Text {
                text: "Hello bold tail".into(),
                size: 14.,
                font: TextFont::Sans,
                alignment: crate::model::TextAlign::Left,
                color: [20; 3],
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: vec![crate::model::TextRun {
                    start: 6,
                    end: 10,
                    font: Some(TextFont::SansBold),
                    size: Some(20.),
                    underline: Some(true),
                }],
            },
        });
        doc.validate().unwrap();
        export_pdf(&doc, &directory.path().join("Rich.zine"), &output).unwrap();
        let pdf = Pdf::load(&output).unwrap();
        crate::pdfx::audit(&pdf).ensure_passed().unwrap();
        let page = pdf.get_pages()[&1];
        let operations = Content::decode(&pdf.get_page_content(page).unwrap())
            .unwrap()
            .operations;
        assert_eq!(logical_lines(&operations), vec!["Hello bold tail"]);
        let sizes = operations
            .iter()
            .filter(|o| o.operator == "Tf")
            .map(|o| o.operands[1].as_float().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(sizes, vec![14., 20., 14.]);
        let baselines = operations
            .iter()
            .filter(|o| o.operator == "Tm")
            .map(|o| o.operands[5].as_float().unwrap())
            .collect::<Vec<_>>();
        let layouts = crate::typography::layout_document(&doc);
        let glyph_count: usize = layouts[&id]
            .lines
            .iter()
            .flat_map(|line| &line.spans)
            .map(|span| span.glyphs.len())
            .sum();
        assert_eq!(baselines.len(), glyph_count);
        assert!(glyph_count > 3);
        assert!(baselines
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() < 0.001));
        let finish = operations.iter().position(|o| o.operator == "ET").unwrap();
        let underline = operations[finish + 1..]
            .iter()
            .find(|o| o.operator == "re")
            .unwrap();
        assert!(
            (underline.operands[2].as_float().unwrap()
                - crate::typography::text_width("bold", TextFont::SansBold, 20.) * PT)
                .abs()
                < 0.001
        );
    }
    #[test]
    fn exports_ordered_pages_with_bleed_boxes_and_vector_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proof.pdf");
        let doc = example();
        export_pdf(&doc, &dir.path().join("test.zine"), &path).unwrap();
        let pdf = Pdf::load(&path).unwrap();
        let pages = pdf.get_pages();
        assert_eq!(pages.len(), 2);
        let first = pdf.get_object(pages[&1]).unwrap().as_dict().unwrap();
        let trim = first.get(b"TrimBox").unwrap().as_array().unwrap();
        assert!((trim[0].as_float().unwrap() - 3.0 * PT).abs() < 0.001);
        assert!((trim[2].as_float().unwrap() - 151.0 * PT).abs() < 0.001);
        assert_eq!(
            first.get(b"BleedBox").unwrap(),
            first.get(b"MediaBox").unwrap()
        );
        let first_ops = Content::decode(&pdf.get_page_content(pages[&1]).unwrap()).unwrap();
        assert!(first_ops.operations.iter().any(|o| o.operator == "re"));
        let text_ops = Content::decode(&pdf.get_page_content(pages[&2]).unwrap()).unwrap();
        assert_eq!(logical_lines(&text_ops.operations), vec!["A zine caption"]);
    }
    #[test]
    fn images_keep_source_dimensions_transparency_and_clip() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([22, 100, 255, 128]))
            .save(dir.path().join("photo.png"))
            .unwrap();
        let mut doc = example();
        doc.assets.push(Asset {
            id: 200,
            name: "photo.png".into(),
            path: "photo.png".into(),
            width: 40,
            height: 20,
            folder: String::new(),
            tags: vec![],
        });
        doc.pages[0].objects.push(Frame {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id: 201,
            x: 10.0,
            y: 10.0,
            width: 20.0,
            height: 20.0,
            kind: ObjectKind::Image {
                asset_id: 200,
                fit: ImageFit::Fill,
                crop_x: 1.0,
                crop_y: 0.5,
                transform: None,
                stroke: None,
                stroke_width: 0.3,
            },
        });
        let path = dir.path().join("image.pdf");
        export_pdf(&doc, &dir.path().join("test.zine"), &path).unwrap();
        let pdf = Pdf::load(path).unwrap();
        let image = pdf
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .find(|s| s.dict.has(b"SMask"))
            .unwrap();
        assert_eq!(image.dict.get(b"Width").unwrap().as_i64().unwrap(), 40);
        assert_eq!(image.dict.get(b"Height").unwrap().as_i64().unwrap(), 20);
        let ops = Content::decode(&pdf.get_page_content(pdf.get_pages()[&1]).unwrap()).unwrap();
        assert!(ops.operations.iter().any(|o| o.operator == "W"));
        let matrix = ops.operations.iter().find(|o| o.operator == "cm").unwrap();
        assert!((matrix.operands[0].as_float().unwrap() - 40.0 * PT).abs() < 0.001);
        assert!((matrix.operands[4].as_float().unwrap() - (-7.0 * PT)).abs() < 0.001);
    }
    fn transformed_image_doc(transform: Option<ImageTransform>) -> Document {
        let mut doc = example();
        doc.assets.push(Asset {
            id: 200,
            name: "photo.png".into(),
            path: "photo.png".into(),
            width: 40,
            height: 20,
            folder: String::new(),
            tags: vec![],
        });
        doc.pages[0].objects = vec![Frame {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id: 201,
            x: 10.,
            y: 10.,
            width: 20.,
            height: 20.,
            kind: ObjectKind::Image {
                asset_id: 200,
                fit: ImageFit::Fill,
                crop_x: 0.5,
                crop_y: 0.5,
                transform,
                stroke: None,
                stroke_width: 0.3,
            },
        }];
        doc
    }
    fn exported_ops(doc: &Document) -> Content {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(40, 20, image::Rgb([255, 0, 0]))
            .save(dir.path().join("photo.png"))
            .unwrap();
        let path = dir.path().join("proof.pdf");
        export_pdf(doc, &dir.path().join("test.zine"), &path).unwrap();
        let pdf = Pdf::load(path).unwrap();
        Content::decode(&pdf.get_page_content(pdf.get_pages()[&1]).unwrap()).unwrap()
    }
    fn assert_numbers(operation: &Operation, expected: &[f32]) {
        assert_eq!(operation.operands.len(), expected.len());
        for (actual, expected) in operation.operands.iter().zip(expected) {
            assert!(
                (actual.as_float().unwrap() - expected).abs() < 0.002,
                "{}: {:?} != {:?}",
                operation.operator,
                operation.operands,
                expected
            );
        }
    }
    #[test]
    fn rotated_source_keeps_fixed_crop_and_maps_pdf_image_orientation() {
        let doc = transformed_image_doc(Some(ImageTransform {
            frame_rotation: 0.,
            source: [0., 40., -20., 0., 20., -10.],
        }));
        let ops = exported_ops(&doc);
        let height = (doc.settings.height + 2. * doc.settings.bleed) * PT;
        let matrix = ops.operations.iter().find(|o| o.operator == "cm").unwrap();
        assert_numbers(
            matrix,
            &[0., -40. * PT, 20. * PT, 0., 13. * PT, height - 3. * PT],
        );
        let crop = ops.operations.iter().find(|o| o.operator == "m").unwrap();
        assert_numbers(crop, &[13. * PT, height - 13. * PT]);
        assert!(ops
            .operations
            .windows(3)
            .any(|ops| ops[0].operator == "h" && ops[1].operator == "W" && ops[2].operator == "n"));
    }
    #[test]
    fn mirrored_original_exports_reflected_pixels_with_unchanged_crop() {
        for horizontal in [false, true] {
            let mut doc = transformed_image_doc(None);
            let mut g = ImageGeometry::resolve(&doc.pages[0].objects[0], &doc.assets[0]).unwrap();
            let frame = g.frame;
            g.mirror_source(horizontal);
            g.write(&mut doc.pages[0].objects[0]);
            let restored: Document =
                serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
            assert_eq!(restored, doc);
            assert_eq!(g.frame, frame);
            let ops = exported_ops(&doc);
            let matrix = ops.operations.iter().find(|o| o.operator == "cm").unwrap();
            let a = matrix.operands[0].as_float().unwrap();
            let b = matrix.operands[1].as_float().unwrap();
            let c = matrix.operands[2].as_float().unwrap();
            let d = matrix.operands[3].as_float().unwrap();
            assert!(a * d - b * c < 0.);
            assert_eq!(a < 0., horizontal);
            assert_eq!(d < 0., !horizontal);
            let crop = ops.operations.iter().find(|o| o.operator == "m").unwrap();
            let height = (doc.settings.height + 2. * doc.settings.bleed) * PT;
            assert_numbers(crop, &[13. * PT, height - 13. * PT]);
            g.mirror_source(horizontal);
            let original = ImageGeometry::resolve(
                &transformed_image_doc(None).pages[0].objects[0],
                &doc.assets[0],
            )
            .unwrap();
            assert_eq!(g, original);
        }
    }

    #[test]
    fn cropped_frame_rotation_composes_with_source_and_survives_roundtrip() {
        let doc = transformed_image_doc(Some(ImageTransform {
            frame_rotation: 90.,
            source: [40., 0., 0., 20., -10., 0.],
        }));
        let restored: Document =
            serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        assert_eq!(restored, doc);
        let ops = exported_ops(&restored);
        let height = (doc.settings.height + 2. * doc.settings.bleed) * PT;
        assert_numbers(
            ops.operations.iter().find(|o| o.operator == "cm").unwrap(),
            &[0., -40. * PT, 20. * PT, 0., 13. * PT, height - 3. * PT],
        );
        let corners: Vec<_> = ops
            .operations
            .iter()
            .filter(|o| o.operator == "m" || o.operator == "l")
            .collect();
        for (corner, [x, y]) in
            corners
                .into_iter()
                .zip([[30., 10.], [30., 30.], [10., 30.], [10., 10.]])
        {
            assert_numbers(corner, &[(3. + x) * PT, height - (3. + y) * PT]);
        }
        assert!(preflight(&doc, None)
            .iter()
            .any(|message| message.contains("25 ppi")));
    }
    #[test]
    fn rejects_nonfinite_and_overflowing_image_transforms_before_output() {
        let mut doc = transformed_image_doc(Some(ImageTransform {
            frame_rotation: 0.,
            source: [40., 0., 0., 20., f32::MAX, 0.],
        }));
        assert!(validate(&doc).unwrap_err().contains("overflowing"));
        if let ObjectKind::Image {
            transform: Some(transform),
            ..
        } = &mut doc.pages[0].objects[0].kind
        {
            transform.source[4] = f32::NAN;
        }
        assert!(validate(&doc).is_err());
    }
    #[test]
    fn cmyk_print_embeds_output_profile_converts_rasters_and_vector_ink() {
        let dir = tempfile::tempdir().unwrap();
        let rgb = [230, 40, 20];
        image::RgbaImage::from_pixel(40, 20, image::Rgba([rgb[0], rgb[1], rgb[2], 128]))
            .save(dir.path().join("photo.png"))
            .unwrap();
        let mut doc = transformed_image_doc(None);
        doc.settings.print.mode = PrintColorMode::Cmyk;
        let pipeline = ColorPipeline::new(&doc.settings.print).unwrap();
        let path = dir.path().join("print.pdf");
        export_pdf(&doc, &dir.path().join("project.zine"), &path).unwrap();
        let pdf = Pdf::load(path).unwrap();
        let catalog = pdf.catalog().unwrap();
        let intents = catalog.get(b"OutputIntents").unwrap().as_array().unwrap();
        let intent = pdf
            .get_object(intents[0].as_reference().unwrap())
            .unwrap()
            .as_dict()
            .unwrap();
        let profile_id = intent
            .get(b"DestOutputProfile")
            .unwrap()
            .as_reference()
            .unwrap();
        let profile = pdf.get_object(profile_id).unwrap().as_stream().unwrap();
        assert_eq!(profile.dict.get(b"N").unwrap().as_i64().unwrap(), 4);
        assert_eq!(
            profile.decompressed_content().unwrap(),
            pipeline.profile_bytes.clone().unwrap()
        );
        let image = pdf
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .find(|stream| stream.dict.has(b"SMask"))
            .unwrap();
        let mask = pdf
            .get_object(image.dict.get(b"SMask").unwrap().as_reference().unwrap())
            .unwrap()
            .as_stream()
            .unwrap();
        assert_eq!(mask.decompressed_content().unwrap(), vec![128; 40 * 20]);
        let space = image.dict.get(b"ColorSpace").unwrap().as_array().unwrap();
        assert_eq!(space[0].as_name().unwrap(), b"ICCBased");
        assert_eq!(space[1].as_reference().unwrap(), profile_id);
        let pixels = image.decompressed_content().unwrap();
        assert_eq!(pixels.len(), 40 * 20 * 4);
        assert_eq!(&pixels[..4], pipeline.pixels(&[rgb]));
        let first = pdf.get_pages()[&1];
        let page = pdf.get_object(first).unwrap().as_dict().unwrap();
        let resources = page.get(b"Resources").unwrap().as_dict().unwrap();
        assert!(resources
            .get(b"ColorSpace")
            .unwrap()
            .as_dict()
            .unwrap()
            .has(b"CS1"));
        let operations = Content::decode(&pdf.get_page_content(first).unwrap())
            .unwrap()
            .operations;
        assert!(!operations.iter().any(|op| op.operator == "rg"));
        let background = operations.iter().find(|op| op.operator == "scn").unwrap();
        assert_numbers(background, &pipeline.color(doc.settings.background));
        assert!(operations
            .iter()
            .any(|op| op.operator == "cs" && op.operands[0].as_name().unwrap() == b"CS1"));
        // Text on the second page is also separated into the same ICC space.
        let text_ops = Content::decode(&pdf.get_page_content(pdf.get_pages()[&2]).unwrap())
            .unwrap()
            .operations;
        assert!(text_ops
            .iter()
            .any(|op| op.operator == "scn" && op.operands.len() == 4));
    }
    #[test]
    fn embeds_true_type_cid_font_and_unicode_map_for_portable_print() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("font.pdf");
        export_pdf(&example(), &dir.path().join("project.zine"), &path).unwrap();
        let pdf = Pdf::load(path).unwrap();
        let font = pdf
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .find(|dict| dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Type0"))
            .unwrap();
        assert_eq!(
            font.get(b"Encoding").unwrap().as_name().unwrap(),
            b"Identity-H"
        );
        let descendants = font.get(b"DescendantFonts").unwrap().as_array().unwrap();
        assert_eq!(descendants.len(), 1);
        let descendant = pdf
            .get_dictionary(descendants[0].as_reference().unwrap())
            .unwrap();
        assert_eq!(
            descendant.get(b"Subtype").unwrap().as_name().unwrap(),
            b"CIDFontType2"
        );
        let descriptor = pdf
            .get_object(
                descendant
                    .get(b"FontDescriptor")
                    .unwrap()
                    .as_reference()
                    .unwrap(),
            )
            .unwrap()
            .as_dict()
            .unwrap();
        let font_file = pdf
            .get_object(
                descriptor
                    .get(b"FontFile2")
                    .unwrap()
                    .as_reference()
                    .unwrap(),
            )
            .unwrap()
            .as_stream()
            .unwrap();
        assert_eq!(
            font_file.decompressed_content().unwrap().as_slice(),
            TextFont::Mono.bytes().as_ref()
        );
        let used: std::collections::HashSet<_> = "A zine caption".chars().collect();
        let widths = descendant.get(b"W").unwrap().as_array().unwrap();
        assert_eq!(widths[0].as_i64().unwrap(), 1);
        assert_eq!(widths[1].as_array().unwrap().len(), used.len());
        let map = pdf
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
        assert_eq!(map.len(), (used.len() + 1) * 2);
        let font_data = TextFont::Mono.bytes();
        let face = ttf_parser::Face::parse(&font_data, 0).unwrap();
        let expected_glyphs: std::collections::HashSet<_> = used
            .iter()
            .map(|character| face.glyph_index(*character).unwrap().0)
            .collect();
        let mapped_glyphs = map[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|bytes| u16::from_be_bytes(*bytes))
            .collect();
        assert_eq!(expected_glyphs, mapped_glyphs);
        let cmap = pdf
            .get_object(font.get(b"ToUnicode").unwrap().as_reference().unwrap())
            .unwrap()
            .as_stream()
            .unwrap()
            .decompressed_content()
            .unwrap();
        let cmap = String::from_utf8(cmap).unwrap();
        assert!(cmap.contains("<0000> <FFFF>"));
        assert!(cmap.contains(" <0041>"));
        assert!(cmap.contains(" <0061>"));
        assert!(pdf
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .all(|dict| !matches!(
                dict.get(b"BaseFont").ok().and_then(|o| o.as_name().ok()),
                Some(b"Courier")
            )));
    }
    #[test]
    fn missing_or_invalid_print_profile_preserves_existing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("print.pdf");
        std::fs::write(&path, b"previous output").unwrap();
        let mut doc = example();
        doc.settings.print.mode = PrintColorMode::Cmyk;
        doc.settings.print.profile = "unavailable".into();
        assert!(export_pdf(&doc, &dir.path().join("project.zine"), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"previous output");
        doc.settings.print.profile = "custom".into();
        doc.settings.print.custom_profile = Some(crate::model::IccProfile {
            name: "bad".into(),
            bytes: vec![0; 128],
        });
        assert!(preflight(&doc, None)
            .iter()
            .any(|message| message.contains("ICC")));
        assert!(export_pdf(&doc, &dir.path().join("project.zine"), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"previous output");
    }
    #[test]
    fn exports_covered_unicode_but_refuses_missing_glyphs_and_images_without_replacing_output() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = example();
        let output = dir.path().join("unicode.pdf");
        let project = dir.path().join("test.zine");
        if let ObjectKind::Text { text, .. } = &mut doc.pages[1].objects[0].kind {
            *text = "café".into();
        }
        export_pdf(&doc, &project, &output).unwrap();
        let pdf = Pdf::load(&output).unwrap();
        let content = Content::decode(&pdf.get_page_content(pdf.get_pages()[&2]).unwrap()).unwrap();
        assert_eq!(logical_lines(&content.operations), vec!["café"]);
        let previous = std::fs::read(&output).unwrap();
        if let ObjectKind::Text { text, .. } = &mut doc.pages[1].objects[0].kind {
            *text = "missing \u{10ffff}".into();
        }
        assert!(export_pdf(&doc, &project, &output)
            .unwrap_err()
            .contains("U+10FFFF"));
        assert_eq!(std::fs::read(&output).unwrap(), previous);
        doc.pages[1].objects[0].kind = ObjectKind::Image {
            asset_id: 999,
            fit: ImageFit::Fit,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        };
        assert!(export_pdf(&doc, &project, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), previous);
        assert!(export_pdf(&doc, &project, &dir.path().join("missing-image.pdf")).is_err());
        assert!(!dir.path().join("missing-image.pdf").exists());
    }

    #[test]
    fn protects_existing_output_project_and_originals() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("test.zine");
        let output = dir.path().join("proof.pdf");
        std::fs::write(&project, b"project sentinel").unwrap();
        std::fs::write(&output, b"previous PDF sentinel").unwrap();
        let mut doc = example();
        assert!(export_pdf(&doc, &project, &project).is_err());
        assert_eq!(std::fs::read(&project).unwrap(), b"project sentinel");
        if let ObjectKind::Text { text, .. } = &mut doc.pages[1].objects[0].kind {
            *text = "invalid\u{0001}control".into();
        }
        assert!(preflight(&doc, Some(&project))
            .iter()
            .any(|w| w.contains("unsupported")));
        assert!(export_pdf(&doc, &project, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"previous PDF sentinel");
        doc = example();
        doc.assets.push(Asset {
            id: 200,
            name: "original".into(),
            path: "original.png".into(),
            width: 40,
            height: 20,
            folder: String::new(),
            tags: vec![],
        });
        let original = dir.path().join("original.png");
        std::fs::write(&original, b"original sentinel").unwrap();
        assert!(export_pdf(&doc, &project, &original).is_err());
        assert_eq!(std::fs::read(&original).unwrap(), b"original sentinel");
        export_pdf(&doc, &project, &output).unwrap();
        assert!(Pdf::load(&output).is_ok());
        assert!(!std::fs::read_dir(dir.path()).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".zine-export-")));
    }

    #[test]
    fn selected_fonts_alignment_and_linked_story_match_pdf_operators() {
        use crate::model::TextAlign;
        let mut doc = example();
        let mut continuation = doc.pages[1].objects[0].clone();
        continuation.id = 102;
        continuation.x = 70.;
        continuation.width = 60.;
        continuation.height = 30.;
        if let ObjectKind::Text {
            text,
            font,
            alignment,
            ..
        } = &mut continuation.kind
        {
            text.clear();
            *font = TextFont::SansBold;
            *alignment = TextAlign::Right;
        }
        if let ObjectKind::Text {
            text,
            font,
            alignment,
            next_frame,
            ..
        } = &mut doc.pages[1].objects[0].kind
        {
            *text = "First line\nSecond line\nThird line".into();
            *font = TextFont::Sans;
            *alignment = TextAlign::Center;
            *next_frame = Some(102);
        }
        doc.pages[1].objects[0].height = crate::typography::line_height(12.) + 0.001;
        doc.pages[1].objects.push(continuation);
        let layouts = crate::typography::layout_document(&doc);
        assert_eq!(layouts[&101].lines.len(), 1);
        assert_eq!(layouts[&102].lines.len(), 2);
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("linked.pdf");
        export_pdf(&doc, &dir.path().join("project.zine"), &output).unwrap();
        let pdf = Pdf::load(output).unwrap();
        let operations = Content::decode(&pdf.get_page_content(pdf.get_pages()[&2]).unwrap())
            .unwrap()
            .operations;
        let fonts: Vec<_> = operations
            .iter()
            .filter(|o| o.operator == "Tf")
            .map(|o| o.operands[0].as_name().unwrap())
            .collect();
        assert_eq!(fonts, vec![b"F2".as_slice(), b"F3".as_slice()]);
        assert_eq!(
            logical_lines(&operations),
            vec!["First line", "Second line", "Third line"]
        );
        let positions = first_glyph_positions(&operations);
        assert_eq!(positions.len(), 3);
        for (index, (id, line_index, object_x)) in [(101, 0, 10.), (102, 0, 70.), (102, 1, 70.)]
            .into_iter()
            .enumerate()
        {
            let line = &layouts[&id].lines[line_index];
            let first = &line.spans[0].glyphs[0];
            assert!(
                (positions[index][0]
                    - (doc.settings.bleed + object_x + line.x + line.spans[0].x + first.x) * PT)
                    .abs()
                    < 0.001
            );
            assert!(
                (positions[index][1]
                    - (doc.settings.height + doc.settings.bleed - 15. - line.baseline + first.y)
                        * PT)
                    .abs()
                    < 0.001
            );
        }
        // Each proportional face embeds used CID advances rather than a fixed
        // 600-unit legacy width. Both linked-frame styles must be present.
        let cid_fonts: Vec<_> = pdf
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .filter(|font| {
                font.get(b"Subtype")
                    .ok()
                    .and_then(|value| value.as_name().ok())
                    == Some(b"CIDFontType2")
            })
            .collect();
        assert_eq!(cid_fonts.len(), 2);
        for font in cid_fonts {
            let widths = font.get(b"W").unwrap().as_array().unwrap()[1]
                .as_array()
                .unwrap();
            assert!(widths.len() > 1);
            assert!(widths.iter().skip(1).any(|width| width != &widths[0]));
        }
    }
    #[test]
    fn page_background_overrides_and_default_fill_entire_bleed_in_rgb_and_cmyk() {
        for mode in [PrintColorMode::Rgb, PrintColorMode::Cmyk] {
            let mut doc = example();
            doc.settings.print.mode = mode;
            doc.pages[0].background = Some([23, 71, 109]);
            let dir = tempfile::tempdir().unwrap();
            let output = dir.path().join("background.pdf");
            export_pdf(&doc, &dir.path().join("project.zine"), &output).unwrap();
            let pdf = Pdf::load(output).unwrap();
            let pipeline = ColorPipeline::new(&doc.settings.print).unwrap();
            for (index, page) in pdf.get_pages() {
                let operations = Content::decode(&pdf.get_page_content(page).unwrap())
                    .unwrap()
                    .operations;
                let ink = operations
                    .iter()
                    .find(|o| {
                        o.operator
                            == if mode == PrintColorMode::Cmyk {
                                "scn"
                            } else {
                                "rg"
                            }
                    })
                    .unwrap();
                assert_numbers(
                    ink,
                    &pipeline.color(if index == 1 {
                        [23, 71, 109]
                    } else {
                        doc.settings.background
                    }),
                );
                let fill = operations.iter().find(|o| o.operator == "re").unwrap();
                assert_numbers(
                    fill,
                    &[
                        0.,
                        0.,
                        (doc.settings.width + 2. * doc.settings.bleed) * PT,
                        (doc.settings.height + 2. * doc.settings.bleed) * PT,
                    ],
                );
            }
        }
    }

    #[test]
    fn rotated_text_pdf_transforms_frame_clip_and_keeps_shared_baseline() {
        let mut doc = example();
        if let ObjectKind::Text { rotation, .. } = &mut doc.pages[1].objects[0].kind {
            *rotation = 90.;
        }
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("rotated.pdf");
        export_pdf(&doc, &directory.path().join("book.zine"), &output).unwrap();
        let pdf = Pdf::load(output).unwrap();
        let ops = Content::decode(&pdf.get_page_content(pdf.get_pages()[&2]).unwrap())
            .unwrap()
            .operations;
        let transform = ops.iter().position(|o| o.operator == "cm").unwrap();
        let x = (doc.settings.bleed + 10.) * PT;
        let y = (doc.settings.height + doc.settings.bleed - 35.) * PT;
        let w = 50. * PT;
        let h = 20. * PT;
        let cx = x + w / 2.;
        let cy = y + h / 2.;
        assert_numbers(&ops[transform], &[0., -1., 1., 0., cx - cy, cy + cx]);
        assert_eq!(ops[transform + 1].operator, "re");
        assert_numbers(&ops[transform + 1], &[x, y, w, h]);
        assert_eq!(ops[transform + 2].operator, "W");
        let baseline = ops.iter().find(|o| o.operator == "Tm").unwrap();
        assert_numbers(
            baseline,
            &[
                1.,
                0.,
                0.,
                1.,
                x,
                y + h - crate::typography::ascent(TextFont::Mono, 12.) * PT,
            ],
        );
        assert_eq!(logical_lines(&ops), vec!["A zine caption"]);
        let expected = crate::typography::layout_document(&doc);
        let glyphs: Vec<_> = expected[&101].lines[0]
            .spans
            .iter()
            .flat_map(|span| &span.glyphs)
            .collect();
        let matrices: Vec<_> = ops.iter().filter(|op| op.operator == "Tm").collect();
        assert_eq!(matrices.len(), glyphs.len());
        for (matrix, glyph) in matrices.into_iter().zip(glyphs) {
            assert!((matrix.operands[4].as_float().unwrap() - x - glyph.x * PT).abs() < 0.001);
            assert!(
                (matrix.operands[5].as_float().unwrap()
                    - baseline.operands[5].as_float().unwrap()
                    - glyph.y * PT)
                    .abs()
                    < 0.001
            );
        }
    }
}

#[cfg(test)]
mod svg_export_tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Document, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Vector.zine");
        let source = dir.path().join("drawing.SVG");
        std::fs::write(&source,r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><defs><linearGradient id="g"><stop stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient></defs><path d="M0 0H80V40H0Z" fill="url(#g)"/></svg>"##).unwrap();
        let mut doc = Document::default();
        doc.pages.truncate(1);
        assert!(crate::storage::import_assets(&project, &mut doc, &[source]).is_empty());
        let asset = doc.assets[0].id;
        let id = doc.id();
        doc.pages[0].objects.push(crate::model::Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 10.,
            y: 20.,
            width: 40.,
            height: 20.,
            kind: ObjectKind::Image {
                asset_id: asset,
                fit: crate::model::ImageFit::Fill,
                crop_x: 0.5,
                crop_y: 0.5,
                transform: None,
                stroke: None,
                stroke_width: 0.3,
            },
        });
        (dir, doc, project)
    }
    fn subtype(object: &Object, name: &[u8]) -> bool {
        object.as_stream().is_ok_and(|stream| {
            stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|value| value.as_name().is_ok_and(|value| value == name))
        })
    }
    #[test]
    fn ordinary_rgb_svg_export_keeps_vector_form_and_gradients() {
        let (dir, doc, project) = fixture();
        let output = dir.path().join("vectors.pdf");
        export_pdf(&doc, &project, &output).unwrap();
        let pdf = Pdf::load(&output).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        assert!(pdf.objects.values().any(|object| subtype(object, b"Form")));
        assert!(!pdf.objects.values().any(|object| subtype(object, b"Image")));
        assert!(!preflight(&doc, Some(&project))
            .iter()
            .any(|warning| warning.contains("effective resolution")));
    }
    #[test]
    fn print_svg_export_uses_print_resolution_and_profile_managed_pixels() {
        for mode in [PrintColorMode::Cmyk, PrintColorMode::PdfX4] {
            let (dir, mut doc, project) = fixture();
            doc.settings.print.mode = mode;
            let output = dir.path().join("print.pdf");
            export_pdf(&doc, &project, &output).unwrap();
            let pdf = Pdf::load(&output).unwrap();
            let images: Vec<_> = pdf
                .objects
                .values()
                .filter(|object| subtype(object, b"Image"))
                .collect();
            assert!(!images.is_empty());
            assert!(images.iter().any(|object| object
                .as_stream()
                .unwrap()
                .dict
                .get(b"Width")
                .unwrap()
                .as_i64()
                .unwrap()
                >= 470));
            assert!(images.iter().any(|object| object
                .as_stream()
                .unwrap()
                .dict
                .get(b"ColorSpace")
                .unwrap()
                .as_array()
                .is_ok_and(|array| array[0].as_name().is_ok_and(|name| name == b"ICCBased"))));
            assert!(preflight(&doc, Some(&project))
                .iter()
                .any(|warning| warning.contains("SVG is rasterized at 300 ppi")));
        }
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use crate::cancellation::CancellationToken;
    #[test]
    fn cancel_during_page_composition_preserves_existing_pdf_and_leaves_no_temporary_file() {
        let temp = tempfile::tempdir().unwrap();
        let output = temp.path().join("output.pdf");
        let project = temp.path().join("project.zine");
        std::fs::write(&output, b"existing PDF sentinel").unwrap();
        let token = CancellationToken::default();
        let mut pages = Vec::new();
        let result = export_pdf_with_progress(
            &Document::default(),
            &project,
            &output,
            &token,
            |done, total| {
                pages.push((done, total));
                token.cancel();
            },
        );
        assert_eq!(result.unwrap_err(), "Operation cancelled.");
        assert_eq!(pages.len(), 1);
        assert_eq!(std::fs::read(&output).unwrap(), b"existing PDF sentinel");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }
    #[test]
    fn already_cancelled_export_creates_no_output() {
        let temp = tempfile::tempdir().unwrap();
        let output = temp.path().join("output.pdf");
        let token = CancellationToken::default();
        token.cancel();
        assert!(export_pdf_cancellable(
            &Document::default(),
            &temp.path().join("project.zine"),
            &output,
            &token
        )
        .is_err());
        assert!(!output.exists());
    }
}

#[cfg(test)]
mod glyph_diagnostic_tests {
    use super::*;
    #[test]
    fn missing_glyph_warning_identifies_font_character_code_and_remedy() {
        let layout = crate::typography::layout_frame(
            "\u{10ffff}",
            crate::model::TextFont::Sans,
            crate::model::TextAlign::Left,
            12.,
            100.,
            50.,
        );
        let warning = layout
            .lines
            .iter()
            .flat_map(|line| &line.spans)
            .find_map(missing_glyph_message)
            .expect("unsupported character must be diagnosed");
        assert!(warning.contains("U+10FFFF"));
        assert!(warning.contains(&crate::fonts::family(crate::model::TextFont::Sans)));
        assert!(warning.contains("Choose a font"));
    }
}
