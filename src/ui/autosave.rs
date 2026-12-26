use super::*;

const INTERVAL: Duration = Duration::from_secs(5 * 60);

pub(super) struct AutoSave {
    pub enabled: bool,
    pub checkpoint: Instant,
    pub in_flight: bool,
}

impl Default for AutoSave {
    fn default() -> Self {
        Self {
            enabled: false,
            checkpoint: Instant::now(),
            in_flight: false,
        }
    }
}

impl ZineApp {
    pub(super) fn maybe_auto_save(&mut self, ctx: &egui::Context, now: Instant) {
        if !self.autosave.enabled
            || self.autosave.in_flight
            || now.saturating_duration_since(self.autosave.checkpoint) < INTERVAL
            || self.doc == self.saved
            || self.job.is_some()
            || self.crop.is_some()
            || self.pending_media_import.is_some()
            || ctx.input(|i| i.pointer.any_down())
        {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if !self.safety.has_lock(&path) {
            match storage::ProjectLock::acquire(&path) {
                Ok(lock) => self.safety.project_lock = Some(lock),
                Err(error) => {
                    self.status = error;
                    self.autosave.checkpoint = now;
                    return;
                }
            }
        }
        let snapshot = self.doc.clone();
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.autosave.checkpoint = now;
        self.autosave.in_flight = true;
        self.status = "Auto-saving…".into();
        std::thread::spawn(move || {
            let result = storage::save_project(&path, &snapshot);
            let _ = tx.send(Job::AutoSave(path, Box::new(snapshot), result));
        });
    }

    pub(super) fn finish_auto_save(
        &mut self,
        path: PathBuf,
        snapshot: Document,
        result: Result<(), String>,
    ) {
        self.autosave.in_flight = false;
        match result {
            Ok(()) if self.path.as_ref() == Some(&path) => {
                // Edits made while the worker was saving must remain unsaved.
                self.dirty = self.doc != snapshot;
                if !self.dirty {
                    self.safety.saved(Some(&path));
                }
                self.saved = snapshot;
                self.status = "Auto-saved locally".into();
            }
            Ok(()) => {}
            Err(error) => self.status = format!("Auto-save failed: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_only_changed_named_projects_after_five_minutes_and_keeps_later_edits() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.path = None;
        app.autosave.enabled = true;
        let due = app.autosave.checkpoint + INTERVAL;
        app.doc.title = "Changed".into();
        app.maybe_auto_save(&ctx, due);
        assert!(app.job.is_none(), "never open a save dialog automatically");
        let dir = std::env::temp_dir().join(format!("zine-autosave-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        app.path = Some(dir.join("Test.zine"));
        app.maybe_auto_save(&ctx, due - Duration::from_secs(1));
        assert!(app.job.is_none());
        app.autosave.enabled = false;
        app.maybe_auto_save(&ctx, due);
        assert!(app.job.is_none());
        app.autosave.enabled = true;
        app.saved = app.doc.clone();
        app.maybe_auto_save(&ctx, due);
        assert!(app.job.is_none());
        app.doc.title = "Snapshot".into();
        app.maybe_auto_save(&ctx, due);
        assert!(app.autosave.in_flight);
        app.doc.title = "Newer edit".into();
        assert!(!app.save(false), "manual save must not race the worker");
        let job = app
            .job
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        let Job::AutoSave(path, snapshot, result) = job else {
            panic!("wrong job")
        };
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(storage::load_project(&path).unwrap().title, "Snapshot");
        app.finish_auto_save(path, *snapshot, result);
        assert_eq!(app.saved.title, "Snapshot");
        assert_eq!(app.doc.title, "Newer edit");
        assert!(!app.autosave.in_flight);
        app.maybe_auto_save(&ctx, due + Duration::from_secs(1));
        assert!(app.job.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_auto_save_keeps_dirty_state() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let saved = app.saved.clone();
        app.doc.title = "Dirty".into();
        app.autosave.in_flight = true;
        app.finish_auto_save(
            PathBuf::from("unused.zine"),
            app.doc.clone(),
            Err("Read-only location".into()),
        );
        assert_eq!(app.saved, saved);
        assert!(!app.autosave.in_flight);
        assert!(app.status.contains("Read-only location"));
    }
}
