use super::*;
use theme::{icon_button, Icon};
impl ZineApp {
    pub(super) fn inspector(&mut self, ctx: &egui::Context) {
        let mut ids: Vec<u64> = self.selection.iter().copied().collect();
        ids.sort_unstable();
        let context = (self.page, self.selected, ids);
        if self.inspector_context.as_ref() != Some(&context) {
            self.inspector_tab = if self.selected.is_some() {
                InspectorTab::Element
            } else {
                InspectorTab::Page
            };
            self.inspector_context = Some(context);
        }
        egui::SidePanel::right("inspector")
            .exact_width(282.)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.inspector_tab, InspectorTab::Element, "Element");
                    ui.selectable_value(&mut self.inspector_tab, InspectorTab::Page, "Page");
                });
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(4.);
                    match self.inspector_tab {
                        InspectorTab::Element => {
                            let index = self.selected_object_index();
                            if let Some(index) = index {
                                self.inspect_object(ui, ctx, index);
                            } else {
                                ui.label(
                                    RichText::new(
                                        "Select an element on the page or from the Page tab to edit its controls.",
                                    )
                                    .color(MUTED),
                                );
                            }
                        }
                        InspectorTab::Page => {
                            // With a selection, page controls always describe that
                            // element's page, even while the Element tab is inactive.
                            let page = self
                                .selected
                                .and_then(|id| {
                                    self.doc
                                        .pages
                                        .iter()
                                        .position(|p| p.objects.iter().any(|o| o.id == id))
                                })
                                .unwrap_or(self.page);
                            ui.heading(format!("Page {} of {}", page + 1, self.doc.pages.len()));
                            ui.separator();
                            ui.checkbox(&mut self.guides, "Show guides");
                            self.page_background_controls(ui, page);
                            self.element_list(ui, None, page);
                        }
                    }
                });
            });
    }
    fn inspect_object(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, index: usize) {
        let original = self.doc.pages[self.page].objects[index].clone();
        let ids = self.selected_ids();
        let multiple = ids.len() > 1;
        let group = original.group_id.filter(|g| {
            multiple
                && self.doc.pages[self.page]
                    .objects
                    .iter()
                    .filter(|o| ids.contains(&o.id))
                    .all(|o| o.group_id == Some(*g))
        });
        ui.heading(if group.is_some() {
            original.display_group_name()
        } else if multiple {
            format!("{} elements", ids.len())
        } else {
            original.display_name()
        });
        ui.separator();
        self.element_identity(ui);
        ui.separator();
        let locked = self.selection_locked()
            || matches!(original.kind, ObjectKind::Text { .. }) && self.story_locked(original.id);
        ui.add_enabled_ui(!locked, |ui| {
            if multiple {
                if let Some(mut geometry) = self.selected_group_frame() {
                    ui.strong("Transform");
                    let before = geometry.frame;
                    let mut w = before.width;
                    let mut h = before.height;
                    egui::Grid::new("group-transform")
                        .num_columns(4)
                        .spacing([7., 8.])
                        .show(ui, |ui| {
                            ui.label("X");
                            number(ui, &mut geometry.frame.x, " mm");
                            ui.label("Y");
                            number(ui, &mut geometry.frame.y, " mm");
                            ui.end_row();
                            ui.label("W");
                            if number(ui, &mut w, " mm") {
                                let factor = w.max(0.5) / before.width;
                                geometry.frame.width = w.max(0.5);
                                geometry.frame.height = before.height * factor;
                            }
                            ui.label("H");
                            if number(ui, &mut h, " mm") {
                                let factor = h.max(0.5) / before.height;
                                geometry.frame.height = h.max(0.5);
                                geometry.frame.width = before.width * factor;
                            }
                            ui.end_row();
                            theme::icon(ui, Icon::Rotate, 20.);
                            number(ui, &mut geometry.frame.rotation, "°");
                            ui.end_row();
                        });
                    self.transform_group(self.page, &ids, before, geometry.frame);
                    ui.label(
                        RichText::new("Group scaling preserves proportions.")
                            .small()
                            .color(MUTED),
                    );
                }
                self.arrange_controls(ui);
                return;
            }
            let image = self.selected_image();
            if let Some(mut geometry) = image
                .as_ref()
                .map(|(_, _, g)| *g)
                .or_else(|| zine::typography::text_geometry(&original))
            {
                ui.strong(if self.crop.is_some() {
                    "Crop frame"
                } else {
                    "Transform"
                });
                let mut x = geometry.frame.x;
                let mut y = geometry.frame.y;
                let mut w = geometry.frame.width;
                let mut h = geometry.frame.height;
                let mut changed = false;
                egui::Grid::new("element-transform")
                    .num_columns(4)
                    .spacing([7., 8.])
                    .show(ui, |ui| {
                        ui.label("X");
                        changed |= number(ui, &mut x, " mm");
                        ui.label("Y");
                        changed |= number(ui, &mut y, " mm");
                        ui.end_row();
                        ui.label("W");
                        changed |= number(ui, &mut w, " mm");
                        ui.label("H");
                        changed |= number(ui, &mut h, " mm");
                        ui.end_row();
                        theme::icon(ui, Icon::Rotate, 20.);
                        ui.add_enabled_ui(self.crop.is_none(), |ui| {
                            changed |= number(ui, &mut geometry.frame.rotation, "°");
                        });
                        ui.end_row();
                    });
                if changed {
                    geometry.resize_frame([0., 0., w.max(0.5), h.max(0.5)], self.crop.is_none());
                    geometry.frame.x = x;
                    geometry.frame.y = y;
                    let target = &mut self.doc.pages[self.page].objects[index];
                    if image.is_some() {
                        geometry.write(target);
                    } else {
                        target.x = x;
                        target.y = y;
                        target.width = geometry.frame.width;
                        target.height = geometry.frame.height;
                        match &mut target.kind {
                            ObjectKind::Text { rotation, .. }
                            | ObjectKind::Rectangle { rotation, .. }
                            | ObjectKind::Shape { rotation, .. } => {
                                *rotation = super::objects::constrained_angle(
                                    geometry.frame.rotation,
                                    false,
                                )
                            }
                            _ => {}
                        }
                    }
                }
            }
            if self.arrange_controls(ui) {
                return;
            }
            if matches!(original.kind, ObjectKind::Text { .. }) {
                self.text_style_controls(ui, false);
                ui.separator();
            }
            if self.selected_image().is_some() {
                self.inspect_image_details(ui, ctx, index, &original);
            } else {
                self.inspect_text_or_shape_details(ui, index, &original);
            }
        });
        if multiple || original.group_id.is_some() {
            self.element_list(ui, group.or(original.group_id), self.page);
        }
    }
    fn inspect_image_details(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        index: usize,
        original: &Object,
    ) {
        let Some((_, asset, mut geometry)) = self.selected_image() else {
            return;
        };

        ui.separator();
        ui.horizontal(|ui| {
            if let Some(texture) = self.thumbnail(ctx, asset.id) {
                ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(54., 60.)));
            }
            ui.vertical(|ui| {
                ui.add(egui::Label::new(RichText::new(&asset.name).strong()).truncate());
                ui.label(format!("{} × {} px", asset.width, asset.height));
            });
        });
        if self.crop.is_some() {
            ui.separator();
            ui.strong("Original image");
            let corners = geometry.source_corners();
            let center = [
                (corners[0][0] + corners[2][0]) / 2.,
                (corners[0][1] + corners[2][1]) / 2.,
            ];
            let mut x = center[0];
            let mut y = center[1];
            let oldw = (geometry.source[0].powi(2) + geometry.source[1].powi(2)).sqrt();
            let mut w = oldw;
            let oldangle = geometry.source[1].atan2(geometry.source[0]).to_degrees();
            let mut angle = oldangle;
            egui::Grid::new("crop-source-transform")
                .num_columns(4)
                .spacing([7., 8.])
                .show(ui, |ui| {
                    ui.label("X");
                    number(ui, &mut x, " mm");
                    ui.label("Y");
                    number(ui, &mut y, " mm");
                    ui.end_row();
                    ui.label("W");
                    number(ui, &mut w, " mm");
                    ui.end_row();
                    theme::icon(ui, Icon::Rotate, 20.);
                    number(ui, &mut angle, "°");
                    ui.end_row();
                });
            geometry.translate_source(x - center[0], y - center[1]);
            geometry.scale_source(w.clamp(1., 5000.) / oldw, [x, y]);
            geometry.rotate_source(
                super::objects::constrained_angle(angle, false) - oldangle,
                [x, y],
            );
            geometry.write(&mut self.doc.pages[self.page].objects[index]);
        } else if ui.button("Crop image").clicked() {
            self.start_crop();
        }
        ui.separator();
        if zine::vector::is_svg(std::path::Path::new(&asset.path)) {
            ui.strong("Vector source");
            ui.label("SVG artwork scales independently of print resolution.");
        } else {
            ui.strong("Resolution");
            let ppi = geometry.effective_ppi(&asset);
            ui.label(format!(
                "{ppi:.0} ppi · {}",
                if ppi >= 300. {
                    "Good for print"
                } else {
                    "Below 300 ppi"
                }
            ));
        }
        ui.separator();
        ui.strong("Appearance");
        if let ObjectKind::Image {
            stroke,
            stroke_width,
            ..
        } = &mut self.doc.pages[self.page].objects[index].kind
        {
            appearance_controls(
                ui,
                &mut self.colors,
                original.id,
                None,
                stroke,
                stroke_width,
            );
        }
    }

    fn inspect_text_or_shape_details(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        original: &Object,
    ) {
        let is_continuation = self.doc.pages.iter().flat_map(|p| &p.objects).any(
            |o| matches!(o.kind,ObjectKind::Text{next_frame:Some(next),..} if next==original.id),
        );
        let object = &mut self.doc.pages[self.page].objects[index];
        ui.separator();
        match &mut object.kind {
            ObjectKind::Text {
                text,
                color,
                alignment,
                runs,
                box_style,
                ..
            } => {
                ui.horizontal(|ui| {
                    ui.label("Text color");
                    self.colors
                        .picker(ui, color, colors::Target::Text(object.id));
                });
                ui.horizontal(|ui| {
                    for (icon, value, label) in [
                        (Icon::TextAlignLeft, TextAlign::Left, "Align text left"),
                        (Icon::TextAlignCenter, TextAlign::Center, "Center text"),
                        (Icon::TextAlignRight, TextAlign::Right, "Align text right"),
                    ] {
                        if icon_button(ui, icon, 30., *alignment == value, true, label).clicked() {
                            *alignment = value;
                        }
                    }
                });
                ui.separator();
                ui.strong("Frame appearance");
                appearance_controls(
                    ui,
                    &mut self.colors,
                    object.id,
                    Some((&mut box_style.fill_enabled, &mut box_style.fill)),
                    &mut box_style.stroke,
                    &mut box_style.stroke_width,
                );
                ui.separator();
                ui.label("Content");
                if is_continuation {
                    ui.label(
                        RichText::new("Edit this frame on the page, or edit the full story.")
                            .small()
                            .color(MUTED),
                    );
                } else {
                    let mut buffer = text.clone();
                    let changed = egui::ScrollArea::vertical()
                        .id_salt("story-content")
                        .max_height(160.)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut buffer)
                                    .desired_width(238.)
                                    .desired_rows(4),
                            )
                            .changed()
                        })
                        .inner;
                    if changed {
                        let end = text.len();
                        zine::typography::replace_story_text(text, runs, 0..end, &buffer);
                    }
                }
                if ui.button("Edit on page").clicked() {
                    self.begin_text_edit(self.page, original.id);
                }
            }
            ObjectKind::Rectangle {
                color,
                fill_enabled,
                stroke,
                stroke_width,
                ..
            }
            | ObjectKind::Shape {
                color,
                fill_enabled,
                stroke,
                stroke_width,
                ..
            } => {
                ui.strong("Appearance");
                let line = matches!(
                    original.kind,
                    ObjectKind::Shape {
                        shape: ShapeKind::Line,
                        ..
                    }
                );
                appearance_controls(
                    ui,
                    &mut self.colors,
                    object.id,
                    if line {
                        None
                    } else {
                        Some((fill_enabled, color))
                    },
                    stroke,
                    stroke_width,
                );
            }
            _ => {}
        }
        if matches!(original.kind, ObjectKind::Text { .. }) {
            self.text_flow_controls(ui, original.id);
        }
    }

    fn arrange_controls(&mut self, ui: &mut egui::Ui) -> bool {
        ui.separator();
        ui.strong("Arrange");
        let mut removed = false;
        ui.horizontal(|ui| {
            for (icon, tip, arrangement) in [
                (
                    Icon::Back,
                    "Send selection to back",
                    grouping::Arrangement::Back,
                ),
                (
                    Icon::Backward,
                    "Send selection backward",
                    grouping::Arrangement::Backward,
                ),
                (
                    Icon::Forward,
                    "Bring selection forward",
                    grouping::Arrangement::Forward,
                ),
                (
                    Icon::Front,
                    "Bring selection to front",
                    grouping::Arrangement::Front,
                ),
            ] {
                if icon_button(ui, icon, 47., false, true, tip).clicked() {
                    self.arrange_selection(arrangement);
                    removed = true;
                }
            }
        });
        let ids = self.selected_ids();
        let grouped = ids.len() > 1
            && self.doc.pages[self.page]
                .objects
                .iter()
                .filter(|o| ids.contains(&o.id))
                .all(|o| {
                    o.group_id.is_some()
                        && o.group_id
                            == self.doc.pages[self.page]
                                .objects
                                .iter()
                                .find(|o| Some(o.id) == self.selected)
                                .and_then(|o| o.group_id)
                });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    ids.len() > 1,
                    egui::Button::new(if grouped { "Ungroup" } else { "Group" }),
                )
                .clicked()
            {
                if grouped {
                    self.ungroup_selection();
                } else {
                    self.group_selection();
                }
                removed = true;
            }
            if ui.button("Duplicate").clicked() {
                self.duplicate_selection();
                removed = true;
            }
            if ui.button("Delete").clicked() {
                self.delete_selection();
                removed = true;
            }
        });
        removed
    }
}
fn appearance_controls(
    ui: &mut egui::Ui,
    colors: &mut colors::ColorControls,
    id: u64,
    fill: Option<(&mut bool, &mut [u8; 3])>,
    stroke: &mut Option<[u8; 3]>,
    stroke_width: &mut f32,
) {
    if let Some((enabled, color)) = fill {
        ui.horizontal(|ui| {
            ui.checkbox(enabled, "Fill");
            if *enabled {
                colors.picker(ui, color, colors::Target::Fill(id));
            }
        });
    }
    ui.horizontal(|ui| {
        let mut enabled = stroke.is_some();
        if ui.checkbox(&mut enabled, "Stroke").changed() {
            *stroke = if enabled { Some([35, 37, 39]) } else { None };
        }
        if let Some(color) = stroke {
            colors.picker(ui, color, colors::Target::Stroke(id));
            ui.add(
                super::fine_drag::DragValue::new(stroke_width)
                    .range(0.01..=30.)
                    .speed(0.1)
                    .suffix(" mm"),
            );
        }
    });
}
fn number(ui: &mut egui::Ui, value: &mut f32, suffix: &str) -> bool {
    ui.add_sized(
        [78., 28.],
        super::fine_drag::DragValue::new(value)
            .speed(0.2)
            .suffix(suffix),
    )
    .changed()
}

