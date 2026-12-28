use super::*;

/// A fresh editor with an unsaved default document, shared by UI tests that
/// only need an isolated in-memory workspace.
pub(super) fn blank_app(ctx: &egui::Context) -> ZineApp {
    let mut app = ZineApp::new(ctx);
    app.doc = Document::default();
    app.path = None;
    app
}
