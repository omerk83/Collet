//! The sheet as it prints, with pan and zoom, and the sheet tabs under it.

use collet_app_core::{SheetFormat, SheetText, formats};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use super::Picked;
use crate::Model;
use crate::property::theme;

/// A cap height is about this much of an egui font size.
const CAP: f32 = 0.7;
/// Margin round the sheet when fitted, in points.
const MARGIN: f32 = 24.0;
pub(super) const INK: Color32 = Color32::BLACK;
const PAPER: Color32 = Color32::WHITE;

/// Where the sheet sits on screen: the sheet point in the middle of the view, and points
/// per millimetre. `None` until it has been fitted.
#[derive(Debug, Clone, Copy, Default)]
pub struct Canvas {
    at: Option<(egui::Vec2, f32)>,
}

impl Canvas {
    /// Fits the sheet to the view again at the next frame.
    pub fn fit(&mut self) {
        self.at = None;
    }
}

/// The mapping between the sheet (mm, y up) and the screen.
pub(super) struct Map {
    origin: Pos2,
    pub(super) zoom: f32,
}

impl Map {
    pub(super) fn to_sheet(&self, p: Pos2) -> [f64; 2] {
        let d = (p - self.origin) / self.zoom;
        [f64::from(d.x), -f64::from(d.y)]
    }

    pub(super) fn to_screen(&self, p: [f64; 2]) -> Pos2 {
        self.origin + Vec2::new(p[0] as f32 * self.zoom, -(p[1] as f32) * self.zoom)
    }
}

/// The central panel of a drawing.
pub(crate) fn view(ui: &mut egui::Ui, model: &mut Model) {
    super::confirm::show(ui.ctx(), model);
    super::tools::show_depth(ui.ctx(), model);
    let tabs = egui::Panel::bottom("sheet tabs").show(ui, |ui| sheet_tabs(ui, model));
    drop(tabs);
    let Some(sheet) = model.drawing_sheet() else {
        return;
    };
    let first_angle = model
        .drawing_document()
        .is_some_and(|d| d.projection_on(&sheet.id) == "first_angle");
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let Some(state) = &mut model.drawing else {
        return;
    };
    let (w, h) = (sheet.width as f32, sheet.height as f32);
    let fitted = || {
        let room = rect.size() - Vec2::splat(2.0 * MARGIN);
        let zoom = (room.x / w).min(room.y / h).max(0.01);
        (Vec2::new(w / 2.0, h / 2.0), zoom)
    };
    let (mut middle, mut zoom) = state.canvas.at.unwrap_or_else(fitted);
    let mut moved = false;
    // Read from the pointer: the views on the sheet take drags from it.
    let (panning, d) = ui.input(|i| {
        let from_here = i.pointer.press_origin().is_some_and(|p| rect.contains(p));
        let held = i.pointer.button_down(egui::PointerButton::Middle);
        (held && from_here, i.pointer.delta())
    });
    if panning && d != Vec2::ZERO {
        middle += Vec2::new(-d.x, d.y) / zoom;
        moved = true;
    }
    // Also over a field, which takes the clicks from the sheet under it.
    let pointer = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| rect.contains(*p));
    if let Some(pointer) = pointer {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = (scroll / 200.0).exp() * pinch;
        if (factor - 1.0).abs() > 1e-4 {
            // Zoom about the point under the pointer.
            let off = pointer - rect.center();
            let at = middle + Vec2::new(off.x, -off.y) / zoom;
            zoom = (zoom * factor).clamp(0.05, 200.0);
            middle = at - Vec2::new(off.x, -off.y) / zoom;
            moved = true;
        }
    }
    if moved {
        state.canvas.at = Some((middle, zoom));
    }
    let map = Map {
        origin: rect.center() + Vec2::new(-middle.x * zoom, middle.y * zoom),
        zoom,
    };
    let paper = Rect::from_two_pos(
        map.to_screen([0.0, 0.0]),
        map.to_screen([sheet.width, sheet.height]),
    );
    painter.rect_filled(paper, 0.0, PAPER);
    if state.format.is_some() {
        super::format_edit::show(ui, &painter, &map, model, &sheet, &response);
        return;
    }
    for p in &sheet.sheet_format.pictures {
        super::pictures::paint(ui.ctx(), &painter, &map, p, &mut state.pictures);
    }
    let hits = format(ui, &painter, &map, &sheet.sheet_format, state, first_angle);
    let idle = state.views.mode == super::views::Mode::Idle;
    let mut double = None;
    let mut edit = false;
    for (field, r) in &hits {
        let cell = ui.interact(
            *r,
            ui.scope_id().with(("field", field)),
            if idle { Sense::click() } else { Sense::hover() },
        );
        cell.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Field {field}"))
        });
        let chosen = matches!(&state.picked, Picked::Field(name) if name == field);
        if chosen || cell.hovered() {
            let width = if chosen { 2.0 } else { 1.0 };
            painter.rect_stroke(
                *r,
                0.0,
                Stroke::new(width, ui.visuals().selection.bg_fill),
                egui::StrokeKind::Outside,
            );
        }
        if cell.clicked() {
            state.picked = Picked::Field(field.clone());
        }
        if cell.double_clicked() {
            double = Some(field.clone());
        }
        cell.context_menu(|ui| {
            if ui.button("Edit sheet format").clicked() {
                edit = true;
                ui.close();
            }
        });
    }
    if let Some(field) = double {
        let text = sheet.sheet_format.texts.iter().find(|t| t.field == field);
        let held = model
            .drawing_document()
            .zip(text)
            .map(|(drawing, t)| super::fields::open(&drawing, &t.text).0);
        if let Some(state) = &mut model.drawing {
            state.editing = Some((field, held.unwrap_or_default()));
        }
    }
    response.context_menu(|ui| {
        if ui.button("Edit sheet format").clicked() {
            edit = true;
            ui.close();
        }
    });
    if edit {
        model.edit_format();
        return;
    }
    model.follow_dimensions();
    super::views::show(ui, &painter, &map, model, &response);
    if let Some(drawing) = model.drawing_document() {
        super::dimensions::show(ui, &painter, &map, model, &drawing);
        super::tables::show(ui, &painter, &map, model, &drawing);
    }
    if let Some(hint) = model.drawing.as_ref().and_then(|s| s.views.mode.hint()) {
        // While the agent holds the model a click would be refused, so say that instead.
        let hint = model.agent_holds().unwrap_or(hint);
        painter.text(
            rect.left_top() + Vec2::splat(8.0),
            Align2::LEFT_TOP,
            hint,
            FontId::proportional(13.0),
            ui.visuals().strong_text_color(),
        );
    }
    editor(ui, model, &hits);
}

