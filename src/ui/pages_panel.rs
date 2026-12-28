use super::*;

impl ZineApp {
    pub(super) fn navigator(&mut self, ctx: &egui::Context) {
        let target = (self.doc.pages[self.page].id, self.doc.settings.facing);
        let reveal = self.navigator_page != Some(target);
        self.navigator_page = Some(target);
        egui::SidePanel::left("pages")
            .exact_width(254.)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::PASTEBOARD).inner_margin(12.))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Pages").size(17.).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("+").on_hover_text("Add page").clicked() {
                            self.finish_crop(false);
                            self.finish_text_edit();
                            self.doc.add_page();
                            self.page = self.doc.pages.len() - 1;
                            self.selected = None;
                            self.inspector_tab = InspectorTab::Page;
                            self.canvas_scroll_to = Some(self.page);
                        }
                        ui.label(RichText::new("Drag to reorder").small().color(MUTED));
                    });
                });
                ui.separator();
                let spreads = self.doc.spreads();
                let row_height = 144.;
                let spread_count = spreads.len();
                let mut pending_drop = None;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("spread_previews")
                    .drag_to_scroll(false);
                if reveal {
                    if let Some(index) = spreads
                        .iter()
                        .position(|spread| spread.contains(&self.page))
                    {
                        let viewport = ui.available_height();
                        let max = (spread_count as f32 * row_height - viewport).max(0.);
                        let centered = index as f32 * row_height - (viewport - 132.) / 2.;
                        scroll = scroll.vertical_scroll_offset(centered.clamp(0., max));
                    }
                }
                scroll.show_viewport(ui, |ui, viewport| {
                    ui.set_min_size(egui::vec2(
                        ui.available_width(),
                        spread_count as f32 * row_height,
                    ));
                    let first = (viewport.top() / row_height).floor().max(0.) as usize;
                    let last = ((viewport.bottom() / row_height).ceil() as usize).min(spread_count);
                    let origin = ui.min_rect().min;
                    for (index, spread) in spreads.iter().enumerate().take(last).skip(first) {
                        let label = spread
                            .iter()
                            .map(|p| (p + 1).to_string())
                            .collect::<Vec<_>>()
                            .join("–");
                        let selected = spread.contains(&self.page);
                        let rect = egui::Rect::from_min_size(
                            origin + egui::vec2(0., index as f32 * row_height),
                            egui::vec2(ui.available_width(), 132.),
                        );
                        let mut row = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        let response = self.page_thumbnail(&mut row, ctx, spread, &label, selected);
                        if self.page_drag_allowed(index, spread_count) {
                            if response.drag_started() {
                                self.page_drag = Some(index);
                                self.page_press = None;
                            } else if response.is_pointer_button_down_on()
                                && ctx.input(|input| input.pointer.primary_pressed())
                            {
                                self.page_press =
                                    ctx.pointer_latest_pos().map(|position| (index, position));
                            }
                        }
                        if self.page_drag == Some(index) {
                            ui.painter().rect_stroke(
                                response.rect.expand(3.),
                                4.,
                                egui::Stroke::new(2_f32, BLUE),
                                egui::StrokeKind::Outside,
                            );
                        }
                        // Browsing the overview never pulls it back on its own;
                        // only a newly active page requests revealing.
                        if response.clicked() {
                            self.finish_crop(false);
                            self.finish_text_edit();
                            self.page = spread[0];
                            self.selected = None;
                            self.inspector_tab = InspectorTab::Page;
                            self.canvas_scroll_to = Some(self.page);
                        }
                        response.context_menu(|ui| self.page_actions(ui, spread[0]));
                    }
                    if self.page_drag.is_none() {
                        if let Some((from, start)) = self.page_press {
                            if ctx.input(|input| input.pointer.primary_down()) {
                                if ctx
                                    .pointer_latest_pos()
                                    .is_some_and(|pointer| pointer.distance(start) >= 6.)
                                {
                                    self.page_drag = Some(from);
                                    self.page_press = None;
                                }
                            } else {
                                self.page_press = None;
                            }
                        }
                    }
                    if let Some(from) = self.page_drag {
                        if !self.page_drag_allowed(from, spread_count)
                            || ctx.input(|input| input.key_pressed(egui::Key::Escape))
                        {
                            self.page_drag = None;
                        } else {
                            let (slot_start, slot_end) =
                                self.page_drag_slot_range(from, spread_count);
                            let pointer = ctx.pointer_latest_pos();
                            let slot = pointer.map(|pointer| {
                                let position = (pointer.y - origin.y) / row_height;
                                if position <= slot_start as f32 {
                                    slot_start
                                } else if position >= slot_end as f32 {
                                    slot_end
                                } else {
                                    let floor = position.floor() as usize;
                                    let fraction = position - floor as f32;
                                    (floor + usize::from(fraction > 0.5))
                                        .clamp(slot_start, slot_end)
                                }
                            });
                            let inside = pointer
                                .zip(slot)
                                .filter(|(pointer, _)| ui.clip_rect().contains(*pointer));
                            if ctx.input(|input| input.pointer.primary_down()) {
                                if let Some((_, slot)) = inside {
                                    let y = if slot == 0 {
                                        origin.y + 3.
                                    } else {
                                        origin.y + slot as f32 * row_height - 6.
                                    };
                                    let line = [
                                        egui::pos2(origin.x + 10., y),
                                        egui::pos2(origin.x + ui.available_width() - 10., y),
                                    ];
                                    ui.painter()
                                        .line_segment(line, egui::Stroke::new(4_f32, BLUE));
                                    for point in line {
                                        ui.painter().circle_filled(point, 4., BLUE);
                                    }
                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                }
                            } else {
                                if let Some((_, slot)) = inside {
                                    if ctx.input(|input| input.pointer.any_released()) {
                                        pending_drop = Some((from, slot));
                                    }
                                }
                                self.page_drag = None;
                            }
                        }
                    }
                });
                if let Some((from, slot)) = pending_drop {
                    self.reorder_spread(from, slot);
                }
            });
    }
    fn page_drag_slot_range(&self, spread_index: usize, spread_count: usize) -> (usize, usize) {
        if !self.doc.settings.facing || spread_count <= 1 {
            return (0, spread_count);
        }
        let has_back_leaf = self.doc.pages.len().is_multiple_of(2);
        if spread_index == 0 || (has_back_leaf && spread_index + 1 == spread_count) {
            // Cover leaves are not draggable in facing mode.
            return (0, 0);
        }
        let end = if has_back_leaf {
            spread_count - 1
        } else {
            spread_count
        };
        (1, end)
    }

    fn page_drag_allowed(&self, spread_index: usize, spread_count: usize) -> bool {
        if spread_count <= 1 || spread_index >= spread_count {
            return false;
        }
        if !self.doc.settings.facing {
            return true;
        }
        let has_back_leaf = self.doc.pages.len().is_multiple_of(2);
        spread_index != 0 && !(has_back_leaf && spread_index + 1 == spread_count)
    }

    /// Move a displayed page or spread block to the insertion slot before the
    /// original row `slot`. Facing-mode cover/back leaves stay fixed so moving an
    /// interior spread never splits it across a new spread boundary.
    pub(super) fn reorder_spread(&mut self, from: usize, slot: usize) -> bool {
        let spreads = self.doc.spreads();
        let count = spreads.len();
        if from >= count || !self.page_drag_allowed(from, count) {
            return false;
        }
        let (start_slot, end_slot) = self.page_drag_slot_range(from, count);
        let slot = slot.clamp(start_slot, end_slot);
        if slot == from || slot == from + 1 {
            return false;
        }
        let active_id = self.doc.pages.get(self.page).map(|page| page.id);
        let source_start = spreads[from][0];
        let block_len = spreads[from].len();
        let source_end = source_start + block_len;
        if slot < from {
            let target = spreads[slot][0];
            // [target pages][moved block] -> [moved block][target pages]
            self.doc.pages[target..source_end].rotate_left(source_start - target);
        } else {
            let target_end = spreads
                .get(slot)
                .map(|spread| spread[0])
                .unwrap_or(self.doc.pages.len());
            // [moved block][pages before insertion slot] -> [pages before slot][moved block]
            self.doc.pages[source_start..target_end].rotate_left(block_len);
        }
        if let Some(id) = active_id {
            if let Some(page) = self.doc.pages.iter().position(|page| page.id == id) {
                self.page = page;
            }
        }
        self.finish_crop(false);
        self.finish_text_edit();
        self.navigator_page = None;
        self.canvas_scroll_to = Some(self.page);
        self.document_revision = self.document_revision.wrapping_add(1);
        true
    }

    fn page_actions(&mut self, ui: &mut egui::Ui, page: usize) {
        if ui.button("Add page").clicked() {
            self.doc.add_page();
            self.page = self.doc.pages.len() - 1;
            self.selected = None;
            self.inspector_tab = InspectorTab::Page;
            self.canvas_scroll_to = Some(self.page);
            ui.close_menu();
        }
        if ui.button("Duplicate page").clicked() {
            self.duplicate_page(page);
            self.inspector_tab = InspectorTab::Page;
            ui.close_menu();
        }
        if ui
            .add_enabled(self.doc.pages.len() > 1, egui::Button::new("Delete page"))
            .clicked()
        {
            self.delete_page(page);
            self.inspector_tab = InspectorTab::Page;
            ui.close_menu();
        }
        if ui
            .add_enabled(page > 0, egui::Button::new("Move page left"))
            .clicked()
        {
            self.doc.pages.swap(page, page - 1);
            self.page = page - 1;
            self.inspector_tab = InspectorTab::Page;
            self.canvas_scroll_to = Some(self.page);
            ui.close_menu();
        }
        if ui
            .add_enabled(
                page + 1 < self.doc.pages.len(),
                egui::Button::new("Move page right"),
            )
            .clicked()
        {
            self.doc.pages.swap(page, page + 1);
            self.page = page + 1;
            self.inspector_tab = InspectorTab::Page;
            self.canvas_scroll_to = Some(self.page);
            ui.close_menu();
        }
    }
    fn page_thumbnail(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        spread: &[usize],
        label: &str,
        selected: bool,
    ) -> egui::Response {
        let (r, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 132.),
            egui::Sense::click_and_drag(),
        );
        let pagew = 62.;
        let slots = if self.doc.settings.facing {
            2
        } else {
            spread.len()
        };
        let cover_offset = if self.doc.settings.facing && spread == [0] {
            pagew
        } else {
            0.
        };
        let start = r.center_top() + egui::vec2(-(slots as f32 * pagew) / 2. + cover_offset, 4.);
        // Request only the small thumbnail tier for this visible overview row.
        // The handles are cloned before borrowing the document for painting.
        let mut handles = HashMap::new();
        let asset_ids: Vec<u64> = spread
            .iter()
            .flat_map(|page| &self.doc.pages[*page].objects)
            .filter_map(|object| match object.kind {
                ObjectKind::Image { asset_id, .. } => Some(asset_id),
                _ => None,
            })
            .collect();
        for asset_id in asset_ids {
            if let std::collections::hash_map::Entry::Vacant(entry) = handles.entry(asset_id) {
                if let Some(texture) = self.thumbnail(ctx, asset_id) {
                    entry.insert(texture);
                }
            }
        }
        for (i, page) in spread.iter().enumerate() {
            let pr = egui::Rect::from_min_size(
                start + egui::vec2(i as f32 * pagew, 0.),
                egui::vec2(pagew, 96.),
            );
            let bg = self.doc.pages[*page]
                .background
                .unwrap_or(self.doc.settings.background);
            ui.painter()
                .rect_filled(pr, 1., Color32::from_rgb(bg[0], bg[1], bg[2]));
            let p = ui.painter().with_clip_rect(pr);
            for object in &self.doc.pages[*page].objects {
                let rect = egui::Rect::from_min_size(
                    pr.min
                        + egui::vec2(
                            object.x / self.doc.settings.width * pr.width(),
                            object.y / self.doc.settings.height * pr.height(),
                        ),
                    egui::vec2(
                        object.width / self.doc.settings.width * pr.width(),
                        object.height / self.doc.settings.height * pr.height(),
                    ),
                );
                match object.kind {
                    ObjectKind::Image {
                        asset_id,
                        stroke,
                        stroke_width,
                        ..
                    } => {
                        if let Some(texture) = handles.get(&asset_id) {
                            if let Some(a) = self.doc.assets.iter().find(|a| a.id == asset_id) {
                                if let Some(g) = ImageGeometry::resolve(object, a) {
                                    let scale = pr.width() / self.doc.settings.width;
                                    super::objects::paint_image(
                                        &p,
                                        texture,
                                        &g,
                                        pr,
                                        scale,
                                        true,
                                        Color32::WHITE,
                                    );
                                    super::objects::paint_image_stroke(
                                        &p,
                                        &g,
                                        pr,
                                        scale,
                                        stroke,
                                        stroke_width,
                                    );
                                }
                            }
                        }
                    }
                    ObjectKind::Rectangle { .. } | ObjectKind::Shape { .. } => {
                        super::objects::paint_rectangle(
                            &p,
                            object,
                            pr,
                            pr.width() / self.doc.settings.width,
                        );
                    }
                    _ => {
                        p.line_segment(
                            [rect.min, rect.right_top()],
                            egui::Stroke::new(1_f32, Color32::DARK_GRAY),
                        );
                    }
                }
            }
            ui.painter().rect_stroke(
                pr,
                0.,
                egui::Stroke::new(0.5_f32, Color32::BLACK),
                egui::StrokeKind::Inside,
            );
        }
        if selected {
            ui.painter().rect_stroke(
                egui::Rect::from_min_size(
                    start - egui::vec2(4., 4.),
                    egui::vec2(pagew * spread.len() as f32 + 8., 104.),
                ),
                4.,
                egui::Stroke::new(2_f32, BLUE),
                egui::StrokeKind::Outside,
            );
        }
        ui.painter().text(
            r.center_bottom() - egui::vec2(0., 6.),
            egui::Align2::CENTER_BOTTOM,
            label,
            egui::FontId::proportional(12.),
            if selected {
                Color32::from_rgb(138, 174, 214)
            } else {
                Color32::from_gray(230)
            },
        );
        response
    }
}
