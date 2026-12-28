//! Headless acceptance of the complete local create → compose → copy → export workflow.
use lopdf::{content::Content, Document as Pdf};
use zine::{
    export::{export_pdf, preflight},
    history::History,
    model::{Document, ImageFit, Object, ObjectKind},
    storage,
};

#[test]
fn portable_zine_workflow_preserves_layout_originals_recovery_and_pdf() {
    let root = tempfile::tempdir().unwrap();
    let external = root.path().join("external-photos");
    std::fs::create_dir(&external).unwrap();
    let jpeg = external.join("coast.jpg");
    let png = external.join("tide.png");
    image::RgbImage::from_pixel(1200, 900, image::Rgb([90, 140, 180]))
        .save(&jpeg)
        .unwrap();
    image::RgbaImage::from_pixel(600, 800, image::Rgba([190, 160, 100, 180]))
        .save(&png)
        .unwrap();

    let project = root.path().join("working/Coastal Notes.zine");
    let mut doc = Document {
        title: "A weekend at the coast".into(),
        ..Document::default()
    };
    doc.pages.truncate(4);
    doc.settings.width = 160.;
    doc.settings.height = 220.;
    doc.settings.margin_inside = 16.;
    doc.settings.margin_outside = 10.;
    doc.settings.bleed = 3.;
    storage::save_project(&project, &doc).unwrap();
    assert!(storage::import_assets(&project, &mut doc, &[jpeg, png]).is_empty());
    assert_eq!(doc.assets.len(), 2);
    doc.assets[0].folder = "Weekend/Coast".into();
    doc.assets[0].tags = vec!["cover".into(), "blue".into()];
    doc.assets[1].folder = "Weekend/Tide".into();

    // Two placements of one original have independent nondestructive crops.
    let photo_id = doc.assets[0].id;
    for (page, crop) in [(0, 0.1), (1, 0.9)] {
        let id = doc.id();
        doc.pages[page].objects.push(Object {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id,
            x: -3.,
            y: -3.,
            width: 166.,
            height: 170.,
            kind: ObjectKind::Image {
                asset_id: photo_id,
                fit: ImageFit::Fill,
                crop_x: crop,
                crop_y: 0.5,
                transform: None,
                stroke: None,
                stroke_width: 0.3,
            },
        });
    }
    let id = doc.id();
    doc.pages[1].objects.push(Object {
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        id,
        x: 16.,
        y: 180.,
        width: 120.,
        height: 20.,
        kind: ObjectKind::Text {
            text: "A quiet coast, a turning tide.".into(),
            size: 12.,
            color: [30; 3],
            font: Default::default(),
            alignment: Default::default(),
            vertical_alignment: Default::default(),
            next_frame: None,
            rotation: 0.,
            underline: false,
            box_style: Default::default(),
            runs: Vec::new(),
        },
    });
    let id = doc.id();
    doc.pages[2].objects.push(Object {
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        id,
        x: 10.,
        y: 20.,
        width: 120.,
        height: 150.,
        kind: ObjectKind::Image {
            asset_id: doc.assets[1].id,
            fit: ImageFit::Fit,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        },
    });
    let id = doc.id();
    doc.pages[3].objects.push(Object {
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        id,
        x: -3.,
        y: -3.,
        width: 166.,
        height: 226.,
        kind: ObjectKind::Rectangle {
            color: [210, 220, 225],
            fill_enabled: true,
            stroke: None,
            stroke_width: 0.3,
            rotation: 0.,
        },
    });
    assert_eq!(doc.usage(photo_id), vec![0, 1]);
    assert_eq!(doc.spreads(), vec![vec![0], vec![1, 2], vec![3]]);
    doc.validate().unwrap();

    let composed = doc.clone();
    let mut history = History::new();
    history.record(&doc);
    doc.pages.swap(1, 2);
    assert_eq!(doc.usage(photo_id), vec![0, 2]);
    assert!(history.undo(&mut doc));
    assert_eq!(doc, composed);
    assert!(history.redo(&mut doc));
    assert_eq!(doc.usage(photo_id), vec![0, 2]);
    storage::save_project(&project, &doc).unwrap();
    let explicit = doc.clone();
    doc.title = "Recovered working title".into();
    storage::save_recovery(&project, &doc).unwrap();
    assert_eq!(storage::load_project(&project).unwrap(), explicit);
    assert_eq!(storage::load_recovery(&project).unwrap(), doc);
    doc = explicit;

    let copied = root.path().join("portable/Renamed Book.zine");
    storage::copy_project(&project, &copied, &doc).unwrap();
    // Prove both external and original managed files are unnecessary after copying.
    std::fs::remove_dir_all(&external).unwrap();
    std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    let reopened = storage::load_project(&copied).unwrap();
    assert_eq!(reopened.settings, doc.settings);
    assert_eq!(reopened.pages, doc.pages);
    for asset in &reopened.assets {
        assert!(asset.path.starts_with("Renamed Book.assets/originals/"));
        let decoded = image::open(storage::asset_path(&copied, asset)).unwrap();
        assert_eq!(
            (decoded.width(), decoded.height()),
            (asset.width, asset.height)
        );
    }
    assert_eq!(reopened.assets[0].folder, "Weekend/Coast");
    assert_eq!(reopened.assets[0].tags, vec!["cover", "blue"]);
    let warnings = preflight(&reopened, Some(&copied));
    assert!(
        !warnings
            .iter()
            .any(|w| w.contains("missing image") || w.contains("unknown image")),
        "{warnings:?}"
    );

    let output = root.path().join("portable/proof.pdf");
    export_pdf(&reopened, &copied, &output).unwrap();
    let pdf = Pdf::load(output).unwrap();
    let pages = pdf.get_pages();
    assert_eq!(pages.len(), 4);
    let first = pdf.get_object(pages[&1]).unwrap().as_dict().unwrap();
    let media = first.get(b"MediaBox").unwrap().as_array().unwrap();
    let trim = first.get(b"TrimBox").unwrap().as_array().unwrap();
    let pt = 72. / 25.4;
    assert!((media[2].as_float().unwrap() - 166. * pt).abs() < 0.01);
    assert!((media[3].as_float().unwrap() - 226. * pt).abs() < 0.01);
    assert!((trim[0].as_float().unwrap() - 3. * pt).abs() < 0.01);
    assert!((trim[2].as_float().unwrap() - 163. * pt).abs() < 0.01);
    // Page reordering survives storage and is reflected in exported reading order.
    let second = Content::decode(&pdf.get_page_content(pages[&2]).unwrap()).unwrap();
    assert!(!second.operations.iter().any(|o| o.operator == "Tj"));
    let third = Content::decode(&pdf.get_page_content(pages[&3]).unwrap()).unwrap();
    let actual_lines: Vec<_> = third
        .operations
        .iter()
        .filter(|op| op.operator == "BDC")
        .map(|op| {
            let bytes = op.operands[1]
                .as_dict()
                .unwrap()
                .get(b"ActualText")
                .unwrap()
                .as_str()
                .unwrap();
            assert_eq!(&bytes[..2], &[0xfe, 0xff]);
            String::from_utf16(
                &bytes[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|unit| u16::from_be_bytes(*unit))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        })
        .collect();
    assert_eq!(actual_lines, vec!["A quiet coast, a turning tide."]);
    let glyph_count: usize = zine::typography::layout_document(&reopened)
        .values()
        .flat_map(|frame| &frame.lines)
        .flat_map(|line| &line.spans)
        .map(|span| span.glyphs.len())
        .sum();
    assert!(glyph_count > 0);
    assert_eq!(
        third
            .operations
            .iter()
            .filter(|op| op.operator == "Tj")
            .count(),
        glyph_count
    );
    assert!(third
        .operations
        .iter()
        .filter(|op| op.operator == "Tj")
        .all(|op| op.operands[0].as_str().unwrap().len() == 2));
    let image_dimensions: Vec<_> = pdf
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .filter_map(|s| {
            if s.dict.get(b"Subtype").ok()?.as_name().ok()? != b"Image"
                || s.dict.get(b"ColorSpace").ok()?.as_name().ok()? != b"DeviceRGB"
            {
                return None;
            }
            Some((
                s.dict.get(b"Width").ok()?.as_i64().ok()?,
                s.dict.get(b"Height").ok()?.as_i64().ok()?,
            ))
        })
        .collect();
    assert_eq!(
        image_dimensions.len(),
        2,
        "Repeated placement should reuse the embedded original"
    );
    assert!(image_dimensions.contains(&(1200, 900)));
    assert!(image_dimensions.contains(&(600, 800)));
}
