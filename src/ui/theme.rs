//! Shared native styling and resolution-independent line icons.
use egui::{Color32, Painter, Rect, Response, Sense, Stroke, Ui, Vec2};
pub(super) const BLUE: Color32 = Color32::from_rgb(54, 95, 140);
pub(super) const ACCENT_BG: Color32 = Color32::from_rgb(41, 73, 108);
pub(super) const PANEL: Color32 = Color32::from_rgb(37, 39, 41);
pub(super) const PASTEBOARD: Color32 = Color32::from_rgb(45, 47, 50);
pub(super) const MUTED: Color32 = Color32::from_rgb(173, 176, 181);

pub(super) fn configure(ctx: &egui::Context) {
    zine::fonts::start_discovery();
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "zine-ui".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/LiberationSans-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "zine-heading".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/LiberationSans-Bold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "zine-document".into(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/LiberationMono-Regular.ttf"
        ))),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "zine-ui".into());
    fonts
        .families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(0, "zine-document".into());
    fonts.families.insert(
        egui::FontFamily::Name("heading".into()),
        vec!["zine-heading".into()],
    );
    for (font, bytes) in zine::model::TextFont::ALL
        .into_iter()
        .map(|font| (font, font.bytes()))
        .chain(zine::fonts::registered())
    {
        let key = font.key();
        fonts.font_data.insert(
            key.clone(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes.to_vec())),
        );
        fonts
            .families
            .insert(egui::FontFamily::Name(key.clone().into()), vec![key]);
    }
    ctx.set_fonts(fonts);
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(Color32::from_rgb(236, 237, 239));
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(31, 33, 35);
    visuals.faint_bg_color = Color32::from_rgb(43, 45, 48);
    visuals.selection.bg_fill = ACCENT_BG;
    visuals.selection.stroke.color = Color32::from_rgb(102, 150, 203);
    visuals.widgets.inactive.bg_fill = PANEL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, Color32::from_gray(102));
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(3);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(51, 57, 64);
    visuals.widgets.active.bg_fill = ACCENT_BG;
    visuals.widgets.active.bg_stroke = Stroke::new(1_f32, BLUE);
    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8., 8.);
    style.spacing.button_padding = egui::vec2(10., 6.);
    style.spacing.interact_size = egui::vec2(32., 30.);
    for (text, size) in [
        (egui::TextStyle::Body, 14.),
        (egui::TextStyle::Button, 14.),
        (egui::TextStyle::Heading, 23.),
        (egui::TextStyle::Small, 12.),
    ] {
        style
            .text_styles
            .insert(text, egui::FontId::proportional(size));
    }
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(23., egui::FontFamily::Name("heading".into())),
    );
    ctx.set_style(style);
}
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub(super) enum Icon {
    Magnet,
    Eyedropper,
    Select,
    Hand,
    Image,
    Crop,
    Text,
    Rectangle,
    Ellipse,
    Line,
    Scissors,
    Export,
    Save,
    Folder,
    Search,
    Grid,
    TextAlignLeft,
    TextAlignCenter,
    TextAlignRight,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignTop,
    AlignMiddle,
    AlignBottom,
    Front,
    Back,
    Forward,
    Backward,
    Rotate,
    RotateLeft,
    MirrorHorizontal,
    MirrorVertical,
    Link,
    ChevronLeft,
    ChevronRight,
    First,
    Last,
    Import,
    Check,
    Minimize,
    Maximize,
    Restore,
    Close,
    Fit,
    Fill,
    ChevronDown,
    ChevronUp,
    Plus,
    Minus,
    Undo,
    Redo,
    ZoomIn,
    ZoomOut,
}
pub(super) fn icon(ui: &mut Ui, icon: Icon, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_icon(ui.painter(), rect, icon, ui.visuals().text_color());
    response
}
pub(super) fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    size: f32,
    selected: bool,
    enabled: bool,
    tip: &str,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
        let visuals = ui.style().interact_selectable(&response, selected);
        if selected || response.hovered() {
            ui.painter().rect(
                rect,
                3.,
                if selected { ACCENT_BG } else { visuals.bg_fill },
                visuals.bg_stroke,
                egui::StrokeKind::Inside,
            );
        }
        paint_icon(ui.painter(), rect.shrink(7.), icon, visuals.fg_stroke.color);
        response.on_hover_text(tip)
    })
    .inner
}
pub(super) fn icon_text_button(ui: &mut Ui, icon: Icon, text: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let text_width = ui
            .painter()
            .layout_no_wrap(
                text.into(),
                egui::TextStyle::Button.resolve(ui.style()),
                ui.visuals().text_color(),
            )
            .size()
            .x;
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2((text_width + 44.).max(82.), 32.), Sense::click());
        let visuals = ui.style().interact(&response);
        ui.painter().rect(
            rect,
            3.,
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        paint_icon(
            ui.painter(),
            Rect::from_min_size(rect.min + egui::vec2(8., 7.), Vec2::splat(18.)),
            icon,
            visuals.fg_stroke.color,
        );
        ui.painter().text(
            rect.left_center() + egui::vec2(34., 0.),
            egui::Align2::LEFT_CENTER,
            text,
            egui::TextStyle::Button.resolve(ui.style()),
            visuals.fg_stroke.color,
        );
        response
    })
    .inner
}
// The source SVG paths and license are retained with the generated drawing data.
include!("../../assets/icons/lucide_paths.rs");

pub(super) fn paint_icon(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let scale = side / 24.;
    let offset = rect.center() - Vec2::splat(side / 2.);
    let stroke = Stroke::new(1.75_f32 * scale.max(0.8), color);
    let paths_icon = match icon {
        Icon::ChevronUp => Icon::ChevronDown,
        other => other,
    };
    for path in lucide_paths(paths_icon) {
        let points: Vec<_> = path
            .iter()
            .map(|point| {
                let [x, y] = *point;
                let (x, y) = match icon {
                    Icon::RotateLeft => (24. - x, y),
                    Icon::ChevronUp => (24. - x, 24. - y),
                    Icon::MirrorVertical
                    | Icon::AlignLeft
                    | Icon::AlignCenter
                    | Icon::AlignRight => (y, x),
                    _ => (x, y),
                };
                offset + egui::vec2(x, y) * scale
            })
            .collect();
        let caps = points.first().copied().zip(points.last().copied());
        p.add(egui::Shape::line(points, stroke));
        // egui's path strokes have flat ends. These half-width discs reproduce
        // the rounded end caps specified in the original Lucide SVGs.
        if let Some((first, last)) = caps {
            if first.distance(last) > 0.01 {
                p.circle_filled(first, stroke.width / 2., color);
                p.circle_filled(last, stroke.width / 2., color);
            }
        }
    }
}

/// Refresh egui only when a newly opened/selected portable face changes the cache.
pub(super) fn sync_document_fonts(ctx: &egui::Context, document: &zine::model::Document) {
    let _ = zine::fonts::register_document(document);
    let mut keys: Vec<_> = zine::fonts::registered()
        .iter()
        .map(|(f, _)| f.key())
        .collect();
    keys.sort();
    let id = egui::Id::new("portable-font-cache");
    let changed = ctx.data_mut(|data| {
        let changed = data.get_temp::<Vec<String>>(id).as_ref() != Some(&keys);
        if changed {
            data.insert_temp(id, keys);
        }
        changed
    });
    if changed {
        configure(ctx);
    }
}
