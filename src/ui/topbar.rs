use super::*;

const MODE_TAB_WIDTH: f32 = 128.;

#[derive(Clone, Copy)]
enum WindowAction {
    Minimize,
    Maximize,
    Close,
}

fn window_button(ui: &mut egui::Ui, action: WindowAction) -> egui::Response {
    let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
    let (icon, tip, command) = match action {
        WindowAction::Minimize => (
            theme::Icon::Minimize,
            "Minimize",
            egui::ViewportCommand::Minimized(true),
        ),
        WindowAction::Maximize => (
            if maximized {
                theme::Icon::Restore
            } else {
                theme::Icon::Maximize
            },
            if maximized {
                "Restore window"
            } else {
                "Maximize"
            },
            egui::ViewportCommand::Maximized(!maximized),
        ),
        WindowAction::Close => (theme::Icon::Close, "Close", egui::ViewportCommand::Close),
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38., 38.), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            3.,
            if matches!(action, WindowAction::Close) {
                Color32::from_rgb(161, 52, 53)
            } else {
                ui.visuals().widgets.hovered.bg_fill
            },
        );
    }
    theme::paint_icon(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(17., 17.)),
        icon,
        ui.visuals().text_color(),
    );
    if response.clicked() {
        ui.ctx().send_viewport_cmd(command);
    }
    response.on_hover_text(tip)
}

