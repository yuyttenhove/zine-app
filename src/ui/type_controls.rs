//! Typography controls shared by the inspector and document editor.
use super::*;

pub(super) fn document_font(font: TextFont, size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(font.key().into()))
}
/// Font definitions become active at the next egui pass. A newly selected or
/// opened system face must never reach layout before that pass has begun.
pub(super) fn ready_document_font(ctx: &egui::Context, font: TextFont, size: f32) -> egui::FontId {
    let requested = document_font(font, size);
    if ctx.fonts(|fonts| fonts.families().contains(&requested.family)) {
        requested
    } else {
        egui::FontId::monospace(size)
    }
}
pub(super) fn text_align(alignment: TextAlign) -> egui::Align {
    match alignment {
        TextAlign::Left => egui::Align::LEFT,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::RIGHT,
    }
}
#[derive(Clone, Copy)]
pub(super) enum TextChange {
    Font(TextFont),
    Size(f32),
    Underline(bool),
}
fn remember_format_focus(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|data| {
        let ids = data
            .get_temp_mut_or_default::<HashSet<egui::Id>>(egui::Id::new("text-format-control-ids"));
        if ids.len() > 128 {
            ids.clear();
        }
        ids.insert(id);
    });
}
pub(super) fn is_format_focus(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|data| {
        data.get_temp::<HashSet<egui::Id>>(egui::Id::new("text-format-control-ids"))
            .is_some_and(|ids| ids.contains(&id))
    })
}
#[derive(Clone)]
struct FontPreview {
    pass: u64,
    target: u64,
    root: u64,
    range: std::ops::Range<usize>,
    selected_range: bool,
    font: TextFont,
}
fn preview_id() -> egui::Id {
    egui::Id::new("transient-font-preview")
}
pub(super) fn clear_font_preview(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<FontPreview>(preview_id()));
}
/// A paint-only snapshot. Export, saving, history and the editing buffer always
/// use the real project, so leaving a font menu never commits a hover preview.
pub(super) fn preview_document(ctx: &egui::Context, document: &Document) -> Option<Document> {
    let preview = ctx.data(|data| data.get_temp::<FontPreview>(preview_id()))?;
    if preview.pass != ctx.cumulative_pass_nr() {
        return None;
    }
    let mut document = document.clone();
    if let Some(font) = zine::fonts::embedded_face(preview.font) {
        if !document.fonts.iter().any(|existing| existing.id == font.id) {
            document.fonts.push(font);
        }
    }
    if !preview.selected_range {
        if let Some(object) = document
            .pages
            .iter_mut()
            .flat_map(|page| &mut page.objects)
            .find(|object| object.id == preview.target)
        {
            if let ObjectKind::Text { font, .. } = &mut object.kind {
                *font = preview.font;
            }
        }
    }
    if let Some(object) = document
        .pages
        .iter_mut()
        .flat_map(|page| &mut page.objects)
        .find(|object| object.id == preview.root)
    {
        if let ObjectKind::Text { runs, .. } = &mut object.kind {
            zine::typography::apply_run(
                runs,
                TextRun {
                    start: preview.range.start,
                    end: preview.range.end,
                    font: Some(preview.font),
                    ..Default::default()
                },
            );
        }
    }
    Some(document)
}
pub(super) fn preview_key(ctx: &egui::Context) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let preview = ctx.data(|data| data.get_temp::<FontPreview>(preview_id()))?;
    if preview.pass != ctx.cumulative_pass_nr() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    preview.target.hash(&mut hasher);
    preview.root.hash(&mut hasher);
    preview.range.hash(&mut hasher);
    preview.selected_range.hash(&mut hasher);
    preview.font.hash(&mut hasher);
    Some(hasher.finish())
}
/// Paint a font-preview label inside a fixed rectangle. Oversized glyphs are
/// left-aligned, vertically centered and clipped instead of growing the control.
fn paint_font_preview(
    painter: &egui::Painter,
    rect: egui::Rect,
    text: &str,
    font: egui::FontId,
    color: Color32,
) {
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let position = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.);
    painter.with_clip_rect(rect).galley(position, galley, color);
}