/// Draws the border and title block. Returns where each field is on screen.
fn format(
    ui: &egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    format: &SheetFormat,
    state: &super::State,
    first_angle: bool,
) -> Vec<(String, Rect)> {
    for line in &format.lines {
        let width = if line.thick { 0.7 } else { 0.25 };
        painter.line_segment(
            [map.to_screen(line.from), map.to_screen(line.to)],
            Stroke::new((width * map.zoom).max(1.0), INK),
        );
    }
    let mut hits = Vec::new();
    for text in &format.texts {
        let words = if text.field.is_empty() {
            text.text.as_str()
        } else {
            state.filled(&text.field).unwrap_or("")
        };
        let rect = write(ui, painter, map, text, words);
        if text.field == "projection" {
            let (at, height) = formats::projection_symbol_at(text);
            for [from, to] in formats::projection_symbol(first_angle, at, height) {
                painter.line_segment(
                    [map.to_screen(from), map.to_screen(to)],
                    Stroke::new((0.25 * map.zoom).max(1.0), INK),
                );
            }
        }
        if !text.field.is_empty() {
            let width = if text.width > 0.0 { text.width } else { 20.0 } as f32 * map.zoom;
            let height = text.height as f32 * map.zoom * 1.4;
            let base = map.to_screen(text.at);
            let left = if text.centred {
                base.x - width / 2.0
            } else {
                base.x
            };
            let cell = Rect::from_min_size(
                Pos2::new(left, base.y - height * 0.85),
                Vec2::new(width, height),
            );
            hits.push((text.field.clone(), rect.map_or(cell, |r| cell.union(r))));
        }
    }
    hits
}

/// Writes `words` as `text` says, narrower if it must. Returns what it covers.
pub(super) fn write(
    ui: &egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    text: &SheetText,
    words: &str,
) -> Option<Rect> {
    if words.is_empty() {
        return None;
    }
    let mut size = text.height as f32 * map.zoom / CAP;
    // Too small to read: a bar of grey would say as much.
    if size < 1.0 {
        return None;
    }
    let measure = |size: f32| {
        ui.fonts_mut(|f| f.layout_no_wrap(words.to_owned(), FontId::proportional(size), INK))
    };
    let mut galley = measure(size);
    let room = text.width as f32 * map.zoom;
    if room > 0.0 && galley.size().x > room {
        size *= room / galley.size().x;
        galley = measure(size);
    }
    let base = map.to_screen(text.at);
    let anchor = if text.centred {
        Align2::CENTER_BOTTOM
    } else {
        Align2::LEFT_BOTTOM
    };
    // The galley reaches below the baseline by about a quarter of the size.
    let rect = anchor.anchor_size(base + Vec2::new(0.0, size * 0.22), galley.size());
    painter.galley(rect.min, galley, INK);
    Some(rect)
}

