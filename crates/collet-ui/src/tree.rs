//! The feature list: every part with its features in order, and the rollback bar.
//!
//! It shows the rebuild report of the session, as the other panels do.

use std::collections::HashMap;

use eframe::egui;

use crate::Model;
use crate::actions::{Action, Do, Item};
use crate::icons;
use crate::panels::{list, parts, text};

/// The word shown after a feature that is not simply built.
pub(crate) fn badge(status: &str) -> Option<&'static str> {
    match status {
        "built" => None,
        "error" => Some("error"),
        "waiting" => Some("waiting"),
        "suppressed" => Some("suppressed"),
        "rolled_back" => Some("rolled back"),
        _ => Some("unknown type"),
    }
}

/// The height of the strip the rollback bar takes in the list, and how far the grip reaches in.
const BAR_HEIGHT: f32 = 10.0;
const GRIP: f32 = 18.0;

/// A part's rollback bar, as it is laid out in the feature list.
///
/// The bar is a widget of its own between two rows. While it is dragged it stays where it
/// was in the layout (so the rows do not jump under the pointer); it is drawn faint there and
/// in full at the gap between rows nearest the pointer. Only the release runs a command, so
/// the model does not rebuild during the drag.
struct Bar<'a> {
    /// The part's id.
    part: &'a str,
    /// The ids of the features in the list, in order.
    ids: &'a [&'a str],
    /// Where the bar stands: the number of features above it.
    slot: usize,
    /// The vertical extent of each row drawn so far.
    rows: Vec<egui::Rangef>,
    /// The bar's widget, once it is laid out.
    response: Option<egui::Response>,
    /// What its menu asked for.
    chosen: Option<Action>,
}

