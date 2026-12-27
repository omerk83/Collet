//! The Hole panel, laid out as SolidWorks' Hole Wizard: a Type tab (what kind of hole, which
//! screw, how deep, what else) and a Positions tab (the sketch's points, and settings for one
//! hole alone). Every input of the feature type is somewhere: one this layout does not know
//! lands under Options.

use collet_app_core::{ParamKind, hole_dims};
use eframe::egui;
use egui::{Pos2, Role, Stroke, WidgetInfo};
use serde_json::json;

use super::hole_section as section;
use super::theme;
use super::{Editing, direction, field, holes, widgets};
use crate::names::Names;

/// The hole kinds: the value, the words on the button and the full name.
const KINDS: [(&str, &str, &str); 5] = [
    ("simple", "Simple", "Simple"),
    ("counterbore", "C'bore", "Counterbore"),
    ("countersink", "C'sink", "Countersink"),
    ("tapped", "Tapped", "Tapped"),
    ("pem", "PEM", "PEM"),
];

/// Inputs this layout places itself.
const PLACED: [&str; 29] = [
    "points",
    "kind",
    "size",
    "fit",
    "diameter",
    "bore_diameter",
    "bore_depth",
    "sink_diameter",
    "sink_angle",
    "end",
    "depth",
    "to",
    "offset",
    "point",
    "flip",
    "near_sink",
    "near_sink_angle",
    "far_sink",
    "far_sink_angle",
    "teardrop",
    "teardrop_up",
    "teardrop_edge",
    "teardrop_angle",
    "recess",
    "plug",
    "plug_fit",
    "plug_closed",
    "thread",
    "thread_depth",
];

fn index(editing: &Editing, key: &str) -> Option<usize> {
    editing.kind.params.iter().position(|p| p.key == key)
}

/// The value of input `key`, or its choice's default.
fn word(editing: &Editing, key: &str) -> String {
    let Some(at) = index(editing, key) else {
        return String::new();
    };
    let default = match &editing.kind.params[at].kind {
        ParamKind::Choice { default, .. } => default.as_str(),
        _ => "",
    };
    editing.values[at].as_str().unwrap_or(default).to_owned()
}

fn set(editing: &mut Editing, key: &str, value: &str) {
    if let Some(at) = index(editing, key) {
        editing.values[at] = json!(value);
        editing.picks_changed();
    }
}

/// The rows of those inputs that matter now, in a grid.
fn rows(ui: &mut egui::Ui, editing: &mut Editing, names: &Names, grid: &str, keys: &[&str]) {
    egui::Grid::new(grid).num_columns(2).show(ui, |ui| {
        for key in keys {
            let Some(at) = index(editing, key) else {
                continue;
            };
            let param = editing.kind.params[at].clone();
            if editing.shown(&param) && direction::shown(editing, key) {
                field(ui, editing, at, &param, names);
            }
        }
    });
}

pub(super) fn show(ui: &mut egui::Ui, editing: &mut Editing, names: &Names) {
    let count = holes::point_count(editing);
    let positions = count.map_or("Positions".to_owned(), |n| format!("Positions ({n})"));
    let tab = if editing.hole_positions { "p" } else { "t" };
    if let Some(chosen) = widgets::segmented(ui, tab, &[("t", "Type"), ("p", &positions)]) {
        editing.hole_positions = chosen == "p";
    }
    ui.add_space(4.0);
    if editing.hole_positions {
        positions_tab(ui, editing, names);
    } else {
        type_tab(ui, editing, names);
    }
}

fn type_tab(ui: &mut egui::Ui, editing: &mut Editing, names: &Names) {
    let chosen =
        index(editing, "points").is_some_and(|at| editing.values[at]["sketch"].is_string());
    if !chosen {
        rows(ui, editing, names, "hole points first", &["points"]);
    }
    kind_buttons(ui, editing);
    widgets::group(ui, "Specification", |ui| {
        specification(ui, editing, names);
    });
    widgets::group(ui, "End condition", |ui| {
        rows(
            ui,
            editing,
            names,
            "hole end",
            &["end", "depth", "to", "offset", "flip", "point"],
        );
    });
    widgets::group(ui, "Options", |ui| options(ui, editing, names));
}

