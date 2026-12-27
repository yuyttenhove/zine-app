use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum MediaCategory {
    #[default]
    Images,
    Vectors,
    Fonts,
}
pub(super) struct MediaState {
    pub category: MediaCategory,
    pub font: Option<u64>,
    pub strip_scroll: f32,
    pub folder_draft: String,
    pub rename: Option<(String, String)>,
    pub selected_assets: HashSet<u64>,
    pub asset_anchor: Option<u64>,
}
impl Default for MediaState {
    fn default() -> Self {
        Self {
            category: MediaCategory::Images,
            font: None,
            strip_scroll: 0.,
            folder_draft: String::new(),
            rename: None,
            selected_assets: HashSet::new(),
            asset_anchor: None,
        }
    }
}
fn media_kind(asset: &Asset) -> usize {
    match std::path::Path::new(&asset.path)
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => 1,
        "svg" => 2,
        _ => 0,
    }
}
fn normalized_folder(folder: &str) -> Result<String, String> {
    let parts: Vec<_> = folder.split('/').map(str::trim).collect();
    if parts.is_empty()
        || parts.iter().any(|part| {
            part.is_empty() || [".", ".."].contains(part) || part.contains(['\\', '\0'])
        })
    {
        return Err("Use a folder name or a path such as Travel/Coast.".into());
    }
    Ok(parts.join("/"))
}
fn in_folder(path: &str, folder: &str) -> bool {
    path == folder || path.starts_with(&format!("{folder}/"))
}