impl<'a> Bar<'a> {
    fn new(part: &'a str, features: &serde_json::Value, ids: &'a [&'a str]) -> Self {
        // The first feature the last build did not reach because of the bar.
        let first = list(features)
            .iter()
            .find(|f| f["status"] == "rolled_back")
            .map(|f| text(&f["id"]));
        let slot = first
            .and_then(|first| ids.iter().position(|id| *id == first))
            .unwrap_or(ids.len());
        Bar {
            part,
            ids,
            slot,
            rows: Vec::new(),
            response: None,
            chosen: None,
        }
    }

    /// `rollback.set` with the bar in front of the feature at `slot`, or at the end.
    fn roll(&self, slot: usize) -> Action {
        let mut params = serde_json::json!({"part": self.part});
        if let Some(before) = self.ids.get(slot) {
            params["before"] = serde_json::json!(before);
        }
        Action::run("rollback.set", params)
    }

    /// Lays out the bar here, with its menu.
    fn show(&mut self, ui: &mut egui::Ui) {
        let size = egui::vec2(ui.available_width(), BAR_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let id = ui.make_persistent_id(("rollback bar", self.part));
        let response = ui
            .interact(rect, id, egui::Sense::click_and_drag())
            .on_hover_text("Rollback bar: drag it to build only the features above it.");
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Rollback bar"));
        let (end, previous) = (self.slot < self.ids.len(), self.slot > 0);
        let mut chosen = None;
        crate::keys::context_menu(&response, |ui| {
            if ui
                .add_enabled(end, egui::Button::new("Roll to end"))
                .clicked()
            {
                chosen = Some(self.ids.len());
                ui.close();
            }
            if ui
                .add_enabled(previous, egui::Button::new("Roll to previous"))
                .clicked()
            {
                chosen = Some(self.slot - 1);
                ui.close();
            }
        });
        self.chosen = chosen.map(|slot| self.roll(slot));
        self.response = Some(response);
    }

    /// The height in the list of the gap in front of the feature at `slot`.
    fn gap(&self, slot: usize, bar: egui::Rect) -> f32 {
        if slot == self.slot {
            return bar.center().y;
        }
        // The bar's strip sits between rows `self.slot - 1` and `self.slot`.
        let above = slot.checked_sub(1).and_then(|i| self.rows.get(i));
        let below = self.rows.get(slot);
        match (above, below) {
            (Some(above), Some(below)) => (above.max + below.min) / 2.0,
            (Some(above), None) => above.max + BAR_HEIGHT / 2.0,
            (None, Some(below)) => below.min - BAR_HEIGHT / 2.0,
            (None, None) => bar.center().y,
        }
    }

    /// The slot nearest to height `y`.
    fn nearest(&self, y: f32, bar: egui::Rect) -> usize {
        (0..=self.ids.len())
            .min_by(|a, b| {
                let a = (self.gap(*a, bar) - y).abs();
                let b = (self.gap(*b, bar) - y).abs();
                a.total_cmp(&b)
            })
            .unwrap_or(self.slot)
    }

    /// Draws the bar and, when a drag ends somewhere else or its menu was used, returns the
    /// `rollback.set` to run.
    fn finish(self, ui: &egui::Ui) -> Option<Action> {
        let response = self.response.as_ref()?;
        let rect = response.rect;
        let colour = bar_colour();
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let across = rect.x_range();
        let dragging = response.dragged() || response.drag_stopped();
        let target = match pointer {
            Some(pointer) if dragging => self.nearest(pointer.y, rect),
            _ => self.slot,
        };
        if response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            // Where it was, faint; where it would go, in full.
            paint(
                ui,
                across,
                rect.center().y,
                colour.gamma_multiply(0.3),
                false,
            );
            paint(ui, across, self.gap(target, rect), colour, true);
        } else {
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            let shown = if response.hovered() {
                colour
            } else {
                colour.gamma_multiply(0.75)
            };
            paint(ui, across, rect.center().y, shown, response.hovered());
        }
        if response.drag_stopped() && target != self.slot {
            return Some(self.roll(target));
        }
        self.chosen
    }
}

/// A feature row dragged to another place in its part's list.
///
/// As the bar does, it works the drop out after all the rows are laid out, so that the line
/// shows where the feature would land. The feature stays where it is until the release; the
/// release runs `feature.reorder`, or nothing when the feature would land where it stands.
struct Reorder<'a> {
    /// The part's id.
    part: &'a str,
    /// The ids of the features in the list, in order.
    ids: &'a [&'a str],
    /// The vertical extent of each row, in list order (the same order as `ids`).
    rows: Vec<egui::Rangef>,
    /// The index of the row being dragged, if one is.
    source: Option<usize>,
    /// Whether the drag was let go on this frame.
    dropped: bool,
}

