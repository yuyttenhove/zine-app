//! Regenerate the living, editable guide: cargo run --offline --example feature_showcase
use serde::Deserialize;
use std::{fs, path::Path};
use zine::{export, image_geometry::ImageGeometry, model::*, storage, typography};

const INK: [u8; 3] = [35, 53, 64];
const BLUE: [u8; 3] = [54, 95, 140];
const PAPER: [u8; 3] = [245, 243, 235];
const GOLD: [u8; 3] = [232, 182, 91];
const SAGE: [u8; 3] = [126, 158, 148];

#[derive(Deserialize)]
struct Guide {
    revision: String,
    pages: Vec<GuidePage>,
}
#[derive(Deserialize)]
struct GuidePage {
    kind: String,
    kicker: String,
    title: String,
    body: String,
    try_it: String,
}

fn text(
    doc: &mut Document,
    page: usize,
    rect: [f32; 4],
    value: &str,
    size: f32,
    font: TextFont,
    color: [u8; 3],
) -> u64 {
    let id = doc.id();
    doc.pages[page].objects.push(Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: rect[0],
        y: rect[1],
        width: rect[2],
        height: rect[3],
        kind: ObjectKind::Text {
            text: value.into(),
            size,
            color,
            font,
            alignment: TextAlign::Left,
            next_frame: None,
            rotation: 0.,
            underline: false,
            box_style: Default::default(),
            runs: vec![],
        },
    });
    id
}
fn shape(
    doc: &mut Document,
    page: usize,
    rect: [f32; 4],
    ellipse: bool,
    fill: Option<[u8; 3]>,
    stroke: Option<[u8; 3]>,
    angle: f32,
) -> u64 {
    let id = doc.id();
    let color = fill.unwrap_or(PAPER);
    let kind = if ellipse {
        ObjectKind::Shape {
            shape: ShapeKind::Ellipse,
            color,
            fill_enabled: fill.is_some(),
            stroke,
            stroke_width: 0.7,
            rotation: angle,
        }
    } else {
        ObjectKind::Rectangle {
            color,
            fill_enabled: fill.is_some(),
            stroke,
            stroke_width: 0.7,
            rotation: angle,
        }
    };
    doc.pages[page].objects.push(Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: rect[0],
        y: rect[1],
        width: rect[2],
        height: rect[3],
        kind,
    });
    id
}
fn line(doc: &mut Document, page: usize, x: f32, y: f32, width: f32, angle: f32, color: [u8; 3]) {
    let id = doc.id();
    doc.pages[page].objects.push(Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x,
        y,
        width,
        height: 1.,
        kind: ObjectKind::Shape {
            shape: ShapeKind::Line,
            color,
            fill_enabled: false,
            stroke: Some(color),
            stroke_width: 0.5,
            rotation: angle,
        },
    });
}
fn image(doc: &mut Document, page: usize, rect: [f32; 4], asset: u64, angle: f32, mirror: bool) {
    let id = doc.id();
    let mut object = Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: rect[0],
        y: rect[1],
        width: rect[2],
        height: rect[3],
        kind: ObjectKind::Image {
            asset_id: asset,
            fit: ImageFit::Fill,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        },
    };
    let source = doc.assets.iter().find(|a| a.id == asset).unwrap();
    let mut geometry = ImageGeometry::resolve(&object, source).unwrap();
    geometry.frame.rotation = angle;
    if mirror {
        geometry.mirror_source(true);
    }
    geometry.write(&mut object);
    doc.pages[page].objects.push(object);
}
fn label(doc: &mut Document, page: usize, x: f32, y: f32, value: &str) {
    text(
        doc,
        page,
        [x, y, 124. - (x - 12.), 9.],
        value,
        8.,
        TextFont::Mono,
        INK,
    );
}
fn rotate_text(doc: &mut Document, page: usize, id: u64, angle: f32) {
    let object = doc.pages[page]
        .objects
        .iter_mut()
        .find(|o| o.id == id)
        .unwrap();
    if let ObjectKind::Text { rotation, .. } = &mut object.kind {
        *rotation = angle;
    }
}

