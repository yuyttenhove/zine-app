//! Native media ingress. Dialogs, clipboard reads, encoding, and disk work stay off the UI thread.
use super::*;

pub(super) enum Input {
    Dialog,
    FontsDialog,
    Files(Vec<PathBuf>),
    Dropped(Vec<egui::DroppedFile>),
    Clipboard,
    ClipboardOnPage,
}

fn font_only_input(input: &Input) -> bool {
    match input {
        Input::FontsDialog => true,
        Input::Files(paths) => {
            !paths.is_empty() && paths.iter().all(|path| zine::fonts::is_font_file(path))
        }
        Input::Dropped(files) => {
            !files.is_empty()
                && files.iter().all(|file| {
                    file.path.as_deref().is_some_and(zine::fonts::is_font_file)
                        || file.path.is_none()
                            && zine::fonts::is_font_file(std::path::Path::new(&file.name))
                })
        }
        _ => false,
    }
}

impl ZineApp {
    pub(super) fn paste_image(&mut self) {
        self.start_media_import(Input::Clipboard);
    }
    pub(super) fn paste_image_on_page(&mut self) {
        self.start_media_import(Input::ClipboardOnPage);
    }
    pub(super) fn media_save_prompt(&mut self, ctx: &egui::Context) {
        if self.pending_media_import.is_none() {
            return;
        }
        let response=egui::Modal::new(egui::Id::new("save-before-media")).show(ctx,|ui| {
            ui.set_max_width(360.);
            ui.heading("Save before importing media");
            ui.label("Save your project first so Zine can store imported media alongside it. The next window lets you choose the project filename and location.");
            ui.add_space(12.);
            ui.horizontal(|ui| (ui.button("Save project…").clicked(),ui.button("Cancel").clicked())).inner
        });
        if response.inner.1 || response.should_close() {
            self.pending_media_import = None;
        } else if response.inner.0 && self.save(false) {
            if let Some(input) = self.pending_media_import.take() {
                self.start_media_import(input);
            }
        }
    }
    pub(super) fn start_media_import(&mut self, input: Input) {
        if self.job.is_some() {
            self.status = "Please wait for the current import or export to finish.".into();
            return;
        }
        if self.path.is_none() && !font_only_input(&input) {
            self.pending_media_import = Some(input);
            self.status = "Save the project before importing media.".into();
            return;
        }
        if let Some(project_path) = self.path.as_ref() {
            if !self.safety.has_lock(project_path) {
                match storage::ProjectLock::acquire(project_path) {
                    Ok(lock) => self.safety.project_lock = Some(lock),
                    Err(error) => {
                        self.status = error;
                        return;
                    }
                }
            }
        }
        self.pending_paste_page = if matches!(input, Input::ClipboardOnPage) {
            self.doc.pages.get(self.page).map(|page| page.id)
        } else {
            None
        };
        self.commit();
        let project = self.path.clone();
        let import_folder = self.folder.clone();
        let mut doc = self.doc.clone();
        let original_ids: HashSet<_> = doc.assets.iter().map(|a| a.id).collect();
        let original_fonts: HashSet<_> = doc.fonts.iter().map(|font| font.id).collect();
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.importing = true;
        let cancellation = zine::cancellation::CancellationToken::default();
        self.job_cancel = Some(cancellation.clone());
        self.status = match input {
            Input::Dialog => "Choose media to import…",
            Input::FontsDialog => "Choose fonts to add…",
            Input::Clipboard | Input::ClipboardOnPage => "Reading image from clipboard…",
            _ => "Importing originals into project…",
        }
        .into();
        std::thread::spawn(move || {
            let staging = std::env::temp_dir().join(format!(
                "zine-media-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            let result = (|| -> Result<Vec<PathBuf>, String> {
                cancellation.check()?;
                match input {
                    Input::Files(paths) => Ok(paths),
                    Input::Dialog | Input::FontsDialog => {
                        let fonts_only = matches!(input, Input::FontsDialog);
                        let preferences = import_preferences_path();
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(directory) =
                            preferences.as_deref().and_then(read_import_directory)
                        {
                            dialog = dialog.set_directory(directory);
                        }
                        let dialog = if fonts_only {
                            dialog.add_filter(
                                "Fonts",
                                &["ttf", "otf", "ttc", "otc", "TTF", "OTF", "TTC", "OTC"],
                            )
                        } else {
                            dialog.add_filter(
                                "Images and fonts",
                                &[
                                    "jpg", "jpeg", "png", "svg", "SVG", "Svg", "JPG", "JPEG",
                                    "PNG", "Jpg", "Jpeg", "Png", "ttf", "otf", "ttc", "otc", "TTF",
                                    "OTF", "TTC", "OTC",
                                ],
                            )
                        };
                        let paths = dialog.add_filter("All files", &["*"]).pick_files();
                        if paths.is_none() {
                            cancellation.cancel();
                        }
                        let paths = paths.unwrap_or_default();
                        if let (Some(preferences), Some(directory)) =
                            (preferences, paths.first().and_then(|p| p.parent()))
                        {
                            // Remember a confirmed selection, never a cancelled dialog
                            // or temporary clipboard/drop staging directory.
                            if let Err(error) = write_import_directory(&preferences, directory) {
                                eprintln!("Could not remember media import location: {error}");
                            }
                        }
                        Ok(paths)
                    }
                    Input::Dropped(files) => {
                        let mut paths = Vec::new();
                        for (index, file) in files.into_iter().enumerate() {
                            cancellation.check()?;
                            if let Some(path) = file.path {
                                paths.push(path);
                            } else if let Some(bytes) = file.bytes {
                                std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
                                let name = std::path::Path::new(&file.name)
                                    .file_name()
                                    .filter(|v| !v.is_empty())
                                    .map(|v| v.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| format!("Dropped image {index}.png"));
                                let path = staging.join(format!("{index}-{name}"));
                                std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
                                paths.push(path);
                            }
                        }
                        Ok(paths)
                    }
                    Input::Clipboard | Input::ClipboardOnPage => {
                        let files = clipboard_files();
                        if !files.is_empty() {
                            Ok(files)
                        } else {
                            let bytes = clipboard_image()?;
                            std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
                            let path = staging.join("Clipboard image.png");
                            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
                            Ok(vec![path])
                        }
                    }
                }
            })();
            let mut last = Instant::now();
            let report = match result {
                Ok(paths) => import_media_paths(
                    project.as_deref(),
                    &mut doc,
                    &paths,
                    |done, total| {
                        if last.elapsed() > Duration::from_millis(200) {
                            let _ = tx.send(Job::ImportProgress(done, total));
                            last = Instant::now();
                        }
                    },
                    &cancellation,
                ),
                Err(error) => storage::ImportReport {
                    files: vec![storage::ImportOutcome {
                        path: PathBuf::from("Media input"),
                        status: if cancellation.is_cancelled() {
                            storage::ImportStatus::Cancelled
                        } else {
                            storage::ImportStatus::Failed(error)
                        },
                    }],
                    cancelled: cancellation.is_cancelled(),
                },
            };
            let _ = std::fs::remove_dir_all(&staging);
            let assets = doc
                .assets
                .into_iter()
                .filter(|a| !original_ids.contains(&a.id))
                .map(|mut asset| {
                    asset.folder = import_folder.clone();
                    asset
                })
                .collect();
            let fonts = doc
                .fonts
                .into_iter()
                .filter(|font| !original_fonts.contains(&font.id))
                .collect();
            let _ = tx.send(Job::Import(assets, fonts, report));
        });
    }
}

