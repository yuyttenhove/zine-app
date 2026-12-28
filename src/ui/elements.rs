//! Element identity and the inspector's page/group contents share model names.
use super::*;
impl ZineApp {
    pub(super) fn story_locked(&mut self, id: u64) -> bool {
        let layouts = self.layout_cache.get(&self.doc, self.document_revision);
        let Some(layout) = layouts.get(&id) else {
            return false;
        };
        self.doc.pages.iter().flat_map(|p| &p.objects).any(|o| {
            o.locked
                && layouts
                    .get(&o.id)
                    .is_some_and(|other| other.story_id == layout.story_id)
        })
    }
    pub(super) fn current_object_index(&self, id: u64) -> Option<usize> {
        self.doc.pages[self.page]
            .objects
            .iter()
            .position(|object| object.id == id)
    }

    pub(super) fn selected_object_index(&self) -> Option<usize> {
        self.selected.and_then(|id| self.current_object_index(id))
    }

    pub(super) fn select_single_element(&mut self, id: u64) {
        self.finish_text_edit();
        self.finish_crop(false);
        self.selected = Some(id);
        self.selection.clear();
        self.selection.insert(id);
        self.navigator_page = None;
        self.inspector_tab = InspectorTab::Element;
    }
    pub(super) fn element_list(&mut self, ui: &mut egui::Ui, group: Option<u64>, page: usize) {
        ui.separator();
        ui.strong(if group.is_some() {
            "Group elements"
        } else {
            "Page elements"
        });
        struct Row {
            id: u64,
            group_id: Option<u64>,
            name: String,
            group_name: String,
            locked: bool,
        }
        let objects: Vec<Row> = self.doc.pages[page]
            .objects
            .iter()
            .rev()
            .filter(|o| group.is_none() || o.group_id == group)
            .map(|o| Row {
                id: o.id,
                group_id: o.group_id,
                name: o.display_name(),
                group_name: o.display_group_name(),
                locked: o.locked,
            })
            .collect();
        if objects.is_empty() {
            ui.label(RichText::new("No elements on this page").color(MUTED));
        }
        let mut seen = HashSet::new();
        let selected = self.selected_ids();
        egui::ScrollArea::vertical()
            .id_salt(("elements", group))
            .max_height(240.)
            .show(ui, |ui| {
                for object in &objects {
                    if group.is_none() {
                        if let Some(id) = object.group_id {
                            if !seen.insert(id) {
                                continue;
                            }
                            let all_selected = objects
                                .iter()
                                .filter(|o| o.group_id == Some(id))
                                .all(|o| selected.contains(&o.id));
                            let response = ui.selectable_label(
                                all_selected && selected.len() > 1,
                                &object.group_name,
                            );
                            if response.hovered() {
                                self.hovered_group = Some((page, id));
                            }
                            if response.clicked() {
                                self.select_object(page, object.id, false, false);
                            }
                            ui.indent(id, |ui| {
                                for child in objects.iter().filter(|o| o.group_id == Some(id)) {
                                    self.element_row(ui, child.id, &child.name, child.locked);
                                }
                            });
                            continue;
                        }
                    }
                    self.element_row(ui, object.id, &object.name, object.locked);
                }
            });
    }
    fn element_row(&mut self, ui: &mut egui::Ui, id: u64, name: &str, locked: bool) {
        let text = if locked {
            format!("{name} · Locked")
        } else {
            name.to_owned()
        };
        let single = self.selected == Some(id) && self.selected_ids().len() == 1;
        let response = ui.selectable_label(single, text);
        if response.hovered() {
            self.hovered_element = Some(id);
        }
        if response.clicked() {
            self.select_single_element(id);
        }
    }
    pub(super) fn element_identity(&mut self, ui: &mut egui::Ui) {
        let ids = self.selected_ids();
        let Some(id) = self.selected else { return };
        let grouped = if ids.len() > 1 {
            self.doc.pages[self.page]
                .objects
                .iter()
                .find(|o| o.id == id)
                .and_then(|o| o.group_id)
                .filter(|group| {
                    self.doc.pages[self.page]
                        .objects
                        .iter()
                        .filter(|o| ids.contains(&o.id))
                        .all(|o| o.group_id == Some(*group))
                })
        } else {
            None
        };
        let object = self.doc.pages[self.page]
            .objects
            .iter()
            .find(|o| o.id == id)
            .unwrap();
        let mut name = if grouped.is_some() {
            object.display_group_name()
        } else {
            object.display_name()
        };
        ui.label("Name");
        if ui
            .add(
                egui::TextEdit::singleline(&mut name)
                    .desired_width(238.)
                    .char_limit(256),
            )
            .changed()
        {
            for object in &mut self.doc.pages[self.page].objects {
                if grouped.is_some() && object.group_id == grouped {
                    object.group_name = name.clone();
                } else if object.id == id {
                    object.name = name.clone();
                }
            }
        }
        let mut locked = self.selection_locked();
        if ui
            .checkbox(
                &mut locked,
                if ids.len() > 1 {
                    "Lock selected elements"
                } else {
                    "Lock element"
                },
            )
            .changed()
        {
            self.finish_text_edit();
            self.finish_crop(false);
            for object in &mut self.doc.pages[self.page].objects {
                if ids.contains(&object.id) {
                    object.locked = locked;
                }
            }
        }
    }
    /// A final guard protects locked artwork even through color popups or
    /// keyboard routes. Undo/redo remains able to change the lock state itself.
    pub(super) fn retain_locked_artwork(&mut self, before: &Document) {
        // Document switches and history restoration are whole-document
        // transactions, not attempts to manipulate a locked object.
        if self.skip_track {
            return;
        }
        if !before
            .pages
            .iter()
            .flat_map(|p| &p.objects)
            .any(|o| o.locked)
        {
            return;
        }
        let artwork_changed = |old: &Object, current: &Object| {
            old.id != current.id
                || old.group_id != current.group_id
                || old.group_rotation != current.group_rotation
                || old.x != current.x
                || old.y != current.y
                || old.width != current.width
                || old.height != current.height
                || old.kind != current.kind
        };
        let mut violated = false;
        for (page_index, page) in before.pages.iter().enumerate() {
            for (object_index, old) in page.objects.iter().enumerate() {
                if !old.locked {
                    continue;
                }
                let location = self
                    .doc
                    .pages
                    .iter()
                    .enumerate()
                    .find_map(|(page, page_data)| {
                        page_data
                            .objects
                            .iter()
                            .position(|object| object.id == old.id)
                            .map(|index| (page, index))
                    });
                match location {
                    Some((page, index)) => {
                        let current = &mut self.doc.pages[page].objects[index];
                        if current.locked && artwork_changed(old, current) {
                            // Renaming an element or its group stays allowed;
                            // keep that metadata while restoring protected artwork.
                            current.group_id = old.group_id;
                            current.group_rotation = old.group_rotation;
                            current.x = old.x;
                            current.y = old.y;
                            current.width = old.width;
                            current.height = old.height;
                            current.kind = old.kind.clone();
                            violated = true;
                        }
                    }
                    None => {
                        // Deleting locked artwork is a violation; put it back on
                        // its original page without discarding other edits.
                        if let Some(page) = self.doc.pages.get_mut(page_index) {
                            let index = object_index.min(page.objects.len());
                            page.objects.insert(index, old.clone());
                        } else {
                            self.doc.pages.push(Page {
                                id: before.pages[page_index].id,
                                background: before.pages[page_index].background,
                                objects: vec![old.clone()],
                            });
                        }
                        violated = true;
                    }
                }
            }
        }
        if violated {
            self.document_revision = self.document_revision.wrapping_add(1);
            self.dirty = self.doc != self.saved;
            self.status = "Unlock the element before changing its artwork.".into();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_selection_and_locks_share_identity_and_survive_save() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.add_object(Tool::Rectangle);
        let first = app.selected.unwrap();
        app.add_object(Tool::Text);
        let second = app.selected.unwrap();
        app.finish_text_edit();
        app.selection = [first, second].into_iter().collect();
        app.group_selection();
        app.select_single_element(first);
        assert_eq!(app.selected_ids(), [first].into_iter().collect());
        app.doc.pages[0].objects[0].name = "Cover mark".into();
        app.doc.pages[0].objects[0].locked = true;
        let before = app.doc.clone();
        app.doc.pages[0].objects[0].x += 20.;
        app.retain_locked_artwork(&before);
        assert_eq!(app.doc, before);
        app.doc.pages[0].objects[0].name = "New name".into();
        app.retain_locked_artwork(&before);
        assert_eq!(app.doc.pages[0].objects[0].display_name(), "New name");
        let bytes = serde_json::to_vec(&app.doc).unwrap();
        assert_eq!(storage::decode_project(&bytes).unwrap(), app.doc);
    }
    #[test]
    fn incoming_flow_menu_connects_named_frames_and_refreshes_renamed_labels() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.add_object(Tool::Text);
        let source = app.selected.unwrap();
        app.doc.pages[0].objects[0].name = "Lead story".into();
        app.add_object(Tool::Text);
        let target = app.selected.unwrap();
        app.finish_text_edit();
        let render = |app: &mut ZineApp, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 700.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.text_flow_controls(ui, target));
                },
            )
        };
        let locate = |output: &egui::FullOutput, needle: &str| {
            output.shapes.iter().find_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    if text.galley.text().contains(needle) {
                        return Some(text.pos + text.galley.rect.center().to_vec2());
                    }
                    None
                } else {
                    None
                }
            })
        };
        let click = |app: &mut ZineApp, pos| {
            render(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
            );
            render(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
            )
        };
        render(&mut app, vec![]);
        let output = render(&mut app, vec![]);
        let button = locate(&output, "Connect incoming").unwrap();
        click(&mut app, button);
        render(&mut app, vec![]);
        let menu = render(&mut app, vec![]);
        let choice = locate(&menu, "Page 1 · Lead story").unwrap();
        click(&mut app, choice);
        let ObjectKind::Text { next_frame, .. } = app.doc.pages[0].objects[0].kind else {
            panic!()
        };
        assert_eq!(next_frame, Some(target));
        assert_ne!(source, target);
        app.doc.pages[0].objects[0].name = "Renamed lead".into();
        let output = render(&mut app, vec![]);
        assert!(locate(&output, "Incoming: Page 1 · Renamed lead").is_some());
        assert!(locate(&output, "Lead story").is_none());
        app.doc.validate().unwrap();
    }
    #[test]
    fn locked_artwork_does_not_restore_an_old_document_after_new_project() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        app.add_object(Tool::Rectangle);
        app.doc.pages[0].objects[0].locked = true;
        app.saved = app.doc.clone();
        let before = app.doc.clone();
        app.new_project();
        app.retain_locked_artwork(&before);
        assert_eq!(app.doc, Document::default());
        assert!(app.path.is_none());
    }
}