impl ZineApp {
    /// Paint on a noninteractive layer so the thumbnail cannot steal the drop.
    pub(super) fn media_drag_preview(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.primary_down()) {
            return;
        }
        let Some(id) = egui::DragAndDrop::payload::<u64>(ctx) else {
            return;
        };
        let Some(pointer) = ctx.pointer_latest_pos() else {
            return;
        };
        let Some(asset) = self.doc.assets.iter().find(|asset| asset.id == *id) else {
            return;
        };
        let source_size = egui::vec2(asset.width.max(1) as f32, asset.height.max(1) as f32);
        let size = source_size * (132. / source_size.x).min(100. / source_size.y);
        let rect = egui::Rect::from_center_size(pointer, size);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("media_drag_preview"),
        ));
        painter.rect_filled(
            rect.expand(3.).translate(egui::vec2(3., 4.)),
            3.,
            Color32::from_black_alpha(95),
        );
        painter.rect_filled(rect.expand(2.), 2., theme::PANEL);
        if let Some(texture) = self.texture(ctx, *id) {
            painter.image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::from_white_alpha(225),
            );
        } else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Loading…",
                egui::FontId::proportional(12.),
                MUTED,
            );
        }
        painter.rect_stroke(
            rect.expand(2.),
            2.,
            egui::Stroke::new(1.5_f32, BLUE),
            egui::StrokeKind::Outside,
        );
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    pub(super) fn library(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("media_toolbar")
            .exact_height(54.)
            .show(ctx, |ui| self.library_toolbar(ui));
        egui::SidePanel::left("library_sidebar")
            .exact_width(216.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(super::theme::PANEL)
                    .inner_margin(16.),
            )
            .show(ctx, |ui| self.library_sidebar(ui));
        egui::SidePanel::right("asset_details")
            .exact_width(292.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(super::theme::PANEL)
                    .inner_margin(16.),
            )
            .show(ctx, |ui| self.library_details(ui, ctx));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(super::theme::PANEL)
                    .inner_margin(12.),
            )
            .show(ctx, |ui| self.library_contact_sheet(ui, ctx));
    }

    fn library_toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(16.);
            ui.label(RichText::new("Project media").size(17.).strong());
            ui.separator();
            ui.label(format!(
                "{} images · {} fonts",
                self.doc.assets.len(),
                self.doc.fonts.iter().filter(|font| font.imported).count()
            ));
            ui.add_space(16.);
            egui::Frame::new()
                .stroke(egui::Stroke::new(1_f32, Color32::from_gray(102)))
                .corner_radius(3.)
                .inner_margin(egui::Margin::symmetric(8, 0))
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(216., ui.spacing().interact_size.y),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            super::theme::icon(ui, super::theme::Icon::Search, 16.);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("Search media")
                                    .desired_width(190.)
                                    .margin(egui::Margin::symmetric(2, 4))
                                    .vertical_align(egui::Align::Center)
                                    .frame(false),
                            );
                        },
                    );
                });
            ui.add_space(10.);
            ui.selectable_value(&mut self.unused, false, "All");
            ui.selectable_value(&mut self.unused, true, "Unused");
            ui.separator();
            ui.label("Grid size");
            super::theme::icon(ui, super::theme::Icon::Grid, 15.);
            ui.scope(|ui| {
                ui.spacing_mut().slider_width = 150.;
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(110);
                ui.visuals_mut().widgets.inactive.bg_stroke =
                    egui::Stroke::new(1_f32, Color32::from_gray(165));
                ui.add(egui::Slider::new(&mut self.grid_size, 64.0..=420.).show_value(false));
            });
            super::theme::icon(ui, super::theme::Icon::Grid, 21.);
            ui.separator();
            if ui
                .add_enabled(self.job.is_none(), egui::Button::new("Paste image"))
                .clicked()
            {
                self.media.category = MediaCategory::Images;
                self.paste_image();
            }
            if ui
                .add_enabled(
                    self.job.is_none(),
                    egui::Button::new(if self.media.category == MediaCategory::Fonts {
                        "Add font…"
                    } else {
                        "Import media"
                    }),
                )
                .clicked()
            {
                if self.media.category == MediaCategory::Fonts {
                    self.start_media_import(super::media_import::Input::FontsDialog);
                } else {
                    self.import(None);
                }
            }
            let selected = self.selected_asset_ids();
            if ui
                .add_enabled(
                    self.job.is_none() && !selected.is_empty(),
                    egui::Button::new("Delete"),
                )
                .on_hover_text("Remove selected unused images from the media library")
                .clicked()
            {
                self.delete_selected_assets();
            }
        });
    }

    fn library_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.);
        ui.label(RichText::new("Library").size(16.).strong());
        ui.add_space(10.);
        for (category, label, icon, count) in [
            (
                MediaCategory::Images,
                "Images",
                theme::Icon::Image,
                self.doc
                    .assets
                    .iter()
                    .filter(|asset| media_kind(asset) != 2)
                    .count(),
            ),
            (
                MediaCategory::Vectors,
                "Vector graphics",
                theme::Icon::Rectangle,
                self.doc
                    .assets
                    .iter()
                    .filter(|asset| media_kind(asset) == 2)
                    .count(),
            ),
            (
                MediaCategory::Fonts,
                "Fonts",
                theme::Icon::Text,
                self.doc.fonts.iter().filter(|font| font.imported).count(),
            ),
        ] {
            if library_filter_row(ui, self.media.category == category, label, count, icon).clicked()
            {
                self.media.category = category;
                self.unused = false;
                self.folder.clear();
                self.asset = None;
                self.media.selected_assets.clear();
                self.media.asset_anchor = None;
                self.media.font = None;
            }
        }
        let unused_count = if self.media.category == MediaCategory::Fonts {
            self.doc
                .fonts
                .iter()
                .filter(|font| font.imported && self.font_usage(font.id).is_empty())
                .count()
        } else {
            self.doc
                .assets
                .iter()
                .filter(|asset| {
                    self.doc.usage(asset.id).is_empty()
                        && match self.media.category {
                            MediaCategory::Images => media_kind(asset) != 2,
                            MediaCategory::Vectors => media_kind(asset) == 2,
                            MediaCategory::Fonts => false,
                        }
                })
                .count()
        };
        if library_filter_row(
            ui,
            self.unused,
            "Unused",
            unused_count,
            super::theme::Icon::Ellipse,
        )
        .clicked()
        {
            self.unused = true;
        }

        if self.media.category == MediaCategory::Fonts {
            return;
        }
        ui.add_space(18.);
        ui.separator();
        ui.strong("Folders");
        let folders = self.media_folders();
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.media.folder_draft)
                    .hint_text("New folder")
                    .desired_width(125.),
            );
            if ui
                .small_button("+")
                .on_hover_text("Create folder; use / for subfolders")
                .clicked()
                || response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                let draft = self.media.folder_draft.clone();
                match self.create_media_folder(&draft) {
                    Ok(path) => {
                        self.folder = path;
                        self.media.folder_draft.clear();
                    }
                    Err(error) => self.status = error,
                }
            }
        });
        for folder in folders {
            let count = self
                .doc
                .assets
                .iter()
                .filter(|asset| in_folder(&asset.folder, &folder))
                .count();
            let response = library_filter_row(
                ui,
                self.folder == folder,
                &folder,
                count,
                super::theme::Icon::Folder,
            );
            if response.clicked() {
                self.folder = if self.folder == folder {
                    String::new()
                } else {
                    folder.clone()
                };
            }
            if response.dnd_hover_payload::<u64>().is_some() {
                ui.painter().rect_stroke(
                    response.rect,
                    3.,
                    egui::Stroke::new(1.5_f32, BLUE),
                    egui::StrokeKind::Inside,
                );
            }
            if let Some(id) = response.dnd_release_payload::<u64>() {
                if let Some(asset) = self.doc.assets.iter_mut().find(|asset| asset.id == *id) {
                    asset.folder = folder.clone();
                    self.status = format!("Moved {} to {folder}.", asset.name);
                }
            }
            response.context_menu(|ui| {
                if ui.button("Rename folder…").clicked() {self.media.rename=Some((folder.clone(),folder.clone()));ui.close_menu();}
                if ui.button("Delete folder").on_hover_text("Move its assets into its parent folder; keep originals and page placements").clicked() {self.delete_media_folder(&folder);ui.close_menu();}
            });
        }
        if let Some((old, mut draft)) = self.media.rename.take() {
            ui.separator();
            ui.label(format!("Rename {old}"));
            ui.text_edit_singleline(&mut draft);
            let mut retain = true;
            ui.horizontal(|ui| {
                if ui.button("Rename").clicked() {
                    match self.rename_media_folder(&old, &draft) {
                        Ok(()) => retain = false,
                        Err(error) => self.status = error,
                    }
                }
                if ui.button("Cancel").clicked() {
                    retain = false;
                }
            });
            if retain {
                self.media.rename = Some((old, draft));
            }
        }
    }

    pub(super) fn media_folders(&self) -> Vec<String> {
        let mut folders = std::collections::BTreeSet::new();
        for folder in self
            .doc
            .folders
            .iter()
            .chain(self.doc.assets.iter().map(|asset| &asset.folder))
            .filter(|folder| !folder.is_empty())
        {
            let mut path = String::new();
            for part in folder.split('/') {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(part);
                folders.insert(path.clone());
            }
        }
        folders.into_iter().collect()
    }
    fn create_media_folder(&mut self, name: &str) -> Result<String, String> {
        let name = normalized_folder(name)?;
        if self.media_folders().contains(&name) {
            return Err("A folder with that path already exists.".into());
        }
        self.doc.folders.push(name.clone());
        self.doc.folders = self.media_folders();
        self.status = format!("Created folder {name}.");
        Ok(name)
    }
    fn rename_media_folder(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = normalized_folder(new)?;
        if new == old {
            return Ok(());
        }
        if in_folder(&new, old) {
            return Err("A folder cannot be moved inside itself.".into());
        }
        if self.media_folders().contains(&new) {
            return Err("A folder with that path already exists.".into());
        }
        let rename = |path: &str| {
            if in_folder(path, old) {
                format!("{new}{}", &path[old.len()..])
            } else {
                path.to_string()
            }
        };
        self.doc.folders = self
            .media_folders()
            .iter()
            .map(|path| rename(path))
            .collect();
        for asset in &mut self.doc.assets {
            asset.folder = rename(&asset.folder);
        }
        self.folder = rename(&self.folder);
        self.doc.folders = self.media_folders();
        self.status = format!("Renamed folder to {new}.");
        Ok(())
    }
    fn delete_media_folder(&mut self, folder: &str) {
        let parent = folder
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent)
            .to_string();
        self.doc.folders = self
            .media_folders()
            .into_iter()
            .filter(|path| !in_folder(path, folder))
            .collect();
        for asset in &mut self.doc.assets {
            if in_folder(&asset.folder, folder) {
                asset.folder = parent.clone();
            }
        }
        if in_folder(&self.folder, folder) {
            self.folder = parent;
        }
        self.status = "Folder deleted; its assets were moved to the parent folder.".into();
    }

    fn library_details(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.media.category == MediaCategory::Fonts {
            self.font_details(ui, ctx);
            return;
        }
        ui.add_space(10.);
        ui.label(RichText::new("Asset details").size(17.).strong());
        ui.separator();
        let Some(id) = self.asset else {
            ui.label(RichText::new("Select a photograph to inspect and organize it.").color(MUTED));
            return;
        };
        if let Some(texture) = self.texture(ctx, id) {
            let width = ui.available_width();
            ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(width, width * 0.7)));
        }
        let Some(index) = self.doc.assets.iter().position(|asset| asset.id == id) else {
            return;
        };
        let usage = self.doc.usage(id);
        let folders = self.media_folders();
        let asset = &mut self.doc.assets[index];
        ui.add_space(5.);
        ui.add(
            egui::TextEdit::singleline(&mut asset.name)
                .font(egui::TextStyle::Heading)
                .desired_width(ui.available_width()),
        );
        ui.label(format!("{} × {} px", asset.width, asset.height));
        ui.label(
            RichText::new(
                ["JPEG original", "PNG original", "SVG vector original"][media_kind(asset)],
            )
            .color(MUTED),
        );
        ui.add_space(12.);
        ui.separator();
        ui.label("Move to folder");
        egui::ComboBox::from_id_salt("asset-folder")
            .selected_text(if asset.folder.is_empty() {
                "Unfiled"
            } else {
                &asset.folder
            })
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut asset.folder, String::new(), "Unfiled");
                for folder in folders {
                    ui.selectable_value(&mut asset.folder, folder.clone(), folder);
                }
            });
        ui.add_space(10.);
        ui.separator();
        ui.strong("Used in document");
        if usage.is_empty() {
            ui.label(RichText::new("Not placed yet").color(MUTED));
        }
        for page in &usage {
            if ui.link(format!("Page {}", page + 1)).clicked() {
                self.page = *page;
                self.selected = None;
                self.inspector_tab = InspectorTab::Page;
                self.canvas_scroll_to = Some(*page);
                self.mode = Mode::Edit;
            }
        }
        ui.add_space(12.);
        ui.label(
            RichText::new("Original copied to project assets")
                .small()
                .color(MUTED),
        );
        if ui.button("Place on current page").clicked() {
            self.place_image(id);
        }
        ui.add_enabled(false, egui::Button::new("Reveal original"))
            .on_hover_text("Coming soon");
        if usage.is_empty() && ui.button("Remove unused asset").clicked() {
            self.doc.assets.retain(|asset| asset.id != id);
            self.asset = None;
            self.textures.remove(&id);
            self.texture_used.remove(&id);
            self.thumbnails.remove(&id);
            self.thumbnail_used.remove(&id);
            self.status = "Removed from catalog. Managed original retained for recovery.".into();
        }
    }

    fn library_contact_sheet(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.media.category == MediaCategory::Fonts {
            self.font_contact_sheet(ui, ctx);
            return;
        }
        let ids = self.filtered_assets();
        let columns = ((ui.available_width() + 14.) / (self.grid_size + 14.))
            .floor()
            .max(1.) as usize;
        if ids.is_empty() {
            egui::ScrollArea::vertical().show(ui, |ui| self.library_empty_state(ui));
        } else {
            let row_height = self.grid_size * 0.72 + 42.;
            let rows = ids.len().div_ceil(columns);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, row_height, rows + 1, |ui, range| {
                    for row in range {
                        if row == rows {
                            ui.label(
                                RichText::new("Drop images here or paste from the clipboard")
                                    .color(MUTED),
                            );
                            continue;
                        }
                        ui.allocate_ui(egui::vec2(ui.available_width(), row_height), |ui| {
                            ui.horizontal(|ui| {
                                for id in &ids[row * columns..((row + 1) * columns).min(ids.len())]
                                {
                                    ui.vertical(|ui| {
                                        self.asset_tile(
                                            ui,
                                            ctx,
                                            *id,
                                            egui::vec2(self.grid_size, self.grid_size * 0.72),
                                            false,
                                        )
                                    });
                                    ui.add_space(6.);
                                }
                            })
                        });
                    }
                });
        }
    }

    fn library_empty_state(&mut self, ui: &mut egui::Ui) {
        ui.add_space(80.);
        ui.vertical_centered(|ui| {
            let heading = if self.doc.assets.is_empty() {
                "Make room for your photographs"
            } else {
                "No matching media"
            };
            ui.heading(heading);
            ui.label("Import JPEG, PNG, SVG, or supported TrueType fonts, then organize your collection here.");
            if ui.button("Import media").clicked() {
                self.import(None);
            }
        });
        ui.add_space(80.);
    }

    fn font_usage(&self, id: u64) -> Vec<usize> {
        self.doc
            .pages
            .iter()
            .enumerate()
            .filter_map(|(page, contents)| {
                contents
                    .objects
                    .iter()
                    .any(|object| match &object.kind {
                        ObjectKind::Text { font, runs, .. } => {
                            *font == TextFont::System(id)
                                || runs
                                    .iter()
                                    .any(|run| run.font == Some(TextFont::System(id)))
                        }
                        _ => false,
                    })
                    .then_some(page)
            })
            .collect()
    }
    fn filtered_fonts(&self) -> Vec<u64> {
        let query = self.search.to_lowercase();
        self.doc
            .fonts
            .iter()
            .filter(|font| font.imported)
            .filter(|font| {
                (query.is_empty()
                    || font.family.to_lowercase().contains(&query)
                    || font.postscript_name.to_lowercase().contains(&query))
                    && (!self.unused || self.font_usage(font.id).is_empty())
            })
            .map(|font| font.id)
            .collect()
    }
    fn use_library_font(&mut self, ctx: &egui::Context, id: u64) {
        if self.selected.is_some_and(|id| {
            self.doc.pages[self.page]
                .objects
                .iter()
                .any(|object| object.id == id && matches!(object.kind, ObjectKind::Text { .. }))
        }) {
            self.apply_text_style(
                ctx,
                super::type_controls::TextChange::Font(TextFont::System(id)),
            );
            self.mode = Mode::Edit;
            self.status = "Font applied to selected text.".into();
        } else {
            self.status = "Select a text box in Layout, then choose this font.".into();
        }
    }
    fn font_tile(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u64, size: egui::Vec2) {
        let Some(font) = self.doc.fonts.iter().find(|font| font.id == id).cloned() else {
            return;
        };
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        ui.painter().rect_filled(rect, 3., Color32::from_gray(31));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Aa Bb",
            super::type_controls::ready_document_font(
                ctx,
                TextFont::System(id),
                (size.y * 0.45).clamp(22., 64.),
            ),
            Color32::WHITE,
        );
        if self.media.font == Some(id) {
            ui.painter().rect_stroke(
                rect,
                3.,
                egui::Stroke::new(2_f32, BLUE),
                egui::StrokeKind::Inside,
            );
        }
        ui.add(
            egui::Label::new(RichText::new(&font.family).font(
                super::type_controls::ready_document_font(ctx, TextFont::System(id), 13.),
            ))
            .truncate(),
        );
        if response.clicked() {
            self.media.font = Some(id);
            self.asset = None;
        }
        if response.double_clicked() {
            self.use_library_font(ctx, id);
        }
        response.on_hover_text(format!(
            "{}\nDouble-click to apply to selected text",
            font.postscript_name
        ));
    }
    fn font_contact_sheet(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let ids = self.filtered_fonts();
        if ids.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(80.); ui.heading("Bring your own typefaces");
                ui.label("Add TTF, OTF, TTC or OTC files with editable TrueType outlines. Fonts are stored in the project; no system installation is needed.");
                if ui.add_enabled(self.job.is_none(), egui::Button::new("Add font…")).clicked() { self.start_media_import(super::media_import::Input::FontsDialog); }
            });
            return;
        }
        let columns = ((ui.available_width() + 14.) / (self.grid_size + 14.))
            .floor()
            .max(1.) as usize;
        let height = self.grid_size * 0.72 + 42.;
        egui::ScrollArea::vertical().show_rows(
            ui,
            height,
            ids.len().div_ceil(columns),
            |ui, rows| {
                for row in rows {
                    ui.horizontal(|ui| {
                        for id in &ids[row * columns..((row + 1) * columns).min(ids.len())] {
                            ui.vertical(|ui| {
                                self.font_tile(
                                    ui,
                                    ctx,
                                    *id,
                                    egui::vec2(self.grid_size, self.grid_size * 0.72),
                                )
                            });
                            ui.add_space(6.);
                        }
                    });
                }
            },
        );
    }
    fn font_details(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(10.);
        ui.heading("Font details");
        ui.separator();
        let Some(font) = self
            .media
            .font
            .and_then(|id| self.doc.fonts.iter().find(|font| font.id == id))
            .cloned()
        else {
            ui.label("Select a font to inspect it.");
            return;
        };
        ui.label(
            RichText::new(&font.family).font(super::type_controls::ready_document_font(
                ctx,
                TextFont::System(font.id),
                24.,
            )),
        );
        ui.label(&font.postscript_name);
        ui.label(format!(
            "{}{}",
            if font.bold { "Bold" } else { "Regular" },
            if font.italic { " · Italic" } else { "" }
        ));
        ui.label(format!(
            "{:.1} KB · embedded in project",
            font.bytes.len() as f32 / 1024.
        ));
        ui.separator();
        ui.label(RichText::new("The quick brown fox\n0123456789").font(
            super::type_controls::ready_document_font(ctx, TextFont::System(font.id), 20.),
        ));
        if ui.button("Apply to selected text").clicked() {
            self.use_library_font(ctx, font.id);
        }
        let usage = self.font_usage(font.id);
        ui.separator();
        ui.strong("Referenced on pages");
        if usage.is_empty() {
            ui.label("Not used yet");
        }
        for page in usage {
            if ui.link(format!("Page {}", page + 1)).clicked() {
                self.page = page;
                self.selected = None;
                self.inspector_tab = InspectorTab::Page;
                self.canvas_scroll_to = Some(page);
                self.mode = Mode::Edit;
            }
        }
    }

    fn selected_asset_ids(&self) -> Vec<u64> {
        let visible: HashSet<u64> = self.filtered_assets().into_iter().collect();
        let mut ids: Vec<u64> = self
            .media
            .selected_assets
            .iter()
            .copied()
            .filter(|id| visible.contains(id))
            .collect();
        ids.sort_unstable();
        ids
    }

    fn asset_selected(&self, id: u64) -> bool {
        self.media.selected_assets.contains(&id)
            || (self.media.selected_assets.is_empty() && self.asset == Some(id))
    }

    fn select_only_asset(&mut self, id: u64) {
        self.media.selected_assets.clear();
        self.media.selected_assets.insert(id);
        self.media.asset_anchor = Some(id);
        self.asset = Some(id);
    }

    fn select_asset_with_modifiers(&mut self, id: u64, modifiers: egui::Modifiers) {
        let toggle = modifiers.ctrl || modifiers.command;
        if modifiers.shift {
            let ordered = self.filtered_assets();
            let anchor = self.media.asset_anchor.unwrap_or(id);
            if let (Some(a), Some(b)) = (
                ordered.iter().position(|candidate| *candidate == anchor),
                ordered.iter().position(|candidate| *candidate == id),
            ) {
                if !toggle {
                    self.media.selected_assets.clear();
                }
                for selected in &ordered[a.min(b)..=a.max(b)] {
                    self.media.selected_assets.insert(*selected);
                }
            } else if !toggle {
                self.media.selected_assets.clear();
                self.media.selected_assets.insert(id);
            }
            self.asset = Some(id);
        } else if toggle {
            if !self.media.selected_assets.remove(&id) {
                self.media.selected_assets.insert(id);
                self.asset = Some(id);
            } else {
                self.asset = self.media.selected_assets.iter().copied().min();
            }
            self.media.asset_anchor = Some(id);
        } else {
            self.select_only_asset(id);
        }
    }

    pub(super) fn delete_selected_assets(&mut self) {
        let selected = self.selected_asset_ids();
        if selected.is_empty() {
            return;
        }
        let mut removed = 0;
        let mut kept = 0;
        for id in selected {
            if self.doc.usage(id).is_empty() {
                self.doc.assets.retain(|asset| asset.id != id);
                self.textures.remove(&id);
                self.texture_used.remove(&id);
                self.thumbnails.remove(&id);
                self.thumbnail_used.remove(&id);
                removed += 1;
            } else {
                kept += 1;
            }
        }
        self.media.selected_assets.clear();
        self.media.asset_anchor = None;
        self.asset = None;
        self.status = match (removed, kept) {
            (removed, 0) => {
                format!("Removed {removed} unused image(s) from the media library.")
            }
            (0, kept) => {
                format!("{kept} selected image(s) are used in the document and were kept.")
            }
            (removed, kept) => format!(
                "Removed {removed} unused image(s); kept {kept} image(s) used in the document."
            ),
        };
    }

    fn filtered_assets(&self) -> Vec<u64> {
        let q = self.search.to_lowercase();
        self.doc
            .assets
            .iter()
            .filter(|a| {
                (q.is_empty() || a.name.to_lowercase().contains(&q))
                    && (!self.unused || self.doc.usage(a.id).is_empty())
                    && (self.folder.is_empty()
                        || a.folder == self.folder
                        || a.folder.starts_with(&format!("{}/", self.folder)))
                    && match self.media.category {
                        MediaCategory::Images => media_kind(a) != 2,
                        MediaCategory::Vectors => media_kind(a) == 2,
                        MediaCategory::Fonts => false,
                    }
            })
            .map(|a| a.id)
            .collect()
    }

    fn asset_tile(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        size: egui::Vec2,
        film: bool,
    ) {
        let selected = self.asset_selected(id);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        ui.painter().rect_filled(rect, 2., Color32::from_gray(30));
        if let Some(texture) = self.thumbnail(ctx, id) {
            let image_size = texture.size_vec2();
            // Show the complete image at its native aspect ratio inside the tile.
            let scale = (size.x / image_size.x).min(size.y / image_size.y);
            let preview_rect = egui::Rect::from_center_size(rect.center(), image_size * scale);
            ui.painter().image(
                texture.id(),
                preview_rect,
                egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Loading image…",
                egui::FontId::proportional(12.),
                MUTED,
            );
        }
        if selected {
            ui.painter().rect_stroke(
                rect.expand(2.),
                3.,
                egui::Stroke::new(2_f32, BLUE),
                egui::StrokeKind::Outside,
            );
        }
        let usage = self.doc.usage(id);
        if !usage.is_empty() {
            let label = usage
                .iter()
                .map(|page| (page + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let galley = ui.painter().layout(
                label,
                egui::FontId::proportional(11.),
                Color32::WHITE,
                rect.width() - 12.,
            );
            let badge = egui::Rect::from_min_size(
                rect.right_bottom() - egui::vec2(galley.size().x + 12., galley.size().y + 6.),
                galley.size() + egui::vec2(12., 6.),
            );
            ui.painter()
                .rect_filled(badge, 2., Color32::from_rgb(58, 78, 102));
            ui.painter()
                .galley(badge.min + egui::vec2(6., 3.), galley, Color32::WHITE);
        }
        if response.secondary_clicked() && !self.asset_selected(id) {
            self.select_only_asset(id);
        }
        if response.clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            self.select_asset_with_modifiers(id, modifiers);
        }
        if response.double_clicked() {
            self.select_only_asset(id);
            self.place_image(id);
        }
        response.context_menu(|ui| {
            if ui.button("Delete").clicked() {
                self.delete_selected_assets();
                ui.close_menu();
            }
        });
        response.dnd_set_drag_payload(id);
        if let Some(a) = self.doc.assets.iter().find(|a| a.id == id) {
            ui.add_sized(
                [size.x, 18.],
                egui::Label::new(RichText::new(&a.name).size(if film { 11. } else { 12. }))
                    .truncate(),
            );
        }
    }

    pub(super) fn filmstrip(&mut self, ctx: &egui::Context) {
        let height = if self.media_strip_open { 178. } else { 42. };
        egui::TopBottomPanel::bottom("filmstrip")
            .exact_height(height)
            .show(ctx, |ui| {
                if !self.media_strip_open {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        ui.add_space(6.);
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 30.),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.strong("Project media");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if strip_chevron_button(
                                            ui,
                                            theme::Icon::ChevronUp,
                                            "Show media",
                                        )
                                        .clicked()
                                        {
                                            self.media_strip_open = true;
                                        }
                                    },
                                );
                            },
                        );
                    });
                    return;
                }
                if ui.rect_contains_pointer(ui.max_rect())
                    && !ui.input(|i| i.modifiers.ctrl || i.modifiers.command)
                {
                    let delta = ui.input_mut(|i| {
                        let delta = i.smooth_scroll_delta.x + i.smooth_scroll_delta.y;
                        i.smooth_scroll_delta = egui::Vec2::ZERO;
                        delta
                    });
                    self.media.strip_scroll = (self.media.strip_scroll - delta).max(0.);
                }

                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    ui.add_space(6.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.strong("Project media");
                            egui::ComboBox::from_id_salt("strip-media-category")
                                .width(110.)
                                .selected_text(match self.media.category {
                                    MediaCategory::Images => "Images",
                                    MediaCategory::Vectors => "Vector graphics",
                                    MediaCategory::Fonts => "Fonts",
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut self.media.category,
                                        MediaCategory::Images,
                                        "Images",
                                    );
                                    ui.selectable_value(
                                        &mut self.media.category,
                                        MediaCategory::Vectors,
                                        "Vector graphics",
                                    );
                                    ui.selectable_value(
                                        &mut self.media.category,
                                        MediaCategory::Fonts,
                                        "Fonts",
                                    );
                                });
                            egui::ComboBox::from_id_salt("filmstrip_folder")
                                .width(140.)
                                .selected_text(if self.folder.is_empty() {
                                    "All media"
                                } else {
                                    &self.folder
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut self.folder,
                                        String::new(),
                                        "All media",
                                    );
                                    let folders = self.media_folders();
                                    for folder in folders {
                                        ui.selectable_value(
                                            &mut self.folder,
                                            folder.clone(),
                                            folder,
                                        );
                                    }
                                });
                            ui.checkbox(&mut self.unused, "Unused");
                            ui.add_sized(
                                [180., ui.spacing().interact_size.y],
                                egui::TextEdit::singleline(&mut self.search)
                                    .hint_text("Search media")
                                    .margin(egui::Margin::symmetric(8, 4))
                                    .vertical_align(egui::Align::Center),
                            );
                            ui.label(
                                RichText::new("Drag to page · double-click to place or replace")
                                    .size(11.)
                                    .color(MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if strip_chevron_button(
                                        ui,
                                        theme::Icon::ChevronDown,
                                        "Collapse media strip",
                                    )
                                    .clicked()
                                    {
                                        self.media_strip_open = false;
                                    }
                                },
                            );
                        },
                    );
                    ui.add_space(8.);
                    ui.separator();
                });
                let fonts = self.media.category == MediaCategory::Fonts;
                let ids = if fonts {
                    self.filtered_fonts()
                } else {
                    self.filtered_assets()
                };
                let strip = egui::ScrollArea::horizontal()
                    .id_salt("project-media-strip")
                    .horizontal_scroll_offset(self.media.strip_scroll)
                    .show_viewport(ui, |ui, viewport| {
                        let stride = 140.;
                        ui.set_min_size(egui::vec2(ids.len() as f32 * stride, 112.));
                        let first = (viewport.left() / stride).floor().max(0.) as usize;
                        let last = ((viewport.right() / stride).ceil() as usize).min(ids.len());
                        let origin = ui.min_rect().min;
                        for (index, id) in ids.iter().enumerate().take(last).skip(first) {
                            let rect = egui::Rect::from_min_size(
                                origin + egui::vec2(index as f32 * stride, 0.),
                                egui::vec2(132., 112.),
                            );
                            let mut tile = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            if fonts {
                                self.font_tile(&mut tile, ctx, *id, egui::vec2(132., 90.));
                            } else {
                                self.asset_tile(&mut tile, ctx, *id, egui::vec2(132., 90.), true);
                            }
                        }
                        if ids.is_empty() {
                            ui.label(
                                RichText::new("Import, drop, or paste photographs to begin.")
                                    .color(MUTED),
                            );
                        }
                    });
                self.media.strip_scroll = strip.state.offset.x;
            });
    }
}

