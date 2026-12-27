//! Editing one hole of a hole feature on its own: the panel's "Single holes" rows write the
//! feature's `overrides`, keyed by the point the hole sits at.

use collet_app_core::{Param, ParamKind};
use eframe::egui;
use serde_json::{Map, Value, json};

use super::{Editing, width};
use crate::Model;

/// A point of a sketch, as a choice of the panel.
#[derive(Debug, Clone)]
pub(super) struct SketchPoint {
    id: String,
    words: String,
}

/// The points of sketch `sketch` of part `part`, in the sketch's own order.
pub(super) fn sketch_points(model: &Model, part: &str, sketch: &str) -> Vec<SketchPoint> {
    let Some(session) = &model.session else {
        return Vec::new();
    };
    let project = &session.bus().working().project;
    let entities = project
        .parts()
        .filter(|p| p.id.as_str() == part)
        .flat_map(|p| p.features.iter())
        .find(|f| f.id.as_str() == sketch)
        .and_then(|f| f.definition.get("entities"))
        .and_then(Value::as_array);
    entities
        .into_iter()
        .flatten()
        .filter_map(|entity| Some((entity["id"].as_str()?, entity.get("point")?)))
        .enumerate()
        .map(|(n, (id, point))| {
            let at = |i: usize| {
                let text = point["at"][i]
                    .as_f64()
                    .map_or("?".to_owned(), |v| format!("{v:.3}"));
                if text.contains('.') {
                    text.trim_end_matches('0').trim_end_matches('.').to_owned()
                } else {
                    text
                }
            };
            SketchPoint {
                id: id.to_owned(),
                words: format!("Hole {} at ({}, {})", n + 1, at(0), at(1)),
            }
        })
        .collect()
}

/// What an input of one hole cannot set: the feature's own, and the surface to stop at,
/// which is picked for the whole feature.
const WHOLE: [&str; 3] = ["points", "flip", "to"];

impl Editing {
    /// True if `param` matters as the other inputs stand.
    pub(super) fn shown(&self, param: &Param) -> bool {
        param.shown(|key| {
            let at = self.kind.params.iter().position(|p| p.key == key)?;
            self.values[at].as_str()
        })
    }
}

const SAME: &str = "As the feature";

/// The points of the chosen sketch.
fn chosen_points(editing: &Editing) -> Option<Vec<SketchPoint>> {
    let profile = editing
        .kind
        .params
        .iter()
        .position(|p| p.kind == ParamKind::Profile)
        .and_then(|at| editing.values[at]["sketch"].as_str().map(str::to_owned));
    let (_, points) = editing
        .points
        .iter()
        .find(|(id, _)| Some(id) == profile.as_ref())?;
    Some(points.clone())
}

impl Editing {
    /// The only sketch with points that no feature uses yet, if there is just one.
    pub(super) fn free_sketch(&self, model: &Model) -> Option<String> {
        let mut free = self
            .points
            .iter()
            .filter(|(id, points)| !points.is_empty() && !used(model, &self.part, id));
        let (id, _) = free.next()?;
        free.next().is_none().then(|| id.clone())
    }
}

/// True if a feature of part `part` is built from sketch `sketch`.
pub(super) fn used(model: &Model, part: &str, sketch: &str) -> bool {
    fn names(value: &Value, sketch: &str) -> bool {
        match value {
            Value::Object(map) => {
                map.get("sketch").and_then(Value::as_str) == Some(sketch)
                    || map.values().any(|v| names(v, sketch))
            }
            Value::Array(list) => list.iter().any(|v| names(v, sketch)),
            _ => false,
        }
    }
    let Some(session) = &model.session else {
        return false;
    };
    let project = &session.bus().working().project;
    project
        .parts()
        .filter(|p| p.id.as_str() == part)
        .flat_map(|p| p.features.iter())
        .any(|f| f.definition.values().any(|v| names(v, sketch)))
}

/// How many points the chosen sketch has.
pub(super) fn point_count(editing: &Editing) -> Option<usize> {
    chosen_points(editing).map(|p| p.len())
}