impl<'a> Reorder<'a> {
    fn new(part: &'a str, ids: &'a [&'a str]) -> Self {
        Reorder {
            part,
            ids,
            rows: Vec::new(),
            source: None,
            dropped: false,
        }
    }

    /// Notes a row that is laid out here, for the gaps between rows.
    fn push(&mut self, rect: egui::Rect) {
        self.rows.push(rect.y_range());
    }

    /// Notes a feature's row and whether it is being dragged.
    fn track(&mut self, response: &egui::Response) {
        self.push(response.rect);
        if response.dragged() || response.drag_stopped() {
            self.source = Some(self.rows.len() - 1);
        }
        self.dropped |= response.drag_stopped();
    }

    /// The height of the gap in front of the row at `slot`, or after the last row.
    fn gap(&self, slot: usize) -> f32 {
        let above = slot.checked_sub(1).and_then(|i| self.rows.get(i));
        let below = self.rows.get(slot);
        match (above, below) {
            (Some(above), Some(below)) => (above.max + below.min) / 2.0,
            (Some(above), None) => above.max,
            (None, Some(below)) => below.min,
            (None, None) => 0.0,
        }
    }

    /// The gap nearest to height `y`, as a position in the list: the feature goes in front of
    /// the row at that index, or at the end when it is the number of rows.
    fn nearest(&self, y: f32) -> usize {
        (0..=self.ids.len())
            .min_by(|a, b| {
                let a = (self.gap(*a) - y).abs();
                let b = (self.gap(*b) - y).abs();
                a.total_cmp(&b)
            })
            .unwrap_or(0)
    }

    /// Draws the line where a dragged feature would land and, when it is let go somewhere
    /// that moves it, returns the `feature.reorder` for that.
    fn finish(self, ui: &egui::Ui) -> Option<Action> {
        let from = self.source?;
        let pointer = ui.input(|input| input.pointer.latest_pos())?;
        let slot = self.nearest(pointer.y);
        // In front of itself, or in front of the row after it: the list stays as it is.
        let moves = slot != from && slot != from + 1;
        if self.dropped {
            return moves.then(|| {
                Action::run(
                    "feature.reorder",
                    serde_json::json!({
                        "part": self.part,
                        "id": self.ids[from],
                        "before": self.ids.get(slot),
                    }),
                )
            });
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if moves {
            let line = egui::Stroke::new(2.0, ui.visuals().selection.bg_fill);
            ui.painter()
                .hline(ui.clip_rect().x_range(), self.gap(slot), line);
        }
        None
    }
}

/// Draws a rollback bar across `across` at height `y`: a line with a grip at its left end.
fn paint(ui: &egui::Ui, across: egui::Rangef, y: f32, colour: egui::Color32, lit: bool) {
    let painter = ui.painter();
    let width = if lit { 3.0 } else { 2.0 };
    let words = painter.layout_no_wrap(
        "Rollback Bar".to_owned(),
        egui::FontId::proportional(9.0),
        colour,
    );
    let half = words.size().x / 2.0 + 6.0;
    let stroke = egui::Stroke::new(width, colour);
    painter.hline(across.min..=across.center() - half, y, stroke);
    painter.hline(across.center() + half..=across.max, y, stroke);
    let at = egui::pos2(across.center(), y) - words.size() / 2.0;
    painter.galley(at, words, colour);
    // The grip is the rollback bar's icon, drawn square at the bar's left end and cut to
    // the bar's strip: its handle with the ridges, without the rows it marks.
    let square = egui::Rect::from_center_size(
        egui::pos2(across.min + GRIP / 2.0, y),
        egui::Vec2::splat(GRIP),
    );
    let strip = egui::Rect::from_x_y_ranges(
        across.min..=across.min + GRIP,
        y - BAR_HEIGHT / 2.0..=y + BAR_HEIGHT / 2.0,
    );
    let icon = icons::of("rollback-bar", ui);
    if let Ok(egui::load::TexturePoll::Ready { texture }) =
        icon.load_for_size(ui.ctx(), square.size())
    {
        let faint = egui::Color32::WHITE.gamma_multiply(f32::from(colour.a()) / 255.0);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter
            .with_clip_rect(strip.intersect(painter.clip_rect()))
            .image(texture.id, square, uv, faint);
    }
}

/// The colour of the rollback bar: the blue of its icon.
fn bar_colour() -> egui::Color32 {
    egui::Color32::from_rgb(0x3d, 0x8b, 0xd9)
}

/// `part.create` for a new part named after the parts there are (Part2, Part3, …).
pub fn new_part(model: &Model) -> Action {
    Action::run(
        "part.create",
        serde_json::json!({"name": new_part_name(model)}),
    )
}

/// The first free `PartN` name.
pub(crate) fn new_part_name(model: &Model) -> String {
    let names: Vec<String> = parts(model)
        .iter()
        .map(|part| text(&part["name"]).to_owned())
        .collect();
    (1..)
        .map(|n| format!("Part{n}"))
        .find(|name| !names.contains(name))
        .unwrap_or_default()
}

/// The part's material, as SolidWorks shows it at the top of the tree: its menu sets it and
/// the colour of the whole part.
fn material_row(ui: &mut egui::Ui, part: &serde_json::Value) -> Vec<Action> {
    let mut actions = Vec::new();
    let current = part["material"].as_str();
    let label = current.map_or_else(
        || egui::RichText::new("Material <not specified>").weak(),
        |name| egui::RichText::new(format!("Material: {name}")),
    );
    ui.menu_button(label, |ui| {
        if let Some(name) = crate::appearance::material_menu(ui, current) {
            let mut params = serde_json::json!({"part": part["id"]});
            if let Some(name) = name {
                params["name"] = name.into();
            }
            actions.push(Action::run("material.set", params));
        }
        ui.menu_button("Appearance", |ui| {
            if let Some(colour) = crate::appearance::colour_menu(ui, true) {
                let mut params = serde_json::json!({"part": part["id"]});
                if let Some(colour) = colour {
                    params["color"] = colour.into();
                }
                actions.push(Action::run("appearance.set", params));
            }
        });
    });
    actions
}

/// Shows the entries of a feature's menu; returns the one that was chosen.
fn menu(ui: &mut egui::Ui, items: Vec<Item>) -> Option<Do> {
    let mut chosen = None;
    for item in items {
        if item.group {
            ui.separator();
        }
        let icon =
            icons::of(icons::item(&item), ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
        if ui
            .add_enabled(item.enabled, egui::Button::image_and_text(icon, item.label))
            .clicked()
        {
            chosen = Some(item.what);
            ui.close();
        }
    }
    chosen
}

/// The key of each feature's picture ([`icons::feature_key`]), by feature id: its type and,
/// if its definition has one, its operation, so that an extrude that cuts shows the cut.
/// Read from the `model.tree` query, which the model asks once per build.
pub fn pictures(model: &mut Model) -> HashMap<String, String> {
    let Some(tree) = model.tree() else {
        return HashMap::new();
    };
    let mut keys = HashMap::new();
    for part in list(&tree["parts"]) {
        for feature in list(&part["features"]) {
            let key = icons::feature_key(text(&feature["type"]), feature);
            keys.insert(text(&feature["id"]).to_owned(), key);
        }
    }
    keys
}

/// The full-width ground of a feature's row, drawn at `slot`: tinted with a line at its
/// left when selected, red with a warning sign when in error, faint under the pointer.
fn row_ground(
    ui: &egui::Ui,
    slot: egui::layers::ShapeIdx,
    line: egui::Rangef,
    selected: bool,
    error: bool,
    response: &egui::Response,
) {
    let t = crate::property::theme::tokens(ui);
    let across = ui.clip_rect().x_range();
    let row = egui::Rect::from_x_y_ranges(across, line);
    let fill = if error {
        t.error_fill
    } else if selected {
        t.accent_light
    } else if response.hovered() {
        t.input_hover
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter()
        .set(slot, egui::Shape::rect_filled(row, 0.0, fill));
    if selected {
        let x = row.left() + 1.0;
        ui.painter()
            .vline(x, line, egui::Stroke::new(1.5, t.accent));
    }
    if error {
        let c = egui::pos2(row.right() - 14.0, row.center().y);
        let at = |x: f32, y: f32| c + egui::vec2(x, y);
        let stroke = egui::Stroke::new(1.2, t.error);
        ui.painter().add(egui::Shape::closed_line(
            vec![at(0.0, -5.5), at(6.0, 4.5), at(-6.0, 4.5)],
            stroke,
        ));
        ui.painter()
            .line_segment([at(0.0, -2.0), at(0.0, 1.0)], stroke);
        ui.painter().circle_filled(at(0.0, 2.8), 0.9, t.error);
    }
}

/// The feature list: every part with its features in order, each with its state, the
/// rollback bar where it stands, and a menu of what can be done to a feature.
pub fn features(ui: &mut egui::Ui, model: &mut Model) {
    egui::Frame::NONE.inner_margin(6.0).show(ui, |ui| {
        if let Some(problem) = &model.problem {
            crate::copy::error(ui, problem);
            return;
        }
        if model.session.is_none() {
            ui.weak("No project is open: File, New or Open.");
            return;
        }
        let rows = model.rows();
        let pictures = pictures(model);
        let shown_parts = parts(model).to_vec();
        let configurations = crate::configurations::lists(model, &shown_parts);
        let mut configuring = std::mem::take(&mut model.configurations);
        let mut select = None;
        let mut chosen = None;
        let mut ask_agent: Option<(String, String)> = None;
        let mut limit: Option<(String, String)> = None;
        let mut renamed = None;
        let mut renaming = model.renaming.take();
        let mut renaming_body = model.renaming_body.take();
        let mut body_actions = Vec::new();
        let mut picked_body = model.selected_body.take();
        let mut row_hover = None;
        let mut picked_part = None;
        let mut rolled = Vec::new();
        let mut dragged = Vec::new();
        let mut open_assembly = None;
        let mut planes = crate::sketch::Planes::default();
        let mut new_part_asked = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            // Above the parts, where a long feature list cannot push them out of sight.
            open_assembly = assemblies(ui, model);
            for part in shown_parts.iter() {
                let name = egui::RichText::new(text(&part["name"])).strong();
                let header = ui.add(egui::Label::new(name).sense(egui::Sense::click()));
                if header.clicked() {
                    picked_part = part["id"].as_str().map(str::to_owned);
                }
                crate::keys::context_menu(&header, |ui| {
                    let icon =
                        icons::of("part", ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
                    if ui
                        .add(egui::Button::image_and_text(icon, "New part"))
                        .clicked()
                    {
                        new_part_asked = true;
                        ui.close();
                    }
                });
                body_actions.extend(material_row(ui, part));
                if let Some(list) = configurations.get(text(&part["id"])) {
                    let id = text(&part["id"]);
                    crate::configurations::rows(ui, &mut configuring, id, list, &mut body_actions);
                }
                crate::sketch::plane_rows(ui, &model.sketch, part, &mut planes);
                // After the planes, where SolidWorks puts it.
                body_actions.extend(crate::bodies::folder(
                    ui,
                    &mut renaming_body,
                    part,
                    &mut picked_body,
                    &mut row_hover,
                ));
                let ids: Vec<&str> = list(&part["features"])
                    .iter()
                    .map(|feature| text(&feature["id"]))
                    .filter(|id| rows.iter().any(|row| row.id == *id))
                    .collect();
                let mut bar = Bar::new(text(&part["id"]), &part["features"], &ids);
                let mut reorder = Reorder::new(text(&part["id"]), &ids);
                let frozen_through = list(&part["features"])
                    .iter()
                    .filter(|feature| feature["frozen"] == true)
                    .map(|feature| text(&feature["id"]))
                    .next_back();
                for feature in list(&part["features"]) {
                    let id = text(&feature["id"]);
                    let status = text(&feature["status"]);
                    let Some(row) = rows.iter().find(|row| row.id == id) else {
                        continue;
                    };
                    if bar.rows.len() == bar.slot {
                        bar.show(ui);
                    }
                    if let Some((_, name)) = renaming.as_mut().filter(|(r, _)| r == id) {
                        let mut edit = egui::TextEdit::singleline(name).show(ui);
                        let field = edit.response.clone();
                        bar.rows.push(field.rect.y_range());
                        reorder.push(field.rect);
                        field.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "New name")
                        });
                        if field.lost_focus() {
                            // Enter takes the name; anything else that ends the typing drops it.
                            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                            renamed = Some(enter.then(|| (row.clone(), name.trim().to_owned())));
                        } else if !field.has_focus() {
                            // Just started: the whole name is selected, so typing replaces it.
                            use egui::text::{CCursor, CCursorRange};
                            let all = CCursorRange::two(
                                CCursor::new(0),
                                CCursor::new(name.chars().count()),
                            );
                            edit.state.cursor.set_char_range(Some(all));
                            edit.state.store(ui.ctx(), field.id);
                            field.request_focus();
                        }
                        continue;
                    }
                    let mut label = text(&feature["name"]).to_owned();
                    // As in SolidWorks, "(-)" marks a sketch that is not fully defined.
                    let not_fully_defined = (row.feature_type == crate::sketch::SKETCH
                        || row.feature_type == crate::sketch::space::SKETCH3D)
                        && feature["sketch"]["degrees_of_freedom"]
                            .as_u64()
                            .unwrap_or(0)
                            > 0;
                    if let Some(badge) = badge(status) {
                        label = format!("{label} ({badge})");
                    }
                    // A sketch nobody shows is greyed, as a hidden body is (ADR-0024).
                    let made_hidden = {
                        let made: Vec<_> = list(&part["bodies"])
                            .iter()
                            .filter(|body| text(&body["feature"]) == id)
                            .collect();
                        !made.is_empty() && made.iter().all(|body| body["hidden"] == true)
                    };
                    let sketch_hidden = feature["hidden"] == true || made_hidden;
                    let mut shown = egui::RichText::new(label);
                    if status == "error" {
                        shown = shown.color(ui.visuals().error_fg_color);
                    } else if status != "built" || sketch_hidden {
                        shown = shown.weak();
                    }
                    let selected = model.selected.as_deref() == Some(id);
                    let tokens = crate::property::theme::tokens(ui);
                    if selected && status != "error" {
                        shown = shown.color(tokens.focus);
                    }
                    if status == "suppressed" {
                        shown = shown.italics();
                    }
                    // The row's ground goes behind what is drawn next.
                    let ground = ui.painter().add(egui::Shape::Noop);
                    let mut response = ui
                        .horizontal(|ui| {
                            let key = pictures.get(id).map_or(&row.feature_type, |k| k);
                            let mut icon = icons::of(key, ui)
                                .fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
                            if (status != "built" && status != "error") || sketch_hidden {
                                // Faded, as the words are.
                                icon = icon.tint(egui::Color32::WHITE.gamma_multiply(0.45));
                            }
                            ui.add(icon);
                            if not_fully_defined {
                                // Its own label, so the sketch's name stays its own.
                                ui.label("(-)").on_hover_text("Under defined");
                            }
                            ui.selectable_label(selected, shown)
                                .interact(egui::Sense::click_and_drag())
                        })
                        .inner;
                    let line = response.rect.expand2(egui::vec2(0.0, 1.0)).y_range();
                    row_ground(ui, ground, line, selected, status == "error", &response);
                    bar.rows.push(response.rect.y_range());
                    reorder.track(&response);
                    // The freeze bar: a yellow line under the last frozen feature.
                    if Some(id) == frozen_through {
                        let y = response.rect.bottom() + 1.0;
                        ui.painter().hline(
                            ui.clip_rect().x_range(),
                            y,
                            egui::Stroke::new(2.0, egui::Color32::from_rgb(0xe0, 0xb4, 0x1e)),
                        );
                    }
                    if row.frozen {
                        response = response.on_hover_text("Frozen: unfreeze to change it.");
                    }
                    if status == "error" {
                        // On a line of its own: the tree is narrow.
                        ui.horizontal(|ui| {
                            ui.add_space(icons::SMALL + 8.0);
                            let ask = ui.small_button("Ask the agent").on_hover_text(
                                "The agent explains what went wrong and proposes a fix for \
                                 you to accept or reject.",
                            );
                            if ask.clicked() {
                                ask_agent = Some((row.part.clone(), row.id.clone()));
                            }
                        });
                    }
                    if let Some(message) = feature["message"].as_str() {
                        response = response.on_hover_text(crate::names::readable(model, message));
                    }
                    if response.clicked() {
                        select = Some((!selected).then(|| id.to_owned()));
                        picked_body = None;
                    }
                    if response.hovered() && status == "built" {
                        row_hover = Some(crate::view3d::Light::Made {
                            part: text(&part["id"]).to_owned(),
                            feature: id.to_owned(),
                        });
                    }
                    // The row the keyboard is on is the selected one, so that F2, Delete and
                    // the Details panel act on it.
                    if response.gained_focus() {
                        select = Some(Some(id.to_owned()));
                        picked_body = None;
                    }
                    if response.secondary_clicked() {
                        select = Some(Some(id.to_owned()));
                    }
                    let sketch = row.feature_type == crate::sketch::SKETCH
                        || row.feature_type == crate::sketch::space::SKETCH3D;
                    if response.double_clicked() && !row.frozen {
                        select = Some(Some(id.to_owned()));
                        if sketch {
                            planes.edit = Some((row.part.clone(), row.id.clone()));
                        } else {
                            chosen = Some((row.clone(), Do::Edit));
                        }
                    }
                    crate::keys::context_menu(&response, |ui| {
                        let icon = icons::of("sketch", ui)
                            .fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
                        let edit = egui::Button::image_and_text(icon, "Edit Sketch");
                        if sketch && ui.add_enabled(!row.frozen, edit).clicked() {
                            planes.edit = Some((row.part.clone(), row.id.clone()));
                            ui.close();
                        }
                        if sketch {
                            let toggle = if sketch_hidden { "Show" } else { "Hide" };
                            if ui.button(toggle).clicked() {
                                body_actions.push(Action::run(
                                    "sketch.set_hidden",
                                    serde_json::json!({
                                        "part": row.part,
                                        "feature": row.id,
                                        "hidden": !sketch_hidden,
                                    }),
                                ));
                                ui.close();
                            }
                        }
                        // As in SolidWorks, a feature that made bodies hides and shows them.
                        let made: Vec<&serde_json::Value> = list(&part["bodies"])
                            .iter()
                            .filter(|body| text(&body["feature"]) == row.id)
                            .collect();
                        if !sketch && !made.is_empty() {
                            let all_hidden = made.iter().all(|body| body["hidden"] == true);
                            let toggle = if all_hidden { "Show" } else { "Hide" };
                            if ui.button(toggle).clicked() {
                                for body in &made {
                                    body_actions.push(Action::run(
                                        "body.set_hidden",
                                        serde_json::json!({
                                            "part": row.part,
                                            "feature": row.id,
                                            "slot": body["slot"],
                                            "hidden": !all_hidden,
                                        }),
                                    ));
                                }
                                ui.close();
                            }
                        }
                        if !sketch {
                            ui.menu_button("Appearance", |ui| {
                                if let Some(colour) = crate::appearance::colour_menu(ui, true) {
                                    let mut params = serde_json::json!({
                                        "part": row.part, "feature": row.id,
                                    });
                                    if let Some(colour) = colour {
                                        params["color"] = colour.into();
                                    }
                                    body_actions.push(Action::run("appearance.set", params));
                                }
                            });
                        }
                        if status == "error" && ui.button("Ask the agent").clicked() {
                            ask_agent = Some((row.part.clone(), row.id.clone()));
                            ui.close();
                        }
                        let message = text(&feature["message"]);
                        if status == "error"
                            && crate::limits::is_kernel_limit(message)
                            && ui.button("Report kernel limit…").clicked()
                        {
                            let kind = &row.feature_type;
                            limit = Some(crate::limits::report(&row.name, kind, message));
                            ui.close();
                        }
                        if let Some(what) = menu(ui, row.items()) {
                            chosen = Some((row.clone(), what));
                        }
                    });
                }
                if bar.rows.len() == bar.slot {
                    bar.show(ui);
                }
                rolled.extend(bar.finish(ui));
                dragged.extend(reorder.finish(ui));
                ui.add_space(6.0);
            }
        });
        model.renaming_body = renaming_body;
        model.configurations = configuring;
        model.selected_body = picked_body;
        if let Some(part) = picked_part {
            // The part alone is selected now.
            model.picked_part = Some(part);
            model.selected_body = None;
            model.selection.items.clear();
            model.selected = None;
            model.sketch.select_datum("", None);
            model.revision += 1;
        }
        if row_hover.is_some() {
            model.row_hover = row_hover;
        }
        model.pending.extend(body_actions);
        model.pending.extend(rolled);
        model.pending.extend(dragged);
        if open_assembly.is_some() {
            model.open_assembly(open_assembly);
        }
        if new_part_asked {
            model.pending.push(new_part(model));
        }
        if let Some(selected) = select {
            model.selected = selected;
            model.sketch.select_datum("", None);
        }
        planes.apply(model);
        match renamed {
            Some(Some((row, name))) => {
                if !name.is_empty() && name != row.name {
                    model.pending.push(Action::run(
                        "feature.rename",
                        serde_json::json!({"part": row.part, "id": row.id, "name": name}),
                    ));
                }
            }
            Some(None) => {}
            None => model.renaming = renaming,
        }
        if limit.is_some() {
            model.limit = limit;
        }
        if ask_agent.is_some() {
            model.repair = ask_agent;
        }
        if let Some((row, what)) = chosen {
            model.choose(&row, what);
        }
    });
}

