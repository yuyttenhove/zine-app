//! Serializable document model. Geometry is measured in millimeters; text sizes are points.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Document {
    pub schema_version: u32,
    pub title: String,
    pub settings: Settings,
    pub pages: Vec<Page>,
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub fonts: Vec<EmbeddedFont>,
    pub next_id: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    pub width: f32,
    pub height: f32,
    pub facing: bool,
    pub margin_inside: f32,
    pub margin_outside: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub bleed: f32,
    pub background: [u8; 3],
    #[serde(default)]
    pub print: PrintSettings,
}
/// Stored with the project so printing remains portable, including custom ICC data.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PrintSettings {
    pub mode: PrintColorMode,
    pub profile: String,
    pub custom_profile: Option<IccProfile>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum PrintColorMode {
    Rgb,
    Cmyk,
    PdfX4,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct IccProfile {
    pub name: String,
    pub bytes: Vec<u8>,
}
impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            mode: PrintColorMode::Rgb,
            profile: "fogra51".into(),
            custom_profile: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Page {
    pub id: u64,
    #[serde(default)]
    pub background: Option<[u8; 3]>,
    pub objects: Vec<Object>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Object {
    pub id: u64,
    #[serde(default)]
    pub group_id: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub group_rotation: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group_name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub kind: ObjectKind,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameAppearance {
    /// Frame fill color and whether the fill is enabled. Images have no fill.
    pub fill: Option<([u8; 3], bool)>,
    /// Frame stroke color and width in millimeters.
    pub stroke: Option<([u8; 3], f32)>,
}

impl ObjectKind {
    /// Default placement for a newly imported image/vector asset.
    pub fn image(asset_id: u64) -> Self {
        Self::Image {
            asset_id,
            fit: ImageFit::Fill,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: default_stroke_width(),
        }
    }
    pub fn text(text: impl Into<String>, size: f32, color: [u8; 3]) -> Self {
        Self::text_with_font(text, TextFont::default(), size, color)
    }
    pub fn text_with_font(
        text: impl Into<String>,
        font: TextFont,
        size: f32,
        color: [u8; 3],
    ) -> Self {
        Self::Text {
            text: text.into(),
            size,
            color,
            font,
            alignment: TextAlign::default(),
            vertical_alignment: VerticalAlign::default(),
            next_frame: None,
            rotation: 0.,
            underline: false,
            box_style: TextBoxStyle::default(),
            runs: Vec::new(),
        }
    }
    pub fn rectangle(color: [u8; 3]) -> Self {
        Self::Rectangle {
            color,
            fill_enabled: true,
            stroke: None,
            stroke_width: default_stroke_width(),
            rotation: 0.,
        }
    }
    pub fn shape(
        shape: ShapeKind,
        color: [u8; 3],
        fill_enabled: bool,
        stroke: Option<[u8; 3]>,
        rotation: f32,
    ) -> Self {
        Self::Shape {
            shape,
            color,
            fill_enabled,
            stroke,
            stroke_width: default_stroke_width(),
            rotation,
        }
    }

    pub fn frame_appearance(&self) -> FrameAppearance {
        match self {
            Self::Text { box_style, .. } => FrameAppearance {
                fill: Some((box_style.fill, box_style.fill_enabled)),
                stroke: box_style
                    .stroke
                    .map(|color| (color, box_style.stroke_width)),
            },
            Self::Rectangle {
                color,
                fill_enabled,
                stroke,
                stroke_width,
                ..
            }
            | Self::Shape {
                color,
                fill_enabled,
                stroke,
                stroke_width,
                ..
            } => FrameAppearance {
                fill: Some((*color, *fill_enabled)),
                stroke: stroke.map(|color| (color, *stroke_width)),
            },
            Self::Image {
                stroke,
                stroke_width,
                ..
            } => FrameAppearance {
                fill: None,
                stroke: stroke.map(|color| (color, *stroke_width)),
            },
        }
    }

    pub fn stroke(&self) -> Option<([u8; 3], f32)> {
        self.frame_appearance().stroke
    }

    pub fn scale_stroke_width(&mut self, factor: f32) {
        match self {
            Self::Text { box_style, .. } => box_style.stroke_width *= factor,
            Self::Rectangle { stroke_width, .. }
            | Self::Shape { stroke_width, .. }
            | Self::Image { stroke_width, .. } => *stroke_width *= factor,
        }
    }

    pub fn set_fill_color(&mut self, value: [u8; 3]) -> bool {
        match self {
            Self::Text { box_style, .. } => {
                box_style.fill = value;
                box_style.fill_enabled = true;
                true
            }
            Self::Rectangle {
                color,
                fill_enabled,
                ..
            }
            | Self::Shape {
                color,
                fill_enabled,
                ..
            } => {
                *color = value;
                *fill_enabled = true;
                true
            }
            Self::Image { .. } => false,
        }
    }

    pub fn set_stroke_color(&mut self, value: [u8; 3]) {
        match self {
            Self::Text { box_style, .. } => box_style.stroke = Some(value),
            Self::Rectangle { stroke, .. }
            | Self::Shape { stroke, .. }
            | Self::Image { stroke, .. } => *stroke = Some(value),
        }
    }

    /// Colors exposed in the document palette: text ink and frame fill/stroke.
    pub fn palette_colors(&self, colors: &mut Vec<[u8; 3]>) {
        if let Self::Text { color, .. } = self {
            colors.push(*color);
        }
        let appearance = self.frame_appearance();
        if let Some((color, true)) = appearance.fill {
            colors.push(color);
        }
        if let Some((color, _)) = appearance.stroke {
            colors.push(color);
        }
    }
}
impl Object {
    pub fn with_kind(id: u64, [x, y, width, height]: [f32; 4], kind: ObjectKind) -> Self {
        Self {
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
            kind,
        }
    }
    pub fn text(
        id: u64,
        rect: [f32; 4],
        text: impl Into<String>,
        size: f32,
        color: [u8; 3],
    ) -> Self {
        Self::with_kind(id, rect, ObjectKind::text(text, size, color))
    }
}
impl Asset {
    pub fn new(
        id: u64,
        name: impl Into<String>,
        path: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            path: path.into(),
            width,
            height,
            folder: String::new(),
            tags: Vec::new(),
        }
    }
}
impl Object {
    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let kind = match self.kind {
            ObjectKind::Image { .. } => "Image",
            ObjectKind::Text { .. } => "Text",
            ObjectKind::Rectangle { .. } => "Rectangle",
            ObjectKind::Shape {
                shape: ShapeKind::Ellipse,
                ..
            } => "Ellipse",
            ObjectKind::Shape {
                shape: ShapeKind::Line,
                ..
            } => "Line",
        };
        format!("{kind} {}", self.id)
    }
    pub fn display_group_name(&self) -> String {
        if !self.group_name.trim().is_empty() {
            self.group_name.clone()
        } else {
            format!("Group {}", self.group_id.unwrap_or(self.id))
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum ObjectKind {
    Image {
        asset_id: u64,
        fit: ImageFit,
        crop_x: f32,
        crop_y: f32,
        #[serde(default)]
        transform: Option<ImageTransform>,
        #[serde(default)]
        stroke: Option<[u8; 3]>,
        #[serde(default = "default_stroke_width")]
        stroke_width: f32,
    },
    Text {
        text: String,
        size: f32,
        color: [u8; 3],
        #[serde(default)]
        font: TextFont,
        #[serde(default)]
        alignment: TextAlign,
        #[serde(default)]
        vertical_alignment: VerticalAlign,
        #[serde(default)]
        next_frame: Option<u64>,
        #[serde(default)]
        rotation: f32,
        #[serde(default)]
        underline: bool,
        #[serde(default)]
        runs: Vec<TextRun>,
        #[serde(default, skip_serializing_if = "TextBoxStyle::is_default")]
        box_style: TextBoxStyle,
    },
    Shape {
        shape: ShapeKind,
        color: [u8; 3],
        fill_enabled: bool,
        stroke: Option<[u8; 3]>,
        stroke_width: f32,
        rotation: f32,
    },
    Rectangle {
        color: [u8; 3],
        #[serde(default = "default_fill_enabled")]
        fill_enabled: bool,
        #[serde(default)]
        stroke: Option<[u8; 3]>,
        #[serde(default = "default_stroke_width")]
        stroke_width: f32,
        #[serde(default)]
        rotation: f32,
    },
}
/// Frame appearance is independent of glyph color and of a linked story's styles.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TextBoxStyle {
    pub fill_enabled: bool,
    pub fill: [u8; 3],
    pub stroke: Option<[u8; 3]>,
    pub stroke_width: f32,
}
impl Default for TextBoxStyle {
    fn default() -> Self {
        Self {
            fill_enabled: false,
            fill: [255; 3],
            stroke: None,
            stroke_width: default_stroke_width(),
        }
    }
}
impl TextBoxStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
/// UTF-8 byte ranges in a root story, with overrides on each frame's defaults.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TextRun {
    pub start: usize,
    pub end: usize,
    #[serde(default)]
    pub font: Option<TextFont>,
    #[serde(default)]
    pub size: Option<f32>,
    #[serde(default)]
    pub underline: Option<bool>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ShapeKind {
    Ellipse,
    Line,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum TextFont {
    #[default]
    Mono,
    Sans,
    SansBold,
    MonoBold,
    MonoItalic,
    MonoBoldItalic,
    SansItalic,
    SansBoldItalic,
    System(u64),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EmbeddedFont {
    pub id: u64,
    pub family: String,
    pub postscript_name: String,
    pub bold: bool,
    pub italic: bool,
    #[serde(with = "embedded_font_bytes")]
    pub bytes: std::sync::Arc<[u8]>,
    /// True only for font files explicitly imported by the user. System faces
    /// embedded automatically for portable use have false and stay out of the
    /// Imported fonts media list.
    #[serde(default = "default_font_imported")]
    pub imported: bool,
}
fn default_font_imported() -> bool {
    true
}
impl TextFont {
    pub const ALL: [Self; 8] = [
        Self::Mono,
        Self::Sans,
        Self::SansBold,
        Self::MonoBold,
        Self::MonoItalic,
        Self::MonoBoldItalic,
        Self::SansItalic,
        Self::SansBoldItalic,
    ];
    pub fn label(self) -> String {
        crate::fonts::family(self)
    }
    pub fn pdf_name(self) -> String {
        crate::fonts::postscript_name(self)
    }
    pub fn bytes(self) -> std::sync::Arc<[u8]> {
        crate::fonts::bytes(self)
    }
    pub fn key(self) -> String {
        format!("document-{self:?}")
    }
    pub fn bundled_postscript(self) -> &'static str {
        match self {
            Self::Mono => "LiberationMono",
            Self::Sans => "LiberationSans",
            Self::SansBold => "LiberationSans-Bold",
            Self::MonoBold => "LiberationMono-Bold",
            Self::MonoItalic => "LiberationMono-Italic",
            Self::MonoBoldItalic => "LiberationMono-BoldItalic",
            Self::SansItalic => "LiberationSans-Italic",
            Self::SansBoldItalic => "LiberationSans-BoldItalic",
            Self::System(_) => "MissingFont",
        }
    }
    pub fn bundled_bytes(self) -> &'static [u8] {
        match self {
            Self::Mono => include_bytes!("../assets/fonts/LiberationMono-Regular.ttf"),
            Self::Sans => include_bytes!("../assets/fonts/LiberationSans-Regular.ttf"),
            Self::SansBold => include_bytes!("../assets/fonts/LiberationSans-Bold.ttf"),
            Self::MonoBold => include_bytes!("../assets/fonts/LiberationMono-Bold.ttf"),
            Self::MonoItalic => include_bytes!("../assets/fonts/LiberationMono-Italic.ttf"),
            Self::MonoBoldItalic => include_bytes!("../assets/fonts/LiberationMono-BoldItalic.ttf"),
            Self::SansItalic => include_bytes!("../assets/fonts/LiberationSans-Italic.ttf"),
            Self::SansBoldItalic => include_bytes!("../assets/fonts/LiberationSans-BoldItalic.ttf"),
            Self::System(_) => &[],
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum VerticalAlign {
    #[default]
    Top,
    Center,
    Bottom,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum ImageFit {
    Fit,
    Fill,
}
/// Backing-image UV to crop-local millimeters, plus crop frame rotation in degrees.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImageTransform {
    pub frame_rotation: f32,
    pub source: [f32; 6],
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub folder: String,
    pub tags: Vec<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            width: 148.,
            height: 210.,
            facing: true,
            margin_inside: 15.,
            margin_outside: 12.,
            margin_top: 12.,
            margin_bottom: 15.,
            bleed: 3.,
            background: [248, 246, 242],
            print: PrintSettings::default(),
        }
    }
}
impl Default for Document {
    fn default() -> Self {
        let mut doc = Self {
            schema_version: SCHEMA_VERSION,
            title: "untitled".into(),
            settings: Settings::default(),
            pages: Vec::new(),
            assets: Vec::new(),
            folders: Vec::new(),
            fonts: Vec::new(),
            next_id: 1,
        };
        for _ in 0..10 {
            doc.add_page();
        }
        doc
    }
}
impl Document {
    pub fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("Document ID limit reached");
        id
    }
    pub fn add_page(&mut self) {
        let id = self.id();
        self.pages.push(Page {
            background: None,
            id,
            objects: Vec::new(),
        });
    }
    /// Reading-order indices: right-hand front cover, interior pairs, back cover.
    pub fn spreads(&self) -> Vec<Vec<usize>> {
        if !self.settings.facing {
            return (0..self.pages.len()).map(|i| vec![i]).collect();
        }
        if self.pages.is_empty() {
            return Vec::new();
        }
        let mut result = vec![vec![0]];
        let mut i = 1;
        while i < self.pages.len() {
            let end = (i + 2).min(self.pages.len());
            result.push((i..end).collect());
            i = end;
        }
        result
    }
    /// Zero-based page indices, once per page even if an asset is placed repeatedly.
    pub fn usage(&self, asset_id: u64) -> Vec<usize> {
        self.pages.iter().enumerate().filter_map(|(i, p)| p.objects.iter().any(|o| matches!(o.kind, ObjectKind::Image { asset_id: id, .. } if id == asset_id)).then_some(i)).collect()
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "Unsupported project version {}",
                self.schema_version
            ));
        }
        if self.pages.is_empty() {
            return Err("A document needs at least one page".into());
        }
        let s = &self.settings;
        if ![s.width, s.height]
            .iter()
            .all(|v| v.is_finite() && *v > 0. && *v <= 5000.)
        {
            return Err("Page dimensions must be finite and between 0 and 5000 mm".into());
        }
        if ![
            s.margin_inside,
            s.margin_outside,
            s.margin_top,
            s.margin_bottom,
            s.bleed,
        ]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.)
        {
            return Err("Margins and bleed must be finite and nonnegative".into());
        }
        if s.margin_inside + s.margin_outside >= s.width
            || s.margin_top + s.margin_bottom >= s.height
        {
            return Err("Margins must leave usable page space".into());
        }
        let mut ids = HashSet::new();
        let mut take_id = |id| {
            if id == 0 || !ids.insert(id) {
                Err("Project contains zero or duplicate IDs".to_string())
            } else {
                Ok(())
            }
        };
        let asset_ids: HashSet<_> = self.assets.iter().map(|a| a.id).collect();
        for asset in &self.assets {
            take_id(asset.id)?;
            if asset.width == 0 || asset.height == 0 {
                return Err("An image has invalid dimensions".into());
            }
            validate_media_path(&asset.path)?;
        }
        for page in &self.pages {
            take_id(page.id)?;
            for object in &page.objects {
                if !object.group_rotation.is_finite()
                    || object.name.len() > 4096
                    || object.group_name.len() > 4096
                {
                    return Err("Element names or group rotation are invalid".into());
                }
                take_id(object.id)?;
                if ![object.x, object.y, object.width, object.height]
                    .iter()
                    .all(|v| v.is_finite())
                    || object.width <= 0.
                    || object.height <= 0.
                {
                    return Err("An object has invalid geometry".into());
                }
                match object.kind {
                    ObjectKind::Image {
                        asset_id,
                        crop_x,
                        crop_y,
                        transform,
                        stroke_width,
                        ..
                    } => {
                        if !asset_ids.contains(&asset_id) {
                            return Err(format!("Image refers to unknown asset {asset_id}"));
                        }
                        if ![crop_x, crop_y]
                            .iter()
                            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                        {
                            return Err("Image crop must be between 0 and 1".into());
                        }
                        if let Some(t) = transform {
                            let [a, b, c, d, _, _] = t.source;
                            let determinant = a as f64 * d as f64 - b as f64 * c as f64;
                            if !t.frame_rotation.is_finite()
                                || !t.source.iter().all(|v| v.is_finite())
                                || determinant == 0.
                            {
                                return Err("Image transform must be finite and nonsingular".into());
                            }
                        }
                        if !stroke_width.is_finite() || stroke_width < 0. {
                            return Err("Image frame stroke width must be finite and nonnegative".into());
                        }
                    }
                    ObjectKind::Text { size, rotation, box_style, .. }
                        if !size.is_finite() || size <= 0. || !rotation.is_finite()
                            || !box_style.stroke_width.is_finite() || box_style.stroke_width < 0. =>
                    {
                        return Err("Text size must be positive; rotation and nonnegative frame stroke must be finite".into())
                    }
                    ObjectKind::Rectangle {
                        stroke_width,
                        rotation,
                        ..
                    }
                    | ObjectKind::Shape {
                        stroke_width,
                        rotation,
                        ..
                    } if !stroke_width.is_finite()
                        || stroke_width < 0.
                        || !rotation.is_finite() =>
                    {
                        return Err("Shape stroke and rotation must be finite".into());
                    }
                    _ => {}
                }
            }
        }
        if self.next_id == u64::MAX || ids.iter().any(|id| *id >= self.next_id) {
            return Err("Project ID counter is invalid".into());
        }
        crate::fonts::validate_document(self)?;
        crate::typography::validate_links(self)?;
        Ok(())
    }
}
/// Use forward-slash relative paths on every platform; prohibit traversal on any OS.
pub fn validate_media_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.contains('\\')
        || path.contains(':')
        || path.starts_with('/')
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err("Media paths must be relative and cannot contain traversal".into());
    }
    Ok(())
}