fn kind_buttons(ui: &mut egui::Ui, editing: &mut Editing) {
    let current = word(editing, "kind");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        let room = ui.available_width().min(ui.clip_rect().width());
        let count = KINDS.len() as f32;
        let width = ((room - 4.0 * (count - 1.0)) / count)
            .floor()
            .clamp(36.0, 60.0);
        for (value, words, name) in KINDS {
            if kind_button(ui, value, [words, name], width, current == value) {
                set(editing, "kind", value);
            }
        }
    });
}

/// A button with the section of a `kind` hole drawn on it.
fn kind_button(
    ui: &mut egui::Ui,
    kind: &str,
    [words, name]: [&str; 2],
    width: f32,
    down: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 52.0), egui::Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, down, name));
    let response = response.on_hover_text(name);
    let t = theme::tokens(ui);
    let lit = response.hovered() || response.has_focus();
    let (fill, line, ink) = match (down, lit) {
        (true, _) => (t.accent_light, Stroke::new(1.5, t.accent), t.accent),
        (false, true) => (t.input_hover, Stroke::new(1.0, t.border_strong), t.text),
        (false, false) => (t.card, Stroke::new(1.0, t.border), t.muted),
    };
    ui.painter()
        .rect(rect, theme::CARD, fill, line, egui::StrokeKind::Inside);
    let points = profile(kind);
    let origin = Pos2::new(rect.center().x - 17.0, rect.top() + 7.0);
    let line: Vec<Pos2> = points
        .iter()
        .map(|&[x, y]| origin + egui::vec2(x, y))
        .collect();
    ui.painter()
        .add(egui::Shape::line(line, Stroke::new(1.6, ink)));
    ui.painter().text(
        Pos2::new(rect.center().x, rect.bottom() - 9.0),
        egui::Align2::CENTER_CENTER,
        words,
        egui::FontId::proportional(10.5),
        ink,
    );
    response.clicked()
}

/// The outline of a hole's section in a 34 by 26 box.
fn profile(kind: &str) -> &'static [[f32; 2]] {
    match kind {
        "counterbore" => &[
            [1.0, 2.0],
            [8.0, 2.0],
            [8.0, 10.0],
            [12.0, 10.0],
            [12.0, 24.0],
            [22.0, 24.0],
            [22.0, 10.0],
            [26.0, 10.0],
            [26.0, 2.0],
            [33.0, 2.0],
        ],
        "countersink" => &[
            [1.0, 2.0],
            [5.0, 2.0],
            [12.0, 10.0],
            [12.0, 24.0],
            [22.0, 24.0],
            [22.0, 10.0],
            [29.0, 2.0],
            [33.0, 2.0],
        ],
        "tapped" => &[
            [1.0, 2.0],
            [12.0, 2.0],
            [12.0, 8.0],
            [22.0, 11.0],
            [12.0, 13.0],
            [22.0, 16.0],
            [12.0, 18.0],
            [12.0, 22.0],
            [17.0, 25.0],
            [22.0, 22.0],
            [22.0, 2.0],
            [33.0, 2.0],
        ],
        "pem" => &[
            [1.0, 2.0],
            [9.0, 2.0],
            [9.0, 7.0],
            [12.0, 7.0],
            [12.0, 24.0],
            [22.0, 24.0],
            [22.0, 7.0],
            [25.0, 7.0],
            [25.0, 2.0],
            [33.0, 2.0],
        ],
        _ => &[
            [1.0, 2.0],
            [12.0, 2.0],
            [12.0, 24.0],
            [22.0, 24.0],
            [22.0, 2.0],
            [33.0, 2.0],
        ],
    }
}

