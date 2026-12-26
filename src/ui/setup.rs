use super::*;

impl ZineApp {
    pub(super) fn setup(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("setup_settings")
            .exact_width(320.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(super::theme::PANEL)
                    .inner_margin(24.),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.setup_controls(ui));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PASTEBOARD).inner_margin(0.))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 46.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_height(46.);
                        ui.add_space(16.);
                        ui.label(RichText::new("Document preview").color(MUTED));
                        if self.setup_size.is_some() {
                            ui.label(
                                RichText::new("Proposed page size")
                                    .color(Color32::from_rgb(220, 175, 105)),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(16.);
                            if ui
                                .add_sized(
                                    [145., 34.],
                                    egui::Button::new("Start designing").fill(BLUE),
                                )
                                .clicked()
                            {
                                self.mode = Mode::Edit;
                            }
                        });
                    },
                );
                // Preview a pending format without changing the saved document.
                let original = self.setup_size.map(|size| {
                    let doc = self.doc.clone();
                    if self.resize_scale {
                        self.scale_objects_for_page_size(size);
                    }
                    self.doc.settings.width = size[0];
                    self.doc.settings.height = size[1];
                    self.document_revision = self.document_revision.wrapping_add(1);
                    doc
                });
                self.document_view(ui, ctx);
                if let Some(original) = original {
                    self.doc = original;
                    self.document_revision = self.document_revision.wrapping_add(1);
                }
            });
    }

    fn setup_controls(&mut self, ui: &mut egui::Ui) {
        ui.add_space(0.);
        ui.heading(RichText::new("Setup").strong());
        ui.label(RichText::new("Set the format for your zine").color(MUTED));
        ui.add_space(10.);
        ui.separator();
        ui.add_space(12.);
        self.setup_dimensions(ui);
        self.setup_page_count(ui);
        ui.horizontal(|ui| {
            ui.add_sized([104., 30.], egui::Label::new("Spread mode"));
            if ui
                .checkbox(&mut self.doc.settings.facing, "")
                .on_hover_text("Show facing pages as spreads. Turn off to show single pages.")
                .changed()
            {
                self.canvas_scroll_to = Some(self.page);
            }
        });
        ui.add_space(14.);
        ui.separator();
        ui.label(RichText::new("Margins").strong().color(MUTED));

        let settings = &mut self.doc.settings;
        let inside_label = if settings.facing { "Inside" } else { "Left" };
        let outside_label = if settings.facing { "Outside" } else { "Right" };
        egui::Grid::new("margins")
            .spacing([12., 6.])
            .show(ui, |ui| {
                for (label, value) in [
                    (inside_label, &mut settings.margin_inside),
                    (outside_label, &mut settings.margin_outside),
                    ("Top", &mut settings.margin_top),
                    ("Bottom", &mut settings.margin_bottom),
                ] {
                    ui.add_sized([100., 30.], egui::Label::new(label));
                    ui.add_sized(
                        [112., 30.],
                        super::fine_drag::DragValue::new(value)
                            .range(0.0..=50.)
                            .suffix("   mm"),
                    );
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            ui.add_space(210.);
            super::theme::icon_button(
                ui,
                super::theme::Icon::Link,
                28.,
                false,
                false,
                "Link margins · coming soon",
            );
        });
        ui.add_space(8.);
        ui.separator();
        ui.horizontal(|ui| {
            ui.add_sized([104., 30.], egui::Label::new("Bleed"));
            ui.add(
                super::fine_drag::DragValue::new(&mut settings.bleed)
                    .range(0.0..=20.)
                    .suffix(" mm"),
            );
        });
        ui.horizontal(|ui| {
            ui.add_sized([104., 30.], egui::Label::new("Background"));
            self.colors
                .picker(ui, &mut settings.background, colors::Target::Document);
        });
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.add_sized([104., 30.], egui::Label::new("Units"));
            ui.add_enabled_ui(false, |ui| {
                egui::ComboBox::from_id_salt("units")
                    .selected_text("Millimeters")
                    .width(120.)
                    .show_ui(ui, |ui| {
                        ui.label("Inches");
                    });
            })
            .response
            .on_hover_text("Additional measurement units are coming soon");
        });
        self.print_output_controls(ui);
    }

    fn print_output_controls(&mut self, ui: &mut egui::Ui) {
        use zine::color::{validate_cmyk_profile, BUILTIN_PROFILES};
        ui.add_space(16.);
        ui.separator();
        ui.label(RichText::new("Print output").strong().color(MUTED));
        let print = &mut self.doc.settings.print;
        ui.horizontal(|ui| {
            ui.radio_value(&mut print.mode, PrintColorMode::Rgb, "RGB review");
            ui.radio_value(&mut print.mode, PrintColorMode::Cmyk, "CMYK print");
        });
        ui.radio_value(&mut print.mode, PrintColorMode::PdfX4, "PDF/X-4");
        if print.mode == PrintColorMode::PdfX4 {
            ui.label(RichText::new("CMYK with retained transparency. Built-in checks run on export; independent PDF/X preflight is required for certification.").small().color(MUTED));
        }
        ui.add_enabled_ui(print.mode != PrintColorMode::Rgb, |ui| {
            ui.label("Output profile");
            let selected_name = if print.profile == "custom" {
                print.custom_profile.as_ref().map(|p| p.name.as_str()).unwrap_or("Import a custom profile")
            } else {
                BUILTIN_PROFILES.iter().find(|p| p.id == print.profile).map(|p| p.name).unwrap_or("Select a profile")
            };
            egui::ComboBox::from_id_salt("print_profile").width(ui.available_width()).selected_text(selected_name).show_ui(ui, |ui| {
                for profile in BUILTIN_PROFILES {
                    ui.selectable_value(&mut print.profile, profile.id.to_owned(), profile.name);
                }
                if let Some(custom) = &print.custom_profile {
                    ui.selectable_value(&mut print.profile, "custom".to_owned(), format!("Custom: {}", custom.name));
                }
            });
            if let Some(profile) = BUILTIN_PROFILES.iter().find(|p| p.id == print.profile) {
                ui.label(RichText::new(profile.description).small().color(MUTED));
            } else if let Some(custom) = &print.custom_profile {
                ui.label(RichText::new(format!("Custom CMYK profile · {} KB", custom.bytes.len() / 1024)).small().color(MUTED));
            }
            if ui.button("Import ICC profile…").clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("CMYK ICC profile", &["icc", "icm"]).pick_file() {
                    let result = (|| {
                        let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
                        if metadata.len() > 16 * 1024 * 1024 {
                            return Err("ICC profile must be 16 MB or smaller.".to_owned());
                        }
                        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                        validate_cmyk_profile(&bytes)?;
                        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                        Ok(IccProfile {name, bytes})
                    })();
                    match result {
                        Ok(profile) => {
                            self.status = format!("Imported CMYK profile: {}", profile.name);
                            print.custom_profile = Some(profile);
                            print.profile = "custom".into();
                        }
                        Err(error) => self.status = format!("ICC profile import failed: {error}"),
                    }
                }
            }
            ui.label(RichText::new("Choose the profile requested by your printer. Built-in profiles cover common coated and uncoated papers.").small().color(MUTED));
        });
        ui.add_space(4.);
        ui.label(RichText::new("Images and layout colors are treated as sRGB. CMYK export uses relative colorimetric conversion with black-point compensation.").small().color(MUTED));
        ui.label(
            RichText::new("The canvas remains an RGB preview; request a proof before a print run.")
                .small()
                .color(MUTED),
        );
    }

    fn setup_dimensions(&mut self, ui: &mut egui::Ui) {
        let mut size = self
            .setup_size
            .unwrap_or([self.doc.settings.width, self.doc.settings.height]);
        let old_size = size;
        let preset = match size {
            [148., 210.] => "A5",
            [210., 297.] => "A4",
            [148., 148.] => "Square",
            _ => "Custom",
        };
        ui.horizontal(|ui| {
            ui.add_sized([104., 30.], egui::Label::new("Page size"));
            egui::ComboBox::from_id_salt("preset")
                .selected_text(preset)
                .width(152.)
                .show_ui(ui, |ui| {
                    for (name, value) in [
                        ("A5", [148., 210.]),
                        ("A4", [210., 297.]),
                        ("Square", [148., 148.]),
                    ] {
                        ui.selectable_value(&mut size, value, name);
                    }
                });
        });
        egui::Grid::new("dimensions")
            .num_columns(2)
            .spacing([12., 8.])
            .show(ui, |ui| {
                ui.add_sized([100., 30.], egui::Label::new("Width"));
                ui.add_sized(
                    [152., 30.],
                    super::fine_drag::DragValue::new(&mut size[0])
                        .range(25.0..=1000.)
                        .suffix(" mm"),
                );
                ui.end_row();
                ui.add_sized([100., 30.], egui::Label::new("Height"));
                ui.add_sized(
                    [152., 30.],
                    super::fine_drag::DragValue::new(&mut size[1])
                        .range(25.0..=1000.)
                        .suffix(" mm"),
                );
                ui.end_row();
            });
        ui.horizontal(|ui| {
            ui.add_sized([84., 30.], egui::Label::new("Orientation"));
            if ui
                .selectable_label(size[1] >= size[0], "Portrait")
                .clicked()
                && size[0] > size[1]
            {
                size.swap(0, 1);
            }
            if ui
                .selectable_label(size[0] > size[1], "Landscape")
                .clicked()
                && size[0] < size[1]
            {
                size.swap(0, 1);
            }
        });
        if size != old_size {
            if self.doc.pages.iter().any(|page| !page.objects.is_empty()) {
                self.setup_size = Some(size);
            } else {
                self.doc.settings.width = size[0];
                self.doc.settings.height = size[1];
            }
        }
        if self.setup_size.is_some() {
            self.setup_resize_choice(ui, size);
        }
    }

    fn setup_resize_choice(&mut self, ui: &mut egui::Ui, size: [f32; 2]) {
        ui.group(|ui| {
            ui.label("Apply page size change");
            ui.radio_value(
                &mut self.resize_scale,
                false,
                "Keep object sizes and positions",
            );
            ui.radio_value(&mut self.resize_scale, true, "Scale objects with the page");
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    if self.resize_scale {
                        self.scale_objects_for_page_size(size);
                    }
                    self.doc.settings.width = size[0];
                    self.doc.settings.height = size[1];
                    self.setup_size = None;
                }
                if ui.button("Cancel").clicked() {
                    self.setup_size = None;
                }
            });
        });
    }

    fn setup_page_count(&mut self, ui: &mut egui::Ui) {
        let blank = self.doc.pages.iter().all(|page| page.objects.is_empty());
        ui.horizontal(|ui| {
            if blank {
                ui.add_sized([104., 30.], egui::Label::new("Pages"));
                let mut count = self.doc.pages.len();
                if ui
                    .add(super::fine_drag::DragValue::new(&mut count).range(1..=500))
                    .changed()
                {
                    while self.doc.pages.len() < count {
                        self.doc.add_page();
                    }
                    self.doc.pages.truncate(count);
                    self.page = self.page.min(count - 1);
                    self.selected = None;
                }
            } else {
                ui.label(format!("{} pages", self.doc.pages.len()));
                if ui.small_button("+ Add").clicked() {
                    self.doc.add_page();
                }
            }
        });
    }

    fn scale_objects_for_page_size(&mut self, size: [f32; 2]) {
        let sx = size[0] / self.doc.settings.width;
        let sy = size[1] / self.doc.settings.height;
        let assets = &self.doc.assets;
        for page in &mut self.doc.pages {
            for object in &mut page.objects {
                if let ObjectKind::Image { asset_id, .. } = object.kind {
                    if let Some(asset) = assets.iter().find(|a| a.id == asset_id) {
                        if let Some(mut g) = ImageGeometry::resolve(object, asset) {
                            g.resize_frame([0., 0., g.frame.width * sx, g.frame.height * sy], true);
                            g.frame.x = object.x * sx;
                            g.frame.y = object.y * sy;
                            g.write(object);
                            continue;
                        }
                    }
                }
                object.x *= sx;
                object.y *= sy;
                object.width *= sx;
                object.height *= sy;
                if let ObjectKind::Text { size, .. } = &mut object.kind {
                    *size *= sx.min(sy);
                }
            }
        }
    }
}
