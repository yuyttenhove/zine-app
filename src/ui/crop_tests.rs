//! Pointer-level regression tests for the native editor, without a graphics backend.
use super::*;
use egui::{pos2, vec2, Event, Modifiers, PointerButton, RawInput, Rect};

fn fixture(fit: ImageFit) -> (egui::Context, ZineApp) {
    let ctx = egui::Context::default();
    let mut app = ZineApp::new(&ctx);
    app.doc = Document::default();
    app.doc.pages.truncate(1);
    app.doc.settings.facing = false;
    app.doc.settings.width = 500.;
    app.doc.settings.height = 500.;
    let asset_id = app.doc.id();
    app.doc.assets.push(Asset {
        id: asset_id,
        name: "Landscape".into(),
        path: "media/landscape.png".into(),
        width: 1200,
        height: 600,
        folder: String::new(),
        tags: vec![],
    });
    let id = app.doc.id();
    app.doc.pages[0].objects.push(Object {
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        id,
        x: 60.,
        y: 80.,
        width: 100.,
        height: 100.,
        kind: ObjectKind::Image {
            asset_id,
            fit,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        },
    });
    app.page = 0;
    app.selected = Some(id);
    app.path = None;
    app.mode = Mode::Edit;
    (ctx, app)
}

fn frame(ctx: &egui::Context, app: &mut ZineApp, events: Vec<Event>) {
    frame_modifiers(ctx, app, events, Modifiers::NONE);
}
fn frame_modifiers(
    ctx: &egui::Context,
    app: &mut ZineApp,
    events: Vec<Event>,
    modifiers: Modifiers,
) {
    let input = RawInput {
        modifiers,
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let paper = Rect::from_min_size(pos2(50., 50.), vec2(500., 500.));
            app.draw_objects(ui, ctx, 0, paper, 1.);
            app.draw_crop_overlay(ui, ctx, 0, paper, 1.);
        });
    });
}

fn drag(ctx: &egui::Context, app: &mut ZineApp, from: egui::Pos2, to: egui::Pos2) {
    frame(ctx, app, vec![Event::PointerMoved(from)]);
    frame(
        ctx,
        app,
        vec![Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    frame(ctx, app, vec![Event::PointerMoved(to)]);
    frame(
        ctx,
        app,
        vec![Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
}

fn geometry(app: &ZineApp) -> ImageGeometry {
    ImageGeometry::resolve(&app.doc.pages[0].objects[0], &app.doc.assets[0]).unwrap()
}
fn near(a: [f32; 2], b: [f32; 2]) {
    assert!(
        (a[0] - b[0]).abs() < 0.001 && (a[1] - b[1]).abs() < 0.001,
        "{a:?} != {b:?}"
    );
}

#[test]
fn crop_pointer_move_repositions_source_without_moving_crop() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    app.start_crop();
    let before = geometry(&app);
    drag(&ctx, &mut app, pos2(140., 180.), pos2(153., 187.));
    let after = geometry(&app);
    assert_eq!(before.frame, after.frame);
    for (a, b) in after
        .image_corners()
        .into_iter()
        .zip(before.image_corners())
    {
        near(a, [b[0] + 13., b[1] + 7.]);
    }
}

#[test]
fn crop_pointer_corner_and_edge_resize_keep_source_stationary() {
    for (from, to, expected) in [
        (pos2(210., 230.), pos2(230., 245.), [120., 115.]),
        (pos2(210., 180.), pos2(230., 180.), [120., 100.]),
    ] {
        let (ctx, mut app) = fixture(ImageFit::Fill);
        app.start_crop();
        let before = geometry(&app);
        drag(&ctx, &mut app, from, to);
        let after = geometry(&app);
        near([after.frame.width, after.frame.height], expected);
        for (a, b) in after
            .image_corners()
            .into_iter()
            .zip(before.image_corners())
        {
            near(a, b);
        }
    }
}

#[test]
fn normal_pointer_resize_scales_the_cropped_artwork() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let before = geometry(&app);
    drag(&ctx, &mut app, pos2(210., 230.), pos2(230., 250.));
    let after = geometry(&app);
    near([after.frame.width, after.frame.height], [120., 120.]);
    near(
        [after.frame.x, after.frame.y],
        [before.frame.x, before.frame.y],
    );
    for (a, b) in after
        .source_corners()
        .into_iter()
        .zip(before.source_corners())
    {
        near(a, [b[0] * 1.2, b[1] * 1.2]);
    }
}

#[test]
fn rotated_crop_pointer_resize_keeps_source_stationary() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let mut before = geometry(&app);
    before.frame.rotation = 31.;
    before.write(&mut app.doc.pages[0].objects[0]);
    app.start_crop();
    let corner = before.frame_corners()[2];
    let from = pos2(corner[0] + 50., corner[1] + 50.);
    let destination = before.world([120., 115.]);
    let to = pos2(destination[0] + 50., destination[1] + 50.);
    drag(&ctx, &mut app, from, to);
    let after = geometry(&app);
    near([after.frame.width, after.frame.height], [120., 115.]);
    for (a, b) in after
        .image_corners()
        .into_iter()
        .zip(before.image_corners())
    {
        near(a, b);
    }
}

#[test]
fn crop_pointer_source_corner_scales_image_around_opposite_corner() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    app.start_crop();
    let before = geometry(&app);
    drag(&ctx, &mut app, pos2(60., 130.), pos2(40., 120.));
    let after = geometry(&app);
    assert_eq!(after.frame, before.frame);
    near(after.image_corners()[2], before.image_corners()[2]);
    near(after.image_corners()[0], [-10., 70.]);
}

