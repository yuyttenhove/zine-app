//! Offline installed-font discovery and portable, explicitly selected font faces.
use crate::model::{Document, EmbeddedFont, ObjectKind, TextFont};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, RwLock,
    },
};

#[derive(Clone)]
struct CachedFont {
    bytes: Arc<[u8]>,
    family: String,
    postscript_name: String,
    bold: bool,
    italic: bool,
    portable: bool,
}
fn cache() -> &'static RwLock<HashMap<u64, CachedFont>> {
    static CACHE: OnceLock<RwLock<HashMap<u64, CachedFont>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}
#[derive(Clone)]
struct InstalledFace {
    family: String,
    path: PathBuf,
    bold: bool,
    italic: bool,
    weight: u16,
    face_index: u32,
}
fn catalog() -> &'static RwLock<Vec<InstalledFace>> {
    static CATALOG: OnceLock<RwLock<Vec<InstalledFace>>> = OnceLock::new();
    CATALOG.get_or_init(Default::default)
}
static STARTED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
pub fn discovery_ready() -> bool {
    READY.load(Ordering::Acquire)
}
pub fn start_discovery() {
    if !STARTED.swap(true, Ordering::AcqRel) {
        std::thread::spawn(|| {
            let faces = discover();
            *catalog().write().unwrap() = faces;
            READY.store(true, Ordering::Release);
        });
    }
}
fn name(face: &ttf_parser::Face<'_>, id: u16) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|n| n.name_id == id)
        .find_map(|n| n.to_string())
}
const MAX_FACE_BYTES: usize = 20 * 1024 * 1024;
const MAX_COLLECTION_BYTES: usize = 128 * 1024 * 1024;
const MAX_COLLECTION_FACES: u32 = 1024;

