//! One input of the property panel, as a row of a two column grid.

use std::time::Instant;

use collet_app_core::{Param, ParamKind};
use eframe::egui;
use serde_json::{Value, json};

use super::{Editing, direction, entry_text, picking, widgets, words};
use crate::Model;

/// How wide a field is: what is left of the panel beside the label, within limits, so a
/// narrow panel does not hide half the field under the 3D view.
pub(super) fn width(ui: &egui::Ui) -> f32 {
    // The clip rectangle, not the available width: the tile lets a grid grow past its edge.
    let room = ui
        .available_width()
        .min(ui.clip_rect().right() - ui.cursor().left());
    (room - 8.0).clamp(48.0, 100.0)
}

/// The other parts of the project, to choose the source of an Insert Part from.
fn part_field(ui: &mut egui::Ui, editing: &mut Editing, index: usize, label: egui::Id) {
    let current = editing.values[index]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let name = editing
        .parts
        .iter()
        .find(|(id, _)| *id == current)
        .map_or("Choose a part", |(_, name)| name.as_str())
        .to_owned();
    let mut chosen = current.clone();
    egui::ComboBox::from_id_salt("source part")
        .selected_text(name)
        .width(width(ui))
        .show_ui(ui, |ui| {
            if editing.parts.is_empty() {
                ui.weak("The project has no other part");
            }
            for (id, name) in &editing.parts {
                ui.selectable_value(&mut chosen, id.clone(), name);
            }
        })
        .response
        .labelled_by(label);
    if chosen != current {
        editing.values[index] = json!(chosen);
        editing.picks_changed();
    }
}