fn strip_chevron_button(ui: &mut egui::Ui, icon: super::theme::Icon, tip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(26.), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        ui.painter().rect(
            rect,
            3.,
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    // Keep the 26 px hit target while drawing a larger chevron inside it.
    super::theme::paint_icon(ui.painter(), rect.shrink(4.), icon, visuals.fg_stroke.color);
    response.on_hover_text(tip)
}

fn library_filter_row(
    ui: &mut egui::Ui,
    selected: bool,
    label: &str,
    count: usize,
    icon: super::theme::Icon,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.), egui::Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            3.,
            if selected {
                super::theme::ACCENT_BG
            } else {
                Color32::from_gray(49)
            },
        );
    }
    let color = ui.visuals().text_color();
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 14., rect.center().y),
        egui::vec2(16., 16.),
    );
    super::theme::paint_icon(ui.painter(), icon_rect, icon, color);
    ui.painter().text(
        egui::pos2(rect.left() + 34., rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.),
        color,
    );
    ui.painter().text(
        egui::pos2(rect.right() - 5., rect.center().y),
        egui::Align2::RIGHT_CENTER,
        count.to_string(),
        egui::FontId::proportional(14.),
        color,
    );
    response
}

#[cfg(test)]
mod drag_preview_tests {
    use super::*;

