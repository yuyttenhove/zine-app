//! Rasterize the same positioned font outlines used by print export.
//! Cached white alpha textures keep document colors and frame rotation independent.
use super::ImageGeometry;
use egui::{Color32, Context, Painter, Rect, TextureHandle};
use resvg::tiny_skia;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use zine::typography::TextSpan;

const MAX_TEXTURES: usize = 512;
const MAX_PIXELS: usize = 24 * 1024 * 1024;
const MAX_SIDE: usize = 4096;
const DENSITY_STEP: f32 = 1.25;

/// Reuse a slightly higher-resolution raster across a range of zoom/DPI
/// values. Text is only ever downscaled by at most the bucket step, avoiding a
/// new texture for every small zoom increment.
fn quantize_density(density: f32) -> f32 {
    if !(density.is_finite() && density > 0.) {
        return density;
    }
    let step = DENSITY_STEP.ln();
    ((density.ln() / step).ceil() * step).exp()
}

struct Raster {
    image: egui::ColorImage,
    // Bounds in local millimeters relative to the span baseline; y points down.
    bounds: [f32; 4],
}
#[derive(Clone)]
struct Cached {
    key: u64,
    texture: TextureHandle,
    bounds: [f32; 4],
    pixels: usize,
}
#[derive(Default)]
struct Cache {
    entries: VecDeque<Cached>,
    pixels: usize,
}
impl Cache {
    fn get(&mut self, key: u64) -> Option<Cached> {
        let index = self.entries.iter().position(|entry| entry.key == key)?;
        let entry = self.entries.remove(index)?;
        self.entries.push_back(entry.clone());
        Some(entry)
    }
    fn insert(&mut self, entry: Cached) {
        while self.entries.len() >= MAX_TEXTURES || self.pixels + entry.pixels > MAX_PIXELS {
            let Some(oldest) = self.entries.pop_front() else {
                break;
            };
            self.pixels -= oldest.pixels;
        }
        self.pixels += entry.pixels;
        self.entries.push_back(entry);
    }
}

fn cache(ctx: &Context) -> Arc<Mutex<Cache>> {
    ctx.data_mut(|data| {
        let id = egui::Id::new("shaped-outline-textures");
        if let Some(cache) = data.get_temp::<Arc<Mutex<Cache>>>(id) {
            cache
        } else {
            let cache = Arc::new(Mutex::new(Cache::default()));
            data.insert_temp(id, cache.clone());
            cache
        }
    })
}

fn key(span: &TextSpan, density: f32) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    span.font.hash(&mut hash);
    span.size.to_bits().hash(&mut hash);
    span.text.hash(&mut hash);
    density.to_bits().hash(&mut hash);
    for glyph in &span.glyphs {
        glyph.glyph_id.hash(&mut hash);
        glyph.x.to_bits().hash(&mut hash);
        glyph.y.to_bits().hash(&mut hash);
    }
    hash.finish()
}

struct Outline<'a> {
    path: &'a mut tiny_skia::PathBuilder,
    scale: f32,
    x: f32,
    y: f32,
}
impl ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path
            .move_to(self.x + x * self.scale, self.y - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path
            .line_to(self.x + x * self.scale, self.y - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(
            self.x + x1 * self.scale,
            self.y - y1 * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        );
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path.cubic_to(
            self.x + x1 * self.scale,
            self.y - y1 * self.scale,
            self.x + x2 * self.scale,
            self.y - y2 * self.scale,
            self.x + x * self.scale,
            self.y - y * self.scale,
        );
    }
    fn close(&mut self) {
        self.path.close();
    }
}