fn horizontal_alignment_buttons(ui: &mut egui::Ui, alignment: &mut TextAlign) {
    for (icon, value, label) in [
        (
            theme::Icon::TextAlignLeft,
            TextAlign::Left,
            "Align text left",
        ),
        (
            theme::Icon::TextAlignCenter,
            TextAlign::Center,
            "Center text",
        ),
        (
            theme::Icon::TextAlignRight,
            TextAlign::Right,
            "Align text right",
        ),
    ] {
        if theme::icon_button(ui, icon, 30., *alignment == value, true, label).clicked() {
            *alignment = value;
        }
    }
}

fn vertical_alignment_buttons(ui: &mut egui::Ui, alignment: &mut VerticalAlign) {
    for (icon, value, label) in [
        (
            theme::Icon::TextAlignTop,
            VerticalAlign::Top,
            "Align text to top",
        ),
        (
            theme::Icon::TextAlignMiddle,
            VerticalAlign::Center,
            "Center text vertically",
        ),
        (
            theme::Icon::TextAlignBottom,
            VerticalAlign::Bottom,
            "Align text to bottom",
        ),
    ] {
        if theme::icon_button(ui, icon, 30., *alignment == value, true, label).clicked() {
            *alignment = value;
        }
    }
}

impl ZineApp {
    fn text_format_context(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(
        u64,
        u64,
        std::ops::Range<usize>,
        zine::typography::TextStyle,
    )> {
        let id = self.selected?;
        let index = self.current_object_index(id)?;
        let object = &self.doc.pages[self.page].objects[index];
        let ObjectKind::Text {
            font,
            size,
            underline,
            ..
        } = object.kind
        else {
            return None;
        };
        let layouts = self.layout_cache.get(&self.doc, self.document_revision);
        let layout = layouts.get(&id)?;
        let ObjectKind::Text { text, runs, .. } = &self
            .doc
            .pages
            .iter()
            .flat_map(|p| &p.objects)
            .find(|o| o.id == layout.story_id)?
            .kind
        else {
            return None;
        };
        let last = matches!(
            object.kind,
            ObjectKind::Text {
                next_frame: None,
                ..
            }
        );
        let end = if last { text.len() } else { layout.end };
        let mut range = layout.start..end;
        if self.editing_text == Some((self.page, id)) {
            if let Some(cursor) =
                egui::TextEdit::load_state(ctx, super::text_edit::editor_id(self.page, id))
                    .and_then(|state| state.cursor.char_range())
            {
                let [start, end] = cursor.sorted();
                // Inline editors share the complete logical story; a selection
                // can cross linked frames without changing their defaults.
                let byte = |n| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
                if start.index != end.index {
                    range = byte(start.index)..byte(end.index);
                }
            }
        }
        let style = zine::typography::style_at(
            zine::typography::TextStyle {
                font,
                size,
                underline,
            },
            runs,
            range.start,
        );
        Some((id, layout.story_id, range, style))
    }
    pub(super) fn apply_text_style(&mut self, ctx: &egui::Context, change: TextChange) {
        if self.selected.is_some_and(|id| self.story_locked(id)) {
            self.status = "Unlock the linked text frames before formatting this story.".into();
            return;
        }
        let Some((id, root, range, _)) = self.text_format_context(ctx) else {
            return;
        };
        let selected_range = self.editing_text == Some((self.page, id))
            && egui::TextEdit::load_state(ctx, super::text_edit::editor_id(self.page, id))
                .and_then(|state| state.cursor.char_range())
                .is_some_and(|range| range.primary.index != range.secondary.index);
        if !selected_range {
            if let Some(object) = self
                .doc
                .pages
                .iter_mut()
                .flat_map(|p| &mut p.objects)
                .find(|o| o.id == id)
            {
                if let ObjectKind::Text {
                    font,
                    size,
                    underline,
                    ..
                } = &mut object.kind
                {
                    match change {
                        TextChange::Font(value) => *font = value,
                        TextChange::Size(value) => *size = value,
                        TextChange::Underline(value) => *underline = value,
                    }
                }
            }
        }
        if let Some(object) = self
            .doc
            .pages
            .iter_mut()
            .flat_map(|p| &mut p.objects)
            .find(|o| o.id == root)
        {
            if let ObjectKind::Text { runs, .. } = &mut object.kind {
                let mut patch = TextRun {
                    start: range.start,
                    end: range.end,
                    ..Default::default()
                };
                match change {
                    TextChange::Font(value) => patch.font = Some(value),
                    TextChange::Size(value) => patch.size = Some(value),
                    TextChange::Underline(value) => patch.underline = Some(value),
                };
                zine::typography::apply_run(runs, patch);
            }
        }
        if self.editing_text.is_some() {
            self.text_focus_pending = true;
        }
        ctx.request_repaint();
    }
    fn preview_text_font(&mut self, ctx: &egui::Context, font: TextFont) {
        let Some((target, root, range, _)) = self.text_format_context(ctx) else {
            return;
        };
        let selected_range = self.editing_text == Some((self.page, target))
            && egui::TextEdit::load_state(ctx, super::text_edit::editor_id(self.page, target))
                .and_then(|state| state.cursor.char_range())
                .is_some_and(|range| range.primary.index != range.secondary.index);
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|data| {
            data.insert_temp(
                preview_id(),
                FontPreview {
                    pass,
                    target,
                    root,
                    range,
                    selected_range,
                    font,
                },
            )
        });
    }
    pub(super) fn text_toolbar(&mut self, ui: &mut egui::Ui) {
        self.text_style_controls(ui, true);
    }
    pub(super) fn text_style_controls(&mut self, ui: &mut egui::Ui, compact: bool) {
        let ctx = ui.ctx().clone();
        let Some((target, _, _, style)) = self.text_format_context(&ctx) else {
            return;
        };
        let family = style.font.label();
        let (mut text_color, mut text_alignment, mut vertical_alignment) =
            match self.current_object_index(target).and_then(|index| {
                match &self.doc.pages[self.page].objects[index].kind {
                    ObjectKind::Text {
                        color,
                        alignment,
                        vertical_alignment,
                        ..
                    } => Some((*color, *alignment, *vertical_alignment)),
                    _ => None,
                }
            }) {
                Some(values) => values,
                None => return,
            };
        let (bold, italic) = zine::fonts::style(style.font);
        let mut font_request = None;
        if !compact {
            ui.strong("Typography");
        }
        let mut hover = None;
        let sections = zine::fonts::font_sections(&self.doc);
        let combo_width = if compact { 150. } else { 230. };
        let family_response = ui
            .allocate_ui_with_layout(
                egui::vec2(combo_width, 30.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    egui::ComboBox::from_id_salt(if compact {
                        "toolbar-text-family"
                    } else {
                        "text-family"
                    })
                    .selected_text("")
                    .width(combo_width)
                    .height(320.)
                    .show_ui(ui, |ui| {
                        const MENU_WIDTH: f32 = 250.;
                        ui.set_width(MENU_WIDTH);
                        enum Row {
                            Header(&'static str),
                            Family(String),
                        }
                        let mut rows = Vec::new();
                        for (title, families) in &sections {
                            rows.push(Row::Header(title));
                            rows.extend(families.iter().cloned().map(Row::Family));
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("font-family-preview-list")
                            .max_height(240.)
                            .show_rows(ui, 27., rows.len(), |ui, range| {
                                for row in &rows[range] {
                                    match row {
                                        Row::Header(title) => {
                                            ui.add_sized(
                                                [ui.available_width(), 27.],
                                                egui::Label::new(
                                                    RichText::new(*title)
                                                        .small()
                                                        .strong()
                                                        .color(MUTED),
                                                )
                                                .truncate(),
                                            );
                                        }
                                        Row::Family(item) => {
                                            // Only materialize/preview faces for rows currently
                                            // visible in the scroll viewport.
                                            let face = zine::fonts::preview_family(
                                                &self.doc, item, bold, italic,
                                            );
                                            let font = match face {
                                                Ok(font) => ready_document_font(&ctx, font, 16.),
                                                Err(_) => egui::FontId::proportional(16.),
                                            };
                                            let selected_row = item == &family;
                                            let (rect, response) = ui.allocate_exact_size(
                                                egui::vec2(ui.available_width(), 27.),
                                                egui::Sense::click(),
                                            );
                                            if selected_row {
                                                ui.painter().rect_filled(
                                                    rect,
                                                    3.,
                                                    ui.visuals().selection.bg_fill,
                                                );
                                            } else if response.hovered() {
                                                ui.painter().rect_filled(
                                                    rect,
                                                    3.,
                                                    ui.visuals().widgets.hovered.bg_fill,
                                                );
                                            }
                                            paint_font_preview(
                                                ui.painter(),
                                                rect.shrink2(egui::vec2(8., 0.)),
                                                item,
                                                font,
                                                ui.visuals().text_color(),
                                            );
                                            remember_format_focus(&ctx, response.id);
                                            #[cfg(test)]
                                            ctx.data_mut(|data| {
                                                data.insert_temp(
                                                    egui::Id::new(("font-menu-row", item)),
                                                    response.rect,
                                                )
                                            });
                                            if response.hovered() || response.has_focus() {
                                                if let Ok(font) = face {
                                                    hover = Some(font);
                                                }
                                            }
                                            if response.clicked() {
                                                font_request = Some((item.clone(), bold, italic));
                                                ui.close_menu();
                                            }
                                        }
                                    }
                                }
                            });
                        ui.separator();
                        let add =
                            ui.add_enabled(self.job.is_none(), egui::Button::new("Add font…"));
                        remember_format_focus(&ctx, add.id);
                        if add.clicked() {
                            self.start_media_import(super::media_import::Input::FontsDialog);
                            ui.close_menu();
                        }
                        theme::sync_document_fonts(&ctx, &self.doc);
                    })
                },
            )
            .inner;
        let button_rect = family_response.response.rect;
        let preview_rect = egui::Rect::from_min_max(
            egui::pos2(button_rect.left() + 10., button_rect.top()),
            egui::pos2(
                (button_rect.right() - 24.).max(button_rect.left() + 10.),
                button_rect.bottom(),
            ),
        );
        paint_font_preview(
            ui.painter(),
            preview_rect,
            &family,
            ready_document_font(&ctx, style.font, 15.),
            ui.visuals().text_color(),
        );
        // Only this menu's hover owns the pass-scoped preview. Other copies of
        // the font control (toolbar vs inspector) must not clear it.
        if let Some(font) = hover {
            self.preview_text_font(&ctx, font);
        }
        remember_format_focus(&ctx, family_response.response.id);
        if !compact && !zine::fonts::discovery_ready() {
            ui.label(
                RichText::new("Finding installed fonts…")
                    .small()
                    .color(MUTED),
            );
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.horizontal(|ui| {
            let mut size = style.size;
            let size_response = ui.add(
                super::fine_drag::DragValue::new(&mut size)
                    .range(4.0..=200.)
                    .speed(0.25)
                    .suffix(" pt"),
            );
            remember_format_focus(&ctx, size_response.id);
            #[cfg(test)]
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::new("test-format-size-id"), size_response.id)
            });
            if size_response.changed() {
                self.apply_text_style(&ctx, TextChange::Size(size));
                if size_response.has_focus() {
                    self.text_focus_pending = false;
                }
            }
            let button = ui
                .add_enabled(
                    zine::fonts::style_available(&self.doc, &family, !bold, italic),
                    egui::Button::new(RichText::new("B").strong()).selected(bold),
                )
                .on_hover_text("Bold selected text");
            remember_format_focus(&ctx, button.id);
            if button.clicked() {
                font_request = Some((family.clone(), !bold, italic));
            }
            let button = ui
                .add_enabled(
                    zine::fonts::style_available(&self.doc, &family, bold, !italic),
                    egui::Button::new(RichText::new("I").italics()).selected(italic),
                )
                .on_hover_text("Italic selected text");
            remember_format_focus(&ctx, button.id);
            if button.clicked() {
                font_request = Some((family.clone(), bold, !italic));
            }
            let button = ui
                .add(egui::Button::new(RichText::new("U").underline()).selected(style.underline))
                .on_hover_text("Underline selected text");
            remember_format_focus(&ctx, button.id);
            if button.clicked() {
                self.apply_text_style(&ctx, TextChange::Underline(!style.underline));
            }
            self.colors
                .picker(ui, &mut text_color, colors::Target::Text(target));
            if compact {
                ui.separator();
                horizontal_alignment_buttons(ui, &mut text_alignment);
            }
        });
        if !compact {
            ui.horizontal(|ui| {
                horizontal_alignment_buttons(ui, &mut text_alignment);
                ui.separator();
                vertical_alignment_buttons(ui, &mut vertical_alignment);
            });
        }
        if let Some(index) = self.current_object_index(target) {
            if let ObjectKind::Text {
                color,
                alignment,
                vertical_alignment: current_vertical,
                ..
            } = &mut self.doc.pages[self.page].objects[index].kind
            {
                *color = text_color;
                *alignment = text_alignment;
                *current_vertical = vertical_alignment;
            }
        }
        if let Some((family, bold, italic)) = font_request {
            clear_font_preview(&ctx);
            let (bold, italic) = zine::fonts::preferred_style(&self.doc, &family, bold, italic);
            match zine::fonts::select(&mut self.doc, &family, bold, italic) {
                Ok(font) => {
                    self.apply_text_style(&ctx, TextChange::Font(font));
                    self.status = format!("Font changed to {family}");
                }
                Err(error) => self.status = error,
            }
        }
    }