fn main() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let docs = root.join("docs");
    let project = docs.join("feature-showcase.zine");
    let assets = docs.join("feature-showcase.assets/originals");
    fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
    let content: Guide = serde_json::from_slice(
        &fs::read(docs.join("feature-showcase-content.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let mut doc = Document {
        title: format!("Zine / The living feature guide / {}", content.revision),
        ..Document::default()
    };
    doc.pages.clear();
    doc.settings.background = PAPER;
    doc.settings.margin_inside = 12.;
    doc.settings.margin_outside = 12.;
    doc.settings.margin_top = 12.;
    doc.settings.margin_bottom = 12.;
    for _ in &content.pages {
        let id = doc.id();
        doc.pages.push(Page {
            id,
            background: None,
            objects: vec![],
        });
    }
    doc.folders = vec![
        "Samples".into(),
        "Samples/Raster".into(),
        "Samples/Vector".into(),
        "Screenshots".into(),
        "Your imports".into(),
    ];
    for (name, width, height) in [
        ("Coastal dusk.jpg", 1600, 1000),
        ("Portrait study.png", 800, 1200),
    ] {
        image::RgbImage::from_fn(width, height, |x, y| {
            let u = x as f32 / width as f32;
            let v = y as f32 / height as f32;
            let sun = (u - 0.73).powi(2) + (v - 0.26).powi(2) < 0.011;
            image::Rgb(if sun {
                GOLD
            } else if v > 0.68 + (u * 7.).sin() * 0.035 {
                SAGE
            } else if v > 0.46 + (u * 5.).sin() * 0.045 {
                [54, 95, 140]
            } else {
                [
                    (213. - v * 50.) as u8,
                    (224. - v * 40.) as u8,
                    (222. - v * 25.) as u8,
                ]
            })
        })
        .save(assets.join(name))
        .map_err(|e| e.to_string())?;
    }
    fs::write(assets.join("Orbital mark.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="1000" viewBox="0 0 1000 1000"><rect width="1000" height="1000" fill="#365f8c"/><circle cx="500" cy="500" r="310" fill="none" stroke="#f5f3eb" stroke-width="12"/><ellipse cx="500" cy="500" rx="420" ry="130" transform="rotate(-28 500 500)" fill="none" stroke="#7e9e94" stroke-width="24"/><circle cx="705" cy="240" r="100" fill="#e8b65b"/></svg>"##).map_err(|e| e.to_string())?;
    let mut asset_ids = vec![];
    for (name, width, height, folder) in [
        ("Coastal dusk.jpg", 1600, 1000, "Samples/Raster"),
        ("Portrait study.png", 800, 1200, "Samples/Raster"),
        ("Orbital mark.svg", 1000, 1000, "Samples/Vector"),
    ] {
        let id = doc.id();
        asset_ids.push(id);
        doc.assets.push(Asset {
            id,
            name: name.into(),
            path: format!("feature-showcase.assets/originals/{name}"),
            width,
            height,
            folder: folder.into(),
            tags: vec![],
        });
    }
    let shot = docs.join("screenshots/text-flow-links.png");
    let shot_id = if shot.exists() {
        let name = "Text flow workspace.png";
        fs::copy(&shot, assets.join(name)).map_err(|e| e.to_string())?;
        let (width, height) = image::image_dimensions(&shot).map_err(|e| e.to_string())?;
        let id = doc.id();
        doc.assets.push(Asset {
            id,
            name: name.into(),
            path: format!("feature-showcase.assets/originals/{name}"),
            width,
            height,
            folder: "Screenshots".into(),
            tags: vec![],
        });
        Some((id, width as f32 / height as f32))
    } else {
        None
    };
    let mut story = vec![];
    let mut intentional_overflow = None;
    for (page, entry) in content.pages.iter().enumerate() {
        let dark = entry.kind == "cover" || entry.kind == "back";
        let ink = if dark { PAPER } else { INK };
        if dark {
            doc.pages[page].background = Some(if entry.kind == "cover" { BLUE } else { INK });
        }
        text(
            &mut doc,
            page,
            [12., 12., 124., 8.],
            &entry.kicker,
            8.5,
            TextFont::Mono,
            if dark { GOLD } else { BLUE },
        );
        text(
            &mut doc,
            page,
            [12., 23., 124., if dark { 60. } else { 27. }],
            &entry.title,
            if dark { 42. } else { 28. },
            TextFont::SansBold,
            ink,
        );
        if entry.kind == "cover" {
            text(
                &mut doc,
                page,
                [12., 81., 124., 28.],
                &entry.body,
                13.,
                TextFont::Sans,
                PAPER,
            );
            image(
                &mut doc,
                page,
                [20., 117., 108., 58.],
                asset_ids[0],
                -4.,
                false,
            );
            shape(
                &mut doc,
                page,
                [107., 108., 24., 24.],
                true,
                Some(GOLD),
                None,
                0.,
            );
        } else if entry.kind == "back" {
            text(
                &mut doc,
                page,
                [12., 92., 124., 78.],
                &entry.body,
                10.5,
                TextFont::Mono,
                PAPER,
            );
        } else {
            text(
                &mut doc,
                page,
                [12., 53., 124., 57.],
                &entry.body,
                10.7,
                TextFont::Sans,
                INK,
            );
            match entry.kind.as_str() {
                "start" => {
                    if let Some((id, ratio)) = shot_id {
                        image(&mut doc, page, [36., 115., 76., 76. / ratio], id, 0., false);
                    }
                }
                "setup" | "pages" => {
                    for (x, y, w, h) in [
                        (16., 119., 48., 40.),
                        (76., 119., 25., 40.),
                        (101., 119., 25., 40.),
                    ] {
                        shape(
                            &mut doc,
                            page,
                            [x, y, w, h],
                            false,
                            Some(PAPER),
                            Some(INK),
                            0.,
                        );
                        shape(
                            &mut doc,
                            page,
                            [x + 4., y + 4., w - 8., h - 8.],
                            false,
                            None,
                            Some(SAGE),
                            0.,
                        );
                    }
                    label(
                        &mut doc,
                        page,
                        16.,
                        163.,
                        "SINGLE / COVER           FACING SPREAD",
                    );
                }
                "import" | "library" => {
                    image(
                        &mut doc,
                        page,
                        [14., 119., 43., 32.],
                        asset_ids[0],
                        0.,
                        false,
                    );
                    image(
                        &mut doc,
                        page,
                        [64., 119., 22., 33.],
                        asset_ids[1],
                        0.,
                        false,
                    );
                    image(
                        &mut doc,
                        page,
                        [99., 119., 33., 33.],
                        asset_ids[2],
                        0.,
                        false,
                    );
                    label(&mut doc, page, 14., 159., "JPEG           PNG          SVG");
                }
                "place" => {
                    image(
                        &mut doc,
                        page,
                        [14., 118., 72., 45.],
                        asset_ids[0],
                        0.,
                        false,
                    );
                    image(
                        &mut doc,
                        page,
                        [103., 118., 30., 45.],
                        asset_ids[1],
                        0.,
                        false,
                    );
                }
                "crop" => {
                    image(
                        &mut doc,
                        page,
                        [15., 120., 55., 43.],
                        asset_ids[0],
                        0.,
                        false,
                    );
                    image(
                        &mut doc,
                        page,
                        [88., 120., 43., 43.],
                        asset_ids[0],
                        0.,
                        false,
                    );
                    label(
                        &mut doc,
                        page,
                        15.,
                        165.,
                        "ONE ORIGINAL / TWO INDEPENDENT CROPS",
                    );
                }
                "image-actions" => {
                    for (x, angle, mirror) in
                        [(16., 0., false), (61., 90., false), (106., 0., true)]
                    {
                        image(
                            &mut doc,
                            page,
                            [x, 124., 27., 27.],
                            asset_ids[0],
                            angle,
                            mirror,
                        );
                    }
                    label(
                        &mut doc,
                        page,
                        16.,
                        160.,
                        "ORIGINAL      ROTATE        MIRROR",
                    );
                }
                "text" => {
                    text(
                        &mut doc,
                        page,
                        [15., 119., 118., 22.],
                        "Double-click. Make it yours.",
                        20.,
                        TextFont::SansBold,
                        BLUE,
                    );
                    shape(
                        &mut doc,
                        page,
                        [15., 148., 50., 12.],
                        false,
                        None,
                        Some(SAGE),
                        0.,
                    );
                    text(
                        &mut doc,
                        page,
                        [15., 148., 50., 12.],
                        "",
                        12.,
                        TextFont::Sans,
                        INK,
                    );
                    intentional_overflow = Some(text(
                        &mut doc,
                        page,
                        [90., 151., 35., 3.],
                        "An intentionally too-large story",
                        70.,
                        TextFont::Sans,
                        INK,
                    ));
                    label(
                        &mut doc,
                        page,
                        15.,
                        163.,
                        "EMPTY HINT          TOO-LARGE HINT (EDITOR ONLY)",
                    );
                }
                "rich" => {
                    let value = "Bold, italic, underlined and bigger: real type in one frame.";
                    let id = text(
                        &mut doc,
                        page,
                        [15., 119., 118., 45.],
                        value,
                        15.,
                        TextFont::Sans,
                        INK,
                    );
                    if let ObjectKind::Text { runs, .. } = &mut doc.pages[page]
                        .objects
                        .iter_mut()
                        .find(|o| o.id == id)
                        .unwrap()
                        .kind
                    {
                        for (word, font, size, underline) in [
                            ("Bold", Some(TextFont::SansBold), None, None),
                            ("italic", Some(TextFont::SansItalic), None, None),
                            ("underlined", None, None, Some(true)),
                            ("bigger", Some(TextFont::SansBold), Some(23.), None),
                        ] {
                            let start = value.find(word).unwrap();
                            runs.push(TextRun {
                                start,
                                end: start + word.len(),
                                font,
                                size,
                                underline,
                            });
                        }
                    }
                }
                "flow-a" | "flow-b" => {
                    let boxes = if entry.kind == "flow-a" {
                        vec![[15., 119., 54., 42.], [80., 119., 54., 42.]]
                    } else {
                        vec![[17., 119., 112., 43.]]
                    };
                    for rect in boxes {
                        shape(
                            &mut doc,
                            page,
                            rect,
                            false,
                            None,
                            Some(SAGE),
                            if story.len() == 1 { -4. } else { 0. },
                        );
                        let first = story.is_empty();
                        let content = if first {
                            "A story is more than one frame. It can start in a compact column, continue into a box with a different default face, then travel across the spread. Each box owns its geometry and typography; the story owns the words. Resize one box and the overflow is measured again, so later frames receive the remaining text. Select a box to reveal its immediate connections. The input triangle sits near the top of its left edge and the output near the bottom of its right edge. Turn the frame and those anchors turn with it. Drag between available triangles to join independent stories, or disconnect in the inspector to split the remaining words safely. This example uses three real linked frames with different defaults. The source text is stored only once; the boxes are editable objects, not a flattened illustration. Try changing the middle box to bold or increasing its size, then watch the last box receive more text."
                        } else {
                            ""
                        };
                        let id = text(
                            &mut doc,
                            page,
                            rect,
                            content,
                            if story.len() == 1 { 10. } else { 11. },
                            if story.len() == 1 {
                                TextFont::Mono
                            } else {
                                TextFont::Sans
                            },
                            INK,
                        );
                        if story.len() == 1 {
                            rotate_text(&mut doc, page, id, -4.);
                        }
                        story.push(id);
                    }
                }
                "shapes" => {
                    shape(
                        &mut doc,
                        page,
                        [18., 124., 31., 31.],
                        true,
                        Some(GOLD),
                        Some(BLUE),
                        0.,
                    );
                    shape(
                        &mut doc,
                        page,
                        [63., 127., 36., 25.],
                        true,
                        None,
                        Some(BLUE),
                        -16.,
                    );
                    shape(
                        &mut doc,
                        page,
                        [112., 123., 20., 33.],
                        false,
                        Some(SAGE),
                        Some(INK),
                        12.,
                    );
                }
                "lines" => {
                    line(&mut doc, page, 18., 127., 104., 0., BLUE);
                    line(&mut doc, page, 18., 145., 46., -20., INK);
                    line(&mut doc, page, 83., 146., 42., 25., SAGE);
                    label(&mut doc, page, 18., 165., "ENDPOINTS / MIDPOINT / ROTATION");
                }
                "groups" => {
                    let group = doc.id();
                    for (x, y, w, h, color) in [
                        (18., 123., 28., 29., BLUE),
                        (54., 132., 31., 20., GOLD),
                        (94., 119., 34., 33., SAGE),
                    ] {
                        let id = shape(&mut doc, page, [x, y, w, h], false, Some(color), None, 0.);
                        doc.pages[page]
                            .objects
                            .iter_mut()
                            .find(|o| o.id == id)
                            .unwrap()
                            .group_id = Some(group);
                    }
                    label(&mut doc, page, 18., 163., "THREE ELEMENTS / ONE GROUP");
                }
                "snapping" => {
                    for (i, color) in [BLUE, [229, 115, 203], [73, 203, 142], [245, 174, 66]]
                        .into_iter()
                        .enumerate()
                    {
                        let x = 16. + i as f32 * 32.;
                        shape(
                            &mut doc,
                            page,
                            [x, 124., 20., 24.],
                            false,
                            Some(color),
                            None,
                            0.,
                        );
                    }
                    line(&mut doc, page, 16., 154., 116., 0., BLUE);
                    label(
                        &mut doc,
                        page,
                        16.,
                        163.,
                        "PAGE / EDGES / CENTERS / EQUAL GAPS",
                    );
                }
                "navigate" => {
                    image(
                        &mut doc,
                        page,
                        [25., 122., 98., 38.],
                        asset_ids[0],
                        -5.,
                        false,
                    );
                    label(
                        &mut doc,
                        page,
                        18.,
                        165.,
                        "MOVE / SCALE / ROTATE / PAN / ZOOM",
                    );
                }
                "colors" | "print" => {
                    if entry.kind == "colors" {
                        doc.pages[page].background = Some([223, 233, 229]);
                    }
                    for (i, color) in [INK, BLUE, SAGE, GOLD, PAPER, [229, 115, 203]]
                        .into_iter()
                        .enumerate()
                    {
                        shape(
                            &mut doc,
                            page,
                            [15. + i as f32 * 21., 124., 16., 30.],
                            false,
                            Some(color),
                            Some(INK),
                            0.,
                        );
                    }
                    label(
                        &mut doc,
                        page,
                        15.,
                        163.,
                        if entry.kind == "colors" {
                            "A DOCUMENT PALETTE / PAGE COLOR INTO BLEED"
                        } else {
                            "RGB PREVIEW / SELECT OUTPUT PROFILE IN SETUP"
                        },
                    );
                }
                "save" => {
                    for (i, value) in ["SAVE", "AUTO-SAVE", "RECOVERY"].iter().enumerate() {
                        let x = 14. + i as f32 * 43.;
                        shape(
                            &mut doc,
                            page,
                            [x, 124., 36., 28.],
                            false,
                            Some(if i == 1 { BLUE } else { SAGE }),
                            None,
                            0.,
                        );
                        text(
                            &mut doc,
                            page,
                            [x + 3., 134., 31., 12.],
                            value,
                            8.,
                            TextFont::SansBold,
                            PAPER,
                        );
                    }
                    label(
                        &mut doc,
                        page,
                        14.,
                        163.,
                        "MANUAL          5 MIN         SEPARATE COPY",
                    );
                }
                "pdfx" | "limits" => {
                    image(
                        &mut doc,
                        page,
                        [15., 119., 43., 43.],
                        asset_ids[2],
                        0.,
                        false,
                    );
                    text(
                        &mut doc,
                        page,
                        [68., 121., 64., 45.],
                        if entry.kind == "pdfx" {
                            "RGB / CMYK\nPDF/X-4 checks\nEmbedded fonts\nTrim + bleed"
                        } else {
                            "EDITABLE SOURCE\nCONVERTIBLE VECTORS\nBOUNDED PREVIEWS\nEXPLICIT LIMITS"
                        },
                        11.,
                        TextFont::Mono,
                        BLUE,
                    );
                }
                "unicode" | "portable-type" => {
                    let id = text(
                        &mut doc,
                        page,
                        [18., 124., 110., 38.],
                        if entry.kind == "unicode" {
                            "Office · cafe\u{301}\nשלום 123 · Hello\nΚαλημέρα · Bonjour"
                        } else {
                            "Real bold. Real italic.\nA portable story,\nwith character."
                        },
                        17.,
                        TextFont::Sans,
                        INK,
                    );
                    let object = doc.pages[page]
                        .objects
                        .iter_mut()
                        .find(|o| o.id == id)
                        .unwrap();
                    if let ObjectKind::Text {
                        rotation,
                        box_style,
                        runs,
                        text,
                        ..
                    } = &mut object.kind
                    {
                        *rotation = -5.;
                        *box_style = TextBoxStyle {
                            fill_enabled: true,
                            fill: [235, 227, 203],
                            stroke: Some(BLUE),
                            stroke_width: 0.6,
                        };
                        if entry.kind == "portable-type" {
                            for (word, font) in [
                                ("bold", TextFont::SansBold),
                                ("italic", TextFont::SansItalic),
                            ] {
                                let start = text.find(word).unwrap();
                                runs.push(TextRun {
                                    start,
                                    end: start + word.len(),
                                    font: Some(font),
                                    size: None,
                                    underline: None,
                                });
                            }
                        }
                    }
                    label(
                        &mut doc,
                        page,
                        18.,
                        171.,
                        "LIVE TYPE / SELECT, ROTATE, EDIT",
                    );
                }
                "font-menu" => {
                    for (i, font) in [
                        TextFont::Sans,
                        TextFont::SansBold,
                        TextFont::SansItalic,
                        TextFont::Mono,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        text(
                            &mut doc,
                            page,
                            [18., 119. + i as f32 * 11., 112., 10.],
                            font.label().as_str(),
                            15.,
                            font,
                            BLUE,
                        );
                    }
                }
                "group-transform" | "element-list" | "locking" => {
                    let group = doc.id();
                    let a = shape(
                        &mut doc,
                        page,
                        [18., 125., 32., 28.],
                        false,
                        Some(BLUE),
                        None,
                        12.,
                    );
                    let b = shape(
                        &mut doc,
                        page,
                        [68., 125., 28., 28.],
                        true,
                        Some(GOLD),
                        Some(INK),
                        12.,
                    );
                    for object in doc.pages[page]
                        .objects
                        .iter_mut()
                        .filter(|o| o.id == a || o.id == b)
                    {
                        object.group_id = Some(group);
                        object.group_name = "Sample marks".into();
                        object.group_rotation = 12.;
                        object.name = if object.id == a {
                            "Blue mark"
                        } else {
                            "Golden circle"
                        }
                        .into();
                    }
                    let id = text(
                        &mut doc,
                        page,
                        [18., 160., 114., 12.],
                        "Named caption · Select through Page elements",
                        10.,
                        TextFont::Sans,
                        INK,
                    );
                    doc.pages[page]
                        .objects
                        .iter_mut()
                        .find(|o| o.id == id)
                        .unwrap()
                        .name = "Named caption".into();
                    if entry.kind == "locking" {
                        let accent = shape(
                            &mut doc,
                            page,
                            [112., 126., 15., 25.],
                            false,
                            Some(SAGE),
                            None,
                            -8.,
                        );
                        let object = doc.pages[page]
                            .objects
                            .iter_mut()
                            .find(|o| o.id == accent)
                            .unwrap();
                        object.name = "Locked accent".into();
                        object.locked = true;
                    }
                }
                "recovery" | "cancel" => {
                    for (i, caption) in if entry.kind == "recovery" {
                        ["RECOVER", "LATER", "DISCARD"]
                    } else {
                        ["IMPORTED", "SKIPPED", "CANCELLED"]
                    }
                    .into_iter()
                    .enumerate()
                    {
                        let x = 14. + i as f32 * 43.;
                        shape(
                            &mut doc,
                            page,
                            [x, 129., 36., 24.],
                            false,
                            Some(if i == 0 { BLUE } else { SAGE }),
                            None,
                            0.,
                        );
                        text(
                            &mut doc,
                            page,
                            [x + 2., 137., 32., 12.],
                            caption,
                            8.,
                            TextFont::SansBold,
                            PAPER,
                        );
                    }
                    label(
                        &mut doc,
                        page,
                        14.,
                        163.,
                        if entry.kind == "recovery" {
                            "REVIEW CHANGES / SAVE TO KEEP THEM"
                        } else {
                            "SAFE CHECKPOINTS / ORIGINALS RETAINED"
                        },
                    );
                }
                kind => return Err(format!("No showcase art for page kind {kind}")),
            }
        }
        text(
            &mut doc,
            page,
            [12., 177., 124., 22.],
            &entry.try_it,
            8.5,
            TextFont::SansItalic,
            ink,
        );
        line(
            &mut doc,
            page,
            12.,
            201.,
            124.,
            0.,
            if dark { SAGE } else { [195, 202, 198] },
        );
        text(
            &mut doc,
            page,
            [12., 203., 113., 5.],
            &format!("ZINE / THE LIVING FEATURE GUIDE / {}", content.revision),
            6.5,
            TextFont::Mono,
            ink,
        );
        text(
            &mut doc,
            page,
            [126., 202.5, 12., 6.],
            &format!("{:02}", page + 1),
            8.,
            TextFont::Mono,
            ink,
        );
    }
    for pair in story.windows(2) {
        typography::link_frames(&mut doc, pair[0], pair[1])?;
    }
    // Keep every generated paragraph inside its frame; the one deliberate tiny
    // text-tool demo is documented and excluded, rather than hiding lost content.
    for _ in 0..14 {
        let overflow: Vec<_> = typography::layout_document(&doc)
            .iter()
            .filter(|(id, layout)| layout.overflow && Some(**id) != intentional_overflow)
            .map(|(id, _)| *id)
            .collect();
        if overflow.is_empty() {
            break;
        }
        for object in doc
            .pages
            .iter_mut()
            .flat_map(|p| &mut p.objects)
            .filter(|o| overflow.contains(&o.id))
        {
            if let ObjectKind::Text { size, .. } = &mut object.kind {
                *size -= 0.25;
            }
        }
    }
    let overflow: Vec<_> = typography::layout_document(&doc)
        .iter()
        .filter(|(id, layout)| layout.overflow && Some(**id) != intentional_overflow)
        .map(|(id, _)| *id)
        .collect();
    if !overflow.is_empty() {
        return Err(format!(
            "Unexpected text overflow in guide frames: {overflow:?}"
        ));
    }
    doc.validate()?;
    storage::save_project(&project, &doc)?;
    let reopened = storage::load_project(&project)?;
    if reopened != doc {
        return Err("Showcase round-trip changed its document".into());
    }
    export::export_pdf(&doc, &project, &project.with_extension("pdf"))?;
    let _ = fs::remove_file(project.with_extension("zine.bak"));
    println!(
        "Generated {} editable pages: {}",
        doc.pages.len(),
        project.display()
    );
    println!("One deliberate too-small text frame demonstrates the editor-only overflow hint.");
    Ok(())
}