#[test]
fn crop_pointer_rotation_turns_source_while_normal_rotation_turns_frame() {
    for crop in [false, true] {
        let (ctx, mut app) = fixture(ImageFit::Fill);
        if crop {
            app.start_crop();
        }
        let before = geometry(&app);
        drag(&ctx, &mut app, pos2(160., 105.), pos2(235., 180.));
        let after = geometry(&app);
        if crop {
            assert_eq!(after.frame, before.frame);
            assert_ne!(after.source, before.source);
            // Top-left source corner rotates 90 degrees about source center.
            near(after.image_corners()[0], [160., 30.]);
        } else {
            assert!((after.frame.rotation - 90.).abs() < 0.001);
            assert_eq!(after.source, before.source);
        }
    }
}

#[test]
fn fit_selection_frame_matches_visible_image_exactly() {
    let (ctx, mut app) = fixture(ImageFit::Fit);
    frame(&ctx, &mut app, vec![]);
    let g = geometry(&app);
    assert_eq!(g.frame_corners(), g.image_corners());
    near([g.frame.width, g.frame.height], [100., 50.]);
    // Selecting the visible image must preserve those exact bounds.
    drag(&ctx, &mut app, pos2(150., 175.), pos2(160., 185.));
    let after = geometry(&app);
    assert_eq!(after.frame_corners(), after.image_corners());
}

#[test]
fn merely_entering_crop_does_not_change_the_document() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let before = app.doc.clone();
    app.start_crop();
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.doc, before);
}

fn shift_drag(ctx: &egui::Context, app: &mut ZineApp, from: egui::Pos2, to: egui::Pos2) {
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    frame_modifiers(ctx, app, vec![Event::PointerMoved(from)], modifiers);
    frame_modifiers(
        ctx,
        app,
        vec![Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers,
        }],
        modifiers,
    );
    frame_modifiers(ctx, app, vec![Event::PointerMoved(to)], modifiers);
    frame_modifiers(
        ctx,
        app,
        vec![Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        }],
        modifiers,
    );
}

#[test]
fn normal_corner_scale_preserves_aspect_unless_shift_is_held() {
    for shift in [false, true] {
        let (ctx, mut app) = fixture(ImageFit::Fit);
        let before = geometry(&app);
        let corner = before.frame_corners()[2];
        let from = pos2(corner[0] + 50., corner[1] + 50.);
        let to = from + vec2(30., 5.);
        if shift {
            shift_drag(&ctx, &mut app, from, to);
        } else {
            drag(&ctx, &mut app, from, to);
        }
        let after = geometry(&app);
        near(after.frame_corners()[0], before.frame_corners()[0]);
        if shift {
            near([after.frame.width, after.frame.height], [130., 55.]);
        } else {
            assert!((after.frame.width / after.frame.height - 2.).abs() < 0.0001);
        }
        assert_eq!(after.frame_corners(), after.image_corners());
    }
}

