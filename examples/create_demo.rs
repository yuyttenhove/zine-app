//! Reproducible, offline MVP fixture: procedural coastal illustrations, NOT photographs.
//! Run: cargo run --example create_demo -- '/tmp/zine-demo/Coastal Notes.zine'
//! Creates eight composed pages, six managed PNG originals and a proof PDF.
use image::{Rgb, RgbImage};
use std::{
    fs,
    path::{Path, PathBuf},
};
use zine::{
    export::export_pdf,
    model::*,
    storage::{load_project, save_project},
};

fn noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut n = x
        .wrapping_mul(374761393)
        .wrapping_add(y.wrapping_mul(668265263))
        .wrapping_add(seed.wrapping_mul(2246822519));
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t)
}
fn landscape(seed: u32) -> RgbImage {
    let (w, h) = (1800, 1200);
    let mut image = RgbImage::new(w, h);
    let evening = seed % 3 == 2;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let u = x as f32 / w as f32;
        let v = y as f32 / h as f32;
        let grain = (noise(x, y, seed) - 0.5) * 7.;
        let horizon = 0.36 + 0.016 * (u * 5. + seed as f32).sin();
        let tide = 0.70 + 0.07 * (u * 3.2 + seed as f32 * 0.8).sin();
        let dune = 0.82 + 0.06 * (u * 7.0 + seed as f32).cos();
        let mut c = if v < horizon {
            let sky = if evening {
                [151., 157., 161.]
            } else {
                [138., 165., 175.]
            };
            let glow = if evening {
                [237., 199., 166.]
            } else {
                [219., 224., 212.]
            };
            let cloud = ((u * 15. + (v * 25.).sin() + seed as f32).sin() * 0.5 + 0.5) * 0.13;
            mix(sky, glow, v / horizon + cloud)
        } else if v < tide {
            let depth = (v - horizon) / (tide - horizon);
            let wave = ((v * 280. + (u * 24. + seed as f32).sin() * 2.).sin())
                .max(0.)
                .powi(10);
            let base = mix([91., 127., 132.], [167., 184., 173.], depth);
            mix(base, [227., 229., 207.], wave * (0.1 + depth * 0.4))
        } else {
            let wet = (v - tide) / 0.07;
            mix([151., 157., 145.], [213., 195., 155.], wet)
        };
        if (v - tide).abs() < 0.004 + (u * 50.).sin() * 0.002 {
            c = mix(c, [242., 238., 218.], 0.7);
        }
        if seed % 2 == 1 && v > dune {
            let shade = (v - dune) * 3.;
            c = mix([193., 173., 125.], [125., 132., 91.], shade);
            let tuft = noise(x / 3, y / 7, seed);
            if tuft > 0.88 && (x as f32 * 0.7 + y as f32 * 0.1).sin() > 0.3 {
                c = [85., 105., 67.];
            }
        }
        // A soft distant headland gives the sequence a coherent location.
        let headland = horizon + 0.04 * (1. - u * 3.).max(0.).powi(2);
        if u < 0.33 && v > horizon && v < headland {
            c = [100., 120., 115.];
        }
        *pixel = Rgb(c.map(|a| (a + grain).clamp(0., 255.) as u8));
    }
    image
}
fn add(doc: &mut Document, page: usize, x: f32, y: f32, w: f32, h: f32, kind: ObjectKind) {
    let id = doc.id();
    doc.pages[page].objects.push(Object {
        group_id: None,
        name: String::new(),
        locked: false,
        group_rotation: 0.,
        group_name: String::new(),
        id,
        x,
        y,
        width: w,
        height: h,
        kind,
    });
}
fn shape(doc: &mut Document, page: usize, x: f32, y: f32, w: f32, h: f32, color: [u8; 3]) {
    add(
        doc,
        page,
        x,
        y,
        w,
        h,
        ObjectKind::Rectangle {
            color,
            fill_enabled: true,
            stroke: None,
            stroke_width: 0.3,
            rotation: 0.,
        },
    );
}
#[allow(clippy::too_many_arguments)] // Fixture layout helper: explicit page geometry.
fn text(
    doc: &mut Document,
    page: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    size: f32,
    value: &str,
    color: [u8; 3],
) {
    add(
        doc,
        page,
        x,
        y,
        w,
        h,
        ObjectKind::Text {
            text: value.into(),
            size,
            color,
            font: Default::default(),
            alignment: Default::default(),
            next_frame: None,
            rotation: 0.,
            underline: false,
            box_style: Default::default(),
            runs: Vec::new(),
        },
    );
}
#[allow(clippy::too_many_arguments)] // Fixture layout helper: explicit page geometry.
fn photo(doc: &mut Document, page: usize, asset: u64, x: f32, y: f32, w: f32, h: f32, crop: f32) {
    add(
        doc,
        page,
        x,
        y,
        w,
        h,
        ObjectKind::Image {
            asset_id: asset,
            fit: ImageFit::Fill,
            crop_x: crop,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        },
    );
}
fn footer(doc: &mut Document, page: usize) {
    text(
        doc,
        page,
        12.,
        195.,
        124.,
        8.,
        7.,
        &format!("{:02}  /  SYNTHETIC COASTAL STUDIES", page + 1),
        [104, 107, 96],
    );
}
fn run() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/zine-demo/Coastal Notes.zine"));
    if path.exists() {
        return Err(format!(
            "{} already exists; choose a fresh path.",
            path.display()
        ));
    }
    let base = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let managed = format!("{stem}.assets/originals");
    fs::create_dir_all(base.join(&managed)).map_err(|e| e.to_string())?;
    let mut doc = Document {
        title: stem.to_string(),
        ..Document::default()
    };
    doc.pages.truncate(8);
    doc.settings.background = [245, 243, 235];
    let mut ids = Vec::new();
    for (i, name) in [
        "Morning tide",
        "Dune grass",
        "Evening water",
        "The long shore",
        "Sea air",
        "Unused horizon",
    ]
    .iter()
    .enumerate()
    {
        let id = doc.id();
        let relative = format!("{managed}/coastal-study-{}.png", i + 1);
        landscape(i as u32)
            .save(base.join(&relative))
            .map_err(|e| e.to_string())?;
        doc.assets.push(Asset {
            id,
            name: format!("{name} - synthetic illustration.png"),
            path: relative,
            width: 1800,
            height: 1200,
            folder: if i % 2 == 0 {
                "Coastal studies".into()
            } else {
                "Dunes".into()
            },
            tags: vec![
                "Synthetic fixture".into(),
                if i % 2 == 0 {
                    "Water".into()
                } else {
                    "Land".into()
                },
            ],
        });
        ids.push(id);
    }
    let ink = [47, 64, 57];
    let paper = [245, 243, 235];
    photo(&mut doc, 0, ids[0], -3., -3., 154., 216., 0.6);
    shape(&mut doc, 0, -3., 126., 154., 87., ink);
    text(
        &mut doc,
        0,
        12.,
        137.,
        124.,
        45.,
        30.,
        "COASTAL\nNOTES",
        paper,
    );
    text(
        &mut doc,
        0,
        13.,
        183.,
        120.,
        18.,
        8.,
        "ISSUE 01 / A STUDY IN QUIET\nPROCEDURAL ILLUSTRATIONS",
        paper,
    );
    text(&mut doc, 1, 12., 17., 124., 10., 9., "01 / ARRIVING", ink);
    text(
        &mut doc,
        1,
        12.,
        40.,
        124.,
        32.,
        23.,
        "A slower\nway of seeing.",
        ink,
    );
    text(&mut doc,1,12.,87.,118.,40.,11.,"Follow the edge of the water.\nNotice the shape of the dunes,\nthe small changes in the light,\nthe space between each wave.",ink);
    shape(&mut doc, 1, 12., 143., 34., 1., [170, 148, 104]);
    text(
        &mut doc,
        1,
        12.,
        154.,
        124.,
        25.,
        8.,
        "DEMO PROJECT\nThese images are generated coastal\nillustrations, not real photographs.",
        ink,
    );
    footer(&mut doc, 1);
    photo(&mut doc, 2, ids[1], -3., -3., 154., 171., 0.5);
    text(
        &mut doc,
        2,
        12.,
        178.,
        124.,
        12.,
        10.,
        "Dune grass / the wind holds still.",
        ink,
    );
    footer(&mut doc, 2);
    photo(&mut doc, 3, ids[2], 12., 16., 124., 82., 0.4);
    text(
        &mut doc,
        3,
        12.,
        107.,
        124.,
        18.,
        16.,
        "WHERE LAND ENDS",
        ink,
    );
    text(&mut doc,3,12.,130.,124.,36.,10.,"Nothing to hurry toward.\nA pale horizon, a line of foam,\nand the last warmth of the day.",ink);
    footer(&mut doc, 3);
    photo(&mut doc, 4, ids[3], 12., 16., 59., 150., 0.2);
    photo(&mut doc, 4, ids[4], 77., 16., 59., 150., 0.8);
    text(
        &mut doc,
        4,
        12.,
        176.,
        124.,
        12.,
        9.,
        "Two moments / one continuous shore.",
        ink,
    );
    footer(&mut doc, 4);
    shape(&mut doc, 5, -3., -3., 154., 216., ink);
    text(
        &mut doc,
        5,
        12.,
        26.,
        124.,
        65.,
        24.,
        "THE SEA\nMAKES ROOM\nFOR SILENCE.",
        paper,
    );
    photo(&mut doc, 5, ids[0], 12., 108., 124., 68., 0.4);
    text(
        &mut doc,
        5,
        12.,
        187.,
        124.,
        15.,
        7.,
        "06 / SYNTHETIC COASTAL STUDIES",
        paper,
    );
    text(&mut doc, 6, 12., 16., 124., 18., 18., "FIELD NOTES", ink);
    photo(&mut doc, 6, ids[1], 12., 44., 124., 83., 0.7);
    text(&mut doc,6,12.,139.,124.,39.,10.,"01  Start with a simple sequence.\n02  Leave space for a caption.\n03  Let the photographs breathe.\n04  Return to the beginning.",ink);
    footer(&mut doc, 6);
    photo(&mut doc, 7, ids[2], -3., -3., 154., 216., 0.65);
    shape(&mut doc, 7, 12., 146., 124., 51., paper);
    text(
        &mut doc,
        7,
        20.,
        155.,
        108.,
        16.,
        15.,
        "UNTIL NEXT TIDE",
        ink,
    );
    text(
        &mut doc,
        7,
        20.,
        177.,
        108.,
        14.,
        8.,
        "COASTAL NOTES / ISSUE 01\nSYNTHETIC DEMO / ZINE MVP",
        ink,
    );
    save_project(&path, &doc)?;
    let reopened = load_project(&path)?;
    assert_eq!(
        doc, reopened,
        "The generated fixture must survive reopening"
    );
    let pdf = path.with_extension("pdf");
    export_pdf(&reopened, &path, &pdf)?;
    println!(
        "Created {} (8 pages, 6 synthetic illustrations, 1 unused asset)",
        path.display()
    );
    println!("RGB proof: {}", pdf.display());
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("Demo creation failed: {error}");
        std::process::exit(1);
    }
}