/// The project's assemblies, above its parts; the one clicked is to be shown.
fn assemblies(ui: &mut egui::Ui, model: &Model) -> Option<collet_core::DocId> {
    let project = &model.session.as_ref()?.bus().working().project;
    let mut clicked = None;
    project.assemblies().next()?;
    ui.weak("Assemblies");
    for assembly in project.assemblies() {
        if ui
            .selectable_label(false, &assembly.name)
            .on_hover_text("Show this assembly")
            .clicked()
        {
            clicked = Some(assembly.id.clone());
        }
    }
    ui.separator();
    clicked
}

/// The feature tree as a flyout over the 3D view, while a feature is edited (SolidWorks
/// hides the tree behind the PropertyManager and lets it fly out over the view): the part
/// and its features in order, the one being edited marked. It only shows; the panel on the
/// left is where the feature is edited. Collapsed to its heading it takes little room.
pub(crate) fn flyout(ctx: &egui::Context, view: egui::Rect, model: &Model) {
    let Some(editing) = &model.editing else {
        return;
    };
    let rows = model.rows();
    let part_name = parts(model)
        .iter()
        .find(|part| text(&part["id"]) == editing.part)
        .map(|part| text(&part["name"]).to_owned())
        .unwrap_or_default();
    static FLYOUT: std::sync::LazyLock<egui::Id> =
        std::sync::LazyLock::new(|| egui::Id::unique("collet feature flyout"));
    egui::Area::new(*FLYOUT)
        .order(egui::Order::Foreground)
        .fixed_pos(view.left_top() + egui::vec2(8.0, 8.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                egui::CollapsingHeader::new(format!("{part_name} (feature tree)"))
                    .default_open(false)
                    .show(ui, |ui| {
                        for row in rows.iter().filter(|row| row.part == editing.part) {
                            let mut label = row.name.clone();
                            if editing.feature.as_deref() == Some(row.id.as_str()) {
                                label.push_str(" (editing)");
                            } else if row.part_rolled_back && row.status == "rolled_back" {
                                label.push_str(" (rolled back)");
                            }
                            let label = if row.suppressed {
                                egui::RichText::new(label).weak()
                            } else {
                                egui::RichText::new(label)
                            };
                            ui.label(label);
                        }
                        if editing.feature.is_none() {
                            ui.label(
                                egui::RichText::new(format!("{} (new)", editing.title)).strong(),
                            );
                        }
                    });
            });
        });
}