    pub(super) fn text_flow_controls(&mut self, ui: &mut egui::Ui, id: u64) {
        let layouts = self.layout_cache.get(&self.doc, self.document_revision);
        let Some(layout) = layouts.get(&id) else {
            return;
        };
        let root = layout.story_id;
        let overflow = layout.overflow;
        let objects: Vec<_> = self
            .doc
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, p)| {
                p.objects
                    .iter()
                    .filter(|o| matches!(o.kind, ObjectKind::Text { .. }))
                    .map(move |o| (page, o.clone()))
            })
            .collect();
        let incoming = objects.iter().find_map(|(_, o)| {
            if matches!(o.kind,ObjectKind::Text{next_frame:Some(next),..} if next==id) {
                Some(o.id)
            } else {
                None
            }
        });
        let next = objects.iter().find_map(|(_, o)| {
            if o.id == id {
                if let ObjectKind::Text { next_frame, .. } = o.kind {
                    next_frame
                } else {
                    None
                }
            } else {
                None
            }
        });
        let label = |target| {
            objects
                .iter()
                .find(|(_, o)| o.id == target)
                .map(|(page, o)| format!("Page {} · {}", page + 1, o.display_name()))
                .unwrap_or_else(|| format!("Text {target}"))
        };
        ui.separator();
        ui.strong("Text flow");
        let locked = self.story_locked(id);
        ui.add_enabled_ui(!locked, |ui| {
            if let Some(source)=incoming {
                ui.label(format!("Incoming: {}",label(source)));
                if ui.button("Disconnect incoming").clicked(){self.finish_text_edit();match zine::typography::unlink_after(&mut self.doc,source){Ok(())=>self.status="Incoming flow disconnected; both stories retained.".into(),Err(e)=>self.status=e}}
            }else{
                ui.menu_button("Connect incoming from…",|ui| {
                    for (_,source) in &objects {
                        if source.id==id || self.story_locked(source.id) || !matches!(source.kind,ObjectKind::Text{next_frame:None,..}){continue;}
                        if ui.button(label(source.id)).clicked(){self.finish_text_edit();match zine::typography::link_frames(&mut self.doc,source.id,id){Ok(())=>self.status="Incoming text flow connected.".into(),Err(e)=>self.status=e}ui.close_menu();}
                    }
                });
            }
            if let Some(target)=next {
                ui.label(format!("Outgoing: {}",label(target)));
                if ui.button("Disconnect next box").clicked(){self.finish_text_edit();match zine::typography::unlink_after(&mut self.doc,id){Ok(())=>self.status="Text boxes disconnected; both stories retained.".into(),Err(e)=>self.status=e}}
            }else{
                ui.menu_button("Connect to text box…",|ui|{
                    for (_,target) in &objects {
                        if target.id==id || self.story_locked(target.id) || objects.iter().any(|(_,o)|matches!(o.kind,ObjectKind::Text{next_frame:Some(next),..}if next==target.id)){continue;}
                        if ui.button(label(target.id)).clicked(){self.finish_text_edit();match zine::typography::link_frames(&mut self.doc,id,target.id){Ok(())=>self.status="Text boxes connected. Overflow continues into the next box.".into(),Err(e)=>self.status=e}ui.close_menu();}
                    }
                });
            }
            if root!=id && ui.button("Edit full story").clicked(){self.edit_story(root);}
        });
        if locked {
            ui.label(
                RichText::new("Unlock all linked frames to edit this story.")
                    .small()
                    .color(MUTED),
            );
        }
        if overflow {
            ui.colored_label(
                Color32::from_rgb(224, 175, 105),
                "Text overflows: enlarge this box or connect another.",
            );
        }
    }
    pub(super) fn edit_story(&mut self, story: u64) {
        if let Some(page) = self
            .doc
            .pages
            .iter()
            .position(|p| p.objects.iter().any(|o| o.id == story))
        {
            self.begin_text_edit(page, story);
        }
    }
}