#[test]
fn crop_backing_corner_shift_allows_free_scale_around_opposite_corner() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    app.start_crop();
    let before = geometry(&app);
    shift_drag(&ctx, &mut app, pos2(60., 130.), pos2(30., 125.));
    let after = geometry(&app);
    assert_eq!(after.frame, before.frame);
    near(after.image_corners()[2], before.image_corners()[2]);
    near(after.image_corners()[0], [-20., 75.]);
    let corners = after.image_corners();
    let width = (corners[1][0] - corners[0][0]).hypot(corners[1][1] - corners[0][1]);
    let height = (corners[3][0] - corners[0][0]).hypot(corners[3][1] - corners[0][1]);
    assert!((width / height - 2.).abs() > 0.01);
}

#[test]
fn rotated_normal_corner_preserves_aspect_and_opposite_anchor() {
    let (ctx, mut app) = fixture(ImageFit::Fit);
    let mut before = geometry(&app);
    before.frame.rotation = 29.;
    before.write(&mut app.doc.pages[0].objects[0]);
    let corner = before.frame_corners()[0];
    let from = pos2(corner[0] + 50., corner[1] + 50.);
    drag(&ctx, &mut app, from, from + vec2(-20., -3.));
    let after = geometry(&app);
    near(after.frame_corners()[2], before.frame_corners()[2]);
    assert!((after.frame.width / after.frame.height - 2.).abs() < 0.0001);
}

#[test]
fn rotated_crop_backing_shift_scale_follows_backing_axes() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let mut before = geometry(&app);
    before.rotate_source(27., [50., 50.]);
    before.write(&mut app.doc.pages[0].objects[0]);
    app.start_crop();
    let corner = before.image_corners()[0];
    let from = pos2(corner[0] + 50., corner[1] + 50.);
    let delta = vec2(-18., -3.);
    shift_drag(&ctx, &mut app, from, from + delta);
    let after = geometry(&app);
    assert_eq!(after.frame, before.frame);
    near(after.image_corners()[2], before.image_corners()[2]);
    near(
        after.image_corners()[0],
        [corner[0] + delta.x, corner[1] + delta.y],
    );
}

#[test]
fn text_box_rotation_gesture_and_rotated_resize_keep_font_and_story() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let object = &mut app.doc.pages[0].objects[0];
    object.kind = ObjectKind::Text {
        text: "A rotating caption".into(),
        size: 12.,
        color: [20; 3],
        font: TextFont::Sans,
        alignment: TextAlign::Center,
        next_frame: None,
        rotation: 0.,
        underline: false,
        box_style: Default::default(),
        runs: Vec::new(),
    };
    frame(&ctx, &mut app, vec![]);
    // Frame center (160,180); top rotation knob (160,105).
    drag(&ctx, &mut app, pos2(160., 105.), pos2(235., 180.));
    let ObjectKind::Text {
        rotation,
        ref text,
        font,
        alignment,
        ..
    } = app.doc.pages[0].objects[0].kind
    else {
        panic!()
    };
    assert!((rotation - 90.).abs() < 0.1, "{rotation}");
    assert_eq!(text, "A rotating caption");
    assert_eq!(font, TextFont::Sans);
    assert_eq!(alignment, TextAlign::Center);
    let before = zine::typography::text_geometry(&app.doc.pages[0].objects[0]).unwrap();
    let corner = before.frame_corners()[2];
    let from = pos2(50. + corner[0], 50. + corner[1]);
    drag(&ctx, &mut app, from, from + vec2(-20., 30.));
    let after = zine::typography::text_geometry(&app.doc.pages[0].objects[0]).unwrap();
    assert!((after.frame.rotation - 90.).abs() < 0.1);
    assert!(after.frame.width > before.frame.width);
    assert!(after.frame.height > before.frame.height);
    let old_anchor = before.frame_corners()[0];
    let new_anchor = after.frame_corners()[0];
    assert!(
        (old_anchor[0] - new_anchor[0]).abs() < 0.1 && (old_anchor[1] - new_anchor[1]).abs() < 0.1
    );
    app.doc.validate().unwrap();
}

#[test]
fn fast_image_drag_keeps_press_target_after_pointer_leaves_image() {
    let (ctx, mut app) = fixture(ImageFit::Fit);
    app.selected = None;
    let before = geometry(&app);
    let from = pos2(160., 180.);
    let to = pos2(340., 350.);
    drag(&ctx, &mut app, from, to);
    let after = geometry(&app);
    assert!(app.selected.is_some());
    near(
        [
            after.frame.x - before.frame.x,
            after.frame.y - before.frame.y,
        ],
        [180., 170.],
    );
}

