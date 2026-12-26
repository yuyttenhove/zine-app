//! Snapshot history records the state immediately before an edit.
use crate::model::Document;
const LIMIT: usize = 100;
#[derive(Default)]
pub struct History {
    undo: Vec<Document>,
    redo: Vec<Document>,
}
impl History {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn record(&mut self, doc: &Document) {
        self.undo.push(doc.clone());
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self, doc: &mut Document) -> bool {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(doc, previous));
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self, doc: &mut Document) -> bool {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(doc, next));
            true
        } else {
            false
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn undo_redo_and_branch() {
        let mut doc = Document::default();
        let original = doc.clone();
        let mut history = History::new();
        history.record(&doc);
        doc.title = "Changed".into();
        assert!(history.undo(&mut doc));
        assert_eq!(doc, original);
        assert!(history.redo(&mut doc));
        assert_eq!(doc.title, "Changed");
        history.undo(&mut doc);
        history.record(&doc);
        doc.title = "Branch".into();
        assert!(!history.can_redo());
    }
}