pub(super) fn field(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    index: usize,
    param: &Param,
    names: &crate::names::Names,
) {
    let mut words = egui::RichText::new(&param.label);
    if super::theme::on(ui) {
        words = words.color(super::theme::tokens(ui).muted);
    }
    let label = ui.label(words).on_hover_text(&param.help);
    match &param.kind {
        ParamKind::Feature if !editing.seeds.is_empty() => {
            let current = editing.values[index]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let name = editing
                .seeds
                .iter()
                .find(|(id, _)| *id == current)
                .map_or("Choose a feature", |(_, name)| name.as_str())
                .to_owned();
            let mut chosen = current.clone();
            egui::ComboBox::from_id_salt(("seed", &param.key))
                .selected_text(name)
                .width(width(ui))
                .show_ui(ui, |ui| {
                    for (id, name) in &editing.seeds {
                        ui.selectable_value(&mut chosen, id.clone(), name);
                    }
                })
                .response
                .on_hover_text(
                    "An earlier extrude, revolve, sweep, loft, coil, hole or rib. Selecting its row in the \
                     feature tree before opening this panel also chooses it.",
                )
                .labelled_by(label.id);
            if chosen != current {
                editing.values[index] = json!(chosen);
                editing.picks_changed();
            }
        }
        ParamKind::Part => part_field(ui, editing, index, label.id),
        ParamKind::Length { .. }
        | ParamKind::Angle { .. }
        | ParamKind::Number { .. }
        | ParamKind::Feature => {
            let mut text = editing.values[index]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            // A fixed id: with an automatic one, a field that comes or goes above it
            // between frames would move its focus to another field.
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .id_salt(("length", &param.key))
                        .desired_width(width(ui)),
                )
                .on_hover_text(
                    "A value (12 mm), or an expression that uses the names in the Parameters \
                     panel (width / 2 + 3 mm).",
                )
                .labelled_by(label.id);
            if edit.changed() {
                editing.typed_at = Some(Instant::now());
                editing.values[index] = json!(text);
            }
        }
        ParamKind::Choice { options, .. } if options == &["no", "yes"] => {
            let mut on = editing.values[index].as_str() == Some("yes");
            if widgets::check(ui, &mut on, "")
                .labelled_by(label.id)
                .changed()
            {
                editing.values[index] = json!(if on { "yes" } else { "no" });
            }
        }
        ParamKind::Choice { options, default } => {
            let mut chosen = editing.values[index].as_str().unwrap_or(default).to_owned();
            egui::ComboBox::from_id_salt(("choice", &param.key))
                .width(width(ui))
                .selected_text(words::option(&chosen))
                .show_ui(ui, |ui| {
                    for option in options {
                        let shown = words::option(option);
                        ui.selectable_value(&mut chosen, option.clone(), shown);
                    }
                })
                .response
                .labelled_by(label.id);
            editing.values[index] = json!(chosen);
        }
        ParamKind::Profile => {
            let current = editing.values[index]["sketch"].as_str().map(str::to_owned);
            let name = |id: &Option<String>| {
                let found = editing
                    .sketches
                    .iter()
                    .find(|(s, _)| Some(s) == id.as_ref());
                found
                    .map_or("Choose a sketch", |(_, name)| name.as_str())
                    .to_owned()
            };
            let mut chosen = current.clone();
            egui::ComboBox::from_id_salt(("profile", &param.key))
                .selected_text(name(&current))
                .show_ui(ui, |ui| {
                    for (id, name) in &editing.sketches {
                        ui.selectable_value(&mut chosen, Some(id.clone()), name);
                    }
                })
                .response
                .labelled_by(label.id);
            if chosen != current
                && let Some(sketch) = &chosen
            {
                editing.set_profile(index, sketch);
            }
        }
        ParamKind::SketchLine { profile } => line_field(ui, editing, index, profile, label.id),
        ParamKind::Instances => direction::skip_list(ui, editing, index),
        ParamKind::Select { entity, faces_too } => {
            let picking = editing.picking == Some(index);
            widgets::selection_box(ui, picking, |ui| {
                let words = if matches!(
                    editing.kind.type_name.as_str(),
                    "builtin/combine" | "builtin/move_body" | "builtin/delete_body"
                ) || param.key == "bodies"
                {
                    // A face stands for its body.
                    "Pick bodies".to_owned()
                } else {
                    picking::words(*entity, *faces_too)
                };
                if ui
                    .selectable_label(picking, words)
                    .on_hover_text(
                        "While this box is active (highlighted) the 3D view shows the model in \
                         front of this feature and the preview over it; a click adds or \
                         removes. Click the box again to leave it.",
                    )
                    .clicked()
                {
                    editing.picking = (!picking).then_some(index);
                }
                let mut entries = editing.values[index]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if param.key == "plane" {
                    // Datums, reference planes and sketches are one click each, as in
                    // SolidWorks' plane box: no trip to the 3D view.
                    let mut choices: Vec<(Value, String)> = crate::sketch::geometry::Datum::ALL
                        .into_iter()
                        .map(|datum| (json!({"datum": datum.key()}), datum.name().to_owned()))
                        .collect();
                    // A new plane starts from a plane: a sketch is listed only if the plane
                    // already stands on it.
                    let sketches = editing.sketches.iter().filter(|(id, _)| {
                        editing.kind.type_name != "builtin/plane"
                            || entries.contains(&json!({"plane": id}))
                    });
                    choices.extend(
                        editing
                            .planes
                            .iter()
                            .chain(sketches)
                            .map(|(id, name)| (json!({"plane": id}), name.clone())),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for (entry, name) in choices {
                            let active = entries.contains(&entry);
                            if ui.selectable_label(active, name).clicked() {
                                if active {
                                    entries.retain(|e| e != &entry);
                                    if picking {
                                        editing.others.retain(|e| e != &entry);
                                    }
                                } else {
                                    entries.push(entry.clone());
                                    if picking {
                                        editing.others.push(entry);
                                    }
                                }
                                editing.values[index] = Value::Array(entries.clone());
                                editing.picks_changed();
                            }
                        }
                    });
                }
                if entries.is_empty() {
                    ui.weak("Nothing picked");
                }
                // While picking the list follows the view; entries are removed by clicking
                // them there.
                let mut remove = None;
                for (position, entry) in entries.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if !picking && widgets::remove_button(ui) {
                            remove = Some(position);
                        }
                        // A long name is cut short to the pane's width, whole on hover.
                        let text = widgets::short_name(&names.readable(&entry_text(entry)));
                        ui.add(egui::Label::new(&text).truncate())
                            .on_hover_text(names.readable(&entry_text(entry)));
                    });
                }
                if let Some(position) = remove {
                    let mut entries = entries;
                    entries.remove(position);
                    editing.values[index] = Value::Array(entries);
                }
            });
        }
    }
    ui.end_row();
}

