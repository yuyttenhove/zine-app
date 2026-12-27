mod autosave;
mod canvas;
mod clipboard;
mod colors;
#[cfg(test)]
mod crop_tests;
mod document_view;
mod elements;
mod fine_drag;
mod group_geometry;
mod grouping;
mod inspector;
mod layout_cache;
mod library;
mod media_import;
mod objects;
mod previews;
mod safety;
#[cfg(test)]
mod safety_tests;
mod setup;
mod shaped_text;
mod snapping;
#[cfg(test)]
mod text_box_tests;
mod text_draw;
mod text_edit;
mod text_flow;
mod theme;
mod topbar;
mod type_controls;
use egui::{Color32, RichText};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use zine::{export, history::History, model::*, storage};

use theme::{BLUE, MUTED};
use zine::image_geometry::ImageGeometry;
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Setup,
    Edit,
    Media,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum InspectorTab {
    Element,
    #[default]
    Page,
}
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Hand,
    Crop,
    Text,
    Rectangle,
    Ellipse,
    Line,
    Cut,
}
struct CropSession {
    page: usize,
    id: u64,
    original: Object,
}

enum Job {
    AutoSave(PathBuf, Box<Document>, Result<(), String>),
    Import(Vec<Asset>, Vec<EmbeddedFont>, storage::ImportReport),
    ImportProgress(usize, usize),
    ExportProgress(usize, usize),
    Export(Result<String, String>),
}
pub struct ZineApp {
    doc: Document,
    colors: colors::ColorControls,
    history: History,
    pending: Option<Document>,
    skip_track: bool,
    importing: bool,
    pending_media_import: Option<media_import::Input>,
    saved: Document,
    path: Option<PathBuf>,
    mode: Mode,
    tool: Tool,
    page: usize,
    selected: Option<u64>,
    selection: HashSet<u64>,
    inspector_tab: InspectorTab,
    inspector_context: Option<(usize, Option<u64>, Vec<u64>)>,
    hovered_element: Option<u64>,
    hovered_group: Option<(usize, u64)>,
    page_drag: Option<usize>,
    page_press: Option<(usize, egui::Pos2)>,
    media_strip_open: bool,
    pending_paste_page: Option<u64>,
    asset: Option<u64>,
    textures: HashMap<u64, egui::TextureHandle>,
    thumbnails: HashMap<u64, egui::TextureHandle>,
    previews: previews::PreviewLoader,
    texture_used: HashMap<u64, u64>,
    texture_clock: u64,
    thumbnail_used: HashMap<u64, u64>,
    thumbnail_clock: u64,
    layout_cache: layout_cache::LayoutCache,
    document_revision: u64,
    dirty: bool,
    editing_text: Option<(usize, u64)>,
    text_focus_pending: bool,
    text_transfer: Option<(u64, usize, u64, usize)>,
    text_draw: Option<(usize, [f32; 2])>,
    flow_drag: Option<text_flow::FlowDrag>,
    crop: Option<CropSession>,
    search: String,
    unused: bool,
    folder: String,
    grid_size: f32,
    media: library::MediaState,
    element_clipboard: Option<clipboard::ElementClipboard>,
    guides: bool,
    zoom: f32,
    requested_zoom: Option<f32>,
    canvas_scroll: egui::Vec2,
    canvas_padding: egui::Vec2,
    canvas_panning: bool,
    pan_dragging: bool,
    object_drag: Option<(usize, u64)>,
    snap_options: snapping::SnapOptions,
    snap_state: Option<(usize, u64, egui::Vec2)>,
    snap_guides: Vec<snapping::SnapGuide>,
    snap_dimensions: Vec<snapping::SnapDimension>,
    canvas_scroll_to: Option<usize>,
    navigator_page: Option<(u64, bool)>,
    status: String,
    job: Option<mpsc::Receiver<Job>>,
    job_cancel: Option<zine::cancellation::CancellationToken>,
    safety: safety::SafetyState,
    last_recovery: Instant,
    autosave: autosave::AutoSave,
    drag_start: Option<Object>,
    move_gesture: Option<objects::MoveGesture>,
    preflight: Option<Vec<String>>,
    pending_export: bool,
    setup_size: Option<[f32; 2]>,
    resize_scale: bool,
    smoke_dir: Option<PathBuf>,
    smoke_frame: u32,
    smoke_step: u8,
}
impl ZineApp {
    pub fn new(ctx: &egui::Context) -> Self {
        theme::configure(ctx);
        let args: Vec<_> = std::env::args_os().collect();
        let path = args
            .iter()
            .position(|a| a == "--project")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::args_os().nth(1).map(PathBuf::from).filter(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("zine"))
                })
            });
        let recovery_project = path.clone();
        let smoke_dir = args
            .iter()
            .position(|a| a == "--smoke-dir")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from);
        let mut safety = safety::SafetyState::new(smoke_dir.is_some());
        let mut protected_path = path;
        let mut lock_error = None;
        if let Some(project) = &protected_path {
            match storage::ProjectLock::acquire(project) {
                Ok(lock) => safety.project_lock = Some(lock),
                Err(error) => {
                    lock_error = Some(error);
                    protected_path = None;
                }
            }
        }
        let (doc, path, mut status) = Self::initial_document(protected_path);
        if path.is_none() {
            safety.project_lock = None;
        }
        if let Some(error) = lock_error {
            status = error;
        }
        safety.discover(recovery_project.as_deref());
        Self {
            saved: doc.clone(),
            colors: Default::default(),
            doc,
            history: History::default(),
            pending: None,
            skip_track: false,
            importing: false,
            pending_media_import: None,
            path,
            mode: Mode::Setup,
            tool: Tool::Select,
            page: 0,
            selected: None,
            selection: HashSet::new(),
            inspector_tab: InspectorTab::default(),
            inspector_context: None,
            hovered_element: None,
            hovered_group: None,
            page_drag: None,
            page_press: None,
            media_strip_open: true,
            pending_paste_page: None,
            asset: None,
            textures: HashMap::new(),
            thumbnails: HashMap::new(),
            previews: previews::PreviewLoader::new(ctx),
            texture_used: HashMap::new(),
            texture_clock: 0,
            thumbnail_used: HashMap::new(),
            thumbnail_clock: 0,
            layout_cache: Default::default(),
            document_revision: 0,
            dirty: false,
            editing_text: None,
            text_focus_pending: false,
            text_transfer: None,
            text_draw: None,
            flow_drag: None,
            crop: None,
            search: String::new(),
            unused: false,
            folder: String::new(),
            grid_size: 185.,
            media: Default::default(),
            element_clipboard: None,
            guides: true,
            zoom: 0.65,
            requested_zoom: None,
            canvas_scroll: egui::Vec2::ZERO,
            canvas_padding: egui::Vec2::ZERO,
            canvas_panning: false,
            pan_dragging: false,
            object_drag: None,
            snap_options: Default::default(),
            snap_state: None,
            snap_guides: Vec::new(),
            snap_dimensions: Vec::new(),
            canvas_scroll_to: None,
            navigator_page: None,
            status,
            job: None,
            job_cancel: None,
            safety,
            last_recovery: Instant::now(),
            autosave: Default::default(),
            drag_start: None,
            move_gesture: None,
            preflight: None,
            pending_export: false,
            setup_size: None,
            resize_scale: false,
            smoke_dir,
            smoke_frame: 0,
            smoke_step: 0,
        }
    }
    fn commit(&mut self) {
        if let Some(before) = self.pending.take() {
            if before != self.doc {
                self.history.record(&before);
            }
            self.dirty = self.doc != self.saved;
        }
    }
    fn initial_document(path: Option<PathBuf>) -> (Document, Option<PathBuf>, String) {
        if let Some(path) = path {
            match storage::load_project(&path) {
                Ok(doc) => return (doc, Some(path), "Project opened.".into()),
                Err(error) => return (Document::default(), None, error),
            }
        }
        (
            Document::default(),
            None,
            "Choose your format, then start designing.".into(),
        )
    }
    fn finish_tracking(&mut self, before: Document) {
        if !self.skip_track && self.doc != before && self.pending.is_none() {
            self.pending = Some(before);
            self.dirty = true;
            self.document_revision = self.document_revision.wrapping_add(1);
        }
    }
    fn undo(&mut self) {
        self.commit();
        self.history.undo(&mut self.doc);
        self.document_revision = self.document_revision.wrapping_add(1);
        self.dirty = self.doc != self.saved;
        self.selected = None;
        self.selection.clear();
        self.page = self.page.min(self.doc.pages.len() - 1);
        self.canvas_scroll_to = Some(self.page);
        self.editing_text = None;
        self.text_transfer = None;
        self.flow_drag = None;
        self.crop = None;
        self.skip_track = true;
    }
    fn redo(&mut self) {
        self.commit();
        self.history.redo(&mut self.doc);
        self.document_revision = self.document_revision.wrapping_add(1);
        self.dirty = self.doc != self.saved;
        self.selected = None;
        self.selection.clear();
        self.page = self.page.min(self.doc.pages.len() - 1);
        self.canvas_scroll_to = Some(self.page);
        self.editing_text = None;
        self.text_transfer = None;
        self.flow_drag = None;
        self.crop = None;
        self.skip_track = true;
    }
    fn apply_import(
        &mut self,
        assets: Vec<Asset>,
        fonts: Vec<EmbeddedFont>,
        mut report: storage::ImportReport,
    ) {
        self.importing = false;
        self.commit();
        let pending_paste_page = self.pending_paste_page.take();
        if !assets.is_empty() || !fonts.is_empty() {
            let before = self.doc.clone();
            let mut added_assets = Vec::new();
            for mut asset in assets {
                asset.id = self.doc.id();
                added_assets.push(asset.id);
                self.doc.assets.push(asset);
            }
            for font in fonts {
                if let Some(existing) = self.doc.fonts.iter_mut().find(|f| f.id == font.id) {
                    if font.imported {
                        existing.imported = true;
                    }
                } else {
                    let name = font.family.clone();
                    self.doc.fonts.push(font);
                    if let Err(error) = self.doc.validate() {
                        self.doc.fonts.pop();
                        report.files.push(storage::ImportOutcome {
                            path: PathBuf::from(name),
                            status: storage::ImportStatus::Failed(format!(
                                "Could not merge font into the current project: {error}"
                            )),
                        });
                    }
                }
            }
            if let Some(page_id) = pending_paste_page {
                if !added_assets.is_empty() {
                    if let Some(page) = self.doc.pages.iter().position(|page| page.id == page_id) {
                        self.page = page;
                        self.canvas_scroll_to = Some(page);
                    }
                    for (index, id) in added_assets.iter().copied().enumerate() {
                        self.selected = None;
                        self.selection.clear();
                        self.asset = Some(id);
                        self.place_image(id);
                        if index > 0 {
                            if let Some(object_id) = self.selected {
                                if let Some(object) = self.doc.pages[self.page]
                                    .objects
                                    .iter_mut()
                                    .find(|object| object.id == object_id)
                                {
                                    let offset = index as f32 * 4.;
                                    object.x += offset;
                                    object.y += offset;
                                }
                            }
                        }
                    }
                }
            }
            if self.doc != before {
                self.history.record(&before);
                self.dirty = true;
            }
            let _ = zine::fonts::register_document(&self.doc);
        }
        self.previews.clear_failures();
        self.skip_track = true;
        self.status = format!(
            "{} imported · {} skipped · {} failed{}",
            report.imported_count(),
            report.skipped_count(),
            report.failed_count(),
            if report.cancelled {
                " · cancelled"
            } else {
                ""
            }
        );
        self.safety.import_report = Some(report);
    }
    fn recover(&mut self) {
        if self.importing {
            self.status = "Wait for media import before recovering a project.".into();
            return;
        }
        if self.autosave.in_flight {
            self.status = "Auto-save is finishing; try again shortly.".into();
            return;
        }
        let Some(path) = &self.path else {
            self.status = "Save a project before using recovery.".into();
            return;
        };
        match storage::load_recovery(path) {
            Ok(doc) => {
                self.commit();
                self.history.record(&self.doc);
                self.doc = doc;
                self.document_revision = self.document_revision.wrapping_add(1);
                self.dirty = self.doc != self.saved;
                self.page = self.page.min(self.doc.pages.len() - 1);
                self.canvas_scroll_to = Some(self.page);
                self.selected = None;
                self.selection.clear();
                self.asset = None;
                self.pending = None;
                self.setup_size = None;
                self.clear_project_caches();
                self.editing_text = None;
                self.text_transfer = None;
                self.flow_drag = None;
                self.crop = None;
                self.skip_track = true;
                self.status = "Recovered autosave. Save to keep this version.".into();
            }
            Err(error) => self.status = error,
        }
    }
    fn save(&mut self, choose: bool) -> bool {
        if self.autosave.in_flight {
            self.status = "Auto-save is finishing; try again shortly.".into();
            return false;
        }
        if choose && self.importing {
            self.status = "Wait for media import before copying the project.".into();
            return false;
        }
        self.commit();
        let dest = if choose || self.path.is_none() {
            rfd::FileDialog::new()
                .add_filter("Zine project", &["zine"])
                .set_file_name(self.project_filename())
                .save_file()
        } else {
            self.path.clone()
        };
        let Some(dest) = dest else { return false };
        let new_lock = if !self.safety.has_lock(&dest) {
            match storage::ProjectLock::acquire(&dest) {
                Ok(lock) => Some(lock),
                Err(error) => {
                    self.status = error;
                    return false;
                }
            }
        } else {
            None
        };
        let result = if let Some(source) = &self.path {
            if source != &dest {
                storage::copy_project(source, &dest, &self.doc)
            } else {
                storage::save_project(&dest, &self.doc)
            }
        } else {
            storage::save_project(&dest, &self.doc)
        };
        match result {
            Ok(()) => {
                let changed_path = self.path.as_ref() != Some(&dest);
                if let Ok(doc) = storage::load_project(&dest) {
                    self.doc = doc;
                    self.document_revision = self.document_revision.wrapping_add(1);
                }
                if changed_path {
                    self.element_clipboard = None;
                    self.history = History::default();
                    self.pending = None;
                    self.clear_project_caches();
                    self.editing_text = None;
                    self.text_transfer = None;
                    self.flow_drag = None;
                    self.crop = None;
                    self.skip_track = true;
                }
                self.safety.discard_current_document(self.path.as_deref());
                self.path = Some(dest);
                if let Some(lock) = new_lock {
                    self.safety.project_lock = Some(lock);
                }
                self.saved = self.doc.clone();
                self.dirty = false;
                self.safety.saved(self.path.as_deref());
                self.autosave.checkpoint = Instant::now();
                self.status = "Saved locally".into();
                true
            }
            Err(e) => {
                self.status = e;
                false
            }
        }
    }
    fn new_project(&mut self) {
        if self.autosave.in_flight {
            self.status = "Auto-save is finishing; try again shortly.".into();
            return;
        }
        if self.importing {
            self.status = "Wait for media import before creating another project.".into();
            return;
        }
        if self.doc != self.saved
            && rfd::MessageDialog::new()
                .set_title("Create a new project?")
                .set_description("Unsaved changes will be replaced. Save first to keep them.")
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                != rfd::MessageDialogResult::Ok
        {
            return;
        }
        self.abandon_current_document();
        self.element_clipboard = None;
        self.media = Default::default();
        self.doc = Document::default();
        self.saved = self.doc.clone();
        self.dirty = false;
        self.path = None;
        self.safety.project_lock = None;
        self.history = History::default();
        self.pending = None;
        self.skip_track = true;
        self.clear_project_caches();
        self.page = 0;
        self.canvas_scroll = egui::Vec2::ZERO;
        self.canvas_padding = egui::Vec2::ZERO;
        self.canvas_scroll_to = Some(0);
        self.navigator_page = None;
        self.selected = None;
        self.selection.clear();
        self.asset = None;
        self.editing_text = None;
        self.text_transfer = None;
        self.flow_drag = None;
        self.crop = None;
        self.setup_size = None;
        self.search.clear();
        self.folder.clear();
        self.unused = false;
        self.mode = Mode::Setup;
        self.status = "Choose your format, then start designing.".into();
    }
    fn open(&mut self) {
        if self.autosave.in_flight {
            self.status = "Auto-save is finishing; try again shortly.".into();
            return;
        }
        if self.importing {
            self.status = "Wait for media import before opening another project.".into();
            return;
        }
        if self.doc != self.saved
            && !rfd::MessageDialog::new()
                .set_title("Open another project?")
                .set_description("Unsaved changes will be replaced. Save first to keep them.")
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                .eq(&rfd::MessageDialogResult::Ok)
        {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Zine project", &["zine"])
            .pick_file()
        {
            let lock = if self.safety.has_lock(&p) {
                None
            } else {
                match storage::ProjectLock::acquire(&p) {
                    Ok(lock) => Some(lock),
                    Err(error) => {
                        self.status = error;
                        return;
                    }
                }
            };
            match storage::load_project(&p) {
                Ok(doc) => {
                    self.abandon_current_document();
                    self.element_clipboard = None;
                    self.media = Default::default();
                    self.doc = doc;
                    self.saved = self.doc.clone();
                    self.dirty = false;
                    self.path = Some(p);
                    if let Some(lock) = lock {
                        self.safety.project_lock = Some(lock);
                    }
                    self.safety.discover(self.path.as_deref());
                    self.history = History::default();
                    self.pending = None;
                    self.page = 0;
                    self.canvas_scroll = egui::Vec2::ZERO;
                    self.canvas_padding = egui::Vec2::ZERO;
                    self.canvas_scroll_to = Some(0);
                    self.navigator_page = None;
                    self.selected = None;
                    self.selection.clear();
                    self.asset = None;
                    self.clear_project_caches();
                    self.editing_text = None;
                    self.text_transfer = None;
                    self.flow_drag = None;
                    self.crop = None;
                    self.setup_size = None;
                    self.skip_track = true;
                    self.status =
                        "Project opened. Use Project → Recover autosave if needed.".into();
                }
                Err(e) => self.status = e,
            }
        }
    }
    fn import(&mut self, paths: Option<Vec<PathBuf>>) {
        self.start_media_import(match paths {
            Some(paths) => media_import::Input::Files(paths),
            None => media_import::Input::Dialog,
        });
    }
    fn request_export(&mut self) {
        self.preflight = Some(export::preflight(&self.doc, self.path.as_deref()));
    }
    fn export(&mut self) {
        if self.path.is_none() && !self.save(false) {
            return;
        }
        let Some(output) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(format!("{}.pdf", self.doc.title))
            .save_file()
        else {
            return;
        };
        let doc = self.doc.clone();
        let path = self.path.clone().unwrap();
        let cancel = zine::cancellation::CancellationToken::default();
        self.job_cancel = Some(cancel.clone());
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.status = "Exporting PDF from original media…".into();
        std::thread::spawn(move || {
            let result = export::export_pdf_with_progress(
                &doc,
                &path,
                &output,
                &cancel,
                |done, total| {
                    let _ = tx.send(Job::ExportProgress(done, total));
                },
            )
            .map(|_| {
                if doc.settings.print.mode == PrintColorMode::PdfX4 {
                    "PDF/X-4 exported; built-in checks passed. Independent certification pending."
                        .into()
                } else {
                    "PDF exported with the color settings chosen in Setup.".into()
                }
            });
            let _ = tx.send(Job::Export(result));
        });
    }
    pub(super) fn clear_project_caches(&mut self) {
        self.textures.clear();
        self.texture_used.clear();
        self.texture_clock = 0;
        self.thumbnails.clear();
        self.thumbnail_used.clear();
        self.thumbnail_clock = 0;
        self.previews.reset();
        self.layout_cache.clear();
        self.document_revision = self.document_revision.wrapping_add(1);
    }

    fn asset_path(&self, id: u64) -> Option<PathBuf> {
        let project = self.path.as_ref()?;
        let asset = self.doc.assets.iter().find(|a| a.id == id)?;
        Some(storage::asset_path(project, asset))
    }

    fn request_asset_preview(
        &mut self,
        id: u64,
        tier: previews::PreviewTier,
        priority: previews::PreviewPriority,
    ) {
        let Some(path) = self.asset_path(id) else {
            return;
        };
        self.previews.request(id, path, tier, priority);
    }

    fn touch_texture(&mut self, id: u64, tier: previews::PreviewTier) {
        match tier {
            previews::PreviewTier::Page => {
                self.texture_clock += 1;
                self.texture_used.insert(id, self.texture_clock);
            }
            previews::PreviewTier::Thumbnail => {
                self.thumbnail_clock += 1;
                self.thumbnail_used.insert(id, self.thumbnail_clock);
            }
        }
    }

    fn image_texture(
        &mut self,
        id: u64,
        tier: previews::PreviewTier,
        priority: previews::PreviewPriority,
    ) -> Option<egui::TextureHandle> {
        let existing = match tier {
            previews::PreviewTier::Page => self.textures.get(&id).cloned(),
            previews::PreviewTier::Thumbnail => self.thumbnails.get(&id).cloned(),
        };
        if let Some(texture) = existing {
            self.touch_texture(id, tier);
            return Some(texture);
        }
        self.request_asset_preview(id, tier, priority);
        None
    }

    fn texture(&mut self, _ctx: &egui::Context, id: u64) -> Option<egui::TextureHandle> {
        self.image_texture(
            id,
            previews::PreviewTier::Page,
            previews::PreviewPriority::Visible,
        )
    }

    fn thumbnail(&mut self, _ctx: &egui::Context, id: u64) -> Option<egui::TextureHandle> {
        self.image_texture(
            id,
            previews::PreviewTier::Thumbnail,
            previews::PreviewPriority::Visible,
        )
    }

    fn active_asset_ids(&self) -> HashSet<u64> {
        self.doc
            .spreads()
            .into_iter()
            .find(|s| s.contains(&self.page))
            .into_iter()
            .flatten()
            .flat_map(|p| self.doc.pages[p].objects.iter())
            .filter_map(|o| match o.kind {
                ObjectKind::Image { asset_id, .. } => Some(asset_id),
                _ => None,
            })
            .collect()
    }

    fn warm_previews(&mut self) {
        if self.path.is_none() {
            return;
        }
        let spreads = self.doc.spreads();
        let Some(active) = spreads.iter().position(|s| s.contains(&self.page)) else {
            return;
        };
        let mut targets = Vec::new();
        for (offset, priority) in [
            (0isize, previews::PreviewPriority::Visible),
            (-1, previews::PreviewPriority::Background),
            (1, previews::PreviewPriority::Background),
        ] {
            let index = active as isize + offset;
            let Some(spread) = usize::try_from(index)
                .ok()
                .and_then(|index| spreads.get(index))
            else {
                continue;
            };
            let mut seen = HashSet::new();
            let ids: Vec<u64> = spread
                .iter()
                .flat_map(|p| self.doc.pages[*p].objects.iter())
                .filter_map(|o| match o.kind {
                    ObjectKind::Image { asset_id, .. } => Some(asset_id),
                    _ => None,
                })
                .filter(|id| seen.insert(*id))
                .collect();
            targets.push((ids, priority));
        }
        // Visible artwork is requested first. Neighbouring spreads are only
        // prefetched at background priority so they never delay what is on screen.
        for (ids, priority) in targets {
            for id in ids.into_iter().take(32) {
                let cached = self.textures.contains_key(&id)
                    || self.asset_path(id).is_some_and(|path| {
                        self.previews.is_pending(&path, previews::PreviewTier::Page)
                    });
                if !cached {
                    self.request_asset_preview(id, previews::PreviewTier::Page, priority);
                }
            }
        }
    }

    fn evict_page_texture_if_needed(&mut self) {
        if self.textures.len() < 32 {
            return;
        }
        let protected = self.active_asset_ids();
        let evict = self
            .textures
            .keys()
            .filter(|id| !protected.contains(*id))
            .min_by_key(|id| self.texture_used.get(*id).copied().unwrap_or(0))
            .copied()
            .or_else(|| {
                self.textures
                    .keys()
                    .min_by_key(|id| self.texture_used.get(*id).copied().unwrap_or(0))
                    .copied()
            });
        if let Some(id) = evict {
            self.textures.remove(&id);
            self.texture_used.remove(&id);
        }
    }

    fn evict_thumbnail_if_needed(&mut self) {
        if self.thumbnails.len() < 256 {
            return;
        }
        let mut protected = self.active_asset_ids();
        if let Some(asset) = self.asset {
            protected.insert(asset);
        }
        let evict = self
            .thumbnails
            .keys()
            .filter(|id| !protected.contains(*id))
            .min_by_key(|id| self.thumbnail_used.get(*id).copied().unwrap_or(0))
            .copied()
            .or_else(|| {
                self.thumbnails
                    .keys()
                    .min_by_key(|id| self.thumbnail_used.get(*id).copied().unwrap_or(0))
                    .copied()
            });
        if let Some(id) = evict {
            self.thumbnails.remove(&id);
            self.thumbnail_used.remove(&id);
        }
    }

    fn drain_previews(&mut self, ctx: &egui::Context) {
        for result in self.previews.drain() {
            let current = self.asset_path(result.id);
            if current.as_ref() != Some(&result.path) {
                continue;
            }
            let Ok(image) = result.image else {
                continue;
            };
            match result.tier {
                previews::PreviewTier::Page => {
                    self.evict_page_texture_if_needed();
                    let texture = ctx.load_texture(
                        format!("asset-{}-page", result.id),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.textures.insert(result.id, texture);
                    self.touch_texture(result.id, previews::PreviewTier::Page);
                }
                previews::PreviewTier::Thumbnail => {
                    self.evict_thumbnail_if_needed();
                    let texture = ctx.load_texture(
                        format!("asset-{}-thumb", result.id),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.thumbnails.insert(result.id, texture);
                    self.touch_texture(result.id, previews::PreviewTier::Thumbnail);
                }
            }
        }
    }
    fn selected_image(&self) -> Option<(usize, Asset, ImageGeometry)> {
        let index = self.selected.and_then(|id| {
            self.doc.pages[self.page]
                .objects
                .iter()
                .position(|o| o.id == id)
        })?;
        let object = &self.doc.pages[self.page].objects[index];
        let ObjectKind::Image { asset_id, .. } = object.kind else {
            return None;
        };
        let asset = self.doc.assets.iter().find(|a| a.id == asset_id)?.clone();
        Some((
            index,
            asset.clone(),
            ImageGeometry::resolve(object, &asset)?,
        ))
    }
    fn start_crop(&mut self) {
        if self.selection_locked() || self.selected_ids().len() > 1 {
            return;
        }
        if self.selected_image().is_some() {
            self.commit();
            let id = self.selected.unwrap();
            let original = self.doc.pages[self.page]
                .objects
                .iter()
                .find(|o| o.id == id)
                .unwrap()
                .clone();
            self.crop = Some(CropSession {
                page: self.page,
                id,
                original,
            });
            self.tool = Tool::Crop;
            self.editing_text = None;
            self.text_transfer = None;
            self.flow_drag = None;
        }
    }
    fn finish_crop(&mut self, cancel: bool) {
        if let Some(session) = self.crop.take() {
            if cancel {
                if let Some(o) = self
                    .doc
                    .pages
                    .get_mut(session.page)
                    .and_then(|p| p.objects.iter_mut().find(|o| o.id == session.id))
                {
                    *o = session.original;
                }
            }
        }
        self.tool = Tool::Select;
    }
    fn place_image(&mut self, id: u64) {
        if self.selection_locked() {
            self.status = "Unlock the selected element before replacing it.".into();
            return;
        }
        self.navigator_page = None;
        let Some(asset) = self.doc.assets.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        let mut kind = ObjectKind::Image {
            asset_id: id,
            fit: ImageFit::Fill,
            crop_x: 0.5,
            crop_y: 0.5,
            transform: None,
            stroke: None,
            stroke_width: 0.3,
        };
        if let Some((index, _, mut geometry)) = self.selected_image() {
            if let ObjectKind::Image {
                stroke,
                stroke_width,
                ..
            } = self.doc.pages[self.page].objects[index].kind
            {
                if let ObjectKind::Image {
                    stroke: next_stroke,
                    stroke_width: next_width,
                    ..
                } = &mut kind
                {
                    *next_stroke = stroke;
                    *next_width = stroke_width;
                }
            }
            geometry.reset_fit(&asset, ImageFit::Fill);
            let object = &mut self.doc.pages[self.page].objects[index];
            object.kind = kind;
            geometry.write(object);
            return;
        }
        let oid = self.doc.id();
        let s = &self.doc.settings;
        // Fit the complete original inside the page margins. The frame itself
        // has the source aspect ratio, so placement never introduces a crop.
        let available_width = (s.width - s.margin_inside - s.margin_outside).max(1.);
        let available_height = (s.height - s.margin_top - s.margin_bottom).max(1.);
        let factor = (available_width / asset.width.max(1) as f32)
            .min(available_height / asset.height.max(1) as f32);
        self.doc.pages[self.page].objects.push(Object {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id: oid,
            x: if s.facing && self.page % 2 == 1 {
                s.margin_outside
            } else {
                s.margin_inside
            },
            y: s.margin_top,
            width: asset.width.max(1) as f32 * factor,
            height: asset.height.max(1) as f32 * factor,
            kind,
        });
        self.selected = Some(oid);
        self.mode = Mode::Edit;
        self.canvas_scroll_to = Some(self.page);
    }
    #[cfg(test)]
    fn add_object(&mut self, tool: Tool) {
        let id = self.doc.id();
        let kind = match tool {
            Tool::Text => ObjectKind::Text {
                text: String::new(),
                size: 14.,
                color: [35, 37, 39],
                font: Default::default(),
                alignment: Default::default(),
                next_frame: None,
                rotation: 0.,
                underline: false,
                box_style: Default::default(),
                runs: Vec::new(),
            },
            Tool::Rectangle => ObjectKind::Rectangle {
                color: [120, 150, 155],
                fill_enabled: true,
                stroke: None,
                stroke_width: 0.3,
                rotation: 0.,
            },
            _ => return,
        };
        self.doc.pages[self.page].objects.push(Object {
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            id,
            x: 15.,
            y: 18.,
            width: 100.,
            height: 35.,
            kind,
        });
        self.selected = Some(id);
        if tool == Tool::Text {
            self.begin_text_edit(self.page, id);
        }
    }
}
fn input_may_change_document(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.pointer.any_down()
            || i.events.iter().any(|event| {
                !matches!(
                    event,
                    egui::Event::PointerMoved(_)
                        | egui::Event::MouseMoved(_)
                        | egui::Event::MouseWheel { .. }
                        | egui::Event::PointerGone
                        | egui::Event::WindowFocused(_)
                        | egui::Event::Zoom(_)
                )
            })
    })
}

