//! Group transforms remain exact by applying only similarities (uniform scale + rotation).
use super::*;
use zine::image_geometry::Frame;

pub(super) fn geometry(object: &Object, assets: &[Asset]) -> Option<ImageGeometry> {
    match object.kind {
        ObjectKind::Image { asset_id, .. } => assets
            .iter()
            .find(|asset| asset.id == asset_id)
            .and_then(|asset| ImageGeometry::resolve(object, asset)),
        _ => zine::typography::text_geometry(object),
    }
}

pub(super) fn rotate(point: egui::Vec2, angle: f32) -> egui::Vec2 {
    let (s, c) = angle.to_radians().sin_cos();
    egui::vec2(c * point.x - s * point.y, s * point.x + c * point.y)
}

pub(super) fn frame(objects: &[&Object], assets: &[Asset]) -> Option<ImageGeometry> {
    let first = objects.first()?;
    let rotation = if objects
        .iter()
        .all(|object| (object.group_rotation - first.group_rotation).abs() < 0.001)
    {
        first.group_rotation
    } else {
        0.
    };
    let mut bounds = egui::Rect::NOTHING;
    for object in objects {
        let geometry = geometry(object, assets)?;
        for corner in geometry.frame_corners() {
            let p = rotate(egui::vec2(corner[0], corner[1]), -rotation).to_pos2();
            bounds.extend_with(p);
        }
    }
    if !bounds.is_finite() {
        return None;
    }
    let center = rotate(bounds.center().to_vec2(), rotation);
    Some(ImageGeometry {
        frame: Frame {
            x: center.x - bounds.width() / 2.,
            y: center.y - bounds.height() / 2.,
            width: bounds.width().max(0.01),
            height: bounds.height().max(0.01),
            rotation,
        },
        source: [0.; 6],
    })
}

/// Bake the group similarity into each object's own frame, never into its group tag.
/// Source image affines use frame-local mm, so every component must scale too.
pub(super) fn transform(
    object: &mut Object,
    assets: &[Asset],
    before: Frame,
    after: Frame,
) -> bool {
    let Some(mut geometry) = geometry(object, assets) else {
        return false;
    };
    let factor = after.width / before.width;
    let center_before = egui::vec2(before.x + before.width / 2., before.y + before.height / 2.);
    let center_after = egui::vec2(after.x + after.width / 2., after.y + after.height / 2.);
    let center = egui::vec2(object.x + object.width / 2., object.y + object.height / 2.);
    let rotation = after.rotation - before.rotation;
    let transformed = center_after + rotate(center - center_before, rotation) * factor;
    geometry.frame.width *= factor;
    geometry.frame.height *= factor;
    geometry.frame.x = transformed.x - geometry.frame.width / 2.;
    geometry.frame.y = transformed.y - geometry.frame.height / 2.;
    geometry.frame.rotation = normalized_angle(geometry.frame.rotation + rotation);
    if matches!(object.kind, ObjectKind::Image { .. }) {
        for value in &mut geometry.source {
            *value *= factor;
        }
        geometry.write(object);
    } else {
        object.x = geometry.frame.x;
        object.y = geometry.frame.y;
        object.width = geometry.frame.width;
        object.height = geometry.frame.height;
        match &mut object.kind {
            ObjectKind::Text {
                rotation,
                size,
                box_style,
                ..
            } => {
                *rotation = geometry.frame.rotation;
                *size *= factor;
                box_style.stroke_width *= factor;
            }
            ObjectKind::Rectangle {
                rotation,
                stroke_width,
                ..
            }
            | ObjectKind::Shape {
                rotation,
                stroke_width,
                ..
            } => {
                *rotation = geometry.frame.rotation;
                *stroke_width *= factor;
            }
            _ => {}
        }
    }
    object.group_rotation = normalized_angle(after.rotation);
    true
}

pub(super) fn normalized_angle(angle: f32) -> f32 {
    (angle + 180.).rem_euclid(360.) - 180.
}
