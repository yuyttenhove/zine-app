//! Bounded background image decoding. The UI only requests work and uploads ready pixels.
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver},
        Arc, Condvar, Mutex,
    },
};

const MAX_IN_FLIGHT: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PreviewTier {
    Thumbnail,
    Page,
}

impl PreviewTier {
    fn max_side(self) -> u32 {
        match self {
            Self::Thumbnail => 256,
            Self::Page => 1200,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewPriority {
    Visible,
    Background,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PendingKey {
    path: PathBuf,
    tier: PreviewTier,
}

pub(super) struct PreviewResult {
    pub id: u64,
    pub path: PathBuf,
    pub tier: PreviewTier,
    pub image: Result<egui::ColorImage, String>,
}

struct PreviewRequest {
    id: u64,
    path: PathBuf,
    tier: PreviewTier,
}

struct Queue {
    visible: VecDeque<PreviewRequest>,
    background: VecDeque<PreviewRequest>,
    closed: bool,
}

impl Queue {
    fn pop(&mut self) -> Option<PreviewRequest> {
        self.visible
            .pop_front()
            .or_else(|| self.background.pop_front())
    }
}

pub(super) struct PreviewLoader {
    shared: Arc<(Mutex<Queue>, Condvar)>,
    results: Receiver<PreviewResult>,
    pending: HashSet<PendingKey>,
    failed: HashSet<PendingKey>,
    ctx: egui::Context,
}

impl PreviewLoader {
    pub fn new(ctx: &egui::Context) -> Self {
        Self::with_decoder(ctx, decode_preview)
    }

    fn with_decoder(
        ctx: &egui::Context,
        decode: impl Fn(&Path, PreviewTier) -> Result<egui::ColorImage, String> + Send + 'static,
    ) -> Self {
        let (completed, results) = mpsc::sync_channel(MAX_IN_FLIGHT);
        let shared = Arc::new((
            Mutex::new(Queue {
                visible: VecDeque::new(),
                background: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = shared.clone();
        let worker_ctx = ctx.clone();
        // Dropping the loader signals and disconnects the queue. The worker exits
        // after any current decode without making UI teardown wait for it.
        std::thread::Builder::new()
            .name("zine-image-previews".into())
            .spawn(move || loop {
                let job = {
                    let (queue, wake) = &*worker_shared;
                    let mut queue = queue.lock().unwrap();
                    loop {
                        if queue.closed {
                            return;
                        }
                        if let Some(job) = queue.pop() {
                            break job;
                        }
                        queue = wake.wait(queue).unwrap();
                    }
                };
                let image = decode(&job.path, job.tier);
                if completed
                    .send(PreviewResult {
                        id: job.id,
                        path: job.path,
                        tier: job.tier,
                        image,
                    })
                    .is_err()
                {
                    return;
                }
                worker_ctx.request_repaint();
            })
            .expect("Cannot create image preview worker");
        Self {
            shared,
            results,
            pending: HashSet::new(),
            failed: HashSet::new(),
            ctx: ctx.clone(),
        }
    }

    /// Queue opportunistically. Visible requests jump ahead of background prefetch.
    /// A full queue is retried by a later UI frame; accepted and failed jobs are
    /// deduplicated by path and tier until completed or explicitly cleared.
    pub fn request(
        &mut self,
        id: u64,
        path: PathBuf,
        tier: PreviewTier,
        priority: PreviewPriority,
    ) {
        let key = PendingKey {
            path: path.clone(),
            tier,
        };
        if self.pending.contains(&key) || self.failed.contains(&key) {
            return;
        }
        if self.pending.len() >= MAX_IN_FLIGHT {
            self.ctx.request_repaint();
            return;
        }
        let request = PreviewRequest { id, path, tier };
        let (queue, wake) = &*self.shared;
        let mut queue = queue.lock().unwrap();
        if queue.closed {
            self.failed.insert(key);
            return;
        }
        match priority {
            PreviewPriority::Visible => queue.visible.push_back(request),
            PreviewPriority::Background => queue.background.push_back(request),
        }
        self.pending.insert(key);
        drop(queue);
        wake.notify_one();
    }

    /// Limit texture upload work to two previews in each UI frame.
    pub fn drain(&mut self) -> Vec<PreviewResult> {
        let mut ready = Vec::with_capacity(2);
        for _ in 0..2 {
            let Ok(result) = self.results.try_recv() else {
                break;
            };
            let key = PendingKey {
                path: result.path.clone(),
                tier: result.tier,
            };
            self.pending.remove(&key);
            if result.image.is_err() {
                self.failed.insert(key);
            }
            ready.push(result);
        }
        if self.has_pending() {
            self.ctx.request_repaint();
        }
        ready
    }

    pub fn is_pending(&self, path: &Path, tier: PreviewTier) -> bool {
        self.pending.contains(&PendingKey {
            path: path.to_path_buf(),
            tier,
        })
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn clear_failures(&mut self) {
        self.failed.clear();
    }

    /// Forget in-flight bookkeeping when switching projects. Late results are
    /// rejected by the caller's path check and never enter the new cache.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.failed.clear();
    }
}

impl Drop for PreviewLoader {
    fn drop(&mut self) {
        let (queue, wake) = &*self.shared;
        queue.lock().unwrap().closed = true;
        wake.notify_all();
    }
}

fn cache_path(path: &Path, tier: PreviewTier) -> Option<PathBuf> {
    let originals = path.parent()?;
    if originals.file_name()? != "originals" {
        return None;
    }
    Some(originals.parent()?.join("previews").join(format!(
        "{}-{}-v1.png",
        path.file_stem()?.to_string_lossy(),
        tier.max_side()
    )))
}

fn decode_preview(path: &Path, tier: PreviewTier) -> Result<egui::ColorImage, String> {
    let max_side = tier.max_side();
    let cached = cache_path(path, tier);
    if let Some(cache) = &cached {
        if let Some(image) = read_cached(cache, max_side) {
            return Ok(image);
        }
    }
    // Small thumbnails can reuse an existing page preview without touching the
    // camera original. This keeps first-time navigator tiles cheap after import.
    let image = if tier == PreviewTier::Thumbnail {
        cache_path(path, PreviewTier::Page)
            .and_then(|cache| read_dynamic(&cache, PreviewTier::Page.max_side()))
            .or_else(|| decode_source(path, tier).ok())
    } else {
        decode_source(path, tier).ok()
    }
    .ok_or_else(|| "Could not decode image preview".to_string())?;
    let pixels = if image.width() > max_side || image.height() > max_side {
        image.thumbnail(max_side, max_side).to_rgba8()
    } else {
        image.to_rgba8()
    };
    if let Some(cache) = cached {
        write_cache(&cache, &pixels);
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

fn read_dynamic(cache: &Path, max_side: u32) -> Option<image::DynamicImage> {
    let pixels = image::open(cache).ok()?;
    (pixels.width() <= max_side && pixels.height() <= max_side).then_some(pixels)
}

fn read_cached(cache: &Path, max_side: u32) -> Option<egui::ColorImage> {
    let pixels = read_dynamic(cache, max_side)?.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

fn write_cache(cache: &Path, pixels: &image::RgbaImage) {
    if std::fs::create_dir_all(cache.parent().unwrap()).is_err() {
        return;
    }
    let Ok(file) = std::fs::File::create(cache) else {
        return;
    };
    use image::ImageEncoder;
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        file,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    );
    let _ = encoder.write_image(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
        image::ExtendedColorType::Rgba8,
    );
}

fn decode_source(path: &Path, tier: PreviewTier) -> Result<image::DynamicImage, String> {
    let is_jpeg = path.extension().is_some_and(|e| {
        ["jpg", "jpeg"]
            .iter()
            .any(|v| e.to_string_lossy().eq_ignore_ascii_case(v))
    });
    if zine::vector::is_svg(path) {
        let max_side = tier.max_side();
        Ok(image::DynamicImage::ImageRgba8(zine::vector::render(
            path, max_side, max_side,
        )?))
    } else if is_jpeg {
        decode_jpeg_preview(path).or_else(|_| image::open(path).map_err(|e| e.to_string()))
    } else {
        image::open(path).map_err(|e| e.to_string())
    }
}

fn decode_jpeg_preview(path: &Path) -> Result<image::DynamicImage, String> {
    use zune_core::{
        bytestream::ZCursor,
        colorspace::ColorSpace,
        options::{DecoderOptions, JpegScale},
    };
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions().ok_or("Missing JPEG dimensions")?;
    let longest = width.max(height);
    let ratio = if longest >= 9600 {
        Some(JpegScale::Eighth)
    } else if longest >= 4800 {
        Some(JpegScale::Quarter)
    } else if longest >= 2400 {
        Some(JpegScale::Half)
    } else {
        None
    };
    decoder.set_options(decoder.options().jpeg_set_scale(ratio));
    let data = decoder.decode().map_err(|e| e.to_string())?;
    let (width, height) = decoder
        .output_dimensions()
        .ok_or("Missing JPEG output dimensions")?;
    let image = image::RgbImage::from_raw(width as u32, height as u32, data)
        .ok_or("Invalid JPEG preview pixels")?;
    Ok(image::DynamicImage::ImageRgb8(image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
        time::{Duration, Instant},
    };

    fn await_results(loader: &mut PreviewLoader, count: usize) -> Vec<PreviewResult> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut results = Vec::new();
        while results.len() < count && Instant::now() < deadline {
            results.extend(loader.drain());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(results.len(), count, "preview worker did not finish");
        results
    }

    #[test]
    fn request_decodes_preview_off_thread() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.png");
        image::RgbaImage::from_pixel(1600, 800, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .unwrap();
        let mut loader = PreviewLoader::new(&egui::Context::default());
        loader.request(
            42,
            path.clone(),
            PreviewTier::Page,
            PreviewPriority::Visible,
        );
        assert!(loader.is_pending(&path, PreviewTier::Page));
        let mut results = await_results(&mut loader, 1);
        let result = results.remove(0);
        assert_eq!(result.id, 42);
        assert_eq!(result.path, path);
        assert_eq!(result.tier, PreviewTier::Page);
        assert_eq!(result.image.unwrap().size, [1200, 600]);
        assert!(!loader.has_pending());
    }

    #[test]
    fn same_path_at_two_tiers_is_queued_independently() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.png");
        image::RgbaImage::from_pixel(800, 400, image::Rgba([9, 8, 7, 255]))
            .save(&path)
            .unwrap();
        let mut loader = PreviewLoader::new(&egui::Context::default());
        loader.request(
            1,
            path.clone(),
            PreviewTier::Thumbnail,
            PreviewPriority::Background,
        );
        loader.request(1, path.clone(), PreviewTier::Page, PreviewPriority::Visible);
        let results = await_results(&mut loader, 2);
        let thumb = results
            .iter()
            .find(|r| r.tier == PreviewTier::Thumbnail)
            .unwrap()
            .image
            .as_ref()
            .unwrap();
        let page = results
            .iter()
            .find(|r| r.tier == PreviewTier::Page)
            .unwrap()
            .image
            .as_ref()
            .unwrap();
        assert_eq!(thumb.size, [256, 128]);
        assert_eq!(page.size, [800, 400]);
    }

    #[test]
    fn pending_duplicate_paths_decode_once_and_drain_is_bounded() {
        let calls = Arc::new(AtomicUsize::new(0));
        let worker_calls = calls.clone();
        let ui_thread = std::thread::current().id();
        let mut loader = PreviewLoader::with_decoder(&egui::Context::default(), move |_, _| {
            assert_ne!(std::thread::current().id(), ui_thread);
            worker_calls.fetch_add(1, Ordering::SeqCst);
            Ok(egui::ColorImage::new([1, 1], egui::Color32::WHITE))
        });
        for id in 1..=3 {
            let path = PathBuf::from(format!("image-{id}.png"));
            loader.request(
                id,
                path.clone(),
                PreviewTier::Page,
                PreviewPriority::Visible,
            );
            loader.request(id, path, PreviewTier::Page, PreviewPriority::Visible);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while calls.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        let first = loader.drain();
        assert!(first.len() <= 2);
        let remaining = 3 - first.len();
        await_results(&mut loader, remaining);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn failures_are_reported_once_and_explicitly_retryable() {
        let calls = Arc::new(AtomicUsize::new(0));
        let worker_calls = calls.clone();
        let mut loader = PreviewLoader::with_decoder(&egui::Context::default(), move |path, _| {
            worker_calls.fetch_add(1, Ordering::SeqCst);
            image::open(path).map_err(|error| error.to_string())?;
            unreachable!("nonexistent image should fail")
        });
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.png");
        loader.request(
            1,
            missing.clone(),
            PreviewTier::Page,
            PreviewPriority::Visible,
        );
        assert!(await_results(&mut loader, 1)[0].image.is_err());
        for _ in 0..10 {
            loader.request(
                1,
                missing.clone(),
                PreviewTier::Page,
                PreviewPriority::Visible,
            );
        }
        assert!(!loader.has_pending());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        loader.clear_failures();
        loader.request(1, missing, PreviewTier::Page, PreviewPriority::Visible);
        assert!(await_results(&mut loader, 1)[0].image.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn dropping_loader_does_not_wait_for_decode_and_worker_exits() {
        struct NotifyExit(mpsc::Sender<()>);
        impl Drop for NotifyExit {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (exited_tx, exited_rx) = mpsc::channel();
        let exit = NotifyExit(exited_tx);
        let mut loader = PreviewLoader::with_decoder(&egui::Context::default(), move |_, _| {
            let _keep_exit_signal_alive = &exit;
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            Ok(egui::ColorImage::new([1, 1], egui::Color32::WHITE))
        });
        loader.request(
            1,
            "slow-image.png".into(),
            PreviewTier::Page,
            PreviewPriority::Visible,
        );
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        // A joining Drop would deadlock here: the decoder is still waiting.
        drop(loader);
        release_tx.send(()).unwrap();
        exited_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn managed_preview_cache_reopens_without_decoding_original() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("Project.assets/originals/24.png");
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(100, 50, image::Rgba([20, 30, 40, 255]))
            .save(&original)
            .unwrap();
        let first = decode_preview(&original, PreviewTier::Page).unwrap();
        assert!(cache_path(&original, PreviewTier::Page).unwrap().exists());
        let second = decode_preview(&original, PreviewTier::Page).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn thumbnail_cache_is_separate_and_can_derive_from_page_cache() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("Project.assets/originals/25.png");
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(1400, 700, image::Rgba([20, 30, 40, 255]))
            .save(&original)
            .unwrap();
        let page = decode_preview(&original, PreviewTier::Page).unwrap();
        assert_eq!(page.size, [1200, 600]);
        let thumb = decode_preview(&original, PreviewTier::Thumbnail).unwrap();
        assert_eq!(thumb.size, [256, 128]);
        assert!(cache_path(&original, PreviewTier::Thumbnail)
            .unwrap()
            .exists());
        std::fs::remove_file(&original).unwrap();
        let reopened = decode_preview(&original, PreviewTier::Thumbnail).unwrap();
        assert_eq!(reopened, thumb);
    }

    #[test]
    #[ignore = "Manual benchmark requires ZINE_SAMPLE_IMAGE pointing to a read-only camera photo"]
    fn sample_camera_import_and_preview() {
        let source =
            PathBuf::from(std::env::var_os("ZINE_SAMPLE_IMAGE").expect("Set ZINE_SAMPLE_IMAGE"));
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("Camera.zine");
        let mut doc = zine::model::Document::default();
        let start = std::time::Instant::now();
        let errors = zine::storage::import_assets(&project, &mut doc, &[source]);
        assert!(errors.is_empty(), "{errors:?}");
        let import = start.elapsed();
        assert_eq!((doc.assets[0].width, doc.assets[0].height), (5472, 3648));
        let original = zine::storage::asset_path(&project, &doc.assets[0]);
        let start = std::time::Instant::now();
        let preview = decode_preview(&original, PreviewTier::Page).unwrap();
        let cold = start.elapsed();
        assert_eq!(preview.size, [1200, 800]);
        let start = std::time::Instant::now();
        let warm = decode_preview(&original, PreviewTier::Page).unwrap();
        let cached = start.elapsed();
        assert_eq!(warm, preview);
        eprintln!(
            "camera import={import:?}, first scaled preview={cold:?}, persisted preview={cached:?}"
        );
    }
}
