//! Element clipboard snapshots preserve groups, linked stories and copied formatting.
use super::*;

pub(super) struct ElementClipboard {
    document: Document,
    objects: Vec<Object>,
    marker: String,
    pastes: u32,
}

impl ZineApp {
    pub(super) fn copy_elements(&mut self, ctx: &egui::Context, cut: bool) {
        if cut && self.selection_locked() {
            self.status = "Unlock the selection before cutting it.".into();
            return;
        }
        let ids = self.selected_ids();
        let objects: Vec<_> = self.doc.pages[self.page]
            .objects
            .iter()
            .filter(|o| ids.contains(&o.id))
            .cloned()
            .collect();
        if objects.is_empty() {
            return;
        }
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let marker = format!(
            "zine-elements:{}:{}",
            std::process::id(),
            SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        ctx.copy_text(marker.clone());
        self.element_clipboard = Some(ElementClipboard {
            document: self.doc.clone(),
            objects,
            marker,
            pastes: 0,
        });
        if cut {
            self.finish_crop(false);
            self.remove_objects(&ids);
            self.selected = None;
            self.selection.clear();
        }
        self.status = if cut {
            "Elements cut. Paste to place them on the active page."
        } else {
            "Elements copied. Paste to duplicate them on the active page."
        }
        .into();
    }

    pub(super) fn cut_object(&mut self, ctx: &egui::Context, page: usize, id: u64) {
        self.select_object(page, id, false, false);
        self.copy_elements(ctx, true);
    }

    fn paste_elements(&mut self) {
        let Some(mut clipboard) = self.element_clipboard.take() else {
            return;
        };
        // Clone against the immutable copied story, while allocating IDs from the
        // current document. Later edits/deletions cannot change clipboard content.
        let mut snapshot = clipboard.document.clone();
        snapshot.next_id = snapshot.next_id.max(self.doc.next_id);
        let current = std::mem::replace(&mut self.doc, snapshot);
        let mut copies = self.clone_objects(&clipboard.objects);
        let next_id = self.doc.next_id;
        self.doc = current;
        self.doc.next_id = next_id;
        for font in &clipboard.document.fonts {
            if !self.doc.fonts.iter().any(|f| f.id == font.id) {
                self.doc.fonts.push(font.clone());
            }
        }
        let mut asset_ids = HashMap::new();
        for asset in &clipboard.document.assets {
            if !copies
                .iter()
                .any(|o| matches!(o.kind, ObjectKind::Image {asset_id,..} if asset_id == asset.id))
            {
                continue;
            }
            let target =
                if let Some(existing) = self.doc.assets.iter().find(|a| a.path == asset.path) {
                    existing.id
                } else {
                    let mut restored = asset.clone();
                    restored.id = self.doc.id();
                    let id = restored.id;
                    self.doc.assets.push(restored);
                    id
                };
            asset_ids.insert(asset.id, target);
        }
        for object in &mut copies {
            if let ObjectKind::Image { asset_id, .. } = &mut object.kind {
                if let Some(target) = asset_ids.get(asset_id) {
                    *asset_id = *target;
                }
            }
        }
        clipboard.pastes += 1;
        let offset = 5. * clipboard.pastes as f32;
        self.selection.clear();
        for copy in &mut copies {
            copy.x += offset;
            copy.y += offset;
            self.selection.insert(copy.id);
        }
        self.selected = copies.first().map(|o| o.id);
        self.doc.pages[self.page].objects.extend(copies);
        self.navigator_page = None;
        self.status = "Elements pasted.".into();
        self.element_clipboard = Some(clipboard);
    }

    pub(super) fn element_shortcuts(&mut self, ctx: &egui::Context) {
        if self.mode != Mode::Edit || ctx.wants_keyboard_input() || self.editing_text.is_some() {
            return;
        }
        let (copy, cut, paste) = ctx.input(|i| {
            let command = i.modifiers.command;
            (
                i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                    || command && i.key_pressed(egui::Key::C),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut))
                    || command && i.key_pressed(egui::Key::X),
                i.events.iter().find_map(|e| {
                    if let egui::Event::Paste(text) = e {
                        Some(text.clone())
                    } else {
                        None
                    }
                }),
            )
        });
        if copy || cut {
            self.copy_elements(ctx, cut);
        }
        let owned_paste = paste.as_ref().is_some_and(|text| {
            self.element_clipboard
                .as_ref()
                .is_some_and(|c| text == &c.marker)
        });
        if owned_paste {
            self.paste_elements();
        }
        if copy || cut || owned_paste {
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(e, egui::Event::Copy | egui::Event::Cut)
                        && !(owned_paste && matches!(e, egui::Event::Paste(_)))
                })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (ZineApp, egui::Context) {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.doc.id();
        app.doc.pages[0].objects.push(Object {
            id,
            group_id: None,
            name: String::new(),
            locked: false,
            group_rotation: 0.,
            group_name: String::new(),
            x: 12.,
            y: 18.,
            width: 20.,
            height: 30.,
            kind: ObjectKind::Rectangle {
                color: [12, 34, 56],
                stroke: None,
                stroke_width: 0.3,
                fill_enabled: true,
                rotation: 0.,
            },
        });
        app.selected = Some(id);
        app.mode = Mode::Edit;
        (app, ctx)
    }
    #[test]
    fn copy_is_immutable_and_pastes_on_current_page_with_fresh_ids() {
        let (mut app, ctx) = fixture();
        let before = app.doc.clone();
        app.copy_elements(&ctx, false);
        assert_eq!(app.doc, before);
        app.doc.pages[0].objects[0].x = 100.;
        app.page = 1;
        app.paste_elements();
        let pasted = &app.doc.pages[1].objects[0];
        assert_eq!(pasted.x, 17.);
        assert_ne!(pasted.id, before.pages[0].objects[0].id);
        app.doc.validate().unwrap();
    }
    #[test]
    fn cut_can_be_pasted_after_removal() {
        let (mut app, ctx) = fixture();
        let id = app.selected.unwrap();
        app.cut_object(&ctx, 0, id);
        assert!(app.doc.pages[0].objects.is_empty());
        app.paste_elements();
        assert_eq!(app.doc.pages[0].objects.len(), 1);
        app.doc.validate().unwrap();
    }
    #[test]
    fn grouped_linked_rich_story_pastes_from_snapshot_after_source_deletion() {
        let (mut app, ctx) = fixture();
        let shape_id = app.selected.unwrap();
        let root_id = app.doc.id();
        let continuation_id = app.doc.id();
        let story = "A café story continues into the second linked text box.";
        let runs = vec![TextRun {
            start: 2,
            end: 7,
            font: Some(TextFont::SansBold),
            size: Some(16.),
            underline: Some(true),
        }];
        for (id, text, next_frame, styles) in [
            (root_id, story, Some(continuation_id), runs.clone()),
            (continuation_id, "", None, Vec::new()),
        ] {
            app.doc.pages[0].objects.push(Object {
                id,
                group_id: None,
                name: String::new(),
                locked: false,
                group_rotation: 0.,
                group_name: String::new(),
                x: 10.,
                y: if id == root_id { 10. } else { 40. },
                width: 40.,
                height: 12.,
                kind: ObjectKind::Text {
                    text: text.into(),
                    size: 12.,
                    color: [20, 30, 40],
                    font: TextFont::Sans,
                    alignment: TextAlign::Left,
                    next_frame,
                    rotation: 0.,
                    underline: false,
                    box_style: Default::default(),
                    runs: styles,
                },
            });
        }
        app.select_object(0, root_id, true, false);
        app.select_object(0, continuation_id, true, false);
        app.group_selection();
        let original_group = app.doc.pages[0].objects[0].group_id;
        app.copy_elements(&ctx, false);
        if let ObjectKind::Text { text, runs, .. } = &mut app.doc.pages[0].objects[1].kind {
            *text = "Later edits must not change the clipboard.".into();
            runs.clear();
        }
        app.delete_selection();
        assert!(app.doc.pages[0].objects.is_empty());
        app.page = 1;
        app.paste_elements();

        let pasted = &app.doc.pages[1].objects;
        assert_eq!(pasted.len(), 3);
        let group = pasted[0].group_id;
        assert!(group.is_some());
        assert_ne!(group, original_group);
        assert!(pasted.iter().all(|o| o.group_id == group));
        assert!(pasted
            .iter()
            .all(|o| ![shape_id, root_id, continuation_id].contains(&o.id)));
        assert!(matches!(
            &pasted[1].kind,
            ObjectKind::Text { text, next_frame: Some(next), runs: styles, .. }
                if text == story && *next == pasted[2].id && styles == &runs
        ));
        assert!(matches!(
            &pasted[2].kind,
            ObjectKind::Text { text, next_frame: None, runs, .. }
                if text.is_empty() && runs.is_empty()
        ));
        assert_eq!(app.selected_ids().len(), 3);
        app.doc.validate().unwrap();
        zine::typography::validate_links(&app.doc).unwrap();
    }
    #[test]
    fn matching_clipboard_paste_is_consumed_but_external_image_paste_is_retained() {
        let (mut app, ctx) = fixture();
        app.copy_elements(&ctx, false);
        let marker = app.element_clipboard.as_ref().unwrap().marker.clone();
        let _ =
            ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Paste(marker)],
                    ..Default::default()
                },
                |ctx| {
                    app.element_shortcuts(ctx);
                    assert!(
                        !ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
                    );
                },
            );
        assert_eq!(app.doc.pages[0].objects.len(), 2);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Paste(String::new())],
                ..Default::default()
            },
            |ctx| {
                app.element_shortcuts(ctx);
                assert!(ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))));
            },
        );
        assert_eq!(app.doc.pages[0].objects.len(), 2);
    }
}
