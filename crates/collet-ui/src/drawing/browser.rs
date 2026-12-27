//! The drawing tree on the left: the drawing, its sheets, their views and dimensions, and
//! each sheet's tables and annotations.

use collet_app_core::Drawing;
use collet_core::SheetId;
use eframe::egui;
use serde_json::{Value, json};

use super::Picked;
use crate::Model;
use crate::icons;
use crate::property::theme;

const ROW: f32 = 22.0;
const INDENT: f32 = 12.0;

/// What a row of the tree asks for.
#[derive(Default)]
struct Asked {
    command: Option<(&'static str, Value)>,
    pick: Option<(SheetId, Picked)>,
    add: bool,
    format: Option<SheetId>,
}

/// One row: its chevron if it opens, its picture and its words.
struct Row<'a> {
    depth: u8,
    open: Option<bool>,
    icon: &'a str,
    words: &'a str,
    on: bool,
}

/// Draws `row`. The second value is true when its chevron was pressed.
fn row(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug + Copy,
    row: &Row,
) -> (egui::Response, bool) {
    let t = theme::tokens(ui);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::hover());
    let id = ui.make_persistent_id(("drawing row", salt));
    let response = ui.interact(rect, id, egui::Sense::click());
    let (on, words) = (row.on, row.words);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, words));
    let left = rect.left() + 4.0 + f32::from(row.depth) * INDENT;
    let chevron = egui::Rect::from_min_size(egui::pos2(left, rect.top()), egui::vec2(16.0, ROW));
    let mut toggled = false;
    let lit = response.hovered() || response.has_focus();
    if on || lit {
        let fill = if on { t.accent_light } else { t.input_hover };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    if on {
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(2.0, ROW));
        ui.painter().rect_filled(bar, 0.0, t.accent);
    }
    let ink = if on { t.accent } else { t.text };
    if let Some(open) = row.open {
        let button = ui.interact(chevron, id.with("open"), egui::Sense::click());
        let label = format!("{} {words}", if open { "Close" } else { "Open" });
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        toggled = button.clicked();
        let at = |x: f32, y: f32| chevron.center() + egui::vec2(x, y);
        let points = if open {
            vec![at(-4.0, -2.0), at(0.0, 2.5), at(4.0, -2.0)]
        } else {
            vec![at(-2.0, -4.0), at(2.5, 0.0), at(-2.0, 4.0)]
        };
        let stroke = if button.hovered() || button.has_focus() {
            egui::Stroke::new(1.8, t.accent)
        } else {
            egui::Stroke::new(1.3, t.muted)
        };
        ui.painter().add(egui::Shape::line(points, stroke));
    }
    let picture = egui::Rect::from_center_size(
        egui::pos2(chevron.right() + 10.0, rect.center().y),
        egui::Vec2::splat(icons::SMALL),
    );
    icons::of(row.icon, ui).paint_at(ui, picture);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let start = egui::pos2(picture.right() + 6.0, rect.center().y);
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .text(start, egui::Align2::LEFT_CENTER, words, font, ink);
    (response, toggled)
}

/// Whether the group `salt` is open; `by_default` the first time, and open while `held`
/// (what is picked is inside it).
fn opened(ui: &egui::Ui, salt: &str, by_default: bool, held: bool) -> bool {
    let id = egui::Id::unique(("drawing tree", salt));
    let open = held || ui.data(|d| d.get_temp(id)).unwrap_or(by_default);
    ui.data_mut(|d| d.insert_temp(id, open));
    open
}

fn toggle(ui: &egui::Ui, salt: &str, now: bool) {
    let id = egui::Id::unique(("drawing tree", salt));
    ui.data_mut(|d| d.insert_temp(id, !now));
}

/// True for a row that was clicked, or that Tab has just reached.
fn chosen(response: &egui::Response) -> bool {
    response.clicked() || response.gained_focus()
}