    #[test]
    fn strip_drag_carries_full_thumbnail_at_cursor_until_release() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.doc.id();
        app.doc.assets.push(Asset {
            id,
            name: "Landscape".into(),
            path: "media/landscape.png".into(),
            width: 1200,
            height: 800,
            folder: String::new(),
            tags: vec![],
        });
        let texture = ctx.load_texture(
            "drag-test",
            egui::ColorImage::new([12, 8], Color32::GREEN),
            egui::TextureOptions::LINEAR,
        );
        let texture_id = texture.id();
        app.textures.insert(id, texture);
        let render = |app: &mut ZineApp, pos: egui::Pos2, pressed: Option<bool>| {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.asset_tile(ui, ctx, id, egui::vec2(132., 90.), true);
                    });
                    app.media_drag_preview(ctx);
                },
            )
        };
        let source = egui::pos2(40., 40.);
        render(&mut app, source, None);
        render(&mut app, source, Some(true));
        for pointer in [egui::pos2(240., 200.), egui::pos2(300., 240.)] {
            let output = render(&mut app, pointer, None);
            assert_eq!(*egui::DragAndDrop::payload::<u64>(&ctx).unwrap(), id);
            let mesh = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id => Some(mesh),
                    _ => None,
                })
                .find(|mesh| (mesh.calc_bounds().center() - pointer).length() < 0.01)
                .unwrap();
            let rect = mesh.calc_bounds();
            assert!((rect.width() / rect.height() - 1.5).abs() < 0.001);
            // UVs include all of the original; no cropped preview.
            assert!(mesh.vertices.iter().any(|v| v.uv == egui::Pos2::ZERO));
            assert!(mesh.vertices.iter().any(|v| v.uv == egui::pos2(1., 1.)));
        }
        let pointer = egui::pos2(300., 240.);
        let output = render(&mut app, pointer, Some(false));
        assert!(!output.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id => {
                (mesh.calc_bounds().center() - pointer).length() < 0.01
            }
            _ => false,
        }));
        assert!(app.doc.pages[0].objects.is_empty());
    }
}