#[test]
fn blank_corner_of_rotated_image_bounds_does_not_start_drag() {
    let (ctx, mut app) = fixture(ImageFit::Fit);
    app.selected = None;
    let mut before = geometry(&app);
    before.frame.rotation = 45.;
    before.write(&mut app.doc.pages[0].objects[0]);
    let corners = before.frame_corners();
    let left = corners.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let top = corners.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let point = [left + 2., top + 2.];
    assert!(!before.contains(point));
    let from = pos2(point[0] + 50., point[1] + 50.);
    drag(&ctx, &mut app, from, from + vec2(80., 90.));
    assert!(app.selected.is_none());
    assert_eq!(geometry(&app), before);
}

#[test]
fn fast_rotated_text_drag_retains_press_when_pointer_leaves_frame() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    app.doc.pages[0].objects[0].kind = ObjectKind::Text {
        text: "Caption".into(),
        size: 12.,
        color: [0; 3],
        font: TextFont::Sans,
        alignment: TextAlign::Left,
        next_frame: None,
        rotation: 30.,
        underline: false,
        box_style: Default::default(),
        runs: Vec::new(),
    };
    let before = app.doc.pages[0].objects[0].clone();
    let center = pos2(
        50. + before.x + before.width / 2.,
        50. + before.y + before.height / 2.,
    );
    drag(&ctx, &mut app, center, center + vec2(180., 150.));
    let after = &app.doc.pages[0].objects[0];
    assert!((after.x - before.x - 180.).abs() < 0.1);
    assert!((after.y - before.y - 150.).abs() < 0.1);
    assert!(matches!(after.kind,ObjectKind::Text{rotation,..} if (rotation-30.).abs()<0.01));
}

#[test]
fn rotated_text_paint_clips_font_mesh_before_rotating() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let object = &mut app.doc.pages[0].objects[0];
    object.width = 1.;
    object.height = 20.;
    object.kind = ObjectKind::Text {
        text: "W".into(),
        size: 30.,
        color: [20; 3],
        font: TextFont::SansBold,
        alignment: TextAlign::Left,
        next_frame: None,
        rotation: 30.,
        underline: false,
        box_style: Default::default(),
        runs: Vec::new(),
    };
    app.selected = None;
    let output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.draw_objects(
                    ui,
                    ctx,
                    0,
                    Rect::from_min_size(pos2(50., 50.), vec2(500., 500.)),
                    1.,
                );
            });
        },
    );
    let geometry = zine::typography::text_geometry(&app.doc.pages[0].objects[0]).unwrap();
    let vertices: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                Some(&mesh.vertices)
            }
            _ => None,
        })
        .flatten()
        .collect();
    assert!(
        !vertices.is_empty(),
        "positioned glyph outlines must be painted"
    );
    for vertex in vertices {
        let point = vertex.pos - pos2(50., 50.);
        let local = geometry.local([point.x, point.y]);
        assert!(
            local[0] >= -0.001 && local[0] <= 1.001 && local[1] >= -0.001 && local[1] <= 20.001,
            "rotated glyph vertex outside its local frame: {local:?}"
        );
    }
}

#[test]
fn ctrl_rotation_snaps_five_degrees_without_losing_small_pointer_steps() {
    for source in [false, true] {
        let (ctx, mut app) = fixture(ImageFit::Fill);
        if source {
            app.start_crop();
        }
        let modifiers = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let start = pos2(160., 105.);
        frame_modifiers(&ctx, &mut app, vec![Event::PointerMoved(start)], modifiers);
        frame_modifiers(
            &ctx,
            &mut app,
            vec![Event::PointerButton {
                pos: start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers,
            }],
            modifiers,
        );
        for step in 1..=20 {
            let angle = (step as f32).to_radians();
            let point = pos2(160. + 75. * angle.sin(), 180. - 75. * angle.cos());
            frame_modifiers(&ctx, &mut app, vec![Event::PointerMoved(point)], modifiers);
            let g = geometry(&app);
            let actual = if source {
                g.source[1].atan2(g.source[0]).to_degrees()
            } else {
                g.frame.rotation
            };
            assert!(
                (actual / 5. - (actual / 5.).round()).abs() < 0.001,
                "{actual}"
            );
        }
        let g = geometry(&app);
        let actual = if source {
            g.source[1].atan2(g.source[0]).to_degrees()
        } else {
            g.frame.rotation
        };
        assert!(
            (actual - 20.).abs() < 0.01,
            "small movements were lost: {actual}"
        );
    }
}