/// The left panel.
pub(crate) fn panel(ui: &mut egui::Ui, model: &mut Model) {
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let Some(state) = &model.drawing else {
        return;
    };
    let shown = state.sheet.clone();
    let picked = state.picked.clone();
    let values: Vec<(collet_core::DimensionId, String)> = drawing
        .dimensions
        .iter()
        .map(|d| {
            let read = state.dimensions.of(&d.id);
            let words = read.map_or_else(
                || d.kind.replace('_', " "),
                |r| r.lines.join(" ").replace('⌀', "Ø"),
            );
            (d.id.clone(), words)
        })
        .collect();
    let mut asked = Asked::default();
    let fill = theme::tokens(ui).card;
    ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = Row {
            depth: 0,
            open: None,
            icon: "folder",
            words: &drawing.name,
            on: false,
        };
        row(ui, "title", &title);
        for index in 0..drawing.sheets.len() {
            sheet_rows(ui, &drawing, index, (&shown, &picked), &values, &mut asked);
        }
    });
    if let Some((sheet, pick)) = asked.pick {
        model.show_sheet(sheet);
        if let Some(state) = &mut model.drawing {
            state.picked = pick;
        }
    }
    if asked.add {
        model.add_sheet();
    }
    if let Some(sheet) = asked.format {
        model.show_sheet(sheet);
        model.edit_format();
    }
    if let Some((command, params)) = asked.command {
        model.drawing_command(command, params);
    }
}

fn sheet_rows(
    ui: &mut egui::Ui,
    drawing: &Drawing,
    index: usize,
    (shown, picked): (&SheetId, &Picked),
    values: &[(collet_core::DimensionId, String)],
    asked: &mut Asked,
) {
    let sheet = &drawing.sheets[index];
    let count = drawing.sheets.len();
    let salt = sheet.id.to_string();
    let open = opened(ui, &salt, true, false);
    let line = Row {
        depth: 0,
        open: Some(open),
        icon: "sheet",
        words: &sheet.name,
        on: sheet.id == *shown && *picked == Picked::Sheet,
    };
    let (response, toggled) = row(ui, &sheet.id, &line);
    if toggled {
        toggle(ui, &salt, open);
    }
    if chosen(&response) {
        asked.pick = Some((sheet.id.clone(), Picked::Sheet));
    }
    // So that Shift+F10 opens the menu of the row just clicked.
    if response.clicked() {
        response.request_focus();
    }
    crate::keys::context_menu(&response, |ui| {
        if ui.button("Edit sheet format").clicked() {
            asked.format = Some(sheet.id.clone());
            ui.close();
        }
        if ui.button("Add sheet").clicked() {
            asked.add = true;
            ui.close();
        }
        let up = ui.add_enabled(index > 0, egui::Button::new("Move up"));
        if up.clicked() {
            let params = json!({"sheet": sheet.id, "to": index - 1});
            asked.command = Some(("sheet.move", params));
            ui.close();
        }
        let down = ui.add_enabled(index + 1 < count, egui::Button::new("Move down"));
        if down.clicked() {
            let params = json!({"sheet": sheet.id, "to": index + 1});
            asked.command = Some(("sheet.move", params));
            ui.close();
        }
        if ui
            .add_enabled(count > 1, egui::Button::new("Delete"))
            .clicked()
        {
            asked.command = Some(("sheet.delete", json!({"sheet": sheet.id})));
            ui.close();
        }
    });
    if !open {
        return;
    }
    for view in drawing.views_on(&sheet.id) {
        let of_view: Vec<_> = drawing
            .dimensions
            .iter()
            .filter(|d| d.view == view.id)
            .collect();
        let holds = matches!(picked, Picked::Dimension(id) if of_view.iter().any(|d| &d.id == id));
        let salt = view.id.to_string();
        let open = !of_view.is_empty() && opened(ui, &salt, false, holds);
        let line = Row {
            depth: 1,
            open: (!of_view.is_empty()).then_some(open),
            icon: "view",
            words: &view.name,
            on: *picked == Picked::View(view.id.clone()),
        };
        let (response, toggled) = row(ui, &view.id, &line);
        if toggled {
            toggle(ui, &salt, open);
        }
        if chosen(&response) {
            asked.pick = Some((sheet.id.clone(), Picked::View(view.id.clone())));
        }
        if !open {
            continue;
        }
        for dimension in of_view {
            let words = values
                .iter()
                .find(|(id, _)| *id == dimension.id)
                .map_or("", |(_, words)| words.as_str());
            let line = Row {
                depth: 2,
                open: None,
                icon: "dimension",
                words,
                on: *picked == Picked::Dimension(dimension.id.clone()),
            };
            let (response, _) = row(ui, &dimension.id, &line);
            if chosen(&response) {
                asked.pick = Some((sheet.id.clone(), Picked::Dimension(dimension.id.clone())));
            }
        }
    }
    let tables: Vec<(Picked, &str, String)> = drawing
        .tables
        .iter()
        .filter(|t| t.sheet == sheet.id)
        .map(|t| {
            let (name, icon) = table_face(&t.kind);
            (
                Picked::Table(t.id.clone()),
                icon,
                format!("Table: {}", name.to_lowercase()),
            )
        })
        .collect();
    group(ui, sheet, "Tables", &tables, picked, asked);
    let mut notes: Vec<(Picked, &str, String)> = drawing
        .annotations
        .iter()
        .filter(|a| a.sheet == sheet.id)
        .map(|a| {
            let (name, icon) = annotation_face(&a.kind);
            let words = match a.text.first() {
                Some(text) => format!("{name}: {text}"),
                None => name.to_owned(),
            };
            (Picked::Annotation(a.id.clone()), icon, words)
        })
        .collect();
    let balloons = drawing
        .balloons
        .iter()
        .filter(|b| drawing.view(&b.view).is_some_and(|v| v.sheet == sheet.id));
    for (number, balloon) in balloons.enumerate() {
        let words = format!("Balloon no. {}", number + 1);
        notes.push((Picked::Balloon(balloon.id.clone()), "balloon", words));
    }
    group(ui, sheet, "Annotations", &notes, picked, asked);
}