/// The pointer must be outside every header control before a native window
/// gesture can begin. This also covers the thin empty strips above/below tabs.
fn titlebar_drag(ctx: &egui::Context, header: egui::Rect, controls: &[egui::Rect]) {
    let (position, pressed, double_clicked, maximized) = ctx.input(|input| {
        (
            input.pointer.interact_pos(),
            input.pointer.primary_pressed(),
            input
                .pointer
                .button_double_clicked(egui::PointerButton::Primary),
            input.viewport().maximized.unwrap_or(false),
        )
    });
    if position.is_some_and(|position| {
        header.contains(position) && controls.iter().all(|rect| !rect.contains(position))
    }) {
        if double_clicked {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if pressed {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }
}

fn spread_fit_zoom(viewport: egui::Vec2, page: [f32; 2]) -> f32 {
    let available = egui::vec2(
        (viewport.x - 66. - 254. - 282. - 120.).max(40.),
        (viewport.y - 54. - 46. - 173. - 40.).max(40.),
    );
    (available.x / (2. * page[0])).min(available.y / page[1]) / (96. / 25.4)
}

impl ZineApp {
    pub(super) fn snapping_menu(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let before = self.snap_options;
        let enabled = before.any();
        let original_visuals = ui.visuals().clone();
        let response = ui
            .scope(|ui| {
                if enabled {
                    ui.visuals_mut().widgets.inactive.bg_fill = BLUE;
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = BLUE;
                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1_f32, BLUE);
                }
                ui.menu_button(
                    RichText::new(if enabled {
                        "      Snapping"
                    } else {
                        "      Snapping off"
                    })
                    .color(if enabled { Color32::WHITE } else { MUTED }),
                    |ui| {
                        *ui.visuals_mut() = original_visuals.clone();
                        ui.set_min_width(170.);
                        for (value, label, icon, kind) in [
                            (
                                &mut self.snap_options.page,
                                "Page",
                                theme::Icon::Rectangle,
                                snapping::SnapKind::Page,
                            ),
                            (
                                &mut self.snap_options.edges,
                                "Edges",
                                theme::Icon::AlignLeft,
                                snapping::SnapKind::Edges,
                            ),
                            (
                                &mut self.snap_options.centers,
                                "Centers",
                                theme::Icon::AlignCenter,
                                snapping::SnapKind::Centers,
                            ),
                            (
                                &mut self.snap_options.equidistant,
                                "Equidistant",
                                theme::Icon::Grid,
                                snapping::SnapKind::Equidistant,
                            ),
                        ] {
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::Vec2::splat(17.),
                                    egui::Sense::hover(),
                                );
                                theme::paint_icon(ui.painter(), rect, icon, kind.color());
                                ui.checkbox(value, label);
                            });
                        }
                    },
                )
            })
            .inner;
        theme::paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(
                response.response.rect.left_center() + egui::vec2(16., 0.),
                egui::vec2(18., 18.),
            ),
            theme::Icon::Magnet,
            if enabled { Color32::WHITE } else { MUTED },
        );
        if self.snap_options != before {
            if let Some((page, _, correction)) = self.snap_state.take() {
                let ids = self.selected_ids();
                for object in &mut self.doc.pages[page].objects {
                    if ids.contains(&object.id) {
                        object.x -= correction.x;
                        object.y -= correction.y;
                    }
                }
            }
            self.snap_guides.clear();
            self.snap_dimensions.clear();
        }
        response
            .response
            .on_hover_text("Snapping: page guides, element edges, centers, and equal spacing")
    }

    pub(super) fn project_filename(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.zine", self.doc.title))
    }
    pub(super) fn top(&mut self, ctx: &egui::Context) {
        // Document zoom owns these shortcuts; never resize the application chrome.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let navigation = egui::TopBottomPanel::top("navigation")
            .exact_height(54.)
            .show(ctx, |ui| {
                let mut controls = Vec::new();
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.);
                    ui.label(RichText::new("Zine").size(25.).strong());
                    ui.add_space(12.);
                    ui.separator();
                    let title = format!(
                        "{}{}",
                        self.project_filename(),
                        if self.dirty { " •" } else { "" }
                    );
                    let title_width = (ui.available_width()
                        - 3. * MODE_TAB_WIDTH
                        - if self.mode == Mode::Edit { 610. } else { 560. })
                    .clamp(110., 220.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(title_width, 40.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.scope(|ui| {
                                ui.style_mut().spacing.button_padding = egui::vec2(3., 5.);
                                ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
                                ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                    Color32::TRANSPARENT;
                                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                                let response =
                                    ui.menu_button(RichText::new(title).size(16.), |ui| {
                                        if ui.button("New project").clicked() {
                                            self.new_project();
                                            ui.close_menu();
                                        }
                                        if ui.button("Open…    Ctrl+O").clicked() {
                                            self.open();
                                            ui.close_menu();
                                        }
                                        if ui.button("Save    Ctrl+S").clicked() {
                                            self.save(false);
                                            ui.close_menu();
                                        }
                                        if ui.button("Copy Project To…").clicked() {
                                            self.save(true);
                                            ui.close_menu();
                                        }
                                        if ui.button("Recover autosave").clicked() {
                                            self.recover();
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui
                                            .add_enabled(
                                                self.history.can_undo() || self.pending.is_some(),
                                                egui::Button::new("Undo    Ctrl+Z"),
                                            )
                                            .clicked()
                                        {
                                            self.undo();
                                            ui.close_menu();
                                        }
                                        if ui
                                            .add_enabled(
                                                self.history.can_redo(),
                                                egui::Button::new("Redo    Ctrl+Shift+Z"),
                                            )
                                            .clicked()
                                        {
                                            self.redo();
                                            ui.close_menu();
                                        }
                                    });
                                controls.push(response.response.rect);
                            });
                        },
                    );
                    for (mode, label) in [
                        (Mode::Setup, "Setup"),
                        (Mode::Edit, "Layout"),
                        (Mode::Media, "Media"),
                    ] {
                        let response = ui.add_sized(
                            [MODE_TAB_WIDTH, 38.],
                            egui::Button::new(RichText::new(label).size(16.))
                                .selected(self.mode == mode),
                        );
                        controls.push(response.rect);
                        if response.clicked() {
                            self.finish_crop(false);
                            self.finish_text_edit();
                            self.mode = mode;
                            self.commit();
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.;
                        for action in [
                            WindowAction::Close,
                            WindowAction::Maximize,
                            WindowAction::Minimize,
                        ] {
                            controls.push(window_button(ui, action).rect);
                        }
                        ui.add_space(5.);
                        ui.separator();
                        ui.add_space(5.);
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(140., 34.), egui::Sense::click());
                        controls.push(rect);
                        ui.painter().rect_stroke(
                            rect,
                            3.,
                            egui::Stroke::new(1_f32, Color32::from_gray(102)),
                            egui::StrokeKind::Inside,
                        );
                        let color = if self.job.is_none() {
                            Color32::from_gray(230)
                        } else {
                            MUTED
                        };
                        theme::paint_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(
                                rect.left_center() + egui::vec2(19., 0.),
                                egui::vec2(19., 19.),
                            ),
                            theme::Icon::Export,
                            color,
                        );
                        ui.painter().text(
                            rect.center() + egui::vec2(12., 0.),
                            egui::Align2::CENTER_CENTER,
                            "Export PDF",
                            egui::FontId::proportional(15.),
                            color,
                        );
                        if response.clicked() && self.job.is_none() {
                            self.request_export();
                        }
                        ui.add_space(5.);
                        ui.separator();
                        let saved = !self.dirty && self.path.is_some();
                        let label = ui.label(
                            RichText::new(if saved {
                                "Saved locally"
                            } else {
                                "Unsaved changes"
                            })
                            .size(13.),
                        );
                        controls.push(label.rect);
                        if saved {
                            controls.push(theme::icon(ui, theme::Icon::Check, 17.).rect);
                        }
                        let save = theme::icon_button(
                            ui,
                            theme::Icon::Save,
                            30.,
                            false,
                            true,
                            "Save locally · Ctrl+S",
                        );
                        controls.push(save.rect);
                        // The save control remains available even when no edits are pending.
                        if save.clicked() {
                            self.save(false);
                        }
                        let auto = ui.checkbox(&mut self.autosave.enabled, "Auto-save")
                            .on_hover_text("Save changes every five minutes. Save the project once to choose its location.");
                        controls.push(auto.rect);
                        if auto.changed() {
                            self.autosave.checkpoint = Instant::now();
                        }
                    });
                });
                controls
            });
        titlebar_drag(ctx, navigation.response.rect, &navigation.inner);
        egui::TopBottomPanel::bottom("status")
            .exact_height(40.)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.);
                    let label = match self.mode {
                        Mode::Setup => format!(
                            "{} × {} mm · {} pages · {} mm bleed",
                            self.doc.settings.width,
                            self.doc.settings.height,
                            self.doc.pages.len(),
                            self.doc.settings.bleed
                        ),
                        Mode::Edit => {
                            let spread = self
                                .doc
                                .spreads()
                                .into_iter()
                                .find(|s| s.contains(&self.page))
                                .unwrap_or_default();
                            format!(
                                "Pages {} of {}",
                                spread
                                    .iter()
                                    .map(|p| (p + 1).to_string())
                                    .collect::<Vec<_>>()
                                    .join("–"),
                                self.doc.pages.len()
                            )
                        }
                        Mode::Media => {
                            let unused = self
                                .doc
                                .assets
                                .iter()
                                .filter(|a| self.doc.usage(a.id).is_empty())
                                .count();
                            format!(
                                "{} assets · {} used · {} unused",
                                self.doc.assets.len(),
                                self.doc.assets.len() - unused,
                                unused
                            )
                        }
                    };
                    ui.label(label);
                    if self.job.is_some() {
                        ui.spinner();
                    }
                    if let Some(cancel) = &self.job_cancel {
                        if ui
                            .add_enabled(
                                !cancel.is_cancelled(),
                                egui::Button::new(if cancel.is_cancelled() {
                                    "Cancelling…"
                                } else {
                                    "Cancel"
                                }),
                            )
                            .clicked()
                        {
                            cancel.cancel();
                            self.status = "Cancelling after the current safe step…".into();
                        }
                    }
                    if self.safety.import_report.is_some()
                        && ui.small_button("Import results").clicked()
                    {
                        self.safety.show_import_report = true;
                    }
                    let status_width = (ui.available_width()
                        - if self.mode == Mode::Media { 0. } else { 335. })
                    .max(0.);
                    ui.add_sized(
                        [status_width, 24.],
                        egui::Label::new(RichText::new(&self.status).size(11.).color(MUTED))
                            .truncate(),
                    )
                    .on_hover_text(&self.status);
                    if self.mode != Mode::Media {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("+").clicked() {
                                self.requested_zoom = Some((self.zoom + 0.1).min(3.));
                            }
                            ui.label(format!("{:.0}%", self.zoom * 100.));
                            if ui.button("−").clicked() {
                                self.requested_zoom = Some((self.zoom - 0.1).max(0.1));
                            }
                            if ui.button("Fit spread").clicked() {
                                self.zoom = spread_fit_zoom(
                                    ctx.screen_rect().size(),
                                    [self.doc.settings.width, self.doc.settings.height],
                                )
                                .clamp(0.1, 3.);
                                self.canvas_padding = egui::Vec2::ZERO;
                                self.canvas_scroll.x = 0.;
                                self.canvas_scroll_to = Some(self.page);
                            }
                            ui.checkbox(&mut self.guides, "Guides");
                        });
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        pos2, vec2, Event, Modifiers, PointerButton, RawInput, Rect, ViewportCommand, ViewportId,
    };

    fn click(pos: egui::Pos2) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ]
    }
    fn frame(
        ctx: &egui::Context,
        events: Vec<Event>,
        time: f64,
        maximized: bool,
        mut draw: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(600., 300.))),
            events,
            time: Some(time),
            ..RawInput::default()
        };
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .maximized = Some(maximized);
        ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| draw(ui));
        })
    }
    fn commands(output: &egui::FullOutput) -> &[ViewportCommand] {
        &output.viewport_output[&ViewportId::ROOT].commands
    }
    #[test]
    fn native_window_controls_dispatch_minimize_maximize_restore_and_close() {
        for (action, maximized, expected) in [
            (
                WindowAction::Minimize,
                false,
                ViewportCommand::Minimized(true),
            ),
            (
                WindowAction::Maximize,
                false,
                ViewportCommand::Maximized(true),
            ),
            (
                WindowAction::Maximize,
                true,
                ViewportCommand::Maximized(false),
            ),
            (WindowAction::Close, false, ViewportCommand::Close),
        ] {
            let ctx = egui::Context::default();
            let mut rect = Rect::NOTHING;
            frame(&ctx, vec![], 0., maximized, |ui| {
                rect = window_button(ui, action).rect;
            });
            let output = frame(&ctx, click(rect.center()), 0.1, maximized, |ui| {
                window_button(ui, action);
            });
            assert!(commands(&output).contains(&expected));
            assert!(!commands(&output).contains(&ViewportCommand::StartDrag));
        }
    }
    #[test]
    fn header_blank_space_drags_and_double_click_toggles_maximize() {
        let ctx = egui::Context::default();
        let header = Rect::from_min_size(pos2(0., 0.), vec2(600., 54.));
        let blank = pos2(300., 25.);
        let first = frame(&ctx, click(blank), 0.1, false, |ui| {
            titlebar_drag(ui.ctx(), header, &[])
        });
        assert!(commands(&first).contains(&ViewportCommand::StartDrag));
        let second = frame(&ctx, click(blank), 0.2, false, |ui| {
            titlebar_drag(ui.ctx(), header, &[])
        });
        assert!(commands(&second).contains(&ViewportCommand::Maximized(true)));
    }
    #[test]
    fn header_controls_are_excluded_from_window_gestures() {
        let ctx = egui::Context::default();
        let header = Rect::from_min_size(pos2(0., 0.), vec2(600., 54.));
        let tab = Rect::from_min_size(pos2(200., 8.), vec2(128., 38.));
        for time in [0.1, 0.2] {
            let output = frame(&ctx, click(tab.center()), time, false, |ui| {
                titlebar_drag(ui.ctx(), header, &[tab])
            });
            assert!(!commands(&output).iter().any(|command| matches!(
                command,
                ViewportCommand::StartDrag | ViewportCommand::Maximized(_)
            )));
        }
    }
    #[test]
    fn fit_spread_uses_available_canvas_and_physical_page_size() {
        let viewport = vec2(1400., 1000.);
        let scale = spread_fit_zoom(viewport, [148., 210.]) * 96. / 25.4;
        let available = vec2(678., 687.);
        assert!(296. * scale <= available.x + 0.001);
        assert!(210. * scale <= available.y + 0.001);
        assert!((296. * scale - available.x).abs() < 0.001);
    }
    #[test]
    fn snapping_menu_keeps_independent_checkboxes_open_and_shows_off_state() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let mut trigger = Rect::NOTHING;
        frame(&ctx, vec![], 0., false, |ui| {
            trigger = app.snapping_menu(ui).rect;
        });
        frame(&ctx, click(trigger.center()), 0.1, false, |ui| {
            app.snapping_menu(ui);
        });
        let output = frame(&ctx, vec![], 0.15, false, |ui| {
            app.snapping_menu(ui);
        });
        let text_rect = |output: &egui::FullOutput, text: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(shape) if shape.galley.job.text == text => {
                        Some(Rect::from_min_size(shape.pos, shape.galley.size()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing menu label {text}"))
        };
        let page = text_rect(&output, "Page");
        frame(&ctx, click(page.center()), 0.2, false, |ui| {
            app.snapping_menu(ui);
        });
        assert!(!app.snap_options.any());
        let output = frame(&ctx, vec![], 0.3, false, |ui| {
            app.snapping_menu(ui);
        });
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(shape) if shape.galley.job.text.contains("Snapping off"))));
        let edges = text_rect(&output, "Edges");
        frame(&ctx, click(edges.center()), 0.4, false, |ui| {
            app.snapping_menu(ui);
        });
        assert!(app.snap_options.edges && !app.snap_options.page);
        let output = frame(&ctx, vec![], 0.5, false, |ui| {
            app.snapping_menu(ui);
        });
        let centers = text_rect(&output, "Centers");
        frame(&ctx, click(centers.center()), 0.6, false, |ui| {
            app.snapping_menu(ui);
        });
        assert!(app.snap_options.edges && app.snap_options.centers && !app.snap_options.page);
    }

    #[test]
    fn current_filename_tracks_open_save_as_and_copy_paths() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        assert_eq!(app.project_filename(), "untitled.zine");
        app.path = Some(std::path::PathBuf::from("/tmp/First edition.zine"));
        assert_eq!(app.project_filename(), "First edition.zine");
        app.path = Some(std::path::PathBuf::from("/tmp/Renamed publication.zine"));
        assert_eq!(app.project_filename(), "Renamed publication.zine");
        app.doc.title = "Old internal title".into();
        assert_eq!(app.project_filename(), "Renamed publication.zine");
    }
}