fn import_media_paths(
    project: Option<&std::path::Path>,
    document: &mut Document,
    paths: &[PathBuf],
    mut progress: impl FnMut(usize, usize),
    cancellation: &zine::cancellation::CancellationToken,
) -> storage::ImportReport {
    let mut report = storage::ImportReport::default();
    let mut images = Vec::new();
    let mut completed = 0;
    for path in paths {
        if !zine::fonts::is_font_file(path) {
            images.push(path.clone());
            continue;
        }
        let status = if cancellation.is_cancelled() {
            storage::ImportStatus::Cancelled
        } else {
            let original = document.fonts.len();
            match zine::fonts::import_font_file(document, path) {
                Ok(import) => {
                    for warning in import.warnings {
                        report.files.push(storage::ImportOutcome {
                            path: path.clone(),
                            status: storage::ImportStatus::Skipped(warning),
                        });
                    }
                    if document.fonts.len() == original {
                        storage::ImportStatus::Skipped(
                            "Font faces are already in this project.".into(),
                        )
                    } else {
                        storage::ImportStatus::Imported
                    }
                }
                Err(error) => storage::ImportStatus::Failed(error),
            }
        };
        report.files.push(storage::ImportOutcome {
            path: path.clone(),
            status,
        });
        completed += 1;
        progress(completed, paths.len());
    }
    let image_report = if let Some(project) = project {
        storage::import_assets_cancellable(
            project,
            document,
            &images,
            |done, _| progress(completed + done, paths.len()),
            cancellation,
        )
    } else {
        storage::ImportReport {
            files: images
                .into_iter()
                .map(|path| storage::ImportOutcome {
                    path,
                    status: if cancellation.is_cancelled() {
                        storage::ImportStatus::Cancelled
                    } else {
                        storage::ImportStatus::Failed(
                            "Save the project before importing images.".into(),
                        )
                    },
                })
                .collect(),
            cancelled: cancellation.is_cancelled(),
        }
    };
    report.files.extend(image_report.files);
    report.cancelled = cancellation.is_cancelled();
    report
}

