//! Editor leases and discoverable recovery snapshots. Lock files remain in
//! place after closing: unlinking a held lock could let another process lock a
//! different inode under the same name. The OS lease, not stale PID text, wins.
use super::{
    atomic_write, checked_asset_path, decode_project, load_project, parent, recovery_path,
};
use crate::model::Document;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug)]
pub struct ProjectLock {
    file: fs::File,
    path: PathBuf,
}
#[derive(Serialize, Deserialize)]
struct Owner {
    process: u32,
    computer: String,
    user: String,
    started: String,
}
fn normalized(path: &Path) -> Result<PathBuf, String> {
    if let Ok(path) = path.canonicalize() {
        return Ok(path);
    }
    let name = path.file_name().ok_or("A project lock needs a filename.")?;
    Ok(parent(path)
        .canonicalize()
        .map_err(|e| format!("Cannot locate project folder: {e}"))?
        .join(name))
}
fn lock_path(path: &Path) -> PathBuf {
    parent(path).join(format!(
        ".{}.lock",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}
fn owner_path(lock: &Path) -> PathBuf {
    lock.with_file_name(format!(
        "{}.owner.json",
        lock.file_name().unwrap_or_default().to_string_lossy()
    ))
}
fn validate_lock_file(path: &Path, file: &fs::File) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|e| format!("Cannot inspect project lock: {e}"))?;
    if !metadata.file_type().is_file() {
        return Err("The project lock path is not a regular file. It was left untouched.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata().map_err(|e| e.to_string())?;
        if metadata.dev() != opened.dev() || metadata.ino() != opened.ino() || opened.nlink() != 1 {
            return Err("The project lock file changed or has additional hard links. It was left untouched.".into());
        }
    }
    #[cfg(not(unix))]
    {
        let _ = file;
    }
    Ok(())
}
impl ProjectLock {
    pub fn acquire(path: &Path) -> Result<Self, String> {
        fs::create_dir_all(parent(path))
            .map_err(|e| format!("Cannot create project folder: {e}"))?;
        let path = normalized(path)?;
        let lock = lock_path(&path);
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&lock).map_err(|e| {
            format!(
                "Cannot protect {} against concurrent editing: {e}",
                path.display()
            )
        })?;
        validate_lock_file(&lock, &file)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                // Windows exclusive byte-range locks can prevent reading the
                // lease file itself. A separate atomically published owner
                // record remains readable while the OS lease is held.
                let mut bytes = fs::read(owner_path(&lock)).unwrap_or_default();
                if bytes.is_empty() {
                    let _ = file.read_to_end(&mut bytes);
                }
                let detail = serde_json::from_slice::<Owner>(&bytes)
                    .map(|owner| {
                        format!(
                            "{} on {} (process {}, started {})",
                            owner.user, owner.computer, owner.process, owner.started
                        )
                    })
                    .unwrap_or_else(|_| "another running Zine editor".into());
                return Err(format!("{} is already being edited by {detail}. Close that editor before opening this project. Lock information: {}", path.display(), lock.display()));
            }
            Err(fs::TryLockError::Error(error)) => {
                return Err(format!("Cannot lock {}: {error}", path.display()))
            }
        }
        let owner = Owner {
            process: std::process::id(),
            computer: std::env::var("HOSTNAME")
                .or_else(|_| std::env::var("COMPUTERNAME"))
                .unwrap_or_else(|_| "this computer".into()),
            user: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "a user".into()),
            started: chrono::Utc::now().to_rfc3339(),
        };
        let bytes = serde_json::to_vec_pretty(&owner).map_err(|e| e.to_string())?;
        file.set_len(0)
            .and_then(|_| file.rewind())
            .and_then(|_| file.write_all(&bytes))
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("Cannot record project lock owner: {e}"))?;
        atomic_write(&owner_path(&lock), &bytes)?;
        Ok(Self { file, path })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn matches(&self, path: &Path) -> bool {
        normalized(path).is_ok_and(|path| path == self.path)
    }
}
impl Drop for ProjectLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
fn project_is_locked(path: &Path) -> Result<bool, String> {
    let path = normalized(path)?;
    let file = match fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path(&path))
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("Cannot check recovery session lease: {error}")),
    };
    validate_lock_file(&lock_path(&path), &file)?;
    match file.try_lock() {
        Ok(()) => Ok(false), // Closing this handle releases the probe lease.
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => {
            Err(format!("Cannot check recovery session lease: {error}"))
        }
    }
}
#[derive(Clone, Debug)]
pub struct RecoveryCandidate {
    pub recovery_path: PathBuf,
    pub project_path: Option<PathBuf>,
    pub title: String,
    pub modified: Option<SystemTime>,
    pub session_id: Option<String>,
    /// A valid recovery is offered even if the original project is damaged.
    pub warning: Option<String>,
}
fn valid_session(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
pub fn session_project_path(directory: &Path, id: &str) -> Result<PathBuf, String> {
    if !valid_session(id) {
        return Err("Invalid recovery session identifier.".into());
    }
    Ok(directory.join(format!("{id}.zine")))
}
fn session_recovery_path(directory: &Path, id: &str) -> Result<PathBuf, String> {
    session_project_path(directory, id)?;
    Ok(directory.join(format!("{id}.recovery.json")))
}
pub fn save_session_recovery(
    directory: &Path,
    id: &str,
    document: &Document,
) -> Result<PathBuf, String> {
    document.validate()?;
    if !document.assets.is_empty() {
        return Err("Save this project to a named file before recovering managed media.".into());
    }
    let path = session_recovery_path(directory, id)?;
    atomic_write(
        &path,
        &serde_json::to_vec_pretty(document).map_err(|e| e.to_string())?,
    )?;
    Ok(path)
}
pub fn discover_recoveries(
    projects: &[PathBuf],
    session_directory: &Path,
) -> Vec<RecoveryCandidate> {
    discover_recoveries_with_diagnostics(projects, session_directory).0
}
pub fn discover_recoveries_with_diagnostics(
    projects: &[PathBuf],
    session_directory: &Path,
) -> (Vec<RecoveryCandidate>, Vec<String>) {
    let mut candidates = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for project in projects {
        let recovery = recovery_path(project);
        if !seen.insert(recovery.clone()) || !recovery.exists() {
            continue;
        }
        let result = (|| {
            let document = decode_project(&fs::read(&recovery).map_err(|e| e.to_string())?)?;
            for asset in &document.assets {
                checked_asset_path(project, asset)?;
            }
            let modified = fs::metadata(&recovery)
                .and_then(|metadata| metadata.modified())
                .ok();
            let original = load_project(project);
            let warning = match &original {
                Ok(original) if original == &document => return Ok(None),
                Ok(_) => {
                    let saved = fs::metadata(project).and_then(|metadata| metadata.modified()).ok();
                    if saved.zip(modified).is_some_and(|(saved, recovery)| saved > recovery) { return Ok(None); }
                    None
                }
                Err(error) => Some(format!("The saved project could not be opened: {error}. Its recovery remains available.")),
            };
            Ok::<_, String>(Some(RecoveryCandidate {
                recovery_path: recovery.clone(),
                project_path: Some(project.clone()),
                title: document.title,
                modified,
                session_id: None,
                warning,
            }))
        })();
        match result {
            Ok(Some(candidate)) => candidates.push(candidate),
            Ok(None) => {}
            Err(error) => warnings.push(format!(
                "Recovery {} was left untouched: {error}",
                recovery.display()
            )),
        }
    }
    if let Ok(entries) = fs::read_dir(session_directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(id) = name.strip_suffix(".recovery.json") else {
                continue;
            };
            let result = (|| {
                let session = session_project_path(session_directory, id)?;
                if project_is_locked(&session)? {
                    return Ok(None);
                }
                let document = decode_project(&fs::read(&path).map_err(|e| e.to_string())?)?;
                if !document.assets.is_empty() {
                    return Err(
                        "Untitled recovery contains media without a named project location.".into(),
                    );
                }
                Ok::<_, String>(Some(RecoveryCandidate {
                    recovery_path: path.clone(),
                    project_path: None,
                    title: document.title,
                    modified: entry
                        .metadata()
                        .and_then(|metadata| metadata.modified())
                        .ok(),
                    session_id: Some(id.into()),
                    warning: None,
                }))
            })();
            match result {
                Ok(Some(candidate)) => candidates.push(candidate),
                Ok(None) => {}
                Err(error) => warnings.push(format!(
                    "Recovery {} was left untouched: {error}",
                    path.display()
                )),
            }
        }
    }
    candidates.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then(a.recovery_path.cmp(&b.recovery_path))
    });
    (candidates, warnings)
}
pub fn load_recovery_candidate(candidate: &RecoveryCandidate) -> Result<Document, String> {
    let document = decode_project(
        &fs::read(&candidate.recovery_path).map_err(|e| format!("Cannot open recovery: {e}"))?,
    )?;
    if let Some(project) = &candidate.project_path {
        for asset in &document.assets {
            checked_asset_path(project, asset)?;
        }
    } else if !document.assets.is_empty() {
        return Err("Untitled recovery contains media without a named project location.".into());
    }
    Ok(document)
}
pub fn remove_recovery_candidate(candidate: &RecoveryCandidate) -> Result<(), String> {
    fs::remove_file(&candidate.recovery_path)
        .map_err(|e| format!("Cannot remove recovery: {e}"))?;
    super::sync_directory(parent(&candidate.recovery_path))
        .map_err(|e| format!("Cannot confirm recovery removal: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn set_modified(path: &Path, time: u64) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(time))
            .unwrap();
    }
    #[test]
    fn concurrent_editor_lease_has_owner_diagnostics_and_releases_without_unlinking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        let lease = ProjectLock::acquire(&path).unwrap();
        let canonical = normalized(&path).unwrap();
        assert!(lease.matches(&path));
        assert_eq!(lease.path(), canonical);
        let error = ProjectLock::acquire(&path).unwrap_err();
        assert!(error.contains("already being edited"));
        assert!(error.contains(&std::process::id().to_string()));
        assert!(error.contains("Lock information"));
        assert!(project_is_locked(&path).unwrap());
        drop(lease);
        assert!(lock_path(&path).exists());
        assert!(!project_is_locked(&path).unwrap());
        // Stale owner text is not a stale lease and cannot block reopening.
        let reopened = ProjectLock::acquire(&path).unwrap();
        drop(reopened);
    }
    #[test]
    fn startup_discovery_offers_changed_named_recovery_and_preserves_damaged_original_diagnostics()
    {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("named.zine");
        let mut document = Document::default();
        super::super::save_project(&project, &document).unwrap();
        document.title = "Recovered edits".into();
        super::super::save_recovery(&project, &document).unwrap();
        set_modified(&project, 100);
        set_modified(&recovery_path(&project), 200);
        let (candidates, warnings) = discover_recoveries_with_diagnostics(
            std::slice::from_ref(&project),
            &dir.path().join("sessions"),
        );
        assert!(warnings.is_empty());
        assert_eq!(candidates.len(), 1);
        assert_eq!(load_recovery_candidate(&candidates[0]).unwrap(), document);
        assert_eq!(load_project(&project).unwrap().title, "untitled");
        // A later explicit save makes the old snapshot stale.
        set_modified(&project, 300);
        assert!(
            discover_recoveries(std::slice::from_ref(&project), &dir.path().join("sessions"))
                .is_empty()
        );
        fs::write(&project, b"damaged original").unwrap();
        let candidates =
            discover_recoveries(std::slice::from_ref(&project), &dir.path().join("sessions"));
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0]
            .warning
            .as_ref()
            .unwrap()
            .contains("could not be opened"));
        assert_eq!(fs::read(&project).unwrap(), b"damaged original");
        remove_recovery_candidate(&candidates[0]).unwrap();
        assert!(!recovery_path(&project).exists());
        assert_eq!(fs::read(project).unwrap(), b"damaged original");
    }
    #[test]
    fn equal_saved_snapshot_is_ignored_even_if_its_recovery_timestamp_is_newer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("same.zine");
        super::super::save_project(&path, &Document::default()).unwrap();
        super::super::save_recovery(&path, &Document::default()).unwrap();
        set_modified(&path, 100);
        set_modified(&recovery_path(&path), 200);
        assert!(discover_recoveries(&[path], dir.path()).is_empty());
    }
    #[test]
    fn untitled_recovery_ignores_live_sessions_and_leaves_invalid_snapshots_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let document = Document {
            title: "Unsaved notes".into(),
            ..Document::default()
        };
        let path = save_session_recovery(dir.path(), "crashed-session", &document).unwrap();
        let active = session_project_path(dir.path(), "active-session").unwrap();
        let lease = ProjectLock::acquire(&active).unwrap();
        save_session_recovery(dir.path(), "active-session", &Document::default()).unwrap();
        let invalid = dir.path().join("invalid.recovery.json");
        fs::write(&invalid, b"truncated").unwrap();
        let (candidates, warnings) = discover_recoveries_with_diagnostics(&[], dir.path());
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].session_id.as_deref(), Some("crashed-session"));
        assert_eq!(candidates[0].project_path, None);
        assert_eq!(load_recovery_candidate(&candidates[0]).unwrap(), document);
        assert_eq!(candidates[0].recovery_path, path);
        assert_eq!(warnings.len(), 1);
        assert_eq!(fs::read(&invalid).unwrap(), b"truncated");
        drop(lease);
        assert_eq!(discover_recoveries(&[], dir.path()).len(), 2);
        assert!(save_session_recovery(dir.path(), "../escape", &document).is_err());
        assert!(!dir
            .path()
            .parent()
            .unwrap()
            .join("escape.recovery.json")
            .exists());
    }
    #[cfg(unix)]
    #[test]
    fn a_lockfile_symlink_or_hardlink_cannot_truncate_an_existing_project() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("book.zine");
        super::super::save_project(&project, &Document::default()).unwrap();
        let bytes = fs::read(&project).unwrap();
        let lock = lock_path(&project);
        std::os::unix::fs::symlink(&project, &lock).unwrap();
        assert!(ProjectLock::acquire(&project).is_err());
        assert_eq!(fs::read(&project).unwrap(), bytes);
        fs::remove_file(&lock).unwrap();
        fs::hard_link(&project, &lock).unwrap();
        assert!(ProjectLock::acquire(&project).is_err());
        assert_eq!(fs::read(project).unwrap(), bytes);
    }
    #[cfg(unix)]
    #[test]
    fn project_symlink_alias_uses_the_same_lease() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.zine");
        super::super::save_project(&path, &Document::default()).unwrap();
        let alias = dir.path().join("alias.zine");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let lease = ProjectLock::acquire(&path).unwrap();
        assert!(lease.matches(&alias));
        assert!(ProjectLock::acquire(&alias).is_err());
    }
}