fn default_fill_enabled() -> bool {
    true
}
fn default_stroke_width() -> f32 {
    0.3
}

// Keep portable fonts compact in JSON while accepting earlier byte-array files.
mod embedded_font_bytes {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;
    pub fn serialize<S: Serializer>(bytes: &Arc<[u8]>, serializer: S) -> Result<S::Ok, S::Error> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut encoded = String::with_capacity(bytes.len() * 2 + 4);
        encoded.push_str("hex:");
        for byte in bytes.iter() {
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 15) as usize] as char);
        }
        serializer.serialize_str(&encoded)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<[u8]>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Encoded {
            Hex(String),
            Legacy(Vec<u8>),
        }
        match Encoded::deserialize(deserializer)? {
            Encoded::Legacy(bytes) => Ok(bytes.into()),
            Encoded::Hex(encoded) => {
                let hex = encoded
                    .strip_prefix("hex:")
                    .ok_or_else(|| serde::de::Error::custom("Unknown portable font encoding"))?;
                if hex.len() % 2 != 0 || hex.len() > 40 * 1024 * 1024 {
                    return Err(serde::de::Error::custom("Invalid portable font length"));
                }
                let nibble = |value: u8| match value {
                    b'0'..=b'9' => Some(value - b'0'),
                    b'a'..=b'f' => Some(value - b'a' + 10),
                    b'A'..=b'F' => Some(value - b'A' + 10),
                    _ => None,
                };
                let bytes = hex
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| {
                        Ok(nibble(pair[0])
                            .ok_or_else(|| serde::de::Error::custom("Invalid font byte"))?
                            * 16
                            + nibble(pair[1])
                                .ok_or_else(|| serde::de::Error::custom("Invalid font byte"))?)
                    })
                    .collect::<Result<Vec<u8>, D::Error>>()?;
                Ok(bytes.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_box_appearance_defaults_preserve_legacy_documents_and_validate_strokes() {
        let legacy = r#"{"Text":{"text":"Legacy text","size":12,"color":[1,2,3]}}"#;
        let mut kind: ObjectKind = serde_json::from_str(legacy).unwrap();
        let ObjectKind::Text { box_style, .. } = &mut kind else {
            panic!()
        };
        assert_eq!(*box_style, TextBoxStyle::default());
        *box_style = TextBoxStyle {
            fill_enabled: true,
            fill: [240, 200, 80],
            stroke: Some([10, 30, 50]),
            stroke_width: 1.2,
        };
        assert_eq!(
            serde_json::from_str::<ObjectKind>(&serde_json::to_string(&kind).unwrap()).unwrap(),
            kind
        );
        let mut doc = Document::default();
        let id = doc.id();
        doc.pages[0].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 10.,
            y: 10.,
            width: 60.,
            height: 30.,
            kind,
        });
        doc.validate().unwrap();
        for invalid in [-1., f32::NAN, f32::INFINITY] {
            if let ObjectKind::Text { box_style, .. } = &mut doc.pages[0].objects[0].kind {
                box_style.stroke_width = invalid;
            }
            assert!(doc.validate().is_err());
        }
        let kind: ObjectKind = serde_json::from_str(legacy).unwrap();
        assert!(!serde_json::to_string(&kind).unwrap().contains("box_style"));
    }
    #[test]
    fn default_spreads_and_roundtrip() {
        let doc = Document::default();
        assert_eq!(doc.spreads()[0], vec![0]);
        assert_eq!(doc.spreads()[1], vec![1, 2]);
        assert_eq!(doc.spreads().last().unwrap(), &vec![9]);
        assert!(doc.validate().is_ok());
        assert_eq!(
            serde_json::from_str::<Document>(&serde_json::to_string(&doc).unwrap()).unwrap(),
            doc
        );
    }
    #[test]
    fn legacy_settings_default_to_rgb_and_custom_print_profiles_roundtrip() {
        let mut value = serde_json::to_value(Document::default()).unwrap();
        value["settings"].as_object_mut().unwrap().remove("print");
        let mut document: Document = serde_json::from_value(value).unwrap();
        assert_eq!(document.settings.print, PrintSettings::default());
        document.settings.print = PrintSettings {
            mode: PrintColorMode::Cmyk,
            profile: "custom".into(),
            custom_profile: Some(IccProfile {
                name: "Printer supplied".into(),
                bytes: vec![1, 2, 3, 4],
            }),
        };
        let restored: Document =
            serde_json::from_str(&serde_json::to_string(&document).unwrap()).unwrap();
        assert_eq!(restored, document);
    }
    #[test]
    fn legacy_rectangles_keep_their_fill_and_default_to_no_stroke() {
        let kind: ObjectKind =
            serde_json::from_str(r#"{"Rectangle":{"color":[12,34,56]}}"#).unwrap();
        assert_eq!(
            kind,
            ObjectKind::Rectangle {
                color: [12, 34, 56],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.
            }
        );
    }
    #[test]
    fn rejects_corrupt_geometry_and_ids() {
        let mut doc = Document::default();
        doc.settings.width = f32::NAN;
        assert!(doc.validate().is_err());
        doc.settings = Settings::default();
        doc.pages[1].id = doc.pages[0].id;
        assert!(doc.validate().is_err());
    }
    #[test]
    fn rejects_cross_platform_traversal() {
        for path in [
            "../escape.png",
            "/etc/passwd",
            "C:/a.png",
            "foo\\..\\a.png",
            "foo//a.png",
        ] {
            assert!(validate_media_path(path).is_err(), "{path}");
        }
        assert!(validate_media_path("book.assets/originals/12.png").is_ok());
    }
    #[test]
    fn single_pages_and_odd_counts() {
        let mut doc = Document::default();
        doc.pages.truncate(3);
        assert_eq!(doc.spreads(), vec![vec![0], vec![1, 2]]);
        doc.settings.facing = false;
        assert_eq!(doc.spreads(), vec![vec![0], vec![1], vec![2]]);
    }
}
