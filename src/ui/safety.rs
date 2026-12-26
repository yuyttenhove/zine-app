//! Recovery choices and leases belong to the editing session, never the document.
use super::*;
use std::path::Path;

pub(super) struct SafetyState {
    pub project_lock: Option<storage::ProjectLock>,
    _session_lock: Option<storage::ProjectLock>,
    recovered_lock: Option<storage::ProjectLock>,
    root: Option<PathBuf>,
    session_id: String,
    session_recovery: Option<PathBuf>,
    recovered_source: Option<storage::RecoveryCandidate>,
    recoveries: Vec<storage::RecoveryCandidate>,
    pub import_report: Option<storage::ImportReport>,
    pub show_import_report: bool,
}

fn configuration_root() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let root = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let root = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    root.map(|root| root.join("zine"))
}

impl SafetyState {
    pub fn new(smoke: bool) -> Self {
        let root = if smoke || cfg!(test) {
            None
        } else {
            configuration_root()
        };
        Self::at(root)
    }
    fn at(root: Option<PathBuf>) -> Self {
        let mut random = [0; 16];
        let _ = getrandom::fill(&mut random);
        let session_id = format!(
            "{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            u128::from_le_bytes(random)
        );
        let session_lock = root.as_ref().and_then(|root| {
            let sessions = root.join("sessions");
            std::fs::create_dir_all(&sessions).ok()?;
            storage::ProjectLock::acquire(&sessions.join(format!("{session_id}.zine"))).ok()
        });
        Self {
            project_lock: None,
            _session_lock: session_lock,
            recovered_lock: None,
            root,
            session_id,
            session_recovery: None,
            recovered_source: None,
            recoveries: Vec::new(),
            import_report: None,
            show_import_report: false,
        }
    }
    pub fn has_lock(&self, path: &Path) -> bool {
        self.project_lock
            .as_ref()
            .is_some_and(|lock| lock.matches(path))
    }
    fn recent(&self) -> Vec<PathBuf> {
        self.root
            .as_ref()
            .and_then(|root| {
                let path = root.join("recent-projects.json");
                if std::fs::metadata(&path).ok()?.len() > 256 * 1024 {
                    return None;
                }
                serde_json::from_slice::<Vec<PathBuf>>(&std::fs::read(path).ok()?).ok()
            })
            .unwrap_or_default()
            .into_iter()
            .take(32)
            .collect()
    }
    fn remember(&self, path: &Path) {
        let Some(root) = &self.root else { return };
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut recent = self.recent();
        recent.retain(|p| p != &path);
        recent.insert(0, path);
        recent.truncate(32);
        if let Ok(bytes) = serde_json::to_vec(&recent) {
            if let Err(error) =
                storage::write_metadata_atomic(&root.join("recent-projects.json"), &bytes)
            {
                eprintln!("Could not remember project for recovery discovery: {error}");
            }
        }
    }
    pub fn discover(&mut self, project: Option<&Path>) {
        let Some(root) = &self.root else { return };
        let mut recent = self.recent();
        if let Some(path) = project {
            recent.insert(0, path.to_path_buf());
            self.remember(path);
        }
        let (recoveries, diagnostics) =
            storage::discover_recoveries_with_diagnostics(&recent, &root.join("sessions"));
        self.recoveries = recoveries;
        for warning in diagnostics {
            eprintln!("{warning}");
        }
    }
    pub fn discard_current_session(&mut self) {
        if let Some(path) = self.session_recovery.take() {
            let _ = std::fs::remove_file(path);
        }
        if let Some(candidate) = self.recovered_source.take() {
            let _ = storage::remove_recovery_candidate(&candidate);
        }
        self.recovered_lock = None;
    }
    pub fn discard_current_document(&mut self, project: Option<&Path>) {
        self.discard_current_session();
        if let Some(path) = project.filter(|p| self.has_lock(p)) {
            let _ = std::fs::remove_file(storage::recovery_path(path));
        }
    }
    pub fn saved(&mut self, project: Option<&Path>) {
        self.discard_current_session();
        if let Some(path) = project {
            self.remember(path);
            let _ = std::fs::remove_file(storage::recovery_path(path));
        }
    }
}

