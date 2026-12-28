//! Tiered image preview loading and bounded GPU texture caches for project assets.
use super::*;
use previews::{PreviewLoader, PreviewPriority, PreviewTier};

#[derive(Default)]
struct LruTextures {
    textures: HashMap<u64, egui::TextureHandle>,
    used: HashMap<u64, u64>,
    clock: u64,
}

impl LruTextures {
    fn get(&mut self, id: u64) -> Option<egui::TextureHandle> {
        let texture = self.textures.get(&id)?.clone();
        self.clock += 1;
        self.used.insert(id, self.clock);
        Some(texture)
    }

    fn insert(&mut self, id: u64, texture: egui::TextureHandle) {
        self.textures.insert(id, texture);
        self.clock += 1;
        self.used.insert(id, self.clock);
    }

    fn remove(&mut self, id: u64) {
        self.textures.remove(&id);
        self.used.remove(&id);
    }

    fn clear(&mut self) {
        self.textures.clear();
        self.used.clear();
        self.clock = 0;
    }

    fn len(&self) -> usize {
        self.textures.len()
    }

    fn evict_if_needed(&mut self, limit: usize, protected: &HashSet<u64>) {
        if self.len() < limit {
            return;
        }
        let evict = self
            .textures
            .keys()
            .filter(|id| !protected.contains(*id))
            .min_by_key(|id| self.used.get(*id).copied().unwrap_or(0))
            .copied()
            .or_else(|| {
                self.textures
                    .keys()
                    .min_by_key(|id| self.used.get(*id).copied().unwrap_or(0))
                    .copied()
            });
        if let Some(id) = evict {
            self.remove(id);
        }
    }

    #[cfg(test)]
    fn contains(&self, id: u64) -> bool {
        self.textures.contains_key(&id)
    }
}

pub(super) struct AssetCache {
    pages: LruTextures,
    thumbnails: LruTextures,
    previews: PreviewLoader,
}

impl AssetCache {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            pages: LruTextures::default(),
            thumbnails: LruTextures::default(),
            previews: PreviewLoader::new(ctx),
        }
    }

    pub fn clear_project(&mut self) {
        self.pages.clear();
        self.thumbnails.clear();
        self.previews.reset();
    }

    pub fn clear_failures(&mut self) {
        self.previews.clear_failures();
    }

    pub fn has_pending(&self) -> bool {
        self.previews.has_pending()
    }

    pub fn is_pending(&self, path: &std::path::Path, tier: PreviewTier) -> bool {
        self.previews.is_pending(path, tier)
    }

    pub fn remove_asset(&mut self, id: u64) {
        self.pages.remove(id);
        self.thumbnails.remove(id);
    }

    pub fn acquire(
        &mut self,
        id: u64,
        tier: PreviewTier,
        priority: PreviewPriority,
        path: Option<PathBuf>,
    ) -> Option<egui::TextureHandle> {
        let cache = match tier {
            PreviewTier::Page => &mut self.pages,
            PreviewTier::Thumbnail => &mut self.thumbnails,
        };
        if let Some(texture) = cache.get(id) {
            return Some(texture);
        }
        if let Some(path) = path {
            self.previews.request(id, path, tier, priority);
        }
        None
    }

    pub fn drain(
        &mut self,
        ctx: &egui::Context,
        project: Option<&std::path::Path>,
        assets: &[Asset],
        protected: &HashSet<u64>,
        selected: Option<u64>,
    ) {
        for result in self.previews.drain() {
            let current = project.and_then(|project| {
                assets
                    .iter()
                    .find(|asset| asset.id == result.id)
                    .map(|asset| storage::asset_path(project, asset))
            });
            if current.as_ref() != Some(&result.path) {
                continue;
            }
            let Ok(image) = result.image else {
                continue;
            };
            match result.tier {
                PreviewTier::Page => {
                    self.pages.evict_if_needed(32, protected);
                    let texture = ctx.load_texture(
                        format!("asset-{}-page", result.id),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.pages.insert(result.id, texture);
                }
                PreviewTier::Thumbnail => {
                    let mut keep = protected.clone();
                    if let Some(id) = selected {
                        keep.insert(id);
                    }
                    self.thumbnails.evict_if_needed(256, &keep);
                    let texture = ctx.load_texture(
                        format!("asset-{}-thumb", result.id),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.thumbnails.insert(result.id, texture);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn insert_page_texture(&mut self, ctx: &egui::Context, id: u64) -> egui::TextureId {
        let texture = ctx.load_texture(
            format!("test-asset-{id}"),
            egui::ColorImage::new([2, 2], Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        let texture_id = texture.id();
        self.pages.insert(id, texture);
        texture_id
    }

    #[cfg(test)]
    pub fn has_page_texture(&self, id: u64) -> bool {
        self.pages.contains(id)
    }
}
