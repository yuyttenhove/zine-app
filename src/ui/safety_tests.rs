//! Regression tests for editor-side write leases and cancelled import results.
use super::*;

#[test]
fn conflicting_owner_blocks_manual_save_auto_save_and_recovery_before_replacing_target() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Owned.zine");
    let old = Document::default();
    storage::save_project(&path, &old).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let owner = storage::ProjectLock::acquire(&path).unwrap();
    let ctx = egui::Context::default();
    let mut app = ZineApp::new(&ctx);
    app.doc = old.clone();
    app.saved = old.clone();
    app.path = Some(path.clone());
    app.doc.title = "Must not replace another editor's project".into();
    assert!(!app.save(false));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(app.saved, old);
    assert!(app.safety.project_lock.is_none());
    app.autosave.enabled = true;
    let due = app.autosave.checkpoint + Duration::from_secs(300);
    app.maybe_auto_save(&ctx, due);
    assert!(app.job.is_none());
    assert!(!app.autosave.in_flight);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(app.write_recovery().is_err());
    assert!(!storage::recovery_path(&path).exists());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    drop(owner);
    assert!(app.save(false));
    assert_eq!(storage::load_project(&path).unwrap().title, app.doc.title);
    assert!(
        storage::ProjectLock::acquire(&path).is_err(),
        "successful save retains its lease"
    );
}

#[test]
fn cancelled_import_merges_successful_originals_preserves_edits_and_explains_each_file() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Working.zine");
    let inputs: Vec<_> = (0..3)
        .map(|i| root.path().join(format!("Photo {i}.png")))
        .collect();
    for (i, input) in inputs.iter().enumerate() {
        image::RgbImage::from_pixel(6, 4, image::Rgb([i as u8, 35, 90]))
            .save(input)
            .unwrap();
    }
    let ctx = egui::Context::default();
    let mut app = ZineApp::new(&ctx);
    app.path = Some(path.clone());
    let mut worker = app.doc.clone();
    let cancel = zine::cancellation::CancellationToken::default();
    let report = storage::import_assets_cancellable(
        &path,
        &mut worker,
        &inputs,
        |done, _| {
            if done == 1 {
                cancel.cancel();
            }
        },
        &cancel,
    );
    app.importing = true;
    app.doc.title = "Edits made while the worker was importing".into();
    app.apply_import(worker.assets, vec![], report);
    assert!(!app.importing);
    assert_eq!(app.doc.title, "Edits made while the worker was importing");
    assert_eq!(app.doc.assets.len(), 1);
    assert!(storage::asset_path(&path, &app.doc.assets[0]).exists());
    assert!(app.status.contains("1 imported"));
    assert!(app.status.contains("cancelled"));
    let report = app.safety.import_report.as_ref().unwrap();
    assert!(report.cancelled);
    assert_eq!(report.files.len(), 3);
    assert_eq!(report.files[0].status, storage::ImportStatus::Imported);
    assert!(report.files[1..]
        .iter()
        .all(|f| f.status == storage::ImportStatus::Cancelled));
    app.safety.show_import_report = true;
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900., 700.),
        )),
        ..Default::default()
    };
    let _ = ctx.run(input(), |ctx| app.import_report_window(ctx));
    let output = ctx.run(input(), |ctx| app.import_report_window(ctx));
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| {
            if let egui::Shape::Text(t) = &s.shape {
                Some(t.galley.text())
            } else {
                None
            }
        })
        .collect();
    assert!(
        labels.iter().any(|label| label.contains("Imported")),
        "{labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|label| label.contains("Cancelled; source unchanged")),
        "{labels:?}"
    );
    assert!(inputs.iter().all(|input| input.exists()));
}

#[test]
fn autosave_removes_obsolete_recovery_only_when_no_later_edits_need_it() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Snapshot.zine");
    let ctx = egui::Context::default();
    let mut app = ZineApp::new(&ctx);
    app.path = Some(path.clone());
    app.safety.project_lock = Some(storage::ProjectLock::acquire(&path).unwrap());
    app.doc.title = "Worker snapshot".into();
    let snapshot = app.doc.clone();
    storage::save_project(&path, &snapshot).unwrap();
    app.doc.title = "Newer edit made while saving".into();
    storage::save_recovery(&path, &app.doc).unwrap();
    app.finish_auto_save(path.clone(), snapshot.clone(), Ok(()));
    assert_eq!(app.saved, snapshot);
    assert_ne!(app.doc, app.saved);
    assert_eq!(
        storage::load_recovery(&path).unwrap(),
        app.doc,
        "completing an older snapshot must preserve recovery for newer edits"
    );
    let latest = app.doc.clone();
    storage::save_project(&path, &latest).unwrap();
    app.finish_auto_save(path.clone(), latest, Ok(()));
    assert_eq!(app.doc, app.saved);
    assert!(
        !storage::recovery_path(&path).exists(),
        "a completely saved document must not offer obsolete changes next launch"
    );
}

#[test]
fn discarding_named_changes_deletes_only_recovery_owned_by_current_lease() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Discard.zine");
    let original = Document {
        title: "Saved contents stay intact".into(),
        ..Default::default()
    };
    storage::save_project(&path, &original).unwrap();
    let mut changed = original.clone();
    changed.title = "Discard this edit".into();
    storage::save_recovery(&path, &changed).unwrap();
    let ctx = egui::Context::default();
    let mut app = ZineApp::new(&ctx);
    app.safety.discard_current_document(Some(&path));
    assert!(
        storage::recovery_path(&path).exists(),
        "cannot discard another owner's recovery"
    );
    app.safety.project_lock = Some(storage::ProjectLock::acquire(&path).unwrap());
    app.safety.discard_current_document(Some(&path));
    assert!(!storage::recovery_path(&path).exists());
    assert_eq!(storage::load_project(&path).unwrap(), original);
}