/// What the tree calls an annotation of `kind`, and its picture.
fn annotation_face(kind: &str) -> (&str, &'static str) {
    match kind {
        "note" => ("Note", "note"),
        "datum" => ("Datum", "datum"),
        "frame" => ("Geometric tolerance", "gtol"),
        "finish" => ("Surface finish", "surface-finish"),
        "weld" => ("Weld symbol", "weld-symbol"),
        "revisions" => ("Revision table", "revision-table"),
        other => (other, "note"),
    }
}

fn table_face(kind: &str) -> (&str, &'static str) {
    match kind {
        "bom" => ("Parts list", "parts-list"),
        "hole" => ("Hole table", "hole-table"),
        "bend" => ("Bend table", "bend-table"),
        "cut_list" => ("Cut list", "cut-list"),
        other => (other, "table"),
    }
}

/// A folder of a sheet's tables or annotations; nothing if it has none.
fn group(
    ui: &mut egui::Ui,
    sheet: &collet_app_core::Sheet,
    name: &str,
    items: &[(Picked, &str, String)],
    picked: &Picked,
    asked: &mut Asked,
) {
    if items.is_empty() {
        return;
    }
    let salt = format!("{} {name}", sheet.id);
    let held = items.iter().any(|(item, ..)| item == picked);
    let open = opened(ui, &salt, false, held);
    let line = Row {
        depth: 1,
        open: Some(open),
        icon: "folder",
        words: name,
        on: false,
    };
    let (response, toggled) = row(ui, &salt, &line);
    if toggled || response.clicked() {
        toggle(ui, &salt, open);
    }
    if !open {
        return;
    }
    for (number, (item, icon, words)) in items.iter().enumerate() {
        let line = Row {
            depth: 2,
            open: None,
            icon,
            words,
            on: item == picked,
        };
        let (response, _) = row(ui, (&salt, number), &line);
        if chosen(&response) {
            asked.pick = Some((sheet.id.clone(), item.clone()));
        }
    }
}
