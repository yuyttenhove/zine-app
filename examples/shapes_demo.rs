//! Offline visual fixture: cargo run --example shapes_demo -- /tmp/zine-shapes/Shapes.zine
use std::path::PathBuf;
use zine::{export::export_pdf, image_geometry::ImageGeometry, model::*, storage::save_project};

fn main() -> Result<(), String> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/zine-shapes/Shapes.zine"));
    if path.exists() {
        return Err("Choose a new fixture path; existing projects are not overwritten.".into());
    }
    let parent = path.parent().ok_or("Choose a project directory")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let image_path = parent.join("asymmetric-source.png");
    if image_path.exists() {
        return Err("Choose a new fixture directory.".into());
    }
    image::RgbImage::from_fn(900, 600, |x, y| {
        image::Rgb(if x < 300 {
            [217, 134, 72]
        } else if y < 300 {
            [54, 95, 140]
        } else {
            [126, 158, 148]
        })
    })
    .save(&image_path)
    .map_err(|e| e.to_string())?;
    let mut doc = Document {
        title: "Shapes".into(),
        ..Document::default()
    };
    doc.pages.truncate(1);
    doc.settings.facing = false;
    let asset_id = doc.id();
    doc.assets.push(Asset {
        id: asset_id,
        name: "Asymmetric color blocks".into(),
        path: "asymmetric-source.png".into(),
        width: 900,
        height: 600,
        folder: String::new(),
        tags: vec![],
    });
    let id = doc.id();
    let mut photo = Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: -8.,
        y: 145.,
        width: 112.,
        height: 54.,
        kind: ObjectKind::Image {
            asset_id,
            fit: ImageFit::Fill,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        },
    };
    let mut geometry = ImageGeometry::resolve(&photo, &doc.assets[0]).unwrap();
    geometry.mirror_source(true);
    geometry.write(&mut photo);
    doc.pages[0].objects.push(photo);
    let id = doc.id();
    doc.pages[0].objects.push(Object {
        id,
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        x: 12.,
        y: 12.,
        width: 124.,
        height: 15.,
        kind: ObjectKind::Text {
            text: "CIRCLES / ELLIPSES / LINES".into(),
            size: 15.,
            color: [35, 53, 64],
            font: TextFont::SansBold,
            alignment: TextAlign::Center,
            next_frame: None,
            rotation: 0.,
            underline: false,
            box_style: Default::default(),
            runs: Vec::new(),
        },
    });
    for (x, y, width, height, shape, fill_enabled, rotation) in [
        (16., 40., 42., 42., ShapeKind::Ellipse, true, 0.),
        (75., 43., 58., 30., ShapeKind::Ellipse, true, -20.),
        (16., 96., 42., 25., ShapeKind::Ellipse, false, 15.),
        (77., 96., 50., 1., ShapeKind::Line, false, 0.),
        (77., 113., 50., 1., ShapeKind::Line, false, -25.),
    ] {
        let id = doc.id();
        doc.pages[0].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x,
            y,
            width,
            height,
            kind: ObjectKind::Shape {
                shape,
                color: [126, 158, 148],
                fill_enabled,
                stroke: Some([54, 95, 140]),
                stroke_width: 1.2,
                rotation,
            },
        });
    }
    doc.validate()?;
    save_project(&path, &doc)?;
    export_pdf(&doc, &path, &path.with_extension("pdf"))?;
    println!("{}", path.display());
    Ok(())
}
