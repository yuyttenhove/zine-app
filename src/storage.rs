//! Portable JSON projects and managed originals. External originals are never changed.
use crate::model::{validate_media_path, Asset, Document};
#[path = "storage_import.rs"]
mod imports;
#[path = "storage_safety.rs"]
mod safety;
pub use imports::{
    import_assets, import_assets_cancellable, import_assets_with_progress, ImportOutcome,
    ImportReport, ImportStatus,
};
pub use safety::{
    discover_recoveries, discover_recoveries_with_diagnostics, load_recovery_candidate,
    remove_recovery_candidate, save_session_recovery, session_project_path, ProjectLock,
    RecoveryCandidate,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
fn asset_dir(path: &Path) -> String {
    format!(
        "{}.assets",
        path.file_stem().unwrap_or_default().to_string_lossy()
    )
}
fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomicStage {
    Opened,
    PartialWrite,
    Flushed,
    BeforeRename,
    BeforeDirectorySync,
}
#[cfg(test)]
thread_local! {
    static WRITE_FAILURE: std::cell::Cell<Option<(AtomicStage, usize, std::io::ErrorKind)>> = const { std::cell::Cell::new(None) };
}
fn write_checkpoint(stage: AtomicStage) -> std::io::Result<()> {
    #[cfg(test)]
    return WRITE_FAILURE.with(|failure| {
        if let Some((wanted, skip, kind)) = failure.get() {
            if wanted == stage {
                if skip == 0 {
                    failure.set(None);
                    return Err(std::io::Error::from(kind));
                }
                failure.set(Some((wanted, skip - 1, kind)));
            }
        }
        Ok(())
    });
    #[cfg(not(test))]
    {
        let _ = stage;
        Ok(())
    }
}
fn sync_directory(path: &Path) -> std::io::Result<()> {
    // Unix directory fsync makes the rename durable across power failure.
    // Windows' ordinary directory handles do not offer the same portable flush;
    // the file itself is still flushed before its replace operation.
    #[cfg(unix)]
    {
        fs::File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write_with_check(path, bytes, || Ok(()))
}
/// Durably replace small application metadata using the project writer's
/// checked, flushed temporary-file publication and failure cleanup.
pub fn write_metadata_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write(path, bytes)
}
fn atomic_write_with_check(
    path: &Path,
    bytes: &[u8],
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    check()?;
    fs::create_dir_all(parent(path)).map_err(|e| e.to_string())?;
    let tmp = parent(path).join(format!(".zine-{}-{}.tmp", std::process::id(), stamp()));
    let result = (|| -> Result<(), String> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        write_checkpoint(AtomicStage::Opened).map_err(|e| e.to_string())?;
        let halfway = bytes.len() / 2;
        f.write_all(&bytes[..halfway]).map_err(|e| e.to_string())?;
        write_checkpoint(AtomicStage::PartialWrite).map_err(|e| e.to_string())?;
        f.write_all(&bytes[halfway..]).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        write_checkpoint(AtomicStage::Flushed).map_err(|e| e.to_string())?;
        check()?;
        // Close before replacement: Windows cannot rename an open temporary file.
        drop(f);
        write_checkpoint(AtomicStage::BeforeRename).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        write_checkpoint(AtomicStage::BeforeDirectorySync).map_err(|e| {
            format!("File was written, but directory durability could not be confirmed: {e}")
        })?;
        sync_directory(parent(path)).map_err(|e| {
            format!("File was written, but directory durability could not be confirmed: {e}")
        })?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("Could not save {}: {e}", path.display()))
}
/// Decode the only historical schema actually shipped. Schema 1's added fields
/// have serde defaults; explicitly dispatch before decoding so newer projects
/// never get interpreted as the current schema or silently lose new fields.
pub fn decode_project(bytes: &[u8]) -> Result<Document, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid project: {e}"))?;
    let version = value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or("Invalid project: missing or invalid schema_version")?;
    if version != crate::model::SCHEMA_VERSION as u64 {
        return Err(format!("Unsupported project version {version}"));
    }
    let doc: Document = serde_json::from_value(value)
        .map_err(|e| format!("Invalid schema {version} project: {e}"))?;
    doc.validate()?;
    Ok(doc)
}
pub fn save_project(path: &Path, doc: &Document) -> Result<(), String> {
    doc.validate()?;
    let bytes = serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?;
    // Only overwrite the known-good backup with a project that passes validation.
    if let Ok(previous) = fs::read(path) {
        if serde_json::from_slice::<serde_json::Value>(&previous)
            .ok()
            .and_then(|value| {
                value
                    .get("schema_version")
                    .and_then(serde_json::Value::as_u64)
            })
            .is_some_and(|version| version > crate::model::SCHEMA_VERSION as u64)
        {
            return Err("This project was written by a newer Zine version; save to a new filename to preserve it.".into());
        }
        if decode_project(&previous).is_ok() {
            atomic_write(&path.with_extension("zine.bak"), &previous)?;
        }
    }
    atomic_write(path, &bytes)
}
pub fn load_project(path: &Path) -> Result<Document, String> {
    let bytes = fs::read(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    let doc = decode_project(&bytes)?;
    for asset in &doc.assets {
        checked_asset_path(path, asset)?;
    }
    Ok(doc)
}
/// Invalid paths resolve to an inert missing location. Validated projects always take the normal branch.
pub fn asset_path(project_path: &Path, asset: &Asset) -> PathBuf {
    checked_asset_path(project_path, asset)
        .unwrap_or_else(|_| parent(project_path).join(".zine-invalid-asset"))
}
fn checked_asset_path(project_path: &Path, asset: &Asset) -> Result<PathBuf, String> {
    validate_media_path(&asset.path)?;
    let base = parent(project_path);
    let path = base.join(&asset.path);
    // Missing files remain loadable so the UI can report them. Existing symlinks may not escape the project.
    if let Ok(canonical_base) = base.canonicalize() {
        let mut ancestor = path.as_path();
        loop {
            if let Ok(canonical) = ancestor.canonicalize() {
                if !canonical.starts_with(&canonical_base) {
                    return Err("Media path escapes project through a symbolic link".into());
                }
                break;
            }
            match ancestor.parent() {
                Some(p) if p != ancestor => ancestor = p,
                _ => break,
            }
        }
    }
    Ok(path)
}
pub fn copy_project(source: &Path, dest: &Path, doc: &Document) -> Result<(), String> {
    doc.validate()?;
    if dest.exists() {
        return Err(
            "Choose a new project filename; copying cannot replace an existing project".into(),
        );
    }
    fs::create_dir_all(parent(dest)).map_err(|e| e.to_string())?;
    let mut created = Vec::new();
    let mut expected = None;
    let result = (|| {
        let mut copied = doc.clone();
        for asset in &mut copied.assets {
            let original = checked_asset_path(source, asset)?;
            let extension = Path::new(&asset.path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("img");
            let relative = format!("{}/originals/{}.{}", asset_dir(dest), asset.id, extension);
            let destination_asset = Asset {
                path: relative.clone(),
                ..asset.clone()
            };
            let destination = checked_asset_path(dest, &destination_asset)?;
            if destination.exists() {
                return Err(format!(
                    "Copy destination asset already exists: {}",
                    destination.display()
                ));
            }
            let bytes = fs::read(&original)
                .map_err(|e| format!("Cannot copy {}: {e}", original.display()))?;
            // Record the reserved target before writing so even a post-rename
            // directory flush failure cleans up this incomplete project copy.
            created.push(destination.clone());
            atomic_write(&destination, &bytes)?;
            asset.path = relative;
        }
        expected = Some(copied.clone());
        save_project(dest, &copied)
    })();
    if result.is_err() {
        // A final directory-sync failure can happen after publication. This
        // destination did not exist on entry; remove only our matching project.
        if expected
            .as_ref()
            .is_some_and(|expected| load_project(dest).is_ok_and(|written| &written == expected))
        {
            let _ = fs::remove_file(dest);
        }
        for path in created {
            let _ = fs::remove_file(path);
        }
        let managed = parent(dest).join(asset_dir(dest));
        let _ = fs::remove_dir(managed.join("originals"));
        let _ = fs::remove_dir(managed);
    }
    result
}
pub fn recovery_path(project_path: &Path) -> PathBuf {
    parent(project_path).join(".zine-recovery").join(format!(
        "{}.recovery.json",
        project_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    ))
}
pub fn save_recovery(project_path: &Path, doc: &Document) -> Result<(), String> {
    doc.validate()?;
    atomic_write(
        &recovery_path(project_path),
        &serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?,
    )
}
pub fn load_recovery(project_path: &Path) -> Result<Document, String> {
    // Resolve the recovered catalog relative to the original project, not the recovery folder.
    let doc = decode_project(&fs::read(recovery_path(project_path)).map_err(|e| e.to_string())?)?;
    for asset in &doc.assets {
        checked_asset_path(project_path, asset)?;
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fail_write(stage: AtomicStage, skip: usize, kind: std::io::ErrorKind) {
        WRITE_FAILURE.with(|failure| failure.set(Some((stage, skip, kind))));
    }
    fn assert_no_temporary_files(directory: &Path) {
        for entry in fs::read_dir(directory).unwrap().flatten() {
            if entry.path().is_dir() {
                assert_no_temporary_files(&entry.path());
            } else {
                assert!(
                    !entry.file_name().to_string_lossy().starts_with(".zine-"),
                    "orphan temporary file: {}",
                    entry.path().display()
                );
            }
        }
    }
    #[test]
    fn schema_one_defaults_migrate_explicitly_and_newer_projects_are_preserved() {
        let mut old = serde_json::to_value(Document::default()).unwrap();
        old.as_object_mut().unwrap().remove("fonts");
        old.as_object_mut().unwrap().remove("folders");
        let decoded = decode_project(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(decoded.schema_version, 1);
        assert!(decoded.fonts.is_empty());
        assert_eq!(decoded, Document::default());
        for version in [0, 2, u32::MAX as u64] {
            old["schema_version"] = version.into();
            // Dispatch the schema before attempting to interpret its body.
            old["pages"] = serde_json::Value::Bool(false);
            assert!(decode_project(&serde_json::to_vec(&old).unwrap())
                .unwrap_err()
                .contains("Unsupported project version"));
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("future.zine");
        let future = serde_json::to_vec(&old).unwrap();
        fs::write(&path, &future).unwrap();
        assert!(save_project(&path, &Document::default())
            .unwrap_err()
            .contains("newer Zine"));
        assert_eq!(fs::read(path).unwrap(), future);
    }
    #[test]
    fn legacy_schema_one_text_defaults_are_resaved_without_losing_its_content() {
        let mut old = serde_json::to_value(Document::default()).unwrap();
        old.as_object_mut().unwrap().remove("fonts");
        old.as_object_mut().unwrap().remove("folders");
        old["settings"].as_object_mut().unwrap().remove("print");
        old["pages"][0]
            .as_object_mut()
            .unwrap()
            .remove("background");
        old["pages"][0]["objects"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id":11,"x":10.0,"y":15.0,"width":80.0,"height":20.0,
                "kind":{"Text":{"text":"Legacy café","size":12.0,"color":[20,20,20]}}
            }));
        old["next_id"] = 12.into();
        let decoded = decode_project(&serde_json::to_vec(&old).unwrap()).unwrap();
        let crate::model::ObjectKind::Text {
            text,
            font,
            alignment,
            next_frame,
            rotation,
            underline,
            runs,
            box_style,
            ..
        } = &decoded.pages[0].objects[0].kind
        else {
            panic!()
        };
        assert_eq!(text, "Legacy café");
        assert_eq!(*font, crate::model::TextFont::Mono);
        assert_eq!(*alignment, crate::model::TextAlign::Left);
        assert_eq!(*next_frame, None);
        assert_eq!(*rotation, 0.);
        assert!(!underline && runs.is_empty());
        assert_eq!(*box_style, crate::model::TextBoxStyle::default());
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("migrated.zine");
        save_project(&path, &decoded).unwrap();
        assert_eq!(load_project(&path).unwrap(), decoded);
    }
    #[test]
    fn atomic_failures_preserve_complete_previous_file_and_clean_temporary_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        save_project(&path, &Document::default()).unwrap();
        let previous = fs::read(&path).unwrap();
        for (stage, kind) in [
            (AtomicStage::Opened, std::io::ErrorKind::PermissionDenied),
            (AtomicStage::PartialWrite, std::io::ErrorKind::StorageFull),
            (AtomicStage::Flushed, std::io::ErrorKind::Interrupted),
            (
                AtomicStage::BeforeRename,
                std::io::ErrorKind::PermissionDenied,
            ),
        ] {
            fail_write(stage, 0, kind);
            assert!(atomic_write(&path, b"partial replacement").is_err());
            assert_eq!(fs::read(&path).unwrap(), previous);
            load_project(&path).unwrap();
            assert_no_temporary_files(dir.path());
        }
        fail_write(
            AtomicStage::BeforeDirectorySync,
            0,
            std::io::ErrorKind::Other,
        );
        let replacement = Document {
            title: "Committed before directory flush failed".into(),
            ..Document::default()
        };
        let result = atomic_write(&path, &serde_json::to_vec(&replacement).unwrap());
        assert!(result.unwrap_err().contains("File was written"));
        assert_eq!(load_project(&path).unwrap(), replacement);
        assert_no_temporary_files(dir.path());
    }
    #[test]
    fn cancellation_after_flush_cannot_replace_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        save_project(&path, &Document::default()).unwrap();
        let calls = std::cell::Cell::new(0);
        let result = atomic_write_with_check(&path, b"uncommitted", || {
            calls.set(calls.get() + 1);
            if calls.get() > 1 {
                Err("Cancelled".into())
            } else {
                Ok(())
            }
        });
        assert!(result.unwrap_err().contains("Cancelled"));
        assert_eq!(load_project(&path).unwrap(), Document::default());
        assert_no_temporary_files(dir.path());
    }
    #[test]
    fn failed_backup_and_project_publish_keep_valid_saved_and_backup_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        let mut document = Document::default();
        save_project(&path, &document).unwrap();
        document.title = "Second".into();
        save_project(&path, &document).unwrap();
        document.title = "Uncommitted third".into();
        // The backup succeeds, but the following project file fills the disk.
        fail_write(
            AtomicStage::PartialWrite,
            1,
            std::io::ErrorKind::StorageFull,
        );
        assert!(save_project(&path, &document).is_err());
        assert_eq!(load_project(&path).unwrap().title, "Second");
        assert_eq!(
            load_project(&path.with_extension("zine.bak"))
                .unwrap()
                .title,
            "Second"
        );
        assert_no_temporary_files(dir.path());
    }
    #[test]
    fn failed_asset_copy_rolls_back_only_new_files_and_preserves_source_and_neighbours() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.zine");
        let mut document = Document::default();
        for (index, color) in [[20, 40, 60], [80, 100, 120]].into_iter().enumerate() {
            let path = dir.path().join(format!("photo-{index}.png"));
            image::RgbImage::from_pixel(8, 6, image::Rgb(color))
                .save(&path)
                .unwrap();
            assert!(import_assets(&source, &mut document, &[path]).is_empty());
        }
        save_project(&source, &document).unwrap();
        let dest = dir.path().join("copies/book.zine");
        fs::create_dir_all(parent(&dest).join("book.assets")).unwrap();
        let neighbour = parent(&dest).join("book.assets/keep.txt");
        fs::write(&neighbour, b"unrelated").unwrap();
        fail_write(
            AtomicStage::PartialWrite,
            1,
            std::io::ErrorKind::StorageFull,
        );
        assert!(copy_project(&source, &dest, &document).is_err());
        assert!(!dest.exists());
        assert!(!parent(&dest).join("book.assets/originals").exists());
        assert_eq!(fs::read(neighbour).unwrap(), b"unrelated");
        assert_eq!(load_project(&source).unwrap(), document);
        for asset in &document.assets {
            assert!(image::open(asset_path(&source, asset)).is_ok());
        }
        assert_no_temporary_files(dir.path());
    }
    #[test]
    fn backup_and_recovery_do_not_overwrite_explicit_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        let mut doc = Document::default();
        save_project(&path, &doc).unwrap();
        doc.title = "Second".into();
        save_project(&path, &doc).unwrap();
        assert_eq!(
            load_project(&path.with_extension("zine.bak"))
                .unwrap()
                .title,
            "untitled"
        );
        doc.title = "Recovered".into();
        save_recovery(&path, &doc).unwrap();
        assert_eq!(load_project(&path).unwrap().title, "Second");
        assert_eq!(load_recovery(&path).unwrap(), doc);
    }
    #[test]
    fn import_partial_success_dedup_and_portable_copy() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("source.png");
        image::RgbImage::from_pixel(8, 6, image::Rgb([20, 30, 40]))
            .save(&photo)
            .unwrap();
        let source = dir.path().join("original/book.zine");
        let mut doc = Document::default();
        assert_eq!(
            import_assets(
                &source,
                &mut doc,
                &[photo.clone(), dir.path().join("missing.png")]
            )
            .len(),
            1
        );
        assert!(import_assets(&source, &mut doc, std::slice::from_ref(&photo)).is_empty());
        assert_eq!(doc.assets.len(), 1);
        save_project(&source, &doc).unwrap();
        let dest = dir.path().join("copied/new-name.zine");
        copy_project(&source, &dest, &doc).unwrap();
        fs::remove_file(photo).unwrap();
        fs::remove_dir_all(parent(&source)).unwrap();
        let copied = load_project(&dest).unwrap();
        assert_eq!(
            image::open(asset_path(&dest, &copied.assets[0]))
                .unwrap()
                .width(),
            8
        );
        assert!(copy_project(&dest, &dest, &copied).is_err());
    }
    #[test]
    fn invalid_save_preserves_previous_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        let mut doc = Document::default();
        save_project(&path, &doc).unwrap();
        doc.pages.clear();
        assert!(save_project(&path, &doc).is_err());
        assert_eq!(load_project(&path).unwrap().pages.len(), 10);
    }
    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(external.path(), dir.path().join("escape")).unwrap();
        let asset = Asset {
            id: 25,
            name: "x".into(),
            path: "escape/nonexistent.png".into(),
            width: 1,
            height: 1,
            folder: String::new(),
            tags: Vec::new(),
        };
        assert!(checked_asset_path(&dir.path().join("book.zine"), &asset).is_err());
    }
}
