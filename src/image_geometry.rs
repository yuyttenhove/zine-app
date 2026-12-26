//! Shared image geometry for editing, hit testing, and export.
//! A crop is a rotated rectangle. Its backing image is an independent affine
//! mapping from normalized image UV coordinates into that rectangle's local mm.
use crate::model::{Asset, ImageFit, ImageTransform, Object, ObjectKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rotation: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageGeometry {
    pub frame: Frame,
    pub source: [f32; 6],
}
impl ImageGeometry {
    pub fn resolve(object: &Object, asset: &Asset) -> Option<Self> {
        let ObjectKind::Image {
            fit,
            crop_x,
            crop_y,
            transform,
            ..
        } = object.kind
        else {
            return None;
        };
        let mut g = Self {
            frame: Frame {
                x: object.x,
                y: object.y,
                width: object.width,
                height: object.height,
                rotation: 0.,
            },
            source: [0.; 6],
        };
        if let Some(t) = transform {
            g.frame.rotation = t.frame_rotation;
            g.source = t.source;
        } else {
            g.reset_fit(asset, fit);
            if fit == ImageFit::Fill {
                g.source[4] = (g.frame.width - g.source[0]) * crop_x;
                g.source[5] = (g.frame.height - g.source[3]) * crop_y;
            }
        }
        Some(g)
    }
    pub fn write(&self, object: &mut Object) {
        if let ObjectKind::Image { transform, .. } = &mut object.kind {
            object.x = self.frame.x;
            object.y = self.frame.y;
            object.width = self.frame.width;
            object.height = self.frame.height;
            *transform = Some(ImageTransform {
                frame_rotation: self.frame.rotation,
                source: self.source,
            });
        }
    }
    pub fn world(&self, point: [f32; 2]) -> [f32; 2] {
        let f = self.frame;
        let (s, c) = f.rotation.to_radians().sin_cos();
        let x = point[0] - f.width / 2.;
        let y = point[1] - f.height / 2.;
        [
            f.x + f.width / 2. + c * x - s * y,
            f.y + f.height / 2. + s * x + c * y,
        ]
    }
    pub fn local(&self, point: [f32; 2]) -> [f32; 2] {
        let f = self.frame;
        let (s, c) = f.rotation.to_radians().sin_cos();
        let x = point[0] - f.x - f.width / 2.;
        let y = point[1] - f.y - f.height / 2.;
        [c * x + s * y + f.width / 2., -s * x + c * y + f.height / 2.]
    }
    pub fn frame_corners(&self) -> [[f32; 2]; 4] {
        [
            [0., 0.],
            [self.frame.width, 0.],
            [self.frame.width, self.frame.height],
            [0., self.frame.height],
        ]
        .map(|p| self.world(p))
    }
    pub fn source_corners(&self) -> [[f32; 2]; 4] {
        let [a, b, c, d, x, y] = self.source;
        [
            [x, y],
            [x + a, y + b],
            [x + a + c, y + b + d],
            [x + c, y + d],
        ]
    }
    pub fn image_corners(&self) -> [[f32; 2]; 4] {
        self.source_corners().map(|p| self.world(p))
    }
    pub fn contains(&self, point: [f32; 2]) -> bool {
        let [x, y] = self.local(point);
        x >= 0. && y >= 0. && x <= self.frame.width && y <= self.frame.height
    }
    pub fn source_contains(&self, point: [f32; 2]) -> bool {
        let [a, b, c, d, tx, ty] = self.source;
        let [x, y] = self.local(point);
        let det = a * d - b * c;
        let u = (d * (x - tx) - c * (y - ty)) / det;
        let v = (-b * (x - tx) + a * (y - ty)) / det;
        (0. ..=1.).contains(&u) && (0. ..=1.).contains(&v)
    }
    /// `rect` is [left, top, width, height] in the previous frame's local space.
    /// Normal resizing scales the cropped artwork; recropping leaves the source
    /// stationary on the page even when the crop has a nonzero rotation.
    pub fn resize_frame(&mut self, rect: [f32; 4], scale_artwork: bool) {
        let [left, top, width, height] = rect;
        if !rect.iter().all(|v| v.is_finite()) || width <= 0. || height <= 0. {
            return;
        }
        let center = self.world([left + width / 2., top + height / 2.]);
        if scale_artwork {
            let sx = width / self.frame.width;
            let sy = height / self.frame.height;
            for i in [0, 2, 4] {
                self.source[i] *= sx;
            }
            for i in [1, 3, 5] {
                self.source[i] *= sy;
            }
        } else {
            self.source[4] -= left;
            self.source[5] -= top;
        }
        self.frame.x = center[0] - width / 2.;
        self.frame.y = center[1] - height / 2.;
        self.frame.width = width;
        self.frame.height = height;
    }
    pub fn translate_source(&mut self, dx: f32, dy: f32) {
        self.source[4] += dx;
        self.source[5] += dy;
    }
    pub fn scale_source(&mut self, factor: f32, anchor: [f32; 2]) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        for i in 0..4 {
            self.source[i] *= factor;
        }
        self.source[4] = anchor[0] + (self.source[4] - anchor[0]) * factor;
        self.source[5] = anchor[1] + (self.source[5] - anchor[1]) * factor;
    }
    pub fn rotate_source(&mut self, degrees: f32, anchor: [f32; 2]) {
        let (s, c) = degrees.to_radians().sin_cos();
        for i in [0, 2] {
            let (x, y) = (self.source[i], self.source[i + 1]);
            self.source[i] = c * x - s * y;
            self.source[i + 1] = s * x + c * y;
        }
        let (x, y) = (self.source[4] - anchor[0], self.source[5] - anchor[1]);
        self.source[4] = anchor[0] + c * x - s * y;
        self.source[5] = anchor[1] + s * x + c * y;
    }
    /// Reflect the original in its own horizontal/vertical axis, retaining its
    /// center and the independent crop frame. Negative determinants are valid.
    pub fn mirror_source(&mut self, horizontal: bool) {
        let column = if horizontal { 0 } else { 2 };
        self.source[4] += self.source[column];
        self.source[5] += self.source[column + 1];
        self.source[column] = -self.source[column];
        self.source[column + 1] = -self.source[column + 1];
    }
    pub fn reset_fit(&mut self, asset: &Asset, fit: ImageFit) {
        let fw = self.frame.width;
        let fh = self.frame.height;
        let sx = fw / asset.width.max(1) as f32;
        let sy = fh / asset.height.max(1) as f32;
        let scale = match fit {
            ImageFit::Fill => sx.max(sy),
            ImageFit::Fit => sx.min(sy),
        };
        let w = asset.width as f32 * scale;
        let h = asset.height as f32 * scale;
        if fit == ImageFit::Fit {
            self.resize_frame([(fw - w) / 2., (fh - h) / 2., w, h], false);
            self.source = [w, 0., 0., h, 0., 0.];
        } else {
            self.source = [w, 0., 0., h, (fw - w) / 2., (fh - h) / 2.];
        }
    }
    /// Lowest resolution along any direction of the transformed image.
    pub fn effective_ppi(&self, asset: &Asset) -> f32 {
        let [a, b, c, d, _, _] = self.source;
        let (a, b) = (a / asset.width as f32, b / asset.width as f32);
        let (c, d) = (c / asset.height as f32, d / asset.height as f32);
        let trace = a * a + b * b + c * c + d * d;
        let determinant = a * d - b * c;
        let lambda = (trace
            + (trace * trace - 4. * determinant * determinant)
                .max(0.)
                .sqrt())
            / 2.;
        25.4 / lambda.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn asset() -> Asset {
        Asset {
            id: 2,
            name: "Landscape".into(),
            path: "media/a.png".into(),
            width: 1200,
            height: 600,
            folder: String::new(),
            tags: vec![],
        }
    }
    fn object(fit: ImageFit) -> Object {
        Object {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id: 3,
            x: 10.,
            y: 20.,
            width: 100.,
            height: 100.,
            kind: ObjectKind::Image {
                asset_id: 2,
                fit,
                crop_x: 0.25,
                crop_y: 0.5,
                transform: None,
                stroke: None,
                stroke_width: 0.3,
            },
        }
    }
    fn near(a: [f32; 2], b: [f32; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 0.0001 && (a[1] - b[1]).abs() < 0.0001,
            "{a:?} != {b:?}"
        );
    }
    #[test]
    fn legacy_fit_has_exact_visible_bounds() {
        let g = ImageGeometry::resolve(&object(ImageFit::Fit), &asset()).unwrap();
        assert_eq!(
            g.frame,
            Frame {
                x: 10.,
                y: 45.,
                width: 100.,
                height: 50.,
                rotation: 0.
            }
        );
        assert_eq!(g.image_corners(), g.frame_corners());
        let fill = ImageGeometry::resolve(&object(ImageFit::Fill), &asset()).unwrap();
        assert_eq!(fill.source, [200., 0., 0., 100., -25., 0.]);
    }
    #[test]
    fn backing_transforms_keep_crop_fixed_and_anchor_stationary() {
        let mut g = ImageGeometry::resolve(&object(ImageFit::Fill), &asset()).unwrap();
        g.frame.rotation = 37.;
        let frame = g.frame_corners();
        let before = g.source_corners();
        g.translate_source(10., -5.);
        near(
            g.source_corners()[0],
            [before[0][0] + 10., before[0][1] - 5.],
        );
        let anchor = g.source_corners()[0];
        g.scale_source(1.7, anchor);
        g.rotate_source(53., anchor);
        near(g.source_corners()[0], anchor);
        assert_eq!(g.frame_corners(), frame);
    }
    #[test]
    fn recrop_preserves_backing_image_in_page_space_with_rotation() {
        let mut g = ImageGeometry::resolve(&object(ImageFit::Fill), &asset()).unwrap();
        g.frame.rotation = 31.;
        g.rotate_source(-12., [50., 50.]);
        let original = g.image_corners();
        let top_left = g.world([-12., 7.]);
        g.resize_frame([-12., 7., 130., 60.], false);
        for (a, b) in g.image_corners().into_iter().zip(original) {
            near(a, b);
        }
        near(g.frame_corners()[0], top_left);
    }
    #[test]
    fn normal_resize_scales_affine_artwork_with_crop() {
        let mut g = ImageGeometry::resolve(&object(ImageFit::Fill), &asset()).unwrap();
        g.rotate_source(25., [50., 50.]);
        let old = g.source_corners();
        g.resize_frame([10., -20., 50., 180.], true);
        for (a, b) in g.source_corners().into_iter().zip(old) {
            near(a, [b[0] * 0.5, b[1] * 1.8]);
        }
        assert_eq!(g.frame.width, 50.);
        assert_eq!(g.frame.height, 180.);
    }
    #[test]
    fn affine_persistence_coordinate_roundtrip_and_hit_testing() {
        let mut o = object(ImageFit::Fill);
        let mut g = ImageGeometry::resolve(&o, &asset()).unwrap();
        g.frame.rotation = -43.;
        g.source = [120., 25., -35., 90., -20., -5.];
        for p in [[0., 0.], [10., 70.], [-30., 140.]] {
            near(g.local(g.world(p)), p);
        }
        assert!(g.contains(g.world([50., 50.])));
        assert!(!g.contains(g.world([-1., 50.])));
        let [a, b, c, d, x, y] = g.source;
        assert!(g.source_contains(g.world([x + (a + c) / 2., y + (b + d) / 2.])));
        assert!(!g.source_contains(g.world([x + 2. * a + c / 2., y + 2. * b + d / 2.])));
        g.write(&mut o);
        let saved = serde_json::to_string(&o).unwrap();
        let restored: Object = serde_json::from_str(&saved).unwrap();
        assert_eq!(ImageGeometry::resolve(&restored, &asset()), Some(g));
    }
    #[test]
    fn ppi_uses_most_enlarged_direction_including_shear() {
        let mut g = ImageGeometry::resolve(&object(ImageFit::Fit), &asset()).unwrap();
        assert!((g.effective_ppi(&asset()) - 304.8).abs() < 0.01);
        g.scale_source(2., [0., 0.]);
        assert!((g.effective_ppi(&asset()) - 152.4).abs() < 0.01);
        g.source[2] += 100.;
        assert!(g.effective_ppi(&asset()) < 152.4);
    }
    #[test]
    fn legacy_json_has_no_transform_and_is_still_readable() {
        let mut json = serde_json::to_value(object(ImageFit::Fill)).unwrap();
        json["kind"]["Image"]
            .as_object_mut()
            .unwrap()
            .remove("transform");
        let o: Object = serde_json::from_value(json).unwrap();
        assert!(ImageGeometry::resolve(&o, &asset()).is_some());
    }
    #[test]
    fn document_rejects_nonfinite_and_singular_image_transforms() {
        let mut doc = crate::model::Document::default();
        let mut a = asset();
        a.id = doc.id();
        let mut o = object(ImageFit::Fill);
        o.id = doc.id();
        if let ObjectKind::Image { asset_id, .. } = &mut o.kind {
            *asset_id = a.id;
        }
        let mut g = ImageGeometry::resolve(&o, &a).unwrap();
        doc.assets.push(a);
        g.write(&mut o);
        doc.pages[0].objects.push(o);
        assert!(doc.validate().is_ok());
        for (source, rotation) in [
            ([1., 0., 0., 0., 0., 0.], 0.),
            ([1., 0., 0., 1., 0., f32::NAN], 0.),
            ([1., 0., 0., 1., 0., 0.], f32::INFINITY),
        ] {
            g.source = source;
            g.frame.rotation = rotation;
            g.write(&mut doc.pages[0].objects[0]);
            assert!(doc.validate().is_err());
        }
    }
}