fn import_preferences_path() -> Option<PathBuf> {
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
    root.map(|root| root.join("zine").join("import-directory.json"))
}

fn read_import_directory(preferences: &std::path::Path) -> Option<PathBuf> {
    if std::fs::metadata(preferences).ok()?.len() > 64 * 1024 {
        return None;
    }
    let directory: PathBuf = serde_json::from_slice(&std::fs::read(preferences).ok()?).ok()?;
    directory.is_dir().then_some(directory)
}

fn write_import_directory(
    preferences: &std::path::Path,
    directory: &std::path::Path,
) -> Result<(), String> {
    let parent = preferences
        .parent()
        .ok_or("Missing preferences directory")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(directory).map_err(|e| e.to_string())?;
    let temporary = preferences.with_extension(format!("{}.tmp", std::process::id()));
    let result =
        std::fs::write(&temporary, bytes).and_then(|_| std::fs::rename(&temporary, preferences));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|e| e.to_string())
}

fn clipboard_files() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let mut candidates: Vec<String> = Vec::new();
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            for kind in ["x-special/gnome-copied-files", "text/uri-list"] {
                if let Ok(output) = std::process::Command::new("wl-paste")
                    .args(["--no-newline", "--type", kind])
                    .output()
                {
                    if output.status.success() {
                        candidates.push(String::from_utf8_lossy(&output.stdout).into_owned());
                    }
                }
            }
        }
        for kind in ["x-special/gnome-copied-files", "text/uri-list"] {
            if let Ok(output) = std::process::Command::new("xclip")
                .args(["-selection", "clipboard", "-t", kind, "-o"])
                .output()
            {
                if output.status.success() {
                    candidates.push(String::from_utf8_lossy(&output.stdout).into_owned());
                }
            }
        }
        for text in candidates {
            let paths = parse_file_uri_list(&text);
            if !paths.is_empty() {
                return paths;
            }
        }
    }
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        if let Ok(text) = clipboard.get_text() {
            let paths = parse_file_uri_list(&text);
            if !paths.is_empty() {
                return paths;
            }
        }
    }
    Vec::new()
}