fn inspect(bytes: &[u8]) -> Result<(String, String, bool, bool, u16), String> {
    if bytes.len() > MAX_FACE_BYTES {
        return Err("This font is larger than the 20 MB per-face limit.".into());
    }
    if bytes.starts_with(b"ttcf") {
        return Err("Portable font data must contain an extracted standalone face.".into());
    }
    inspect_face(bytes, 0)
}
fn inspect_face(bytes: &[u8], index: u32) -> Result<(String, String, bool, bool, u16), String> {
    let face =
        ttf_parser::Face::parse(bytes, index).map_err(|e| format!("Cannot read font: {e}"))?;
    if face.tables().glyf.is_none() {
        return Err("This font uses unsupported CFF outlines; choose a TrueType font.".into());
    }
    if !face.is_outline_embedding_allowed()
        || !matches!(
            face.permissions(),
            Some(ttf_parser::Permissions::Installable | ttf_parser::Permissions::Editable)
        )
    {
        return Err(
            "This font's embedding permissions do not allow an editable portable project.".into(),
        );
    }
    let family = name(&face, ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| name(&face, ttf_parser::name_id::FAMILY))
        .ok_or("Font has no family name")?;
    let postscript = name(&face, ttf_parser::name_id::POST_SCRIPT_NAME)
        .unwrap_or_else(|| family.replace(' ', ""));
    Ok((
        family,
        postscript,
        face.is_bold(),
        face.is_italic(),
        face.weight().to_number(),
    ))
}
/// Extract one licensed TrueType collection face into a self-contained sfnt.
/// Table offsets in TTC/OTC files refer to the collection, so copying a slice
/// cannot produce a portable face. Rebuild offsets and sfnt checksums instead.
fn standalone_face(bytes: &[u8], index: u32) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(b"ttcf") {
        if index != 0 {
            return Err("Font face index is out of bounds.".into());
        }
        inspect(bytes)?;
        return Ok(bytes.to_vec());
    }
    collection_faces(bytes)?;
    inspect_face(bytes, index)?;
    let raw = ttf_parser::RawFace::parse(bytes, index)
        .map_err(|e| format!("Cannot read font collection: {e}"))?;
    let mut records: Vec<_> = raw
        .table_records
        .into_iter()
        // A signature for the original collection cannot sign an extracted face.
        .filter(|record| record.tag != ttf_parser::Tag::from_bytes(b"DSIG"))
        .collect();
    records.sort_by_key(|record| record.tag);
    if records.is_empty()
        || records.len() > 4095
        || records.windows(2).any(|pair| pair[0].tag == pair[1].tag)
    {
        return Err("Font collection contains missing, duplicate or excessive tables.".into());
    }
    let count = records.len();
    let size = records.iter().try_fold(12 + count * 16, |size, record| {
        size.checked_add((record.length as usize).checked_add(3)? & !3)
    });
    if size.is_none_or(|size| size > MAX_FACE_BYTES) {
        return Err("This font is larger than the 20 MB per-face limit.".into());
    }
    let mut result = vec![0u8; 12 + count * 16];
    result[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    result[4..6].copy_from_slice(&(count as u16).to_be_bytes());
    let power = 1u16 << (15 - (count as u16).leading_zeros());
    result[6..8].copy_from_slice(&(power * 16).to_be_bytes());
    result[8..10].copy_from_slice(&(power.ilog2() as u16).to_be_bytes());
    result[10..12].copy_from_slice(&((count as u16 - power) * 16).to_be_bytes());
    let mut head_offset = None;
    for (index, record) in records.iter().enumerate() {
        let source = raw
            .table(record.tag)
            .ok_or("Font collection has a truncated table.")?;
        let offset = result.len();
        result.extend_from_slice(source);
        if record.tag == ttf_parser::Tag::from_bytes(b"head") {
            if source.len() < 12 {
                return Err("Font collection has a truncated head table.".into());
            }
            result[offset + 8..offset + 12].fill(0);
            head_offset = Some(offset);
        }
        result.resize((result.len() + 3) & !3, 0);
        let position = 12 + index * 16;
        result[position..position + 4].copy_from_slice(&record.tag.to_bytes());
        let checksum = sfnt_checksum(&result[offset..]);
        result[position + 4..position + 8].copy_from_slice(&checksum.to_be_bytes());
        result[position + 8..position + 12].copy_from_slice(&(offset as u32).to_be_bytes());
        result[position + 12..position + 16].copy_from_slice(&record.length.to_be_bytes());
    }
    let head = head_offset.ok_or("Font collection has no head table.")?;
    let adjustment = 0xb1b0_afbau32.wrapping_sub(sfnt_checksum(&result));
    result[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    inspect(&result)?;
    Ok(result)
}
fn sfnt_checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}
fn collection_faces(bytes: &[u8]) -> Result<u32, String> {
    if bytes.len() > MAX_COLLECTION_BYTES {
        return Err("This font collection exceeds the 128 MB discovery limit.".into());
    }
    let count = ttf_parser::fonts_in_collection(bytes).ok_or("Cannot read font collection.")?;
    if count == 0 || count > MAX_COLLECTION_FACES {
        return Err("Font collection contains an unsupported number of faces.".into());
    }
    Ok(count)
}
fn installed_faces(path: &Path, bytes: &[u8]) -> Vec<InstalledFace> {
    let count = if bytes.starts_with(b"ttcf") {
        let Ok(count) = collection_faces(bytes) else {
            return Vec::new();
        };
        count
    } else {
        if bytes.len() > MAX_FACE_BYTES {
            return Vec::new();
        }
        1
    };
    (0..count)
        .filter_map(|face_index| {
            let (family, _, bold, italic, weight) = inspect_face(bytes, face_index).ok()?;
            // Bound the standalone face without allocating each face during discovery.
            let raw = ttf_parser::RawFace::parse(bytes, face_index).ok()?;
            let size = raw.table_records.into_iter().try_fold(
                12usize + raw.table_records.len() as usize * 16,
                |size, record| {
                    raw.table(record.tag)?;
                    size.checked_add((record.length as usize).checked_add(3)? & !3)
                },
            )?;
            (size <= MAX_FACE_BYTES).then(|| InstalledFace {
                family,
                path: path.into(),
                bold,
                italic,
                weight,
                face_index,
            })
        })
        .collect()
}