#[test]
fn selection_controls_extend_beyond_page_bleed_while_artwork_stays_clipped() {
    for kind in [0, 1, 2, 3, 4] {
        let (ctx, mut app) = fixture(ImageFit::Fill);
        let object = &mut app.doc.pages[0].objects[0];
        object.x = -20.;
        object.y = -10.;
        if kind == 1 {
            object.kind = ObjectKind::Text {
                text: "Outside".into(),
                size: 12.,
                color: [20; 3],
                font: TextFont::Sans,
                alignment: TextAlign::Left,
                next_frame: None,
                rotation: 20.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            };
        } else if kind > 1 {
            object.kind = if kind == 2 {
                ObjectKind::Rectangle {
                    color: [120, 150, 155],
                    fill_enabled: true,
                    stroke: None,
                    stroke_width: 0.3,
                    rotation: 20.,
                }
            } else {
                ObjectKind::Shape {
                    shape: if kind == 3 {
                        zine::model::ShapeKind::Ellipse
                    } else {
                        zine::model::ShapeKind::Line
                    },
                    color: [120, 150, 155],
                    fill_enabled: kind == 3,
                    stroke: Some([10; 3]),
                    stroke_width: 0.3,
                    rotation: 20.,
                }
            };
        }
        let paper = Rect::from_min_size(pos2(80., 80.), vec2(500., 500.));
        let output = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| app.draw_objects(ui, ctx, 0, paper, 1.));
            },
        );
        let selection = Color32::from_rgb(126, 194, 255);
        let outline = output.shapes.iter().find(|s| matches!(&s.shape, egui::Shape::Path(path) if path.stroke.color == egui::epaint::ColorMode::Solid(selection))).expect("selection outline");
        assert!(outline.clip_rect.left() < paper.left() - app.doc.settings.bleed - 20.);
        if kind == 2 || kind == 3 {
            let artwork = output.shapes.iter().find(|s| matches!(&s.shape, egui::Shape::Path(path) if path.fill == Color32::from_rgb(120, 150, 155))).unwrap();
            assert_eq!(artwork.clip_rect, paper.expand(app.doc.settings.bleed));
        }
    }
}

#[test]
fn line_endpoint_drag_keeps_opposite_endpoint_fixed() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let object = &mut app.doc.pages[0].objects[0];
    object.height = 1.;
    object.kind = ObjectKind::Shape {
        shape: zine::model::ShapeKind::Line,
        color: [0; 3],
        fill_enabled: false,
        stroke: Some([35; 3]),
        stroke_width: 0.3,
        rotation: 0.,
    };
    frame(&ctx, &mut app, vec![]);
    drag(&ctx, &mut app, pos2(210., 130.5), pos2(230., 150.5));
    let object = &app.doc.pages[0].objects[0];
    let geometry = zine::typography::text_geometry(object).unwrap();
    near(geometry.world([0., object.height / 2.]), [60., 80.5]);
    near(
        geometry.world([object.width, object.height / 2.]),
        [180., 100.5],
    );
}

