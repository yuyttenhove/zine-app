//! Text frame appearance remains independent of text editing and story ownership.
use super::*;
use egui::{pos2, vec2, Color32, RawInput, Rect};
use zine::model::TextBoxStyle;

fn fixture() -> (egui::Context, ZineApp, u64) {
    let ctx = egui::Context::default();
    let mut app = ZineApp::new(&ctx);
    app.doc = Document::default();
    app.mode = Mode::Edit;
    app.page = 0;
    let id = app.doc.id();
    app.doc.pages[0].objects.push(Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: 80.,
        y: 80.,
        width: 100.,
        height: 55.,
        kind: ObjectKind::Text {
            text: "A frame with its own appearance".into(),
            size: 12.,
            color: [15, 25, 35],
            font: TextFont::Sans,
            alignment: TextAlign::Left,
            next_frame: None,
            rotation: 31.,
            underline: false,
            runs: vec![],
            box_style: TextBoxStyle {
                fill_enabled: true,
                fill: [224, 239, 191],
                stroke: Some([166, 52, 97]),
                stroke_width: 1.7,
            },
        },
    });
    app.selected = Some(id);
    (ctx, app, id)
}

fn style(object: &Object) -> TextBoxStyle {
    let ObjectKind::Text { box_style, .. } = object.kind else {
        panic!("expected text frame")
    };
    box_style
}

fn frame(ctx: &egui::Context, app: &mut ZineApp) -> egui::FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(700., 600.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.draw_objects(
                    ui,
                    ctx,
                    0,
                    Rect::from_min_size(pos2(40., 40.), vec2(600., 500.)),
                    2.,
                );
            });
        },
    )
}

#[test]
fn rotated_text_frame_fill_and_stroke_are_painted_behind_resting_and_inline_text() {
    let (ctx, mut app, id) = fixture();
    let expected = zine::typography::text_geometry(&app.doc.pages[0].objects[0])
        .unwrap()
        .frame_corners()
        .map(|p| pos2(40. + p[0] * 2., 40. + p[1] * 2.));
    for editing in [false, true] {
        if editing {
            app.begin_text_edit(0, id);
        }
        // Warm-up allows inline editor focus and font layout to settle.
        frame(&ctx, &mut app);
        let output = frame(&ctx, &mut app);
        let (index, path) = output
            .shapes
            .iter()
            .enumerate()
            .find_map(|(i, clipped)| match &clipped.shape {
                egui::Shape::Path(path) if path.fill == Color32::from_rgb(224, 239, 191) => {
                    Some((i, path))
                }
                _ => None,
            })
            .expect("text box background must remain visible while editing");
        assert_eq!(path.points.len(), 4);
        for (actual, expected) in path.points.iter().zip(expected) {
            assert!(actual.distance(expected) < 0.001);
        }
        assert!(path.closed);
        assert_eq!(path.stroke.width, 3.4);
        assert_eq!(
            path.stroke.color,
            egui::epaint::ColorMode::Solid(Color32::from_rgb(166, 52, 97))
        );
        assert!(
            output.shapes[index + 1..]
                .iter()
                .any(|shape| matches!(shape.shape, egui::Shape::Text(_) | egui::Shape::Mesh(_))),
            "text must paint above the frame appearance"
        );
        assert_eq!(app.editing_text.is_some(), editing);
    }
}

#[test]
fn disabling_text_frame_fill_keeps_its_rotated_stroke() {
    let (ctx, mut app, _) = fixture();
    if let ObjectKind::Text { box_style, .. } = &mut app.doc.pages[0].objects[0].kind {
        box_style.fill_enabled = false;
    }
    let output = frame(&ctx, &mut app);
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Path(path)
            if path.fill == Color32::TRANSPARENT
            && path.stroke.width == 3.4
            && path.stroke.color == egui::epaint::ColorMode::Solid(Color32::from_rgb(166, 52, 97))
    )));
}

#[test]
fn linking_unlinking_and_copying_preserve_each_text_frames_own_appearance() {
    let (ctx, mut app, first) = fixture();
    let second = app.doc.id();
    let mut continuation = app.doc.pages[0].objects[0].clone();
    continuation.id = second;
    continuation.y += 80.;
    if let ObjectKind::Text {
        text, box_style, ..
    } = &mut continuation.kind
    {
        *text = "Another frame".into();
        *box_style = TextBoxStyle {
            fill_enabled: false,
            fill: [10, 20, 30],
            stroke: Some([11, 99, 44]),
            stroke_width: 0.8,
        };
    }
    app.doc.pages[0].objects.push(continuation);
    let styles: Vec<_> = app.doc.pages[0].objects.iter().map(style).collect();
    zine::typography::link_frames(&mut app.doc, first, second).unwrap();
    assert_eq!(
        app.doc.pages[0]
            .objects
            .iter()
            .map(style)
            .collect::<Vec<_>>(),
        styles
    );
    app.select_object(0, first, false, false);
    app.select_object(0, second, true, false);
    let copied = ctx.run(RawInput::default(), |ctx| app.copy_elements(ctx, false));
    let marker = copied
        .platform_output
        .commands
        .iter()
        .find_map(|command| {
            if let egui::OutputCommand::CopyText(value) = command {
                Some(value.clone())
            } else {
                None
            }
        })
        .expect("copy must publish the element clipboard marker");
    app.page = 1;
    let _ = ctx.run(
        RawInput {
            events: vec![egui::Event::Paste(marker)],
            ..Default::default()
        },
        |ctx| app.element_shortcuts(ctx),
    );
    let copies = &app.doc.pages[1].objects;
    assert_eq!(copies.iter().map(style).collect::<Vec<_>>(), styles);
    let copied_first = copies[0].id;
    let copied_second = copies[1].id;
    assert!(
        matches!(copies[0].kind, ObjectKind::Text { next_frame: Some(next), .. } if next == copied_second)
    );
    zine::typography::unlink_after(&mut app.doc, copied_first).unwrap();
    assert_eq!(
        app.doc.pages[1]
            .objects
            .iter()
            .map(style)
            .collect::<Vec<_>>(),
        styles
    );
    app.doc.validate().unwrap();
}