#[cfg(test)]
mod font_transition_tests {
    use super::*;
    #[test]
    fn selecting_new_system_font_during_a_frame_cannot_layout_an_unregistered_family() {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let _ = ctx.run(Default::default(), |_| {});
        let mut bytes = TextFont::SansBoldItalic.bytes().to_vec();
        bytes.extend_from_slice(b"font-transition-regression");
        let font_id = zine::fonts::font_id(&bytes);
        let font = TextFont::System(font_id);
        app.doc.fonts.push(EmbeddedFont {
            id: font_id,
            family: "Liberation Sans".into(),
            postscript_name: TextFont::SansBoldItalic.pdf_name(),
            bold: true,
            italic: true,
            bytes: bytes.into(),
            imported: true,
        });
        app.doc.validate().unwrap();
        zine::fonts::register_document(&app.doc).unwrap();
        let _ = ctx.run(Default::default(), |ctx| {
            theme::sync_document_fonts(ctx, &app.doc);
            let id = ready_document_font(ctx, font, 14.);
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = ui
                    .painter()
                    .layout_no_wrap("Font change".into(), id, Color32::WHITE);
            });
        });
        let _ = ctx.run(Default::default(), |ctx| {
            let id = ready_document_font(ctx, font, 14.);
            assert_eq!(id.family, document_font(font, 14.).family);
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = ui
                    .painter()
                    .layout_no_wrap("Registered face".into(), id, Color32::WHITE);
            });
        });
        let clone = app.doc.clone();
        assert!(std::sync::Arc::ptr_eq(
            &app.doc.fonts[0].bytes,
            &clone.fonts[0].bytes
        ));
    }
}

