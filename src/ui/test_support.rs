use super::*;
use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect};

/// A fresh editor with an unsaved default document, shared by UI tests that
/// only need an isolated in-memory workspace.
pub(super) fn blank_app(ctx: &egui::Context) -> ZineApp {
    let mut app = ZineApp::new(ctx);
    app.doc = Document::default();
    app.path = None;
    app
}

pub(super) fn pointer_button(pos: Pos2, pressed: bool) -> Event {
    pointer_button_with(pos, pressed, Modifiers::NONE)
}

pub(super) fn pointer_button_with(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    }
}

pub(super) fn key_event(key: egui::Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

pub(super) fn run_frame(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<Event>,
    render: impl FnMut(&egui::Context),
) -> FullOutput {
    run_frame_with(ctx, screen, events, Modifiers::NONE, None, render)
}

pub(super) fn run_frame_with_modifiers(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<Event>,
    modifiers: Modifiers,
    render: impl FnMut(&egui::Context),
) -> FullOutput {
    run_frame_with(ctx, screen, events, modifiers, None, render)
}

pub(super) fn run_frame_with(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<Event>,
    modifiers: Modifiers,
    time: Option<f64>,
    render: impl FnMut(&egui::Context),
) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(screen[0], screen[1]),
            )),
            events,
            modifiers,
            time,
            ..Default::default()
        },
        render,
    )
}