#[cfg(test)]
mod crop_action_tests {
    use super::*;

    #[test]
    fn crop_buttons_transform_original_keep_frame_and_cancel_restores() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.path = None;
        let id = app.doc.id();
        app.doc.assets.push(Asset {
            id,
            name: "Landscape".into(),
            path: "media/test.png".into(),
            width: 1200,
            height: 800,
            folder: String::new(),
            tags: vec![],
        });
        app.place_image(id);
        let original = app.doc.pages[0].objects[0].clone();
        app.start_crop();
        let mut expected = app.selected_image().unwrap().2;
        let frame = expected.frame;
        let render = |app: &mut ZineApp, events: Vec<egui::Event>| {
            let mut points = [egui::Pos2::ZERO; 6];
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::top("test_crop_toolbar").show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            points = app.crop_controls(ui).map(|response| response.rect.center());
                        });
                    });
                    egui::CentralPanel::default().show(ctx, |_| {});
                },
            );
            (output, points)
        };
        for action in 0..5 {
            let (_, points) = render(&mut app, vec![]);
            let point = points[if action == 4 { 1 } else { action + 2 }];
            for pressed in [true, false] {
                render(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            if action == 4 {
                break;
            }
            let corners = expected.source_corners();
            let center = [
                (corners[0][0] + corners[2][0]) / 2.,
                (corners[0][1] + corners[2][1]) / 2.,
            ];
            match action {
                0 => expected.rotate_source(-90., center),
                1 => expected.rotate_source(90., center),
                2 => expected.mirror_source(true),
                _ => expected.mirror_source(false),
            }
            let actual = app.selected_image().unwrap().2;
            assert_eq!(actual.frame, frame);
            for (a, b) in actual.source.into_iter().zip(expected.source) {
                assert!((a - b).abs() < 0.001);
            }
            app.doc.validate().unwrap();
        }
        assert_eq!(app.doc.pages[0].objects[0], original);
        assert!(app.crop.is_none());
    }
}

#[cfg(test)]
mod tab_tests {
    use super::*;

    #[test]
    fn selection_opens_element_tab_and_manual_page_switch_keeps_selection() {
        let ctx = egui::Context::default();
        let mut app = super::test_support::blank_app(&ctx);
        app.mode = Mode::Edit;
        app.add_object(Tool::Rectangle);
        let id = app.selected.unwrap();
        let render = |app: &mut ZineApp| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 700.),
                    )),
                    ..Default::default()
                },
                |ctx| app.inspector(ctx),
            );
        };
        render(&mut app);
        assert_eq!(app.inspector_tab, InspectorTab::Element);
        app.inspector_tab = InspectorTab::Page;
        render(&mut app);
        assert_eq!(app.inspector_tab, InspectorTab::Page);
        assert_eq!(app.selected, Some(id));
        // Selecting the same element again still opens Element.
        app.select_object(0, id, false, false);
        assert_eq!(app.inspector_tab, InspectorTab::Element);
        app.selected = None;
        render(&mut app);
        assert_eq!(app.inspector_tab, InspectorTab::Page);
    }
}