#[cfg(test)]
mod rich_controls_tests {
    use super::*;
    fn fixture() -> (egui::Context, ZineApp, u64) {
        let ctx = egui::Context::default();
        let mut app = ZineApp::new(&ctx);
        let id = app.insert_text_frame(
            0,
            egui::Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(80., 30.)),
        );
        if let ObjectKind::Text { text, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = "first middle last".into();
        }
        let state_id = super::super::text_edit::editor_id(0, id);
        let mut state = egui::TextEdit::load_state(&ctx, state_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(6),
                egui::text::CCursor::new(12),
            )));
        state.store(&ctx, state_id);
        (ctx, app, id)
    }
    #[test]
    fn toolbar_formatting_targets_character_selection_and_preserves_it() {
        let (ctx, mut app, id) = fixture();
        app.apply_text_style(&ctx, TextChange::Font(TextFont::SansBold));
        app.apply_text_style(&ctx, TextChange::Size(22.));
        app.apply_text_style(&ctx, TextChange::Underline(true));
        let ObjectKind::Text {
            font,
            size,
            underline,
            runs,
            ..
        } = &app.doc.pages[0].objects[0].kind
        else {
            panic!()
        };
        assert_eq!((*font, *size, *underline), (TextFont::Sans, 14., false));
        let base = zine::typography::TextStyle {
            font: *font,
            size: *size,
            underline: *underline,
        };
        let selected = zine::typography::style_at(base, runs, 8);
        assert_eq!(
            selected,
            zine::typography::TextStyle {
                font: TextFont::SansBold,
                size: 22.,
                underline: true
            }
        );
        assert_eq!(zine::typography::style_at(base, runs, 2), base);
        assert_eq!(app.editing_text, Some((0, id)));
        let state =
            egui::TextEdit::load_state(&ctx, super::super::text_edit::editor_id(0, id)).unwrap();
        let [start, end] = state.cursor.char_range().unwrap().sorted();
        assert_eq!((start.index, end.index), (6, 12));
        let restored: Document =
            serde_json::from_slice(&serde_json::to_vec(&app.doc).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored, app.doc);
    }
    #[test]
    fn hover_preview_changes_only_the_selected_range_in_a_paint_snapshot_and_clears() {
        let (ctx, mut app, id) = fixture();
        let original = app.doc.clone();
        let _ = ctx.run(Default::default(), |ctx| {
            app.preview_text_font(ctx, TextFont::MonoItalic);
            let preview = preview_document(ctx, &app.doc).unwrap();
            let ObjectKind::Text {
                font,
                runs,
                size,
                underline,
                ..
            } = &preview.pages[0].objects[0].kind
            else {
                panic!()
            };
            assert_eq!(*font, TextFont::Sans);
            let base = zine::typography::TextStyle {
                font: *font,
                size: *size,
                underline: *underline,
            };
            assert_eq!(
                zine::typography::style_at(base, runs, 8).font,
                TextFont::MonoItalic
            );
            assert_eq!(
                zine::typography::style_at(base, runs, 2).font,
                TextFont::Sans
            );
            assert_eq!(app.doc, original);
            assert_eq!(app.editing_text, Some((0, id)));
            clear_font_preview(ctx);
            assert!(preview_document(ctx, &app.doc).is_none());
        });
        assert_eq!(app.doc, original);
    }
    #[test]
    fn hover_preview_expires_next_pass_and_whole_frame_preview_never_becomes_a_saved_change() {
        let (ctx, mut app, _) = fixture();
        app.finish_text_edit();
        let original = app.doc.clone();
        let _ = ctx.run(Default::default(), |ctx| {
            app.preview_text_font(ctx, TextFont::MonoBold);
            let preview = preview_document(ctx, &app.doc).unwrap();
            assert!(matches!(
                preview.pages[0].objects[0].kind,
                ObjectKind::Text {
                    font: TextFont::MonoBold,
                    ..
                }
            ));
        });
        let _ = ctx.run(Default::default(), |ctx| {
            assert!(preview_document(ctx, &app.doc).is_none())
        });
        assert_eq!(app.doc, original);
    }
    #[test]
    fn whole_frame_formatting_works_without_a_text_selection() {
        let (ctx, mut app, _) = fixture();
        app.finish_text_edit();
        app.apply_text_style(&ctx, TextChange::Underline(true));
        app.apply_text_style(&ctx, TextChange::Size(18.));
        let ObjectKind::Text {
            font,
            size,
            underline,
            runs,
            text,
            ..
        } = &app.doc.pages[0].objects[0].kind
        else {
            panic!()
        };
        assert!(*underline);
        assert_eq!(*size, 18.);
        let style = zine::typography::style_at(
            zine::typography::TextStyle {
                font: *font,
                size: *size,
                underline: *underline,
            },
            runs,
            text.len() - 1,
        );
        assert!(style.underline);
        assert_eq!(style.size, 18.);
    }
    #[test]
    fn selection_across_linked_frames_formats_global_unicode_story_ranges() {
        let (ctx, mut app, first) = fixture();
        let story = "Start שלום cafe\u{301} and more words continue in another frame.";
        app.doc.pages[0].objects[0].width = 28.;
        app.doc.pages[0].objects[0].height = 8.;
        if let ObjectKind::Text { text, .. } = &mut app.doc.pages[0].objects[0].kind {
            *text = story.into();
        }
        let second = app.insert_text_frame(
            1,
            egui::Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(80., 40.)),
        );
        zine::typography::link_frames(&mut app.doc, first, second).unwrap();
        let layout = zine::typography::layout_document(&app.doc);
        let boundary = layout[&second].start;
        assert!(boundary > 0 && boundary < story.len());
        let begin = 0;
        let end = story.chars().count() - 3;
        app.begin_text_edit(1, second);
        let id = super::super::text_edit::editor_id(1, second);
        let mut state = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(begin),
                egui::text::CCursor::new(end),
            )));
        state.store(&ctx, id);
        app.apply_text_style(&ctx, TextChange::Underline(true));
        let ObjectKind::Text { text, runs, .. } = &app.doc.pages[0].objects[0].kind else {
            panic!()
        };
        assert_eq!(text, story);
        let selected_end = story.char_indices().nth(end).unwrap().0;
        assert_eq!(runs[0].start, 0);
        assert_eq!(runs[0].end, selected_end);
        assert!(runs[0].underline.unwrap());
        let ObjectKind::Text {
            underline, text, ..
        } = &app.doc.pages[1].objects[0].kind
        else {
            panic!()
        };
        assert!(!underline, "range formatting preserves frame defaults");
        assert!(text.is_empty());
        app.doc.validate().unwrap();
    }
}