fn paths_in(directory: &Path, depth: u8, paths: &mut BTreeSet<PathBuf>) {
    if depth > 10 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            paths_in(&p, depth + 1, paths)
        } else if p.extension().is_some_and(|e| {
            ["ttf", "otf", "ttc", "otc"]
                .iter()
                .any(|extension| e.eq_ignore_ascii_case(extension))
        }) {
            paths.insert(p);
        }
    }
}
fn discover() -> Vec<InstalledFace> {
    let mut paths = BTreeSet::new();
    #[cfg(target_os = "linux")]
    if let Ok(output) = std::process::Command::new("fc-list")
        .args(["-f", "%{file}\n"])
        .output()
    {
        if output.status.success() {
            paths.extend(
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .map(PathBuf::from),
            );
        }
    }
    let mut directories = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        PathBuf::from("/Library/Fonts"),
        PathBuf::from("/System/Library/Fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        directories.extend([
            home.join(".fonts"),
            home.join(".local/share/fonts"),
            home.join("Library/Fonts"),
        ]);
    }
    if let Some(windows) = std::env::var_os("WINDIR") {
        directories.push(PathBuf::from(windows).join("Fonts"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        directories.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
    }
    for directory in directories {
        paths_in(&directory, 0, &mut paths);
    }
    let mut faces = Vec::new();
    for path in paths {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_COLLECTION_BYTES as u64 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        faces.extend(installed_faces(&path, &bytes));
    }
    faces.sort_by(|a, b| a.family.cmp(&b.family).then(a.weight.cmp(&b.weight)));
    faces
}
pub fn font_id(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash.max(1)
}
pub fn register_document(document: &Document) -> Result<(), String> {
    for font in &document.fonts {
        let mut cache = cache().write().unwrap();
        cache
            .entry(font.id)
            .and_modify(|cached| cached.portable = true)
            .or_insert_with(|| CachedFont {
                bytes: font.bytes.clone(),
                family: font.family.clone(),
                postscript_name: font.postscript_name.clone(),
                bold: font.bold,
                italic: font.italic,
                portable: true,
            });
    }
    Ok(())
}
/// Data for a temporarily previewed face. Copy it into a preview document only;
/// hovering a menu must never add a portable font to the user's real project.
pub fn embedded_face(font: TextFont) -> Option<EmbeddedFont> {
    let TextFont::System(id) = font else {
        return None;
    };
    cache().read().unwrap().get(&id).map(|font| EmbeddedFont {
        id,
        family: font.family.clone(),
        postscript_name: font.postscript_name.clone(),
        bold: font.bold,
        italic: font.italic,
        bytes: font.bytes.clone(),
        imported: false,
    })
}
fn cache_preview(bytes: Vec<u8>) -> Result<TextFont, String> {
    let (family, postscript_name, bold, italic, _) = inspect(&bytes)?;
    let id = font_id(&bytes);
    static ORDER: OnceLock<std::sync::Mutex<std::collections::VecDeque<u64>>> = OnceLock::new();
    let mut cached = cache().write().unwrap();
    cached.entry(id).or_insert_with(|| CachedFont {
        bytes: bytes.into(),
        family,
        postscript_name,
        bold,
        italic,
        portable: false,
    });
    let mut order = ORDER.get_or_init(Default::default).lock().unwrap();
    order.retain(|old| *old != id);
    order.push_back(id);
    while order.len() > 48 {
        if let Some(old) = order.pop_front() {
            if cached.get(&old).is_some_and(|font| !font.portable) {
                cached.remove(&old);
            }
        }
    }
    Ok(TextFont::System(id))
}
pub fn preferred_style(
    document: &Document,
    family: &str,
    bold: bool,
    italic: bool,
) -> (bool, bool) {
    [
        (bold, italic),
        (false, false),
        (true, false),
        (false, true),
        (true, true),
    ]
    .into_iter()
    .find(|(bold, italic)| style_available(document, family, *bold, *italic))
    .unwrap_or((false, false))
}
/// Load a face into a bounded transient preview cache without changing a project.
pub fn preview_family(
    document: &Document,
    family: &str,
    bold: bool,
    italic: bool,
) -> Result<TextFont, String> {
    let (bold, italic) = preferred_style(document, family, bold, italic);
    if matches!(family, "Liberation Mono" | "Liberation Sans") {
        return select(&mut Document::default(), family, bold, italic);
    }
    if let Some(font) = document
        .fonts
        .iter()
        .find(|font| font.family == family && font.bold == bold && font.italic == italic)
    {
        register_document(document)?;
        return Ok(TextFont::System(font.id));
    }
    if let Some(id) = cache().read().unwrap().iter().find_map(|(id, font)| {
        (font.family == family && font.bold == bold && font.italic == italic).then_some(*id)
    }) {
        return Ok(TextFont::System(id));
    }
    let installed = catalog()
        .read()
        .unwrap()
        .iter()
        .filter(|font| font.family == family && font.bold == bold && font.italic == italic)
        .min_by_key(|font| font.weight.abs_diff(if bold { 700 } else { 400 }))
        .cloned()
        .ok_or("The requested font style is not installed")?;
    let file = std::fs::read(installed.path).map_err(|error| error.to_string())?;
    cache_preview(standalone_face(&file, installed.face_index)?)
}
#[derive(Debug)]
pub struct FontImport {
    pub fonts: Vec<TextFont>,
    pub warnings: Vec<String>,
}
pub fn is_font_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["ttf", "otf", "ttc", "otc"]
            .iter()
            .any(|supported| extension.eq_ignore_ascii_case(supported))
    })
}
/// Import licensed TrueType faces without installing fonts on the computer.
/// A collection is one transaction: storage limits never leave half its faces.
pub fn import_font_file(document: &mut Document, path: &Path) -> Result<FontImport, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| format!("Cannot open font: {error}"))?
        .len();
    if size > MAX_COLLECTION_BYTES as u64 {
        return Err("This font file exceeds the 128 MB import limit.".into());
    }
    let file = std::fs::read(path).map_err(|error| format!("Cannot read font: {error}"))?;
    let count = if file.starts_with(b"ttcf") {
        collection_faces(&file)?
    } else {
        1
    };
    let mut imported = Vec::new();
    let mut warnings = Vec::new();
    let original_len = document.fonts.len();
    for index in 0..count {
        let bytes = match standalone_face(&file, index) {
            Ok(bytes) => bytes,
            Err(error) => {
                warnings.push(format!("Face {}: {error}", index + 1));
                continue;
            }
        };
        let (family, postscript_name, bold, italic, _) = inspect(&bytes)?;
        let id = font_id(&bytes);
        if let Some(existing) = document.fonts.iter_mut().find(|font| font.id == id) {
            existing.imported = true;
        } else {
            document.fonts.push(EmbeddedFont {
                id,
                family,
                postscript_name,
                bold,
                italic,
                bytes: bytes.into(),
                imported: true,
            });
        }
        imported.push(TextFont::System(id));
    }
    if imported.is_empty() {
        return Err(warnings.join("; "));
    }
    if let Err(error) = validate_document(document) {
        document.fonts.truncate(original_len);
        return Err(error);
    }
    register_document(document)?;
    Ok(FontImport {
        fonts: imported,
        warnings,
    })
}