#[cfg(test)]
mod media_folder_tests {
    use super::*;
    fn fixture() -> ZineApp {
        let mut app = ZineApp::new(&egui::Context::default());
        app.doc = Document::default();
        app.path = None;
        for (index, extension) in ["jpg", "png", "svg"].into_iter().enumerate() {
            let id = app.doc.id();
            app.doc.assets.push(Asset {
                id,
                name: format!("Image {index}.{extension}"),
                path: format!("Media.assets/originals/{id}.{extension}"),
                width: 80,
                height: 40,
                folder: String::new(),
                tags: vec!["legacy category".into()],
            });
        }
        app
    }
    #[test]
    fn empty_folders_survive_save_open_and_rename_moves_subfolders_and_assets() {
        let mut app = fixture();
        app.create_media_folder("Travel/Coast").unwrap();
        app.create_media_folder("Empty").unwrap();
        app.doc.assets[0].folder = "Travel/Coast".into();
        let ids: Vec<_> = app.doc.assets.iter().map(|asset| asset.id).collect();
        app.rename_media_folder("Travel", "Journeys").unwrap();
        assert_eq!(app.doc.assets[0].folder, "Journeys/Coast");
        assert!(app.media_folders().contains(&"Empty".to_string()));
        assert!(!app.media_folders().contains(&"Travel".to_string()));
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Folders.zine");
        storage::save_project(&project, &app.doc).unwrap();
        let opened = storage::load_project(&project).unwrap();
        assert_eq!(opened.folders, app.doc.folders);
        assert!(opened.folders.contains(&"Empty".into()));
        app.delete_media_folder("Journeys/Coast");
        assert_eq!(app.doc.assets[0].folder, "Journeys");
        assert_eq!(
            app.doc
                .assets
                .iter()
                .map(|asset| asset.id)
                .collect::<Vec<_>>(),
            ids
        );
        app.delete_media_folder("Journeys");
        assert!(app.doc.assets[0].folder.is_empty());
        assert!(app.create_media_folder("../Bad").is_err());
        assert!(app.rename_media_folder("Empty", "Empty/Nested").is_err());
    }
    #[test]
    fn fixed_categories_separate_raster_vectors_and_fonts_without_losing_metadata() {
        let mut app = fixture();
        assert_eq!(app.filtered_assets().len(), 2);
        assert!(app.filtered_assets().iter().all(|id| app
            .doc
            .assets
            .iter()
            .find(|asset| asset.id == *id)
            .unwrap()
            .tags
            == ["legacy category"]));
        app.media.category = MediaCategory::Vectors;
        let ids = app.filtered_assets();
        assert_eq!(ids.len(), 1);
        assert_eq!(
            media_kind(
                app.doc
                    .assets
                    .iter()
                    .find(|asset| asset.id == ids[0])
                    .unwrap()
            ),
            2
        );
        app.media.category = MediaCategory::Fonts;
        assert!(app.filtered_assets().is_empty());
        assert!(app.filtered_fonts().is_empty());
    }
    #[test]
    fn font_category_lists_portable_faces_and_can_apply_them_to_selected_text() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let directory = tempfile::tempdir().unwrap();
        let font_path = directory.path().join("font.ttf");
        std::fs::write(&font_path, TextFont::MonoItalic.bytes()).unwrap();
        zine::fonts::import_font_file(&mut app.doc, &font_path).unwrap();
        let font_id = app.doc.fonts[0].id;
        app.media.category = MediaCategory::Fonts;
        assert_eq!(app.filtered_fonts(), vec![font_id]);
        app.search = "Liberation Mono".into();
        assert_eq!(app.filtered_fonts(), vec![font_id]);
        app.search = "missing family".into();
        assert!(app.filtered_fonts().is_empty());
        app.search.clear();
        let text = app.insert_text_frame(
            0,
            egui::Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(80., 30.)),
        );
        app.use_library_font(&ctx, font_id);
        assert!(app.mode == Mode::Edit);
        assert!(
            matches!(app.doc.pages[0].objects.iter().find(|object| object.id == text).unwrap().kind, ObjectKind::Text { font: TextFont::System(id), .. } if id == font_id)
        );
        app.unused = true;
        assert!(app.filtered_fonts().is_empty());
        app.doc.validate().unwrap();
    }
    #[test]
    fn folder_organization_participates_in_undo_and_redo() {
        let mut app = fixture();
        let before = app.doc.clone();
        app.create_media_folder("Empty").unwrap();
        app.finish_tracking(before);
        app.commit();
        app.undo();
        assert!(app.doc.folders.is_empty());
        app.redo();
        assert!(app.doc.folders.contains(&"Empty".into()));
    }
}

#[cfg(test)]
mod strip_scroll_tests {
    use super::*;
    #[test]
    fn vertical_wheel_over_strip_scrolls_thumbnails_without_scrolling_document() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        for i in 0..20 {
            let id = app.doc.id();
            app.doc.assets.push(Asset {
                id,
                name: format!("Image {i}"),
                path: format!("media/{i}.png"),
                width: 100,
                height: 100,
                folder: String::new(),
                tags: Vec::new(),
            });
        }
        let point = egui::pos2(300., 510.);
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(point)],
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -50.),
                modifiers: Default::default(),
            }],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.filmstrip(ctx),
            );
        }
        assert!(app.media.strip_scroll > 0.);
        assert_eq!(app.canvas_scroll, egui::Vec2::ZERO);
    }
}