fn specification(ui: &mut egui::Ui, editing: &mut Editing, names: &Names) {
    // A PEM hole has only its table sizes.
    let pem = word(editing, "kind") == "pem";
    if pem && word(editing, "size") == "custom" {
        let back = editing.back_to_table();
        let back = if hole_dims("pem", &back, "normal").is_some() {
            back
        } else {
            "M6".to_owned()
        };
        set(editing, "size", &back);
    }
    let size = word(editing, "size");
    let custom = size == "custom";
    if !custom {
        let inch = !size.starts_with('M');
        standard_box(ui, editing, inch);
        size_box(ui, editing, inch);
        rows(ui, editing, names, "hole fit", &["fit"]);
        if let Some(dims) = hole_dims(&word(editing, "kind"), &size, &word(editing, "fit")) {
            section::table(ui, dims, in_unit(editing));
        }
    }
    if pem {
        return;
    }
    let mut on = custom;
    if widgets::check(ui, &mut on, "Custom dimensions").changed() {
        if on {
            custom_from(editing, &size);
        } else {
            let back = editing.back_to_table();
            set(editing, "size", &back);
        }
    }
    if custom {
        section::custom(ui, editing, names);
    }
}

/// Turns on custom dimensions, starting from what table size `size` drills. Every field
/// is filled, so that a change of type afterwards starts from the same size.
fn custom_from(editing: &mut Editing, size: &str) {
    let fit = word(editing, "fit");
    let dims = |kind: &str| hole_dims(kind, size, &fit);
    let current = dims(&word(editing, "kind"));
    let unit = in_unit(editing);
    editing.table_size = Some(size.to_owned());
    set(editing, "size", "custom");
    if let Some(hole) = current {
        set(editing, "diameter", &length(hole.diameter, unit));
    }
    if let Some((d, deep)) = dims("counterbore").and_then(|hole| hole.bore) {
        set(editing, "bore_diameter", &length(d, unit));
        set(editing, "bore_depth", &length(deep, unit));
    }
    if let Some((d, angle)) = dims("countersink").and_then(|hole| hole.sink) {
        set(editing, "sink_diameter", &length(d, unit));
        set(editing, "sink_angle", &format!("{angle} deg"));
    }
}

impl Editing {
    /// The table size to show when custom dimensions go: the one they replaced, else the
    /// usual one of the part's units.
    fn back_to_table(&self) -> String {
        self.table_size.clone().unwrap_or_else(|| {
            let usual = if self.unit.symbol() == "in" {
                "1/4-20"
            } else {
                "M6"
            };
            usual.to_owned()
        })
    }
}

/// A length in millimetres for a field: two decimals at most.
fn mm(value: f64) -> String {
    length(value, ("mm", 1.0))
}

/// The part's length unit: its symbol, and how many millimetres it is.
pub(super) fn in_unit(editing: &Editing) -> (&'static str, f64) {
    (editing.unit.symbol(), editing.unit.scale())
}

/// `value` millimetres as a field of a part in `unit` shows it.
fn length(value: f64, (symbol, scale): (&str, f64)) -> String {
    let places = if symbol == "mm" { 100.0 } else { 10_000.0 };
    format!("{} {symbol}", (value / scale * places).round() / places)
}

/// The names of the standards, by whether their sizes are inch.
const STANDARDS: [(bool, &str); 2] = [(false, "ISO metric"), (true, "ANSI inch")];

/// The standard the sizes come from; another one starts at its usual size.
fn standard_box(ui: &mut egui::Ui, editing: &mut Editing, inch: bool) {
    let mut chosen = inch;
    let name = |inch: bool| STANDARDS[usize::from(inch)].1;
    egui::Grid::new("hole standard")
        .num_columns(2)
        .show(ui, |ui| {
            let label = ui.label("Standard");
            egui::ComboBox::from_id_salt("hole standard box")
                .width(field::width(ui))
                .selected_text(name(chosen))
                .show_ui(ui, |ui| {
                    for (value, words) in STANDARDS {
                        ui.selectable_value(&mut chosen, value, words);
                    }
                })
                .response
                .labelled_by(label.id);
            ui.end_row();
        });
    if chosen != inch {
        set(editing, "size", if chosen { "1/4-20" } else { "M6" });
    }
}