#[test]
fn selected_line_uses_line_outline_and_center_pivot_that_rotates_in_place() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    let object = &mut app.doc.pages[0].objects[0];
    object.height = 1.;
    object.kind = ObjectKind::Shape {
        shape: zine::model::ShapeKind::Line,
        color: [0; 3],
        fill_enabled: false,
        stroke: Some([35; 3]),
        stroke_width: 0.3,
        rotation: 0.,
    };
    let cover_id = app.doc.id();
    app.doc.pages[0].objects.push(Object {
        id: cover_id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: 40.,
        y: 40.,
        width: 200.,
        height: 140.,
        kind: ObjectKind::Rectangle {
            color: [210, 20, 30],
            fill_enabled: true,
            stroke: None,
            stroke_width: 0.3,
            rotation: 0.,
        },
    });
    let output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 700.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.draw_objects(
                    ui,
                    ctx,
                    0,
                    Rect::from_min_size(pos2(50., 50.), vec2(500., 500.)),
                    1.,
                );
            });
        },
    );
    let selection = Color32::from_rgb(126, 194, 255);
    let outline = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Path(path)
                if path.stroke.color == egui::epaint::ColorMode::Solid(selection) =>
            {
                Some(path)
            }
            _ => None,
        })
        .expect("line selection outline");
    assert!(!outline.closed);
    assert_eq!(outline.points, vec![pos2(110., 130.5), pos2(210., 130.5)]);
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Circle(circle) if circle.center == pos2(160., 105.))));
    drag(&ctx, &mut app, pos2(160., 105.), pos2(185.5, 130.5));
    let object = &app.doc.pages[0].objects[0];
    let geometry = zine::typography::text_geometry(object).unwrap();
    near(
        geometry.world([object.width / 2., object.height / 2.]),
        [110., 80.5],
    );
    assert!((geometry.frame.rotation - 90.).abs() < 0.001);
    assert_eq!((object.width, object.height), (100., 1.));
}

#[test]
fn resizing_image_snaps_to_page_edge_without_moving_opposite_edge() {
    let (ctx, mut app) = fixture(ImageFit::Fill);
    app.doc.settings.width = 148.;
    drag(&ctx, &mut app, pos2(210., 180.), pos2(199., 180.));
    let g = ImageGeometry::resolve(&app.doc.pages[0].objects[0], &app.doc.assets[0]).unwrap();
    assert!((g.frame.x - 60.).abs() < 0.001);
    assert!(
        (g.frame.x + g.frame.width - app.doc.settings.width).abs() < 0.001,
        "{:?}",
        g.frame
    );
}

#[test]
fn shift_constrains_image_and_shape_moves_on_either_axis_without_deselecting() {
    for shape in [false, true] {
        for horizontal in [false, true] {
            let (ctx, mut app) = fixture(ImageFit::Fill);
            app.snap_options = snapping::SnapOptions {
                page: false,
                edges: false,
                centers: false,
                equidistant: false,
            };
            if shape {
                app.doc.pages[0].objects[0].kind = ObjectKind::Rectangle {
                    color: [30; 3],
                    fill_enabled: true,
                    stroke: None,
                    stroke_width: 0.3,
                    rotation: 0.,
                };
            }
            let from = pos2(150., 180.);
            let change = if horizontal {
                vec2(40., 12.)
            } else {
                vec2(12., 40.)
            };
            frame_modifiers(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(from)],
                Modifiers::SHIFT,
            );
            frame_modifiers(
                &ctx,
                &mut app,
                vec![Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::SHIFT,
                }],
                Modifiers::SHIFT,
            );
            frame_modifiers(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(from + change)],
                Modifiers::SHIFT,
            );
            let o = &app.doc.pages[0].objects[0];
            assert_eq!(app.selected, Some(o.id));
            near(
                [o.x, o.y],
                if horizontal { [100., 80.] } else { [60., 120.] },
            );
        }
    }
}

#[test]
fn ellipse_corner_and_side_resizing_preserve_ratio_unless_shift_is_held() {
    for side in [false, true] {
        for free in [false, true] {
            let (ctx, mut app) = fixture(ImageFit::Fill);
            app.snap_options = snapping::SnapOptions {
                page: false,
                edges: false,
                centers: false,
                equidistant: false,
            };
            let object = &mut app.doc.pages[0].objects[0];
            object.height = 50.;
            object.kind = ObjectKind::Shape {
                shape: ShapeKind::Ellipse,
                color: [30; 3],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.,
            };
            let from = if side {
                pos2(210., 155.)
            } else {
                pos2(210., 180.)
            };
            let to = from + vec2(40., 0.);
            let modifiers = if free {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            };
            frame_modifiers(&ctx, &mut app, vec![Event::PointerMoved(from)], modifiers);
            frame_modifiers(
                &ctx,
                &mut app,
                vec![Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                }],
                modifiers,
            );
            frame_modifiers(&ctx, &mut app, vec![Event::PointerMoved(to)], modifiers);
            let object = &app.doc.pages[0].objects[0];
            if free {
                assert!((object.width / object.height - 2.).abs() > 0.1);
            } else {
                assert!((object.width / object.height - 2.).abs() < 0.001);
            }
        }
    }
}