impl eframe::App for ZineApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        type_controls::clear_font_preview(ctx);
        self.skip_track = false;
        let edit_input = input_may_change_document(ctx);
        self.hovered_element = None;
        self.hovered_group = None;
        if self.mode != Mode::Edit {
            self.page_drag = None;
            self.page_press = None;
        }
        self.apply_text_transfer(ctx);
        self.refresh_gesture_lifetime(ctx);
        self.drain_previews(ctx);
        self.warm_previews();
        let mut before = if edit_input && self.pending.is_none() {
            Some(self.doc.clone())
        } else {
            None
        };
        self.update_color_picker(ctx);
        let job = match self.job.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(job)) => Some(job),
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.job = None;
                self.job_cancel = None;
                self.importing = false;
                self.autosave.in_flight = false;
                self.status = "Background operation stopped before completing.".into();
                None
            }
            _ => None,
        };
        if let Some(job) = job {
            if !matches!(job, Job::ImportProgress(..) | Job::ExportProgress(..)) {
                self.job = None;
                self.job_cancel = None;
            }
            match job {
                Job::AutoSave(path, document, result) => {
                    self.finish_auto_save(path, *document, result);
                }
                Job::ImportProgress(done, total) => {
                    self.status = format!("Importing photographs… {done} / {total}")
                }
                Job::ExportProgress(done, total) => {
                    self.status = format!("Exporting PDF… page {done} / {total}")
                }
                Job::Import(assets, fonts, report) => {
                    self.apply_import(assets, fonts, report);
                    self.document_revision = self.document_revision.wrapping_add(1);
                    before = if edit_input && self.pending.is_none() {
                        Some(self.doc.clone())
                    } else {
                        None
                    };
                    self.skip_track = false;
                }
                Job::Export(result) => {
                    self.status = match result {
                        Ok(message) => message,
                        Err(e) => e,
                    }
                }
            }
        }
        let shortcuts = ctx.input(|i| {
            (
                i.modifiers.command,
                i.key_pressed(egui::Key::S),
                i.key_pressed(egui::Key::O),
                i.key_pressed(egui::Key::Z),
                i.modifiers.shift,
                i.key_pressed(egui::Key::Delete),
            )
        });
        if shortcuts.0 {
            if shortcuts.1 {
                self.save(false);
            }
            if shortcuts.2 {
                self.open();
            }
            if shortcuts.3 && !ctx.wants_keyboard_input() {
                if shortcuts.4 {
                    self.redo();
                } else {
                    self.undo();
                }
            }
        }
        if shortcuts.5 && !ctx.wants_keyboard_input() {
            if self.mode == Mode::Media {
                self.delete_selected_assets();
            } else {
                self.delete_selection();
            }
        }
        self.nudge_selection_with_keys(ctx);
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            self.start_media_import(media_import::Input::Dropped(dropped));
        }
        self.element_shortcuts(ctx);
        let paste = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        if paste && !ctx.wants_keyboard_input() && self.editing_text.is_none() {
            if self.mode == Mode::Edit {
                self.paste_image_on_page();
            } else {
                self.paste_image();
            }
        }
        if !ctx.wants_keyboard_input() && self.crop.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.finish_crop(true);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.finish_crop(false);
            }
        }
        theme::sync_document_fonts(ctx, &self.doc);
        self.top(ctx);
        match self.mode {
            Mode::Setup => self.setup(ctx),
            Mode::Edit => self.editor(ctx),
            Mode::Media => self.library(ctx),
        }
        self.media_save_prompt(ctx);
        self.recovery_prompt(ctx);
        self.import_report_window(ctx);
        self.media_drag_preview(ctx);
        if let Some(warnings) = self.preflight.clone() {
            let mut open = true;
            egui::Window::new("Export PDF · review preflight").open(&mut open).collapsible(false).default_width(510.).show(ctx,|ui|{ui.label("Individual pages in reading order · trim and bleed boxes");ui.label(RichText::new("Output uses shaped Unicode text and embedded fonts. Choose fonts that cover your scripts. Choose RGB, CMYK or PDF/X-4 in Setup. PDF/X-4 runs built-in file checks; independent certification and soft proofing remain separate steps.").color(Color32::from_rgb(224,182,117)));ui.separator();egui::ScrollArea::vertical().max_height(240.).show(ui,|ui|{if warnings.is_empty(){ui.label("No missing images or low-resolution placements detected.");}for w in &warnings{ui.label(w);}});if ui.add_enabled(self.job.is_none(),egui::Button::new("Choose PDF location and export")).clicked(){self.pending_export=true;}});
            if !open {
                self.preflight = None;
            }
        }
        if self.pending_export {
            self.preflight = None;
            self.pending_export = false;
            self.export();
        }
        let first_snapshot = before.is_some();
        let baseline = before.or_else(|| self.pending.take());
        if let Some(baseline) = baseline {
            if !self.skip_track {
                if edit_input {
                    self.retain_locked_artwork(&baseline);
                }
                if first_snapshot {
                    self.finish_tracking(baseline);
                } else {
                    self.pending = Some(baseline);
                    if edit_input {
                        self.document_revision = self.document_revision.wrapping_add(1);
                    }
                }
            }
        }
        if !ctx.input(|i| i.pointer.any_down()) && !ctx.wants_keyboard_input() {
            self.commit();
        }
        self.maybe_auto_save(ctx, Instant::now());
        if self.last_recovery.elapsed() > Duration::from_secs(15) && self.dirty {
            if let Err(e) = self.write_recovery() {
                self.status = e;
            }
            self.last_recovery = Instant::now();
        }
        if self.job.is_some() || self.previews.has_pending() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.job_cancel.is_some() {
            if let Some(cancel) = &self.job_cancel {
                cancel.cancel();
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status =
                "Cancelling the current operation safely; close again when it finishes.".into();
        } else if ctx.input(|i| i.viewport().close_requested()) && self.autosave.in_flight {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "Auto-save is finishing; close again shortly.".into();
        } else if ctx.input(|i| i.viewport().close_requested()) && self.dirty {
            match rfd::MessageDialog::new()
                .set_title("Save before closing?")
                .set_description(
                    "Choose Yes to save, No to discard changes, or Cancel to keep editing.",
                )
                .set_buttons(rfd::MessageButtons::YesNoCancel)
                .show()
            {
                rfd::MessageDialogResult::Yes => {
                    if !self.save(false) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    }
                }
                rfd::MessageDialogResult::No => {
                    self.safety.discard_current_document(self.path.as_deref());
                }
                _ => ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose),
            }
        }
        if let Some(dir) = self.smoke_dir.clone() {
            if self.previews.has_pending() && self.last_recovery.elapsed() < Duration::from_secs(10)
            {
                self.smoke_frame = 0;
            }
            self.smoke_frame += 1;
            for event in ctx.input(|i| i.raw.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    let name = match self.smoke_step {
                        0 => "setup",
                        1 => "edit",
                        2 => "crop",
                        3 => "media",
                        4 => "text",
                        5 => "group",
                        6 => "text-flow",
                        _ => "page-background",
                    };
                    let _ = std::fs::create_dir_all(&dir);
                    let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    let _ = image::save_buffer(
                        dir.join(format!("{name}.png")),
                        &bytes,
                        image.size[0] as u32,
                        image.size[1] as u32,
                        image::ColorType::Rgba8,
                    );
                    match self.smoke_step {
                        0 => {
                            self.mode = Mode::Edit;
                            self.page = 3.min(self.doc.pages.len() - 1);
                            self.selected = self.doc.pages[self.page].objects.first().map(|o| o.id);
                            self.asset = self.doc.assets.first().map(|a| a.id);
                        }
                        1 => {
                            if self.doc.pages.len() > 4 {
                                if let Some(object) = self.doc.pages[4]
                                    .objects
                                    .iter()
                                    .find(|o| matches!(o.kind, ObjectKind::Image { .. }))
                                {
                                    self.page = 4;
                                    self.selected = Some(object.id);
                                }
                            }
                            self.start_crop();
                        }
                        2 => {
                            self.finish_crop(false);
                            self.mode = Mode::Media;
                        }
                        3 => {
                            let text = self.doc.pages.iter().enumerate().find_map(|(page, p)| {
                                p.objects
                                    .iter()
                                    .find(|o| matches!(o.kind, ObjectKind::Text { .. }))
                                    .map(|o| (page, o.id))
                            });
                            if let Some((page, id)) = text {
                                self.mode = Mode::Edit;
                                self.begin_text_edit(page, id);
                            }
                        }
                        4 => {
                            self.finish_text_edit();
                            if let Some((page, id)) =
                                self.doc.pages.iter().enumerate().find_map(|(page, p)| {
                                    p.objects
                                        .iter()
                                        .find(|o| o.group_id.is_some())
                                        .map(|o| (page, o.id))
                                })
                            {
                                self.select_object(page, id, false, false);
                            }
                        }
                        5 => {
                            if let Some((page, id)) =
                                self.doc.pages.iter().enumerate().find_map(|(page, p)| {
                                    p.objects
                                        .iter()
                                        .find_map(|o| match o.kind {
                                            ObjectKind::Text {
                                                next_frame: Some(id),
                                                ..
                                            } => Some(id),
                                            _ => None,
                                        })
                                        .and_then(|id| {
                                            self.doc.pages.iter().enumerate().find_map(
                                                |(target, p)| {
                                                    p.objects
                                                        .iter()
                                                        .any(|o| o.id == id)
                                                        .then_some((target, id))
                                                },
                                            )
                                        })
                                        .or_else(|| {
                                            p.objects
                                                .iter()
                                                .find(|o| matches!(o.kind, ObjectKind::Text { .. }))
                                                .map(|o| (page, o.id))
                                        })
                                })
                            {
                                self.select_object(page, id, false, false);
                            }
                        }
                        6 => {
                            self.finish_text_edit();
                            self.page = 0;
                            self.selected = None;
                            self.selection.clear();
                        }
                        _ => {
                            self.finish_text_edit();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    self.canvas_scroll_to = Some(self.page);
                    self.smoke_step += 1;
                    self.smoke_frame = 0;
                }
            }
            if self.smoke_frame == 3 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> ZineApp {
        ZineApp::new(&egui::Context::default())
    }

    #[test]
    fn frame_tracking_does_not_record_undo_or_destroy_redo() {
        let mut app = app();
        let initial = app.doc.clone();
        app.add_object(Tool::Text);
        app.finish_tracking(initial.clone());
        app.commit();
        let changed = app.doc.clone();
        assert!(app.history.can_undo());
        app.undo();
        app.finish_tracking(changed.clone());
        app.commit();
        assert_eq!(app.doc, initial);
        assert!(app.history.can_redo());
        app.skip_track = false;
        let before_redo = app.doc.clone();
        app.redo();
        app.finish_tracking(before_redo);
        app.commit();
        assert_eq!(app.doc, changed);
        assert!(!app.history.can_redo());
        assert!(app.history.can_undo());
    }

    #[test]
    fn background_import_merges_catalog_without_replacing_current_edits() {
        let mut app = app();
        let worker_next_id = app.doc.next_id;
        app.importing = true;
        app.doc.title = "Edited while import runs".into();
        app.doc.add_page();
        app.add_object(Tool::Rectangle);
        let pages = app.doc.pages.clone();
        let incoming = Asset {
            id: worker_next_id,
            name: "new.png".into(),
            path: format!("test.assets/originals/{worker_next_id}.png"),
            width: 400,
            height: 300,
            folder: String::new(),
            tags: vec![],
        };
        app.apply_import(vec![incoming], vec![], storage::ImportReport::default());
        assert!(!app.importing);
        assert_eq!(app.doc.title, "Edited while import runs");
        assert_eq!(app.doc.pages, pages);
        assert_ne!(app.doc.assets[0].id, worker_next_id);
        app.doc.validate().unwrap();
        app.undo();
        assert!(app.doc.assets.is_empty());
        assert_eq!(app.doc.pages, pages);
        assert_eq!(app.doc.title, "Edited while import runs");
    }

    #[test]
    fn recovery_clamps_page_and_can_be_undone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.zine");
        let mut app = app();
        let original = app.doc.clone();
        let mut recovered = original.clone();
        recovered.pages.truncate(1);
        recovered.title = "Recovered".into();
        storage::save_recovery(&path, &recovered).unwrap();
        app.path = Some(path);
        app.page = 23;
        app.selected = Some(999);
        app.recover();
        assert_eq!(app.page, 0);
        assert_eq!(app.selected, None);
        assert_eq!(app.doc, recovered);
        app.undo();
        assert_eq!(app.doc, original);
    }

    #[test]
    fn failed_initial_open_has_no_save_target_and_import_blocks_project_switch() {
        let dir = tempfile::tempdir().unwrap();
        let invalid = dir.path().join("invalid.zine");
        std::fs::write(&invalid, b"invalid json").unwrap();
        let (_, path, status) = ZineApp::initial_document(Some(invalid.clone()));
        assert!(path.is_none());
        assert!(status.contains("Invalid project"));
        assert_eq!(std::fs::read(invalid).unwrap(), b"invalid json");
        let mut app = app();
        app.importing = true;
        assert!(!app.save(true));
        app.open();
        assert!(app.path.is_none());
        assert!(app.status.contains("Wait for media import"));
    }
    #[test]
    fn new_images_preserve_source_proportions_and_show_all_four_corners() {
        let mut app = app();
        for (width, height) in [(6000, 4000), (4000, 6000), (1000, 1000), (8000, 1000)] {
            let id = app.doc.id();
            app.doc.assets.push(Asset {
                id,
                name: "Original".into(),
                path: format!("media/{id}.jpg"),
                width,
                height,
                folder: String::new(),
                tags: vec![],
            });
            app.selected = None;
            app.place_image(id);
            let object = app.doc.pages[app.page].objects.last().unwrap();
            assert!((object.width / object.height - width as f32 / height as f32).abs() < 0.0001);
            let s = &app.doc.settings;
            assert!(object.width <= s.width - s.margin_inside - s.margin_outside + 0.001);
            assert!(object.height <= s.height - s.margin_top - s.margin_bottom + 0.001);
            let geometry = ImageGeometry::resolve(object, app.doc.assets.last().unwrap()).unwrap();
            for (image, frame) in geometry
                .image_corners()
                .iter()
                .zip(geometry.frame_corners())
            {
                assert!((image[0] - frame[0]).abs() < 0.001);
                assert!((image[1] - frame[1]).abs() < 0.001);
            }
        }
    }

    #[test]
    fn undo_and_redo_keep_unchanged_asset_textures() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.doc.id();
        let texture = ctx.load_texture(
            "undo-cache-test",
            egui::ColorImage::new([2, 2], Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        app.textures.insert(id, texture);
        app.history.record(&app.doc);
        app.doc.title = "Changed".into();
        app.undo();
        assert!(app.textures.contains_key(&id));
        app.redo();
        assert!(app.textures.contains_key(&id));
    }

    #[test]
    fn replacement_preserves_rotated_crop_frame() {
        let mut app = app();
        let asset_id = app.doc.id();
        let next_id = app.doc.id();
        app.doc.assets = vec![
            Asset {
                id: asset_id,
                name: "one".into(),
                path: "media/1.png".into(),
                width: 1200,
                height: 800,
                folder: String::new(),
                tags: vec![],
            },
            Asset {
                id: next_id,
                name: "two".into(),
                path: "media/2.png".into(),
                width: 600,
                height: 1200,
                folder: String::new(),
                tags: vec![],
            },
        ];
        app.place_image(asset_id);
        let (index, _, mut g) = app.selected_image().unwrap();
        g.frame.rotation = 32.;
        g.write(&mut app.doc.pages[app.page].objects[index]);
        let frame = g.frame;
        app.place_image(next_id);
        let (_, asset, replaced) = app.selected_image().unwrap();
        assert_eq!(asset.id, next_id);
        assert_eq!(replaced.frame, frame);
        assert_eq!(app.doc.pages[app.page].objects.len(), 1);
    }
}