/// Every hole with its on/off box, and the settings of the selected one.
pub(super) fn section(ui: &mut egui::Ui, editing: &mut Editing) {
    let Some(points) = chosen_points(editing) else {
        ui.weak("Choose the sketch with a point for each hole.");
        return;
    };
    let mut overrides = editing
        .rest
        .get("overrides")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let was = overrides.clone();
    let off = |own: Option<&Value>| own.and_then(|o| o["skip"].as_str()) == Some("yes");
    for (n, point) in points.iter().enumerate() {
        ui.horizontal(|ui| {
            let mut drilled = !off(overrides.get(&point.id));
            let name = format!("Drill hole {}", n + 1);
            let tick = super::widgets::check(ui, &mut drilled, "").on_hover_text(&name);
            tick.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, drilled, &name)
            });
            if tick.changed() {
                let own = overrides
                    .entry(point.id.clone())
                    .or_insert_with(|| json!({}));
                if let Some(own) = own.as_object_mut() {
                    if drilled {
                        own.remove("skip");
                    } else {
                        own.insert("skip".to_owned(), json!("yes"));
                    }
                }
            }
            let mark = if overrides.contains_key(&point.id) {
                " *"
            } else {
                ""
            };
            let selected = editing.hole.as_ref() == Some(&point.id);
            let words = format!("{}{mark}", point.words);
            if ui.selectable_label(selected, words).clicked() {
                editing.hole = (!selected).then(|| point.id.clone());
            }
        });
    }
    let selected = editing.hole.as_ref().and_then(|id| {
        points
            .iter()
            .position(|p| &p.id == id)
            .map(|n| (n, id.clone()))
    });
    if let Some((n, id)) = selected {
        let mut own = overrides
            .get(&id)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        ui.separator();
        ui.strong(format!("Hole {} only", n + 1))
            .on_hover_text("Change this hole without changing the others.");
        if own.get("skip").and_then(Value::as_str) != Some("yes") {
            egui::Grid::new("single hole inputs")
                .num_columns(2)
                .show(ui, |ui| {
                    for param in editing.kind.params.clone() {
                        if !WHOLE.contains(&param.key.as_str()) && shown_for(editing, &own, &param)
                        {
                            row(ui, editing, &mut own, &param);
                        }
                    }
                });
        }
        if !own.is_empty() && ui.button("Same as the others").clicked() {
            own.clear();
        }
        overrides.insert(id, Value::Object(own));
    }
    overrides.retain(|_, own| own.as_object().is_none_or(|o| !o.is_empty()));
    if overrides == was {
        return;
    }
    if overrides.is_empty() {
        editing.rest.remove("overrides");
    } else {
        editing
            .rest
            .insert("overrides".to_owned(), Value::Object(overrides));
    }
}

/// True if `param` matters for this hole: the feature's inputs with its own laid over them.
fn shown_for(editing: &Editing, own: &Map<String, Value>, param: &Param) -> bool {
    param.shown(|key| {
        own.get(key).and_then(Value::as_str).or_else(|| {
            let at = editing.kind.params.iter().position(|p| p.key == key)?;
            editing.values[at].as_str()
        })
    })
}

/// One input of one hole: empty, or "As the feature", leaves it to the feature.
fn row(ui: &mut egui::Ui, editing: &mut Editing, own: &mut Map<String, Value>, param: &Param) {
    let label = ui.label(&param.label).on_hover_text(&param.help);
    let current = own.get(&param.key).and_then(Value::as_str);
    match &param.kind {
        ParamKind::Choice { options, .. } => {
            let mut chosen = current.map(str::to_owned);
            egui::ComboBox::from_id_salt(("one hole", &param.key))
                .width(width(ui))
                .selected_text(
                    chosen
                        .as_deref()
                        .map_or_else(|| SAME.to_owned(), super::words::option),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, SAME);
                    for option in options {
                        let shown = super::words::option(option);
                        ui.selectable_value(&mut chosen, Some(option.clone()), shown);
                    }
                })
                .response
                .labelled_by(label.id);
            match chosen {
                Some(word) => own.insert(param.key.clone(), json!(word)),
                None => own.remove(&param.key),
            };
        }
        _ => {
            let mut text = current.unwrap_or_default().to_owned();
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .id_salt(("one hole", &param.key))
                        .hint_text("same")
                        .desired_width(width(ui)),
                )
                .labelled_by(label.id);
            if edit.changed() {
                editing.typed_at = Some(std::time::Instant::now());
                if text.is_empty() {
                    own.remove(&param.key);
                } else {
                    own.insert(param.key.clone(), json!(text));
                }
            }
        }
    }
    ui.end_row();
}