pub fn validate_document(document: &Document) -> Result<(), String> {
    if document.fonts.len() > 64
        || document.fonts.iter().map(|f| f.bytes.len()).sum::<usize>() > 100 * 1024 * 1024
    {
        return Err("The document exceeds its portable-font storage limit.".into());
    }
    let mut ids = HashSet::new();
    for font in &document.fonts {
        if !ids.insert(font.id) || font_id(&font.bytes) != font.id {
            return Err("Embedded font IDs are duplicate or invalid.".into());
        }
        let (family, postscript, bold, italic, _) = inspect(&font.bytes)?;
        if family != font.family
            || postscript != font.postscript_name
            || bold != font.bold
            || italic != font.italic
        {
            return Err("Embedded font metadata does not match its font data.".into());
        }
    }
    for object in document.pages.iter().flat_map(|p| &p.objects) {
        if let ObjectKind::Text { font, runs, .. } = &object.kind {
            for font in std::iter::once(*font).chain(runs.iter().filter_map(|run| run.font)) {
                if let TextFont::System(id) = font {
                    if !ids.contains(&id) {
                        return Err(
                            "A text frame or styled range refers to a missing portable font."
                                .into(),
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
pub fn bytes(font: TextFont) -> Arc<[u8]> {
    if let TextFont::System(id) = font {
        return cache()
            .read()
            .unwrap()
            .get(&id)
            .map(|f| f.bytes.clone())
            .unwrap_or_else(|| bytes(TextFont::Mono));
    }
    static BUILTINS: OnceLock<HashMap<TextFont, Arc<[u8]>>> = OnceLock::new();
    BUILTINS.get_or_init(|| {
        TextFont::ALL
            .into_iter()
            .map(|f| (f, Arc::from(f.bundled_bytes())))
            .collect()
    })[&font]
        .clone()
}
pub fn family(font: TextFont) -> String {
    match font {
        TextFont::System(id) => cache()
            .read()
            .unwrap()
            .get(&id)
            .map(|f| f.family.clone())
            .unwrap_or_else(|| "Missing font".into()),
        TextFont::Mono | TextFont::MonoBold | TextFont::MonoItalic | TextFont::MonoBoldItalic => {
            "Liberation Mono".into()
        }
        _ => "Liberation Sans".into(),
    }
}
pub fn postscript_name(font: TextFont) -> String {
    if let TextFont::System(id) = font {
        return cache()
            .read()
            .unwrap()
            .get(&id)
            .map(|f| f.postscript_name.clone())
            .unwrap_or_else(|| "MissingFont".into());
    }
    font.bundled_postscript().into()
}
pub fn style(font: TextFont) -> (bool, bool) {
    match font {
        TextFont::System(id) => cache()
            .read()
            .unwrap()
            .get(&id)
            .map(|f| (f.bold, f.italic))
            .unwrap_or_default(),
        TextFont::SansBold | TextFont::MonoBold => (true, false),
        TextFont::SansItalic | TextFont::MonoItalic => (false, true),
        TextFont::SansBoldItalic | TextFont::MonoBoldItalic => (true, true),
        _ => (false, false),
    }
}
pub fn registered() -> Vec<(TextFont, Arc<[u8]>)> {
    cache()
        .read()
        .unwrap()
        .iter()
        .map(|(id, f)| (TextFont::System(*id), f.bytes.clone()))
        .collect()
}
pub fn families(document: &Document) -> Vec<String> {
    let mut families = BTreeSet::from(["Liberation Mono".into(), "Liberation Sans".into()]);
    families.extend(catalog().read().unwrap().iter().map(|f| f.family.clone()));
    families.extend(document.fonts.iter().map(|f| f.family.clone()));
    families.into_iter().collect()
}
/// Font families grouped for the font menu: used in the document, imported
/// into the project, and available installed/bundled families. Categories are
/// disjoint so each family appears in exactly one non-empty section.
pub fn font_sections(document: &Document) -> Vec<(&'static str, Vec<String>)> {
    let mut used = BTreeSet::new();
    for object in document.pages.iter().flat_map(|page| &page.objects) {
        if let ObjectKind::Text { font, runs, .. } = &object.kind {
            for selected in std::iter::once(*font).chain(runs.iter().filter_map(|run| run.font)) {
                let family = match selected {
                    TextFont::System(id) => document
                        .fonts
                        .iter()
                        .find(|font| font.id == id)
                        .map(|font| font.family.clone())
                        .unwrap_or_else(|| family(selected)),
                    _ => family(selected),
                };
                used.insert(family);
            }
        }
    }
    let imported_all: BTreeSet<String> = document
        .fonts
        .iter()
        .filter(|font| font.imported)
        .map(|font| font.family.clone())
        .collect();
    let mut system_all =
        BTreeSet::from(["Liberation Mono".to_string(), "Liberation Sans".to_string()]);
    system_all.extend(
        catalog()
            .read()
            .unwrap()
            .iter()
            .map(|face| face.family.clone()),
    );
    system_all.extend(
        document
            .fonts
            .iter()
            .filter(|font| !font.imported)
            .map(|font| font.family.clone()),
    );
    let imported: Vec<String> = imported_all
        .iter()
        .filter(|family| !used.contains(*family))
        .cloned()
        .collect();
    let system: Vec<String> = system_all
        .into_iter()
        .filter(|family| !used.contains(family) && !imported_all.contains(family))
        .collect();
    let used: Vec<String> = used.into_iter().collect();
    [
        ("Used in document", used),
        ("Imported fonts", imported),
        ("System fonts", system),
    ]
    .into_iter()
    .filter(|(_, families)| !families.is_empty())
    .collect()
}

pub fn style_available(document: &Document, family: &str, bold: bool, italic: bool) -> bool {
    matches!(family, "Liberation Mono" | "Liberation Sans")
        || document
            .fonts
            .iter()
            .any(|f| f.family == family && f.bold == bold && f.italic == italic)
        || catalog()
            .read()
            .unwrap()
            .iter()
            .any(|f| f.family == family && f.bold == bold && f.italic == italic)
}
pub fn select(
    document: &mut Document,
    family: &str,
    bold: bool,
    italic: bool,
) -> Result<TextFont, String> {
    if family == "Liberation Mono" {
        return Ok(match (bold, italic) {
            (false, false) => TextFont::Mono,
            (true, false) => TextFont::MonoBold,
            (false, true) => TextFont::MonoItalic,
            (true, true) => TextFont::MonoBoldItalic,
        });
    }
    if family == "Liberation Sans" {
        return Ok(match (bold, italic) {
            (false, false) => TextFont::Sans,
            (true, false) => TextFont::SansBold,
            (false, true) => TextFont::SansItalic,
            (true, true) => TextFont::SansBoldItalic,
        });
    }
    if let Some(font) = document
        .fonts
        .iter()
        .find(|f| f.family == family && f.bold == bold && f.italic == italic)
    {
        return Ok(TextFont::System(font.id));
    }
    let faces = catalog().read().unwrap();
    let target = if bold { 700 } else { 400 };
    let installed = faces
        .iter()
        .filter(|f| f.family == family && f.bold == bold && f.italic == italic)
        .min_by_key(|f| f.weight.abs_diff(target))
        .ok_or("The requested font style is not installed")?
        .clone();
    drop(faces);
    embed_installed(document, &installed)
}
fn embed_installed(document: &mut Document, installed: &InstalledFace) -> Result<TextFont, String> {
    let file =
        std::fs::read(&installed.path).map_err(|e| format!("Cannot load installed font: {e}"))?;
    let bytes = standalone_face(&file, installed.face_index)?;
    let (family, postscript_name, bold, italic, _) = inspect(&bytes)?;
    let id = font_id(&bytes);
    document.fonts.push(EmbeddedFont {
        id,
        family,
        postscript_name,
        bold,
        italic,
        bytes: bytes.into(),
        imported: false,
    });
    if let Err(error) = validate_document(document) {
        document.fonts.pop();
        return Err(error);
    }
    register_document(document)?;
    Ok(TextFont::System(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Object, ObjectKind, TextAlign};
    fn portable(font: TextFont) -> EmbeddedFont {
        let bytes = font.bytes().to_vec();
        let (family, postscript_name, bold, italic, _) = inspect(&bytes).unwrap();
        EmbeddedFont {
            id: font_id(&bytes),
            family,
            postscript_name,
            bold,
            italic,
            bytes: bytes.into(),
            imported: true,
        }
    }
    fn collection(faces: &[TextFont]) -> Vec<u8> {
        let mut bytes = vec![0; 12 + faces.len() * 4];
        bytes[..4].copy_from_slice(b"ttcf");
        bytes[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        bytes[8..12].copy_from_slice(&(faces.len() as u32).to_be_bytes());
        for (index, font) in faces.iter().enumerate() {
            bytes.resize((bytes.len() + 3) & !3, 0);
            let start = bytes.len();
            bytes[12 + index * 4..16 + index * 4].copy_from_slice(&(start as u32).to_be_bytes());
            let source = font.bytes();
            bytes.extend_from_slice(&source);
            let count = u16::from_be_bytes(source[4..6].try_into().unwrap()) as usize;
            for table in 0..count {
                let offset_position = 12 + table * 16 + 8;
                let offset = u32::from_be_bytes(
                    source[offset_position..offset_position + 4]
                        .try_into()
                        .unwrap(),
                );
                bytes[start + offset_position..start + offset_position + 4]
                    .copy_from_slice(&(offset + start as u32).to_be_bytes());
            }
        }
        bytes
    }
    #[test]
    fn extracts_collection_faces_with_valid_checksums_and_unchanged_glyph_tables() {
        let fonts = [TextFont::Sans, TextFont::MonoBoldItalic];
        let collection = collection(&fonts);
        for (index, font) in fonts.iter().enumerate() {
            let extracted = standalone_face(&collection, index as u32).unwrap();
            assert!(!extracted.starts_with(b"ttcf"));
            assert_eq!(sfnt_checksum(&extracted), 0xb1b0_afba);
            assert_eq!(
                inspect(&extracted).unwrap(),
                inspect(&font.bytes()).unwrap()
            );
            let parsed = ttf_parser::RawFace::parse(&extracted, 0).unwrap();
            let source_bytes = font.bytes();
            let source = ttf_parser::RawFace::parse(&source_bytes, 0).unwrap();
            for record in parsed.table_records {
                let mut table = parsed.table(record.tag).unwrap().to_vec();
                if record.tag == ttf_parser::Tag::from_bytes(b"head") {
                    table[8..12].fill(0);
                } else {
                    assert_eq!(table, source.table(record.tag).unwrap());
                }
                assert_eq!(sfnt_checksum(&table), record.check_sum);
            }
        }
        assert!(standalone_face(&collection, 2).is_err());
    }
    #[test]
    fn supports_shared_collection_tables_and_checks_the_chosen_faces_permissions() {
        let mut bytes = collection(&[TextFont::Sans, TextFont::Sans]);
        let first = u32::from_be_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let second = u32::from_be_bytes(bytes[16..20].try_into().unwrap()) as usize;
        let count = u16::from_be_bytes(bytes[first + 4..first + 6].try_into().unwrap()) as usize;
        let records = bytes[first + 12..first + 12 + count * 16].to_vec();
        bytes[second + 12..second + 12 + count * 16].copy_from_slice(&records);
        assert_eq!(
            standalone_face(&bytes, 0).unwrap(),
            standalone_face(&bytes, 1).unwrap()
        );
        let mut restricted = collection(&[TextFont::Sans, TextFont::MonoBold]);
        let raw = ttf_parser::RawFace::parse(&restricted, 1).unwrap();
        let offset = raw
            .table_records
            .into_iter()
            .find(|table| table.tag == ttf_parser::Tag::from_bytes(b"OS/2"))
            .unwrap()
            .offset as usize;
        restricted[offset + 8..offset + 10].copy_from_slice(&2u16.to_be_bytes());
        assert!(standalone_face(&restricted, 0).is_ok());
        assert!(standalone_face(&restricted, 1)
            .unwrap_err()
            .contains("embedding permissions"));
        assert_eq!(
            installed_faces(Path::new("restricted.ttc"), &restricted).len(),
            1
        );
    }
    #[test]
    fn discovery_includes_collection_styles_and_embeds_only_the_chosen_standalone_face() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("portable.TTC");
        let bytes = collection(&[TextFont::Mono, TextFont::SansBoldItalic]);
        std::fs::write(&path, &bytes).unwrap();
        let otc = directory.path().join("other.OTC");
        std::fs::write(&otc, &bytes).unwrap();
        let mut paths = BTreeSet::new();
        paths_in(directory.path(), 0, &mut paths);
        assert!(paths.contains(&path) && paths.contains(&otc));
        let faces = installed_faces(&path, &bytes);
        assert_eq!(faces.len(), 2);
        assert_eq!(
            (
                faces[1].family.as_str(),
                faces[1].bold,
                faces[1].italic,
                faces[1].face_index
            ),
            ("Liberation Sans", true, true, 1)
        );
        let mut document = Document::default();
        let selected = embed_installed(&mut document, &faces[1]).unwrap();
        assert_eq!(style(selected), (true, true));
        assert_eq!(document.fonts.len(), 1);
        assert!(!document.fonts[0].bytes.starts_with(b"ttcf"));
        std::fs::remove_file(path).unwrap();
        validate_document(&document).unwrap();
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&document).unwrap()).unwrap();
        assert_eq!(restored, document);
        assert_eq!(
            inspect(&restored.fonts[0].bytes).unwrap().0,
            "Liberation Sans"
        );
    }
    #[test]
    fn rejects_truncated_or_excessive_collections_and_cff_faces() {
        let mut bytes = collection(&[TextFont::Sans]);
        bytes[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(standalone_face(&bytes, 0).is_err());
        assert!(installed_faces(Path::new("bad.ttc"), &bytes).is_empty());
        bytes[8..12].copy_from_slice(&(MAX_COLLECTION_FACES + 1).to_be_bytes());
        assert!(collection_faces(&bytes).is_err());
        assert!(collection_faces(b"ttcf").is_err());
        let mut cff = collection(&[TextFont::Sans]);
        let start = u32::from_be_bytes(cff[12..16].try_into().unwrap()) as usize;
        let count = u16::from_be_bytes(cff[start + 4..start + 6].try_into().unwrap()) as usize;
        for index in 0..count {
            let position = start + 12 + index * 16;
            if &cff[position..position + 4] == b"glyf" {
                cff[position..position + 4].copy_from_slice(b"CFF ");
                break;
            }
        }
        assert!(standalone_face(&cff, 0)
            .unwrap_err()
            .contains("CFF outlines"));
        assert!(installed_faces(Path::new("cff.otc"), &cff).is_empty());
    }
    #[test]
    fn imports_font_files_and_collections_portably_without_system_installation_or_duplicates() {
        let directory = tempfile::tempdir().unwrap();
        let single = directory.path().join("OwnFont.TTF");
        std::fs::write(&single, TextFont::MonoItalic.bytes()).unwrap();
        let collection_path = directory.path().join("Collection.OTC");
        std::fs::write(
            &collection_path,
            collection(&[TextFont::Sans, TextFont::SansBold]),
        )
        .unwrap();
        let mut document = Document::default();
        let first = import_font_file(&mut document, &single).unwrap();
        assert_eq!(first.fonts.len(), 1);
        assert!(first.warnings.is_empty());
        let duplicate = import_font_file(&mut document, &single).unwrap();
        assert_eq!(first.fonts, duplicate.fonts);
        assert_eq!(document.fonts.len(), 1);
        assert_eq!(
            import_font_file(&mut document, &collection_path)
                .unwrap()
                .fonts
                .len(),
            2
        );
        assert_eq!(document.fonts.len(), 3);
        std::fs::remove_file(single).unwrap();
        std::fs::remove_file(collection_path).unwrap();
        validate_document(&document).unwrap();
        assert!(document
            .fonts
            .iter()
            .all(|font| !font.bytes.starts_with(b"ttcf")));
        assert!(is_font_file(Path::new("custom.TTC")));
        assert!(!is_font_file(Path::new("photo.png")));
    }
    #[test]
    fn own_font_import_reports_restricted_collection_faces_and_rolls_back_storage_overflow() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("restricted.ttc");
        let mut file = collection(&[TextFont::Sans, TextFont::MonoBold]);
        let offset = ttf_parser::RawFace::parse(&file, 1)
            .unwrap()
            .table_records
            .into_iter()
            .find(|table| table.tag == ttf_parser::Tag::from_bytes(b"OS/2"))
            .unwrap()
            .offset as usize;
        file[offset + 8..offset + 10].copy_from_slice(&2u16.to_be_bytes());
        std::fs::write(&path, file).unwrap();
        let mut document = Document::default();
        let imported = import_font_file(&mut document, &path).unwrap();
        assert_eq!(imported.fonts.len(), 1);
        assert_eq!(imported.warnings.len(), 1);
        assert!(imported.warnings[0].contains("embedding permissions"));
        document.fonts.clear();
        for index in 0u8..64 {
            let mut font = portable(TextFont::Mono);
            let mut bytes = font.bytes.to_vec();
            bytes.push(index);
            font.id = font_id(&bytes);
            font.bytes = bytes.into();
            document.fonts.push(font);
        }
        validate_document(&document).unwrap();
        let before = document.clone();
        assert!(import_font_file(&mut document, &path)
            .unwrap_err()
            .contains("storage limit"));
        assert_eq!(document, before);
    }
    #[test]
    fn hover_preview_cache_does_not_import_faces_until_explicit_project_registration() {
        let document = Document::default();
        let before = document.clone();
        let mut bytes = TextFont::SansItalic.bytes().to_vec();
        bytes.extend_from_slice(b"temporary-preview-test");
        let font = cache_preview(bytes).unwrap();
        let TextFont::System(id) = font else { panic!() };
        assert!(!cache().read().unwrap()[&id].portable);
        let face = embedded_face(font).unwrap();
        assert_eq!(face.family, "Liberation Sans");
        assert_eq!(document, before);
        let mut chosen = document;
        chosen.fonts.push(face);
        register_document(&chosen).unwrap();
        assert!(cache().read().unwrap()[&id].portable);
    }
    #[test]
    fn bundled_families_have_real_regular_bold_italic_and_combined_faces() {
        let mut doc = Document::default();
        for family in ["Liberation Mono", "Liberation Sans"] {
            for bold in [false, true] {
                for italic in [false, true] {
                    let selected = select(&mut doc, family, bold, italic).unwrap();
                    assert_eq!(style(selected), (bold, italic));
                    let bytes = selected.bytes();
                    let (name, _, actual_bold, actual_italic, _) = inspect(&bytes).unwrap();
                    assert_eq!(name, family);
                    assert_eq!((actual_bold, actual_italic), (bold, italic));
                }
            }
        }
        assert!(doc.fonts.is_empty());
    }
    #[test]
    fn portable_system_face_roundtrips_and_works_without_original_font_path() {
        let mut doc = Document::default();
        let embedded = portable(TextFont::SansItalic);
        let id = embedded.id;
        let expected = embedded.bytes.clone();
        doc.fonts.push(embedded);
        let object = doc.id();
        doc.pages[0].objects.push(Object {
            id: object,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 10.,
            y: 10.,
            width: 70.,
            height: 20.,
            kind: ObjectKind::Text {
                text: "Portable text".into(),
                size: 14.,
                color: [20; 3],
                font: TextFont::System(id),
                alignment: TextAlign::Right,
                vertical_alignment: Default::default(),
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
        });
        doc.validate().unwrap();
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
        register_document(&restored).unwrap();
        assert_eq!(TextFont::System(id).bytes().as_ref(), expected.as_ref());
        assert_eq!(style(TextFont::System(id)), (false, true));
        assert_eq!(TextFont::System(id).label(), "Liberation Sans");
        assert_eq!(
            crate::typography::layout_document(&restored),
            crate::typography::layout_document(&doc)
        );
        let font = TextFont::System(id);
        assert_eq!(
            crate::typography::text_width("Wide iii", font, 14.),
            crate::typography::text_width("Wide iii", TextFont::SansItalic, 14.)
        );
    }
    #[test]
    fn validates_missing_face_and_tampered_font_metadata() {
        let mut doc = Document::default();
        let mut font = portable(TextFont::Sans);
        font.id += 1;
        doc.fonts.push(font);
        assert!(doc.validate().is_err());
        doc.fonts[0] = portable(TextFont::Sans);
        doc.fonts[0].italic = true;
        assert!(doc.validate().is_err());
    }
    #[test]
    fn rejects_restricted_embedding_permissions() {
        let mut bytes = TextFont::Sans.bytes().to_vec();
        let count = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
        let mut found = false;
        for index in 0..count {
            let position = 12 + index * 16;
            if &bytes[position..position + 4] == b"OS/2" {
                let offset =
                    u32::from_be_bytes(bytes[position + 8..position + 12].try_into().unwrap())
                        as usize;
                bytes[offset + 8..offset + 10].copy_from_slice(&2u16.to_be_bytes());
                found = true;
                break;
            }
        }
        assert!(found);
        assert!(inspect(&bytes)
            .unwrap_err()
            .contains("embedding permissions"));
    }
    #[test]
    fn font_registry_is_optional_in_legacy_projects() {
        let mut value = serde_json::to_value(Document::default()).unwrap();
        value.as_object_mut().unwrap().remove("fonts");
        let restored: Document = serde_json::from_value(value).unwrap();
        assert!(restored.fonts.is_empty());
        restored.validate().unwrap();
    }
    #[test]
    fn portable_fonts_use_compact_json_and_accept_legacy_byte_arrays() {
        let mut doc = Document::default();
        doc.fonts.push(portable(TextFont::Sans));
        let mut value = serde_json::to_value(&doc).unwrap();
        assert!(value["fonts"][0]["bytes"]
            .as_str()
            .unwrap()
            .starts_with("hex:"));
        value["fonts"][0]["bytes"] = serde_json::to_value(doc.fonts[0].bytes.as_ref()).unwrap();
        let legacy: Document = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(legacy, doc);
        legacy.validate().unwrap();
        value["fonts"][0]["bytes"] = serde_json::Value::String("hex:zz".into());
        assert!(serde_json::from_value::<Document>(value).is_err());
    }
}
