//! Ctrl uses egui's built-in fine-drag accumulator and extra decimal precision.
//! Scope modifier translation to a numeric drag; normal text shortcuts remain intact.
pub(super) struct DragValue<'a>(egui::DragValue<'a>);
impl<'a> DragValue<'a> {
    pub fn new<N: egui::emath::Numeric>(value: &'a mut N) -> Self {
        Self(egui::DragValue::new(value))
    }
    pub fn speed(mut self, speed: impl Into<f64>) -> Self {
        self.0 = self.0.speed(speed);
        self
    }
    pub fn range<N: egui::emath::Numeric>(mut self, range: std::ops::RangeInclusive<N>) -> Self {
        self.0 = self.0.range(range);
        self
    }
    pub fn suffix(mut self, suffix: impl ToString) -> Self {
        self.0 = self.0.suffix(suffix);
        self
    }
}
impl egui::Widget for DragValue<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let modifiers = ui.input(|i| i.modifiers);
        let id = ui.next_auto_id();
        let fine = modifiers.ctrl
            && ui.ctx().is_being_dragged(id)
            && !ui.memory(|memory| memory.has_focus(id));
        if fine {
            ui.input_mut(|i| i.modifiers = egui::Modifiers::SHIFT);
        }
        let response = self.0.ui(ui);
        if fine {
            ui.input_mut(|i| i.modifiers = modifiers);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn drag(modifiers: egui::Modifiers) -> f32 {
        let ctx = egui::Context::default();
        let mut value = 100_f32;
        let mut rect = egui::Rect::NOTHING;
        let mut frame = |events: Vec<egui::Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600., 200.),
                    )),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        rect = ui
                            .add(DragValue::new(&mut value).speed(1.).suffix(" mm"))
                            .rect;
                        assert_eq!(ui.input(|i| i.modifiers), modifiers);
                    });
                },
            );
        };
        frame(vec![]);
        drop(frame);
        let from = rect.center();
        for (index, position) in [
            from,
            from,
            from + egui::vec2(40., 0.),
            from + egui::vec2(80., 0.),
            from + egui::vec2(80., 0.),
        ]
        .into_iter()
        .enumerate()
        {
            let mut events = vec![egui::Event::PointerMoved(position)];
            if index == 1 || index == 4 {
                events.push(egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: index == 1,
                    modifiers,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600., 200.),
                    )),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(DragValue::new(&mut value).speed(1.).suffix(" mm"));
                        assert_eq!(ui.input(|i| i.modifiers), modifiers);
                    });
                },
            );
        }
        value - 100.
    }
    #[test]
    fn control_numeric_drag_is_ten_times_finer_without_leaking_modifiers() {
        let normal = drag(egui::Modifiers::NONE);
        let fine = drag(egui::Modifiers::CTRL);
        assert!(normal > 20., "{normal}");
        assert!(
            (fine - normal / 10.).abs() < 0.2,
            "normal {normal}, fine {fine}"
        );
    }
}