impl ZineApp {
    pub(super) fn abandon_current_document(&mut self) {
        if self.doc != self.saved {
            self.safety.discard_current_document(self.path.as_deref());
        } else {
            // A recovery deferred with Later is independent of the clean saved
            // version being browsed. Opening another file must retain it.
            self.safety.discard_current_session();
        }
        self.safety.import_report = None;
    }
    pub(super) fn write_recovery(&mut self) -> Result<(), String> {
        if let Some(path) = &self.path {
            if !self.safety.has_lock(path) {
                self.safety.project_lock = Some(storage::ProjectLock::acquire(path)?);
            }
            storage::save_recovery(path, &self.doc)
        } else if let Some(root) = &self.safety.root {
            if self.safety._session_lock.is_none() {
                return Err("Session recovery unavailable: the recovery folder is not writable. Save the project in another location.".into());
            }
            self.safety.session_recovery = Some(storage::save_session_recovery(
                &root.join("sessions"),
                &self.safety.session_id,
                &self.doc,
            )?);
            Ok(())
        } else {
            Ok(())
        }
    }
    fn restore_candidate(&mut self, candidate: storage::RecoveryCandidate) -> Result<(), String> {
        if self.importing || self.autosave.in_flight {
            return Err("Wait for the current import or save before recovering a project.".into());
        }
        let session_lock = if let Some(id) = &candidate.session_id {
            let directory = candidate
                .recovery_path
                .parent()
                .ok_or("Missing recovery folder")?;
            Some(storage::ProjectLock::acquire(
                &storage::session_project_path(directory, id)?,
            )?)
        } else {
            None
        };
        let lock = if let Some(path) = &candidate.project_path {
            if self.safety.has_lock(path) {
                None
            } else {
                Some(storage::ProjectLock::acquire(path)?)
            }
        } else {
            None
        };
        let doc = storage::load_recovery_candidate(&candidate)?;
        let saved = candidate
            .project_path
            .as_deref()
            .and_then(|p| storage::load_project(p).ok())
            .unwrap_or_default();
        self.doc = doc;
        self.saved = saved;
        self.dirty = self.doc != self.saved;
        self.path = candidate.project_path.clone();
        if self.path.is_none() {
            self.safety.project_lock = None;
        }
        if let Some(lock) = lock {
            self.safety.project_lock = Some(lock);
        }
        self.safety.recovered_lock = session_lock;
        self.safety.recovered_source = Some(candidate);
        self.history = History::default();
        self.pending = None;
        self.editing_text = None;
        self.text_transfer = None;
        self.flow_drag = None;
        self.crop = None;
        self.selection.clear();
        self.selected = None;
        self.asset = None;
        self.element_clipboard = None;
        self.setup_size = None;
        self.clear_project_caches();
        self.page = 0;
        self.canvas_scroll_to = Some(0);
        self.navigator_page = None;
        self.skip_track = true;
        self.status = "Recovered changes. Review and Save to keep them; the saved project has not been replaced.".into();
        Ok(())
    }
    pub(super) fn recovery_prompt(&mut self, ctx: &egui::Context) {
        let Some(candidate) = self.safety.recoveries.first().cloned() else {
            return;
        };
        let response = egui::Modal::new(egui::Id::new("startup-recovery")).show(ctx, |ui| {
            ui.set_max_width(470.);
            ui.heading("Recover unfinished work?");
            ui.strong(&candidate.title);
            if let Some(path) = &candidate.project_path { ui.label(path.display().to_string()); }
            else { ui.label("Unsaved project from an earlier session"); }
            if let Some(warning) = &candidate.warning { ui.colored_label(Color32::from_rgb(224,182,117), warning); }
            if let Some(time) = candidate.modified {
                let date: chrono::DateTime<chrono::Local> = time.into();
                ui.label(format!("Recovery saved {}", date.format("%Y-%m-%d %H:%M")));
            }
            ui.label("Recover opens these changes for review. Your saved project stays untouched until you Save. Later keeps the recovery for the next launch; Discard deletes only this recovery.");
            ui.add_space(12.);
            ui.horizontal(|ui| (
                ui.button("Recover changes").clicked(),
                ui.button("Later").clicked(),
                ui.button("Discard recovery").clicked(),
            )).inner
        });
        if response.inner.0 {
            match self.restore_candidate(candidate) {
                Ok(()) => {
                    self.safety.recoveries.clear();
                }
                Err(error) => {
                    self.status = error;
                    self.safety.recoveries.remove(0);
                }
            }
        } else if response.inner.1 || response.should_close() {
            self.safety.recoveries.remove(0);
        } else if response.inner.2 {
            let lease = if let Some(project) = &candidate.project_path {
                if self.safety.has_lock(project) {
                    Ok(None)
                } else {
                    storage::ProjectLock::acquire(project).map(Some)
                }
            } else if let Some(id) = &candidate.session_id {
                candidate
                    .recovery_path
                    .parent()
                    .ok_or_else(|| "Missing recovery folder".to_string())
                    .and_then(|directory| storage::session_project_path(directory, id))
                    .and_then(|path| storage::ProjectLock::acquire(&path))
                    .map(Some)
            } else {
                Ok(None)
            };
            match lease {
                Ok(_lease) => {
                    if let Err(error) = storage::remove_recovery_candidate(&candidate) {
                        self.status = error;
                    }
                }
                Err(error) => self.status = error,
            }
            self.safety.recoveries.remove(0);
        }
    }
    pub(super) fn import_report_window(&mut self, ctx: &egui::Context) {
        if !self.safety.show_import_report {
            return;
        }
        let Some(report) = &self.safety.import_report else {
            return;
        };
        egui::Window::new("Media import results")
            .open(&mut self.safety.show_import_report)
            .default_width(520.)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(380.)
                    .show(ui, |ui| {
                        for file in &report.files {
                            use storage::ImportStatus;
                            let status = match &file.status {
                                ImportStatus::Imported => "Imported".to_string(),
                                ImportStatus::Skipped(reason) => format!("Skipped: {reason}"),
                                ImportStatus::Failed(reason) => format!("Failed: {reason}"),
                                ImportStatus::Cancelled => {
                                    "Cancelled; source unchanged".to_string()
                                }
                            };
                            ui.label(file.path.display().to_string());
                            ui.label(egui::RichText::new(status).color(MUTED));
                            ui.separator();
                        }
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lock_conflicts_do_not_replace_recovered_document_and_untitled_recovery_is_local() {
        let root = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.safety = SafetyState::at(Some(root.path().join("config")));
        app.doc.title = "Untitled edits".into();
        app.write_recovery().unwrap();
        let session = app.safety.session_recovery.clone().unwrap();
        assert!(session.is_file());
        assert!(app.path.is_none());
        let project = root.path().join("Other.zine");
        storage::save_project(&project, &Document::default()).unwrap();
        storage::save_recovery(&project, &app.doc).unwrap();
        let owner = storage::ProjectLock::acquire(&project).unwrap();
        let candidates = storage::discover_recoveries(
            std::slice::from_ref(&project),
            &root.path().join("empty"),
        );
        // Discovery may omit active projects. Test restoration itself also checks the lease.
        let candidate = storage::RecoveryCandidate {
            recovery_path: storage::recovery_path(&project),
            project_path: Some(project.clone()),
            title: "Other".into(),
            modified: None,
            session_id: None,
            warning: None,
        };
        let original = app.doc.clone();
        assert!(app.restore_candidate(candidate.clone()).is_err());
        assert_eq!(app.doc, original);
        drop(owner);
        app.restore_candidate(candidate).unwrap();
        assert_eq!(app.doc.title, "Untitled edits");
        assert_eq!(
            storage::load_project(&project).unwrap(),
            Document::default()
        );
        assert!(app.doc != app.saved);
        drop(candidates);
        app.safety.discard_current_session();
        assert!(!session.exists());
    }
}
