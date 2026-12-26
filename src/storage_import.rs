//! Per-file media outcomes and cooperative cancellation preserve completed originals.
use super::{asset_dir, asset_path, atomic_write_with_check, checked_asset_path, parent};
use crate::cancellation::CancellationToken;
use crate::model::{Asset, Document};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    pub files: Vec<ImportOutcome>,
    pub cancelled: bool,
}
#[derive(Clone, Debug)]
pub struct ImportOutcome {
    pub path: PathBuf,
    pub status: ImportStatus,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportStatus {
    Imported,
    Skipped(String),
    Failed(String),
    Cancelled,
}
impl ImportReport {
    pub fn errors(&self) -> Vec<String> {
        self.files
            .iter()
            .filter_map(|file| {
                if let ImportStatus::Failed(error) = &file.status {
                    Some(format!("{}: {error}", file.path.display()))
                } else {
                    None
                }
            })
            .collect()
    }
    pub fn imported_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.status == ImportStatus::Imported)
            .count()
    }
    pub fn skipped_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| matches!(f.status, ImportStatus::Skipped(_)))
            .count()
    }
    pub fn failed_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| matches!(f.status, ImportStatus::Failed(_)))
            .count()
    }
}
pub fn import_assets(project_path: &Path, doc: &mut Document, paths: &[PathBuf]) -> Vec<String> {
    import_assets_with_progress(project_path, doc, paths, |_, _| {})
}
pub fn import_assets_with_progress(
    project_path: &Path,
    doc: &mut Document,
    paths: &[PathBuf],
    progress: impl FnMut(usize, usize),
) -> Vec<String> {
    import_assets_cancellable(
        project_path,
        doc,
        paths,
        progress,
        &CancellationToken::default(),
    )
    .errors()
}
pub fn import_assets_cancellable(
    project_path: &Path,
    doc: &mut Document,
    paths: &[PathBuf],
    mut progress: impl FnMut(usize, usize),
    cancellation: &CancellationToken,
) -> ImportReport {
    let mut report = ImportReport {
        cancelled: cancellation.is_cancelled(),
        ..Default::default()
    };
    let mut fingerprints = std::collections::HashMap::<PathBuf, u64>::new();
    for (index, source) in paths.iter().enumerate() {
        if cancellation.is_cancelled() {
            report.cancelled = true;
            report
                .files
                .extend(paths[index..].iter().cloned().map(|path| ImportOutcome {
                    path,
                    status: ImportStatus::Cancelled,
                }));
            break;
        }
        let result = (|| -> Result<ImportStatus, String> {
            cancellation.check()?;
            let (extension, width, height) = if crate::vector::is_svg(source) {
                let (width, height) = crate::vector::dimensions(source)?;
                ("svg", width, height)
            } else {
                let reader = image::ImageReader::open(source)
                    .map_err(|e| e.to_string())?
                    .with_guessed_format()
                    .map_err(|e| e.to_string())?;
                let extension = match reader.format().ok_or("Unrecognized image format")? {
                    image::ImageFormat::Png => "png",
                    image::ImageFormat::Jpeg => "jpg",
                    _ => return Err("Only JPEG, PNG, and SVG images are supported".into()),
                };
                let (width, height) = reader
                    .into_dimensions()
                    .map_err(|error| format!("Unreadable image: {error}"))?;
                (extension, width, height)
            };
            if width == 0 || height == 0 {
                return Err("Image dimensions must be positive".into());
            }
            let bytes = fs::read(source).map_err(|e| e.to_string())?;
            use std::hash::{Hash, Hasher};
            let fingerprint = |bytes: &[u8]| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                bytes.hash(&mut h);
                h.finish()
            };
            cancellation.check()?;
            let source_hash = fingerprint(&bytes);
            // Hash only same-size candidates, once per batch; confirm exact bytes on a match.
            if doc.assets.iter().any(|a| {
                let path = asset_path(project_path, a);
                if !fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
                    return false;
                }
                let old_hash = if let Some(hash) = fingerprints.get(&path) {
                    *hash
                } else {
                    let Ok(old) = fs::read(&path) else {
                        return false;
                    };
                    let hash = fingerprint(&old);
                    fingerprints.insert(path.clone(), hash);
                    hash
                };
                old_hash == source_hash && fs::read(path).is_ok_and(|old| old == bytes)
            }) {
                cancellation.check()?;
                return Ok(ImportStatus::Skipped("Already in this document".into()));
            }
            let id = doc.id();
            let mut relative = format!("{}/originals/{id}.{extension}", asset_dir(project_path));
            let mut destination = parent(project_path).join(&relative);
            let mut suffix = 0;
            while destination.exists() {
                suffix += 1;
                relative = format!(
                    "{}/originals/{id}-{suffix}.{extension}",
                    asset_dir(project_path)
                );
                destination = parent(project_path).join(&relative);
            }
            let asset = Asset {
                id,
                name: source
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path: relative,
                width,
                height,
                folder: String::new(),
                tags: Vec::new(),
            };
            checked_asset_path(project_path, &asset)?;
            cancellation.check()?;
            atomic_write_with_check(&destination, &bytes, || cancellation.check())?;
            fingerprints.insert(destination, source_hash);
            doc.assets.push(asset);
            Ok(ImportStatus::Imported)
        })();
        let status = match result {
            Ok(status) => status,
            Err(_) if cancellation.is_cancelled() => {
                report.cancelled = true;
                ImportStatus::Cancelled
            }
            Err(error) => ImportStatus::Failed(error),
        };
        report.files.push(ImportOutcome {
            path: source.clone(),
            status,
        });
        progress(index + 1, paths.len());
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    fn photo(path: &Path, color: u8) {
        image::RgbImage::from_pixel(5, 3, image::Rgb([color, 120, 25]))
            .save(path)
            .unwrap();
    }
    #[test]
    fn cancellation_keeps_finished_originals_and_reports_every_remaining_file() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("test.zine");
        let paths: Vec<_> = (0..3)
            .map(|i| temp.path().join(format!("{i}.png")))
            .collect();
        for (i, path) in paths.iter().enumerate() {
            photo(path, i as u8);
        }
        let mut doc = Document::default();
        let token = CancellationToken::default();
        let report = import_assets_cancellable(
            &project,
            &mut doc,
            &paths,
            |done, _| {
                if done == 1 {
                    token.cancel();
                }
            },
            &token,
        );
        assert!(report.cancelled);
        assert_eq!(report.files.len(), 3);
        assert_eq!(report.imported_count(), 1);
        assert_eq!(report.files[1].status, ImportStatus::Cancelled);
        assert_eq!(report.files[2].status, ImportStatus::Cancelled);
        assert_eq!(doc.assets.len(), 1);
        assert_eq!(
            fs::read(asset_path(&project, &doc.assets[0])).unwrap(),
            fs::read(&paths[0]).unwrap()
        );
        assert_eq!(
            fs::read_dir(parent(&project).join(format!("{}/originals", asset_dir(&project))))
                .unwrap()
                .count(),
            1
        );
    }
    #[test]
    fn report_distinguishes_imported_duplicate_and_failed_files() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("test.zine");
        let good = temp.path().join("good.png");
        let broken = temp.path().join("broken.png");
        photo(&good, 30);
        fs::write(&broken, b"not an image").unwrap();
        let mut doc = Document::default();
        let report = import_assets_cancellable(
            &project,
            &mut doc,
            &[good.clone(), good, broken],
            |_, _| {},
            &CancellationToken::default(),
        );
        assert!(!report.cancelled);
        assert_eq!(report.imported_count(), 1);
        assert_eq!(report.skipped_count(), 1);
        assert_eq!(report.failed_count(), 1);
        assert_eq!(report.errors().len(), 1);
        assert_eq!(doc.assets.len(), 1);
        assert_eq!(report.files[0].status, ImportStatus::Imported);
        assert!(matches!(report.files[1].status, ImportStatus::Skipped(_)));
        assert!(matches!(report.files[2].status, ImportStatus::Failed(_)));
    }
}
