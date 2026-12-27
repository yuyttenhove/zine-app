//! Revision-keyed cache for shaped and flowed text in the on-screen document.
use std::{collections::HashMap, sync::Arc};
use zine::{model::Document, typography::FrameLayout};

type LayoutMap = Arc<HashMap<u64, FrameLayout>>;
type TextLengthMap = Arc<HashMap<u64, usize>>;

#[derive(Default)]
pub(super) struct LayoutCache {
    revision: Option<u64>,
    layouts: Option<LayoutMap>,
    text_lengths: Option<TextLengthMap>,
    preview_key: Option<(u64, u64)>,
    preview_layouts: Option<LayoutMap>,
    preview_lengths: Option<TextLengthMap>,
    #[cfg(test)]
    fingerprint: u64,
}

impl LayoutCache {
    pub fn get(&mut self, doc: &Document, revision: u64) -> LayoutMap {
        self.populate(doc, revision);
        self.layouts
            .clone()
            .expect("layout cache was just populated")
    }

    pub fn get_with_lengths(
        &mut self,
        doc: &Document,
        revision: u64,
    ) -> (LayoutMap, TextLengthMap) {
        self.populate(doc, revision);
        (
            self.layouts
                .clone()
                .expect("layout cache was just populated"),
            self.text_lengths
                .clone()
                .expect("layout cache was just populated"),
        )
    }

    fn populate(&mut self, doc: &Document, revision: u64) {
        #[cfg(test)]
        let fingerprint = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            serde_json::to_vec(doc)
                .unwrap_or_default()
                .hash(&mut hasher);
            hasher.finish()
        };
        let unchanged = self.revision == Some(revision)
            && self.layouts.is_some()
            && self.text_lengths.is_some();
        #[cfg(test)]
        let unchanged = unchanged && self.fingerprint == fingerprint;
        if unchanged {
            return;
        }
        self.layouts = Some(Arc::new(zine::typography::layout_document(doc)));
        self.text_lengths = Some(Arc::new(text_lengths(doc)));
        self.revision = Some(revision);
        #[cfg(test)]
        {
            self.fingerprint = fingerprint;
        }
    }

    pub fn get_preview(
        &mut self,
        doc: &Document,
        revision: u64,
        preview_key: u64,
    ) -> (LayoutMap, TextLengthMap) {
        let key = (revision, preview_key);
        if self.preview_key != Some(key)
            || self.preview_layouts.is_none()
            || self.preview_lengths.is_none()
        {
            self.preview_layouts = Some(Arc::new(zine::typography::layout_document(doc)));
            self.preview_lengths = Some(Arc::new(text_lengths(doc)));
            self.preview_key = Some(key);
        }
        (
            self.preview_layouts
                .clone()
                .expect("preview cache populated"),
            self.preview_lengths
                .clone()
                .expect("preview cache populated"),
        )
    }

    pub fn clear(&mut self) {
        self.revision = None;
        self.layouts = None;
        self.text_lengths = None;
        self.preview_key = None;
        self.preview_layouts = None;
        self.preview_lengths = None;
        #[cfg(test)]
        {
            self.fingerprint = 0;
        }
    }
}

pub(super) fn text_lengths(doc: &Document) -> HashMap<u64, usize> {
    doc.pages
        .iter()
        .flat_map(|page| &page.objects)
        .filter_map(|object| match &object.kind {
            zine::model::ObjectKind::Text { text, .. } => Some((object.id, text.len())),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_layouts_until_the_document_revision_changes() {
        let mut doc = Document::default();
        let mut cache = LayoutCache::default();
        let first = cache.get(&doc, 1);
        let second = cache.get(&doc, 1);
        assert!(Arc::ptr_eq(&first, &second));
        doc.title = "Changed".into();
        let third = cache.get(&doc, 2);
        assert!(!Arc::ptr_eq(&second, &third));
    }
}