/// The box a field is typed into, over the field. Enter takes it, Escape leaves it.
fn editor(ui: &mut egui::Ui, model: &mut Model, hits: &[(String, Rect)]) {
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let linked = |field: &str| {
        let sheet = model.drawing_sheet()?;
        let t = sheet.sheet_format.texts.iter().find(|t| t.field == field)?;
        Some(t.text.clone())
    };
    let editing = model.drawing.as_ref().and_then(|s| s.editing.as_ref());
    let now = editing.and_then(|(field, _)| linked(field));
    let hint = now
        .as_ref()
        .map_or_else(String::new, |t| super::fields::open(&drawing, t).1);
    let Some(state) = &mut model.drawing else {
        return;
    };
    let Some((field, text)) = &mut state.editing else {
        return;
    };
    let Some((_, at)) = hits.iter().find(|(f, _)| f == field) else {
        state.editing = None;
        return;
    };
    let mut taken = false;
    let mut left = false;
    egui::Area::new(egui::Id::unique("sheet field"))
        .fixed_pos(at.left_top())
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let label = ui.label(field.as_str());
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(text)
                            .hint_text(hint)
                            .desired_width(at.width().max(180.0)),
                    )
                    .labelled_by(label.id);
                if edit.lost_focus() {
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    taken = !escape;
                    left = escape;
                } else {
                    edit.request_focus();
                }
            });
        });
    if taken || left {
        let (field, text) = state.editing.take().unwrap_or_default();
        let sheet = model.drawing.as_ref().map(|s| s.sheet.clone());
        if taken
            && let Some(before) = now
            && let Some(sheet) = sheet
            && let Some((command, params)) =
                super::fields::typed(&drawing, &sheet, &field, &before, &text)
        {
            model.drawing_command(command, params);
        }
    }
}

/// The sheets along the bottom, as SolidWorks has them.
fn sheet_tabs(ui: &mut egui::Ui, model: &mut Model) {
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let shown = model.drawing.as_ref().map(|s| s.sheet.clone());
    let mut chosen = None;
    let mut add = false;
    let mut delete = None;
    let mut moved = None;
    let mut format = None;
    let last = drawing.sheets.len().saturating_sub(1);
    let t = theme::tokens(ui);
    ui.horizontal(|ui| {
        // The shown sheet's tab is a pill in the accent, as in the owner's design.
        ui.visuals_mut().selection.bg_fill = t.accent_light;
        ui.visuals_mut().selection.stroke = Stroke::new(1.0, t.focus);
        ui.spacing_mut().button_padding = egui::vec2(10.0, 3.0);
        for (index, sheet) in drawing.sheets.iter().enumerate() {
            let on = shown.as_ref() == Some(&sheet.id);
            let tab = ui.add(
                egui::Button::new(&sheet.name)
                    .selected(on)
                    .frame_when_inactive(on)
                    .corner_radius(6),
            );
            if tab.clicked() {
                chosen = Some(sheet.id.clone());
            }
            // What SolidWorks offers on a sheet's tab.
            crate::keys::context_menu(&tab, |ui| {
                if ui.button("Add sheet").clicked() {
                    add = true;
                    ui.close();
                }
                if ui.button("Edit sheet format").clicked() {
                    format = Some(sheet.id.clone());
                    ui.close();
                }
                if ui.button("Properties").clicked() {
                    chosen = Some(sheet.id.clone());
                    ui.close();
                }
                for (label, to, able) in [
                    ("Move left", index.saturating_sub(1), index > 0),
                    ("Move right", index + 1, index < last),
                ] {
                    if ui.add_enabled(able, egui::Button::new(label)).clicked() {
                        moved = Some((sheet.id.clone(), to));
                        ui.close();
                    }
                }
                if ui
                    .add_enabled(last > 0, egui::Button::new("Delete sheet"))
                    .clicked()
                {
                    delete = Some(sheet.id.clone());
                    ui.close();
                }
            });
        }
        let plus = egui::Button::new("+")
            .stroke(Stroke::new(1.0, t.border_strong))
            .corner_radius(6);
        add |= ui.add(plus).on_hover_text("Add sheet").clicked();
    });
    if let Some(sheet) = delete {
        model.delete_sheet(sheet);
    }
    if let Some((sheet, to)) = moved {
        model.drawing_command("sheet.move", serde_json::json!({"sheet": sheet, "to": to}));
    }
    if let Some(sheet) = chosen {
        model.show_sheet(sheet);
    }
    if add {
        model.add_sheet();
    }
    if let Some(sheet) = format {
        model.show_sheet(sheet);
        model.edit_format();
    }
}