/// A line of a sketch, as a choice of the panel.
#[derive(Debug, Clone)]
pub(super) struct SketchLine {
    /// The entity id.
    pub(super) id: String,
    /// The words that describe it.
    pub(super) words: String,
    /// True for a construction line (a centerline).
    pub(super) construction: bool,
}

/// The lines of sketch `sketch` of part `part`, centerlines first.
pub(super) fn sketch_lines(model: &Model, part: &str, sketch: &str) -> Vec<SketchLine> {
    let Some(session) = &model.session else {
        return Vec::new();
    };
    let project = &session.bus().working().project;
    let Some(feature) = project
        .parts()
        .filter(|p| p.id.as_str() == part)
        .flat_map(|p| p.features.iter())
        .find(|f| f.id.as_str() == sketch)
    else {
        return Vec::new();
    };
    let entities = feature.definition.get("entities").and_then(Value::as_array);
    // Where the lines are is what the last build solved: the stored ends are only where
    // they were drawn, before any dimension moved them (#626).
    let solved = crate::sketch::solved(model, part, sketch).map_or_else(Vec::new, |s| s.1);
    let mut lines: Vec<SketchLine> = entities
        .into_iter()
        .flatten()
        .filter_map(|entity| {
            let id = entity["id"].as_str()?;
            let line = entity.get("line")?;
            let point = |p: &Value| {
                let n = |v: &Value| v.as_f64().map_or("?".to_owned(), |v| format!("{v:.4}"));
                let trim = |t: String| {
                    if t.contains('.') {
                        t.trim_end_matches('0').trim_end_matches('.').to_owned()
                    } else {
                        t
                    }
                };
                format!("({}, {})", trim(n(&p[0])), trim(n(&p[1])))
            };
            let construction = entity["construction"] == true;
            let kind = if construction { "Centerline" } else { "Line" };
            let ends = solved.iter().find_map(|shape| match shape.geom {
                crate::sketch::geometry::Geom::Line(from, to) if shape.id == id => Some((
                    serde_json::json!([from.x, from.y]),
                    serde_json::json!([to.x, to.y]),
                )),
                _ => None,
            });
            let (from, to) = ends.unwrap_or_else(|| (line["from"].clone(), line["to"].clone()));
            let words = format!("{kind} {} to {}", point(&from), point(&to));
            Some(SketchLine {
                id: id.to_owned(),
                words,
                construction,
            })
        })
        .collect();
    // Centerlines first: they are what an axis usually is (the sort is stable, so the
    // sketch's own order holds otherwise).
    lines.sort_by_key(|line| !line.construction);
    lines
}

/// A choice among the lines of the sketch chosen in the input keyed `profile`.
fn line_field(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    index: usize,
    profile: &str,
    label: egui::Id,
) {
    let sketch = editing
        .kind
        .params
        .iter()
        .position(|p| p.key == profile)
        .and_then(|at| editing.values[at]["sketch"].as_str().map(str::to_owned));
    let lines = editing
        .lines
        .iter()
        .find(|(id, _)| Some(id) == sketch.as_ref())
        .map(|(_, lines)| lines.clone())
        .unwrap_or_default();
    let current = editing.values[index]["line"].as_str().map(str::to_owned);
    let shown = match (&sketch, current.as_ref()) {
        (None, _) => "Choose a sketch first".to_owned(),
        (Some(_), Some(id)) => lines
            .iter()
            .find(|line| &line.id == id)
            .map_or_else(|| format!("{id} (not in the sketch)"), |l| l.words.clone()),
        (Some(_), None) if lines.is_empty() => "The sketch has no line".to_owned(),
        (Some(_), None) => "Choose a line".to_owned(),
    };
    let mut chosen = current.clone();
    // A long description is shortened to the pane; the full text is on hover.
    ui.add_enabled_ui(sketch.is_some(), |ui| {
        egui::ComboBox::from_id_salt(("line", index))
            .selected_text(egui::RichText::new(&shown))
            .truncate()
            .show_ui(ui, |ui| {
                for line in &lines {
                    ui.selectable_value(&mut chosen, Some(line.id.clone()), &line.words);
                }
            })
            .response
            .on_hover_text(&shown)
            .labelled_by(label);
    });
    if chosen != current {
        editing.values[index] = chosen.map_or(Value::Null, |id| json!({"line": id}));
    }
}