fn parse_file_uri_list(text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || matches!(line, "copy" | "cut") {
            continue;
        }
        let Some(rest) = line.strip_prefix("file://") else {
            continue;
        };
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let Some(decoded) = percent_decode(rest) else {
            continue;
        };
        #[allow(unused_mut)]
        let mut path = decoded;
        #[cfg(windows)]
        if path.starts_with('/')
            && path.as_bytes().get(2) == Some(&b':')
            && path.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic)
        {
            path.remove(0);
        }
        let path = PathBuf::from(path);
        if path.is_file() {
            paths.push(path);
        }
    }
    paths
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            let digit = |byte: u8| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            };
            out.push(digit(high)? * 16 + digit(low)?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn clipboard_image() -> Result<Vec<u8>, String> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Ok(output) = std::process::Command::new("wl-paste")
            .args(["--no-newline", "--type", "image/png"])
            .output()
        {
            if output.status.success() && !output.stdout.is_empty() {
                return Ok(output.stdout);
            }
        }
    }
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("Cannot open clipboard: {e}"))?;
    let pixels = clipboard.get_image().map_err(|_| {
        "The clipboard does not contain an image. Copy an image, then choose Paste image."
            .to_string()
    })?;
    let width = u32::try_from(pixels.width).map_err(|_| "Clipboard image is too wide")?;
    let height = u32::try_from(pixels.height).map_err(|_| "Clipboard image is too tall")?;
    if pixels.bytes.len() > 512 * 1024 * 1024 {
        return Err("Clipboard image is too large".into());
    }
    encode_clipboard(width, height, pixels.bytes.into_owned())
}
fn encode_clipboard(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let image =
        image::RgbaImage::from_raw(width, height, rgba).ok_or("Invalid clipboard image pixels")?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn await_import(app: &mut ZineApp) {
        let receiver = app.job.take().unwrap();
        loop {
            match receiver.recv_timeout(Duration::from_secs(5)).unwrap() {
                Job::Import(assets, fonts, report) => {
                    assert!(report.errors().is_empty(), "{report:?}");
                    app.apply_import(assets, fonts, report);
                    break;
                }
                Job::ImportProgress(..) => {}
                _ => panic!("unexpected job"),
            }
        }
    }
    #[test]
    fn own_fonts_import_without_a_project_save_and_mixed_import_preserves_concurrent_edits() {
        let directory = tempfile::tempdir().unwrap();
        let font = directory.path().join("Own font.TTF");
        std::fs::write(&font, TextFont::SansItalic.bytes()).unwrap();
        assert!(font_only_input(&Input::Files(vec![font.clone()])));
        assert!(font_only_input(&Input::Dropped(vec![egui::DroppedFile {
            name: "font.TTC".into(),
            bytes: Some(vec![1, 2].into()),
            ..Default::default()
        }])));
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.start_media_import(Input::Files(vec![font.clone()]));
        assert!(app.path.is_none() && app.pending_media_import.is_none());
        app.doc.title = "Still editing while font imports".into();
        await_import(&mut app);
        assert_eq!(app.doc.fonts.len(), 1);
        assert_eq!(app.doc.title, "Still editing while font imports");
        app.doc.validate().unwrap();
        let project = directory.path().join("mixed.zine");
        app.path = Some(project.clone());
        storage::save_project(&project, &app.doc).unwrap();
        let image = directory.path().join("image.png");
        image::RgbImage::from_pixel(8, 6, image::Rgb([20, 40, 60]))
            .save(&image)
            .unwrap();
        assert!(!font_only_input(&Input::Files(vec![
            font.clone(),
            image.clone()
        ])));
        app.start_media_import(Input::Files(vec![font, image]));
        app.doc.title = "Mixed edit survives".into();
        await_import(&mut app);
        assert_eq!(app.doc.fonts.len(), 1);
        assert_eq!(app.doc.assets.len(), 1);
        assert_eq!(app.doc.title, "Mixed edit survives");
    }
    #[test]
    fn cancelling_after_a_completed_font_keeps_that_face_and_skips_remaining_images() {
        let directory = tempfile::tempdir().unwrap();
        let font = directory.path().join("font.ttf");
        std::fs::write(&font, TextFont::Mono.bytes()).unwrap();
        let image = directory.path().join("image.png");
        let token = zine::cancellation::CancellationToken::default();
        let mut document = Document::default();
        let report = import_media_paths(
            Some(&directory.path().join("book.zine")),
            &mut document,
            &[font, image],
            |done, _| {
                if done == 1 {
                    token.cancel();
                }
            },
            &token,
        );
        assert!(report.cancelled);
        assert_eq!(document.fonts.len(), 1);
        assert!(document.assets.is_empty());
        assert!(matches!(
            report.files[0].status,
            storage::ImportStatus::Imported
        ));
        assert!(matches!(
            report.files[1].status,
            storage::ImportStatus::Cancelled
        ));
    }
    #[test]
    fn import_location_persists_and_missing_or_corrupt_locations_fall_back() {
        let temp = tempfile::tempdir().unwrap();
        let preferences = temp.path().join("config/import-directory.json");
        assert_eq!(read_import_directory(&preferences), None);
        let first = temp.path().join("Camera photos");
        let second = temp.path().join("Another folder");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_import_directory(&preferences, &first).unwrap();
        assert_eq!(read_import_directory(&preferences), Some(first));
        write_import_directory(&preferences, &second).unwrap();
        assert_eq!(read_import_directory(&preferences), Some(second.clone()));
        std::fs::remove_dir(&second).unwrap();
        assert_eq!(read_import_directory(&preferences), None);
        std::fs::write(&preferences, b"invalid preferences").unwrap();
        assert_eq!(read_import_directory(&preferences), None);
    }

    #[test]
    fn dropped_paths_bytes_and_clipboard_pixels_import_without_blocking_editor() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Ingress.zine");
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.doc = Document::default();
        app.path = Some(path.clone());
        storage::save_project(&path, &app.doc).unwrap();
        let bytes = encode_clipboard(16, 12, vec![200; 16 * 12 * 4]).unwrap();
        let source = directory.path().join("PHOTO.JPG");
        image::RgbImage::from_pixel(24, 18, image::Rgb([20, 30, 40]))
            .save(&source)
            .unwrap();
        app.start_media_import(Input::Dropped(vec![
            egui::DroppedFile {
                path: Some(source),
                ..Default::default()
            },
            egui::DroppedFile {
                name: "clipboard.png".into(),
                bytes: Some(bytes.into()),
                ..Default::default()
            },
        ]));
        // Concurrent edits survive completion; import only merges the new assets.
        app.doc.title = "Still editing".into();
        await_import(&mut app);
        assert_eq!(app.doc.title, "Still editing");
        assert_eq!(app.doc.assets.len(), 2);
        assert_eq!(
            (app.doc.assets[1].width, app.doc.assets[1].height),
            (16, 12)
        );
        storage::save_project(&path, &app.doc).unwrap();
        assert_eq!(storage::load_project(&path).unwrap().assets.len(), 2);
    }
}