/// The sizes of one standard.
fn size_box(ui: &mut egui::Ui, editing: &mut Editing, inch: bool) {
    let Some(at) = index(editing, "size") else {
        return;
    };
    let ParamKind::Choice { options, .. } = &editing.kind.params[at].kind else {
        return;
    };
    let current = word(editing, "size");
    let mut chosen = current.clone();
    egui::Grid::new("hole size").num_columns(2).show(ui, |ui| {
        let label = ui.label(&editing.kind.params[at].label);
        egui::ComboBox::from_id_salt("hole size box")
            .width(field::width(ui))
            .selected_text(&chosen)
            .show_ui(ui, |ui| {
                let standard = options
                    .iter()
                    .filter(|o| *o != "custom" && o.starts_with('M') != inch);
                for option in standard {
                    ui.selectable_value(&mut chosen, option.clone(), option);
                }
            })
            .response
            .labelled_by(label.id);
        ui.end_row();
    });
    if chosen != current {
        set(editing, "size", &chosen);
    }
}

fn options(ui: &mut egui::Ui, editing: &mut Editing, names: &Names) {
    let kind = word(editing, "kind");
    if kind == "tapped" {
        rows(
            ui,
            editing,
            names,
            "hole thread",
            &["thread", "thread_depth"],
        );
    }
    let size = word(editing, "size");
    // A countersink to start with: a little wider than the mouth it sits on.
    let mouth = hole_dims(&kind, &size, &word(editing, "fit"))
        .map_or(10.0, |d| d.bore.map_or(d.diameter, |(big, _)| big));
    if kind != "countersink" {
        added(
            ui,
            editing,
            names,
            "near_sink",
            "Near side countersink",
            mm(mouth * 1.2),
        );
    }
    if matches!(word(editing, "end").as_str(), "through" | "up_to_next") {
        let hole = hole_dims("simple", &size, &word(editing, "fit")).map_or(10.0, |d| d.diameter);
        added(
            ui,
            editing,
            names,
            "far_sink",
            "Far side countersink",
            mm(hole * 1.2),
        );
    }
    rows(
        ui,
        editing,
        names,
        "hole teardrop",
        &["teardrop", "teardrop_up", "teardrop_edge", "teardrop_angle"],
    );
    if kind == "counterbore" {
        added(
            ui,
            editing,
            names,
            "recess",
            "Sink deeper",
            "2 mm".to_owned(),
        );
        added(
            ui,
            editing,
            names,
            "plug",
            "Hidden-screw plug",
            "2 mm".to_owned(),
        );
    }
    if kind == "counterbore" && !word(editing, "plug").is_empty() {
        let mut closed = word(editing, "plug_closed") == "yes";
        if widgets::check(ui, &mut closed, "Close completely").changed() {
            set(editing, "plug_closed", if closed { "yes" } else { "no" });
        }
    }
    let extra: Vec<String> = editing
        .kind
        .params
        .iter()
        .filter(|p| !PLACED.contains(&p.key.as_str()))
        .map(|p| p.key.clone())
        .collect();
    let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
    rows(ui, editing, names, "hole other", &extra);
}

/// A checkbox that switches an optional length on (at `start`) or off, and while it is on
/// that length and what goes with it (its angle, or the plug's fit).
fn added(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    names: &Names,
    key: &str,
    words: &str,
    start: String,
) {
    let mut on = !word(editing, key).is_empty();
    let rest = match key {
        "plug" => Some("plug_fit".to_owned()),
        // A recess is a depth alone.
        "recess" => None,
        _ => Some(format!("{key}_angle")),
    };
    if widgets::check(ui, &mut on, words).changed() {
        set(editing, key, if on { &start } else { "" });
        if !on {
            if let Some(rest) = &rest {
                set(editing, rest, "");
            }
            if key == "plug" {
                set(editing, "plug_closed", "no");
            }
        }
    }
    if on {
        let mut shown = vec![key];
        shown.extend(rest.as_deref());
        rows(ui, editing, names, words, &shown);
    }
}

fn positions_tab(ui: &mut egui::Ui, editing: &mut Editing, names: &Names) {
    if editing.wants_face() {
        if editing.flat_needed {
            crate::copy::error_wrapped(ui, super::place::FLAT);
        } else {
            ui.label(super::place::HINT);
        }
    }
    widgets::group(ui, "Sketch", |ui| {
        rows(ui, editing, names, "hole sketch", &["points"]);
    });
    widgets::group(ui, "Holes", |ui| holes::section(ui, editing));
}
