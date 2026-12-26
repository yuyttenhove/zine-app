//! Offline acceptance fixture for typography, text flow, and grouping.
//! cargo run --example typography_demo -- '/tmp/zine-type/Typography.zine'
use std::path::PathBuf;
use zine::{export::export_pdf, model::*, storage::save_project, typography::link_frames};

fn text(
    doc: &mut Document,
    page: usize,
    bounds: [f32; 4],
    content: &str,
    font: TextFont,
    alignment: TextAlign,
    size: f32,
) -> u64 {
    let id = doc.id();
    doc.pages[page].objects.push(Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: bounds[0],
        y: bounds[1],
        width: bounds[2],
        height: bounds[3],
        kind: ObjectKind::Text {
            text: content.into(),
            font,
            alignment,
            size,
            color: [35, 53, 64],
            next_frame: None,
            rotation: 0.,
            underline: false,
            box_style: Default::default(),
            runs: Vec::new(),
        },
    });
    id
}
fn main() -> Result<(), String> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/zine-type/Typography.zine"));
    if path.exists() {
        return Err("Choose a new fixture path; existing projects are not overwritten.".into());
    }
    let mut doc = Document {
        title: "Typography study".into(),
        ..Document::default()
    };
    doc.pages.truncate(2);
    for page in &mut doc.pages {
        page.objects.clear();
    }
    doc.settings.facing = false;
    text(
        &mut doc,
        0,
        [12., 12., 124., 18.],
        "TYPE & SPACE",
        TextFont::SansBold,
        TextAlign::Center,
        26.,
    );
    text(
        &mut doc,
        0,
        [12., 34., 124., 15.],
        "Left aligned / Liberation Mono",
        TextFont::Mono,
        TextAlign::Left,
        12.,
    );
    text(
        &mut doc,
        0,
        [12., 51., 124., 15.],
        "Centered / Liberation Sans",
        TextFont::Sans,
        TextAlign::Center,
        12.,
    );
    text(
        &mut doc,
        0,
        [12., 68., 124., 15.],
        "Right aligned / Sans Bold",
        TextFont::SansBold,
        TextAlign::Right,
        12.,
    );
    let a=text(&mut doc,0,[12.,92.,58.,37.],"A story can continue from one text box into the next. Resize either box or change its font, and the text flows again. The story is stored once, so nothing is lost when the page changes.\n\nConnected text boxes can live on different pages, each with its own width, type size and alignment.\n\nThe next page holds the rest of this story. Font selection, alignment and page size are saved with the document, and the PDF embeds the same fonts.\n\nSelect the first box to edit the full story. Disconnect a box to create an independent story without losing its contents.",TextFont::Sans,TextAlign::Left,12.);
    let b = text(
        &mut doc,
        0,
        [78., 92., 58., 60.],
        "",
        TextFont::Sans,
        TextAlign::Left,
        12.,
    );
    let c = text(
        &mut doc,
        1,
        [12., 38., 124., 90.],
        "",
        TextFont::Mono,
        TextAlign::Left,
        12.,
    );
    link_frames(&mut doc, a, b)?;
    link_frames(&mut doc, b, c)?;
    text(
        &mut doc,
        1,
        [12., 12., 124., 18.],
        "THE STORY CONTINUES",
        TextFont::SansBold,
        TextAlign::Left,
        20.,
    );
    let group = doc.id();
    for (x, y, w, h) in [
        (12., 165., 22., 14.),
        (48., 165., 34., 14.),
        (96., 165., 40., 14.),
    ] {
        let id = doc.id();
        doc.pages[0].objects.push(Object {
            id,
            group_id: Some(group),
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x,
            y,
            width: w,
            height: h,
            kind: ObjectKind::Rectangle {
                color: [54, 95, 140],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.,
            },
        });
    }
    text(
        &mut doc,
        0,
        [12., 183., 124., 14.],
        "Click the blue shapes to select their group.",
        TextFont::Sans,
        TextAlign::Center,
        10.,
    );
    doc.pages[0].background = Some([232, 237, 240]);
    if let ObjectKind::Text { rotation, .. } = &mut doc.pages[0].objects[0].kind {
        *rotation = -5.;
    }
    // Exercise a real installed family when available; the fixture embeds it.
    zine::fonts::start_discovery();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !zine::fonts::discovery_ready() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if let Some(family) = zine::fonts::families(&doc).into_iter().find(|f| {
        !f.starts_with("Liberation") && zine::fonts::style_available(&doc, f, true, false)
    }) {
        if let Ok(selected) = zine::fonts::select(&mut doc, &family, true, false) {
            if let ObjectKind::Text { font, .. } = &mut doc.pages[0].objects[0].kind {
                *font = selected;
            }
        }
    }
    if let Some(shape) = doc.pages[0]
        .objects
        .iter_mut()
        .find(|o| matches!(o.kind, ObjectKind::Rectangle { .. }))
    {
        if let ObjectKind::Rectangle {
            stroke,
            stroke_width,
            rotation,
            ..
        } = &mut shape.kind
        {
            *stroke = Some([27, 53, 78]);
            *stroke_width = 0.8;
            *rotation = 8.;
        }
    }
    save_project(&path, &doc)?;
    export_pdf(&doc, &path, &path.with_extension("pdf"))?;
    println!("{}", path.display());
    Ok(())
}