#[cfg(test)]
mod save_prompt_tests {
    use super::*;
    #[test]
    fn unsaved_media_import_explains_save_first_without_opening_a_dialog_and_can_cancel() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let original = app.doc.clone();
        app.start_media_import(Input::Dialog);
        assert!(app.pending_media_import.is_some());
        assert!(app.job.is_none());
        assert!(!app.importing);
        assert!(app.path.is_none());
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.media_save_prompt(ctx));
        let output = ctx.run(egui::RawInput::default(), |ctx| app.media_save_prompt(ctx));
        assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Save before importing media"))));
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: Some(egui::Key::Escape),
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| app.media_save_prompt(ctx),
        );
        assert!(app.pending_media_import.is_none());
        assert_eq!(app.doc, original);
        assert!(app.path.is_none());
    }
}

#[cfg(test)]
mod clipboard_file_tests {
    use super::*;

    #[test]
    fn uri_lists_decode_percent_escapes_and_gnome_headers() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("My Photo #1.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
            .save(&file)
            .unwrap();
        let uri = format!(
            "copy\nfile://{}\n",
            file.to_string_lossy()
                .replace(' ', "%20")
                .replace('#', "%23")
        );
        assert_eq!(parse_file_uri_list(&uri), vec![file]);
        assert!(parse_file_uri_list("just some text").is_empty());
    }
}