fn rasterize(span: &TextSpan, density: f32) -> Option<Raster> {
    if !(density.is_finite() && density > 0. && span.size.is_finite() && span.size > 0.) {
        return None;
    }
    let bytes = zine::fonts::bytes(span.font);
    let face = ttf_parser::Face::parse(&bytes, 0).ok()?;
    let units = span.size * 25.4 / 72. / f32::from(face.units_per_em());
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for glyph in &span.glyphs {
        let Some(bbox) = face.glyph_bounding_box(ttf_parser::GlyphId(glyph.glyph_id)) else {
            continue;
        };
        bounds[0] = bounds[0].min(glyph.x + f32::from(bbox.x_min) * units);
        bounds[1] = bounds[1].min(-glyph.y - f32::from(bbox.y_max) * units);
        bounds[2] = bounds[2].max(glyph.x + f32::from(bbox.x_max) * units);
        bounds[3] = bounds[3].max(-glyph.y - f32::from(bbox.y_min) * units);
    }
    if !bounds.iter().all(|n| n.is_finite()) || bounds[2] <= bounds[0] || bounds[3] <= bounds[1] {
        return None;
    }
    // Reduce resolution uniformly for unusually large glyph runs; physical aspect
    // and baseline bearings remain exact, including at the texture size limit.
    let width = bounds[2] - bounds[0];
    let height = bounds[3] - bounds[1];
    let density = density
        .min((MAX_SIDE as f32 - 4.) / width)
        .min((MAX_SIDE as f32 - 4.) / height)
        .min(((MAX_PIXELS as f32).sqrt() - 4.) / (width * height).sqrt());
    let padding = 1. / density;
    bounds[0] -= padding;
    bounds[1] -= padding;
    let width = ((bounds[2] - bounds[0] + padding) * density).ceil() as u32;
    let height = ((bounds[3] - bounds[1] + padding) * density).ceil() as u32;
    bounds[2] = bounds[0] + width as f32 / density;
    bounds[3] = bounds[1] + height as f32 / density;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let mut path = tiny_skia::PathBuilder::new();
    for glyph in &span.glyphs {
        let mut builder = Outline {
            path: &mut path,
            scale: units * density,
            x: (glyph.x - bounds[0]) * density,
            y: (-glyph.y - bounds[1]) * density,
        };
        face.outline_glyph(ttf_parser::GlyphId(glyph.glyph_id), &mut builder);
    }
    let path = path.finish()?;
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(255, 255, 255, 255);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    Some(Raster {
        image: egui::ColorImage::from_rgba_premultiplied(
            [width as usize, height as usize],
            pixmap.data(),
        ),
        bounds,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_span(
    p: &Painter,
    ctx: &Context,
    span: &TextSpan,
    geometry: &ImageGeometry,
    baseline: [f32; 2],
    paper: Rect,
    scale: f32,
    color: Color32,
) {
    if span.underline {
        let x1 = baseline[0].clamp(0., geometry.frame.width);
        let x2 = (baseline[0] + span.width).clamp(0., geometry.frame.width);
        let y = baseline[1] + span.size * 25.4 / 72. * 0.12;
        let top = y.clamp(0., geometry.frame.height);
        let bottom = (y + (span.size * 25.4 / 72. * 0.05).max(0.3 * 25.4 / 72.))
            .clamp(0., geometry.frame.height);
        if x2 > x1 && bottom > top {
            let corners = [[x1, top], [x2, top], [x2, bottom], [x1, bottom]].map(|point| {
                let point = geometry.world(point);
                paper.min + egui::vec2(point[0], point[1]) * scale
            });
            p.add(egui::Shape::convex_polygon(
                corners.to_vec(),
                color,
                egui::Stroke::NONE,
            ));
        }
    }
    let density = quantize_density(scale * ctx.pixels_per_point());
    let key = key(span, density);
    let cache = cache(ctx);
    let cached = cache.lock().unwrap().get(key);
    let entry = if let Some(entry) = cached {
        entry
    } else {
        let Some(raster) = rasterize(span, density) else {
            return;
        };
        let pixels = raster.image.size[0] * raster.image.size[1];
        let entry = Cached {
            key,
            texture: ctx.load_texture(
                format!("shaped-text-{key:x}"),
                raster.image,
                egui::TextureOptions::LINEAR,
            ),
            bounds: raster.bounds,
            pixels,
        };
        cache.lock().unwrap().insert(entry.clone());
        entry
    };
    let [left, top, right, bottom] = entry.bounds;
    let raster_geometry = ImageGeometry {
        frame: geometry.frame,
        source: [
            right - left,
            0.,
            0.,
            bottom - top,
            baseline[0] + left,
            baseline[1] + top,
        ],
    };
    super::objects::paint_image(
        p,
        &entry.texture,
        &raster_geometry,
        paper,
        scale,
        true,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use zine::model::TextFont;

    fn span(text: &str, font: TextFont, size: f32) -> TextSpan {
        let glyphs = zine::shaping::shape_direction(text, font, size, false);
        let width = glyphs.iter().map(|glyph| glyph.advance).sum();
        TextSpan {
            text: text.into(),
            font,
            size,
            underline: false,
            x: 0.,
            width,
            start: 0,
            end: text.len(),
            glyphs,
            rtl: false,
        }
    }

    #[test]
    fn glyph_outline_holes_and_diacritics_have_antialiased_alpha_and_correct_bearings() {
        let letter = span("O", TextFont::Sans, 48.);
        let raster = rasterize(&letter, 8.).unwrap();
        let [width, height] = raster.image.size;
        assert_eq!(
            raster.image.pixels[(height / 2) * width + width / 2].a(),
            0,
            "the counter of O must remain transparent"
        );
        assert!(raster.image.pixels.iter().any(|pixel| pixel.a() == 255));
        assert!(raster
            .image
            .pixels
            .iter()
            .any(|pixel| pixel.a() > 0 && pixel.a() < 255));
        assert!(
            raster.bounds[1] < 0.,
            "glyph ink must rise above its baseline"
        );
        let combining = span("h\u{301}", TextFont::Sans, 48.);
        assert!(combining.glyphs.iter().all(|glyph| glyph.glyph_id != 0));
        let base = rasterize(&span("h", TextFont::Sans, 48.), 8.).unwrap();
        let marked = rasterize(&combining, 8.).unwrap();
        assert!(
            marked.bounds[1] < base.bounds[1],
            "positioned combining accent must extend ink bounds"
        );
        let italic = rasterize(&span("j", TextFont::SansItalic, 48.), 8.).unwrap();
        assert!(
            italic.bounds[0] < 0.,
            "negative left bearing must survive rasterization"
        );
        assert!(rasterize(&span("   ", TextFont::Sans, 48.), 8.).is_none());
    }

    #[test]
    fn capped_raster_resolution_preserves_physical_bounds_and_aspect_ratio() {
        let text = span("Wide typography", TextFont::Sans, 48.);
        let normal = rasterize(&text, 8.).unwrap();
        let huge = rasterize(&text, 1_000_000.).unwrap();
        assert!(huge.image.size.iter().all(|n| *n <= MAX_SIDE));
        assert!(huge.image.pixels.len() <= MAX_PIXELS);
        for (a, b) in normal.bounds.into_iter().zip(huge.bounds) {
            assert!(
                (a - b).abs() < 0.3,
                "uniform resolution reduction must preserve mm geometry"
            );
        }
    }

    #[test]
    fn raster_quad_clips_before_rotating_and_reuses_color_independent_texture() {
        let ctx = Context::default();
        let text = span("Office", TextFont::Sans, 48.);
        let geometry = ImageGeometry {
            frame: zine::image_geometry::Frame {
                x: 30.,
                y: 30.,
                width: 18.,
                height: 8.,
                rotation: 37.,
            },
            source: [0.; 6],
        };
        let paper = Rect::from_min_size(egui::pos2(20., 20.), egui::vec2(500., 400.));
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for color in [Color32::RED, Color32::BLUE] {
                paint_span(&painter, ctx, &text, &geometry, [-3., 6.], paper, 4., color);
            }
        });
        let meshes: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .collect();
        assert_eq!(meshes.len(), 2);
        assert_eq!(meshes[0].texture_id, meshes[1].texture_id);
        for (mesh, tint) in meshes.iter().zip([Color32::RED, Color32::BLUE]) {
            assert!(mesh.vertices.len() >= 3);
            for vertex in &mesh.vertices {
                let world = (vertex.pos - paper.min) / 4.;
                let local = geometry.local([world.x, world.y]);
                assert!(local[0] >= -0.001 && local[0] <= geometry.frame.width + 0.001);
                assert!(local[1] >= -0.001 && local[1] <= geometry.frame.height + 0.001);
                assert!(vertex.uv.x >= 0. && vertex.uv.x <= 1.);
                assert!(vertex.uv.y >= 0. && vertex.uv.y <= 1.);
                assert_eq!(vertex.color, tint);
            }
        }
        assert_eq!(cache(&ctx).lock().unwrap().entries.len(), 1);
    }

    #[test]
    fn outline_texture_cache_evicts_least_recently_used_entries_and_caps_memory() {
        let ctx = Context::default();
        let texture = ctx.load_texture(
            "cache-test",
            egui::ColorImage::new([1, 1], Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        let make = |key, pixels| Cached {
            key,
            texture: texture.clone(),
            bounds: [0., 0., 1., 1.],
            pixels,
        };
        let mut cache = Cache::default();
        for key in 0..MAX_TEXTURES as u64 {
            cache.insert(make(key, 1));
        }
        assert!(cache.get(0).is_some());
        cache.insert(make(MAX_TEXTURES as u64, 1));
        assert!(cache.get(1).is_none());
        assert!(cache.get(0).is_some());
        cache.insert(make(1000, MAX_PIXELS));
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.pixels, MAX_PIXELS);
    }
}
