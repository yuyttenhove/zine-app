//! Static SVG parsing, bounded previews, and vector PDF conversion.
//! SVG scripts are never executed and external resources are never resolved.
use resvg::{tiny_skia, usvg};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

pub const MAX_SVG_BYTES: u64 = 32 * 1024 * 1024;
pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("svg"))
}

fn font_database() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = usvg::fontdb::Database::new();
            for bytes in [
                include_bytes!("../assets/fonts/LiberationSans-Regular.ttf").as_slice(),
                include_bytes!("../assets/fonts/LiberationSans-Bold.ttf").as_slice(),
                include_bytes!("../assets/fonts/LiberationMono-Regular.ttf").as_slice(),
            ] {
                fonts.load_font_data(bytes.to_vec());
            }
            fonts.set_sans_serif_family("Liberation Sans");
            fonts.set_serif_family("Liberation Sans");
            fonts.set_monospace_family("Liberation Mono");
            Arc::new(fonts)
        })
        .clone()
}

pub fn parse_bytes(bytes: &[u8]) -> Result<usvg::Tree, String> {
    if bytes.len() as u64 > MAX_SVG_BYTES {
        return Err("SVG exceeds the 32 MB import limit".into());
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return Err("Import an uncompressed SVG file; SVGZ is not supported".into());
    }
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut nodes = 0usize;
    loop {
        match reader
            .read_event()
            .map_err(|error| format!("Unreadable SVG XML: {error}"))?
        {
            quick_xml::events::Event::DocType(_) => {
                return Err("SVG document types and entities are not supported".into())
            }
            quick_xml::events::Event::Eof => break,
            _ => {
                nodes += 1;
                if nodes > 250_000 {
                    return Err("SVG exceeds the supported complexity limit".into());
                }
            }
        }
    }
    let mut options = usvg::Options {
        fontdb: font_database(),
        font_family: "Liberation Sans".into(),
        ..Default::default()
    };
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    // usvg is a static renderer, not a browser or script engine. Restrict resource
    // resolution in both the root document and embedded SVGs to in-memory data.
    let tree = usvg::Tree::from_data(bytes, &options)
        .map_err(|error| format!("Unreadable SVG: {error}"))?;
    let size = tree.size();
    if size.width() > 100_000. || size.height() > 100_000. {
        return Err("SVG dimensions exceed 100000 units".into());
    }
    Ok(tree)
}
pub fn parse(path: &Path) -> Result<usvg::Tree, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > MAX_SVG_BYTES {
        return Err("SVG exceeds the 32 MB import limit".into());
    }
    parse_bytes(&std::fs::read(path).map_err(|error| error.to_string())?)
}
pub fn dimensions(path: &Path) -> Result<(u32, u32), String> {
    let size = parse(path)?.size();
    Ok((size.width().ceil() as u32, size.height().ceil() as u32))
}
/// Render within the requested bounds, preserving aspect ratio. The output is
/// straight-alpha sRGB RGBA, suitable for previews and profile-based conversion.
pub fn render(path: &Path, max_width: u32, max_height: u32) -> Result<image::RgbaImage, String> {
    let tree = parse(path)?;
    let size = tree.size();
    let scale =
        (max_width.max(1) as f32 / size.width()).min(max_height.max(1) as f32 / size.height());
    let width = (size.width() * scale).ceil().max(1.) as u32;
    let height = (size.height() * scale).ceil().max(1.) as u32;
    if u64::from(width) * u64::from(height) > 64 * 1024 * 1024 {
        return Err("SVG render exceeds the 64 megapixel limit".into());
    }
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("Cannot allocate SVG preview")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for pixel in pixmap.pixels() {
        let pixel = pixel.demultiply();
        rgba.extend_from_slice(&[pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]);
    }
    image::RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "Invalid SVG preview".into())
}
/// Convert to a one-page PDF. Paths, fills, strokes, clipping, and text remain
/// vector content; svg2pdf rasterizes SVG filter groups where necessary.
/// The result uses SVG RGB colors and must not be relabeled as CMYK/PDF/X.
pub fn to_pdf(path: &Path) -> Result<Vec<u8>, String> {
    let tree = parse(path)?;
    fn filter_extent(group: &usvg::Group, maximum: &mut f32) -> Result<(), String> {
        if !group.filters().is_empty() {
            let bounds = group
                .layer_bounding_box()
                .transform(group.transform())
                .ok_or("SVG filter bounds are invalid")?;
            *maximum = maximum.max(bounds.width()).max(bounds.height());
        }
        for node in group.children() {
            if let usvg::Node::Group(child) = node {
                filter_extent(child, maximum)?;
            }
            let mut error = None;
            node.subroots(|subroot| {
                if let Err(problem) = filter_extent(subroot, maximum) {
                    error = Some(problem);
                }
            });
            if let Some(error) = error {
                return Err(error);
            }
        }
        Ok(())
    }
    let mut extent = tree.size().width().max(tree.size().height());
    filter_extent(tree.root(), &mut extent)?;
    let options = svg2pdf::ConversionOptions {
        raster_scale: 1.5_f32.min(8000. / extent),
        ..Default::default()
    };
    svg2pdf::to_pdf(&tree, options, svg2pdf::PageOptions::default())
        .map_err(|error| format!("SVG PDF conversion failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><path d="M0 0H80V40H0Z" fill="#ff0000" opacity="0.5"/></svg>"##;
    #[test]
    fn svg_dimensions_transparency_and_pdf_paths_are_preserved() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("art.SVG");
        std::fs::write(&path, SVG).unwrap();
        assert_eq!(dimensions(&path).unwrap(), (80, 40));
        let rgba = render(&path, 400, 400).unwrap();
        assert_eq!(rgba.dimensions(), (400, 200));
        assert!(rgba.get_pixel(10, 10)[0] > 250);
        assert!((120..=135).contains(&rgba.get_pixel(10, 10)[3]));
        let pdf = lopdf::Document::load_mem(&to_pdf(&path).unwrap()).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        assert!(!pdf
            .objects
            .values()
            .any(|object| object.as_stream().is_ok_and(|stream| stream
                .dict
                .get(b"Subtype")
                .is_ok_and(|value| value.as_name().is_ok_and(|name| name == b"Image")))));
    }
    #[test]
    fn svg_external_file_references_are_not_loaded() {
        let directory = tempfile::tempdir().unwrap();
        let secret = directory.path().join("private.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
            .save(&secret)
            .unwrap();
        let path = directory.path().join("external.svg");
        std::fs::write(&path,format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image width="8" height="8" href="{}"/></svg>"#,secret.display())).unwrap();
        let rgba = render(&path, 8, 8).unwrap();
        assert!(rgba.pixels().all(|pixel| pixel[3] == 0));
    }
    #[test]
    fn malformed_or_oversized_svg_fails_cleanly() {
        assert!(parse_bytes(b"not svg").is_err());
        assert!(parse_bytes(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="100001" height="2"/>"#
        )
        .is_err());
    }
}
