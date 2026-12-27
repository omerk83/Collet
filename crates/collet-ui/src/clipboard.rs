//! Copy and paste of a sketch, in one document or from one to another (15-2).
//!
//! As SolidWorks does it: select a sketch in the tree, Ctrl+C, select a plane or a planar
//! face (in any open document), Ctrl+V. The copy goes to the system clipboard as text, so it
//! also reaches another Collet window.
//!
//! What is copied stands on its own. A dimension that uses a parameter or another sketch
//! takes the value it has now, and geometry that followed an edge of the model stays where
//! it is as construction geometry. Pasting is one `feature.create`, and so one undo step.

use collet_app_core::Actor;
use collet_core::Expr;
use eframe::egui;
use serde_json::{Value, json};

use crate::actions::{Action, Notice};
use crate::{App, Model};

const SKETCH: &str = "builtin/sketch";

/// What marks the clipboard's text as a sketch of ours.
const MARK: &str = "collet_sketch";

impl Model {
    fn tell(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            error,
        });
    }

    /// The sketch selected in the tree, as the clipboard holds it; `None` if no sketch is.
    pub(crate) fn copy_sketch(&mut self) -> Option<String> {
        let row = self.selected_row().filter(|r| r.feature_type == SKETCH)?;
        let session = self.session.as_mut()?;
        let units = session.bus().committed().project.units;
        let units = (units.length.symbol(), units.angle.symbol());
        let mut definition = session
            .run(
                Actor::User,
                "feature.get",
                json!({"part": row.part, "id": row.id}),
            )
            .ok()?["definition"]
            .take();
        let equations = session.run(Actor::User, "equations.list", json!({})).ok()?;
        let driven: Vec<&Value> = equations["equations"]
            .as_array()?
            .iter()
            .filter(|e| e["feature"] == row.id.as_str())
            .collect();
        let dropped = stand_alone(&mut definition, &driven, units);
        let clip = json!({MARK: 1, "definition": definition}).to_string();
        let links = match dropped {
            0 => String::new(),
            1 => " One link to the model or to another sketch was not copied.".to_owned(),
            n => format!(" {n} links to the model or to other sketches were not copied."),
        };
        self.tell(format!("Copied {}.{links}", row.name), false);
        Some(clip)
    }

    /// Makes a new sketch from `clip` on the selected plane or face. False if `clip` is not
    /// a copied sketch.
    pub(crate) fn paste_sketch(&mut self, clip: &str) -> bool {
        let Some(mut definition) = serde_json::from_str::<Value>(clip)
            .ok()
            .filter(|v| v[MARK] == 1)
            .map(|mut v| v["definition"].take())
        else {
            return false;
        };
        if self.session.is_none() || self.editing.is_some() || self.sketch.active() {
            self.tell("Finish or cancel the open panel first.", true);
            return true;
        }
        let Some((part, plane)) = self.paste_target(&definition["plane"]) else {
            self.tell("Select a plane or a flat face, then paste.", true);
            return true;
        };
        definition["plane"] = plane;
        let created = self.apply(Action::run(
            "feature.create",
            json!({"part": part, "type": SKETCH, "definition": definition}),
        ));
        // A failure is already in the status line.
        if let Ok(created) = created
            && let Some(id) = created["id"].as_str()
        {
            let name = created["name"].as_str().unwrap_or("the sketch").to_owned();
            self.selected = Some(id.to_owned());
            self.tell(format!("Pasted as {name}."), false);
        }
        true
    }

    /// The part and plane a paste goes to: what is selected, else the datum plane the
    /// copied sketch was on.
    fn paste_target(&mut self, copied: &Value) -> Option<(String, Value)> {
        if let Some((part, datum)) = &self.sketch.selected_plane {
            return Some((part.clone(), json!({"datum": datum.key()})));
        }
        if let Some(row) = self.selected_row()
            && matches!(row.feature_type.as_str(), "builtin/plane" | "builtin/csys")
        {
            return Some((row.part, json!({"plane": row.id})));
        }
        if let [face] = &self.selection.items[..]
            && face.kind == collet_viewport::Kind::Face
        {
            return Some((face.part.clone(), face.reference.clone()));
        }
        copied.get("datum")?;
        let part = self.selected_row().map(|row| row.part).or_else(|| {
            let parts = self.display.as_ref()?.report["parts"].as_array()?;
            Some(parts.first()?["id"].as_str()?.to_owned())
        })?;
        Some((part, copied.clone()))
    }
}

/// The dimensions' names: the stored one, or `D<position>` counting from 1.
fn dimension_names(definition: &serde_json::Map<String, Value>) -> Vec<String> {
    let list = definition.get("dimensions").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .enumerate()
        .map(|(i, d)| {
            d["name"]
                .as_str()
                .map_or_else(|| format!("D{}", i + 1), str::to_owned)
        })
        .collect()
}

/// True if `name` is a dimension of the sketch itself (`D2`), which a copy keeps.
fn own(name: &str, names: &[String]) -> bool {
    names.iter().any(|n| n == name)
}

/// Cuts every link from `definition` to what is outside it, and says how many there were.
/// `driven` are the sketch's equations, with the values they have now.
/// `units` are the symbols of what a plain number means in that project: length, angle.
fn stand_alone(definition: &mut Value, driven: &[&Value], units: (&str, &str)) -> usize {
    let mut dropped = 0;
    let Some(object) = definition.as_object_mut() else {
        return 0;
    };
    let names = dimension_names(object);
    if let Some(dimensions) = object.get_mut("dimensions").and_then(Value::as_array_mut) {
        for dimension in dimensions {
            let id = dimension["id"].as_str().unwrap_or_default().to_owned();
            let angle = dimension.get("angle").is_some();
            let Some(text) = dimension["value"].as_str() else {
                continue;
            };
            let Ok(expr) = Expr::parse(text) else {
                continue;
            };
            let outside = expr.idents().iter().any(|i| !own(i, &names));
            // A bare number means the project's unit, which the other one may not share.
            let bare = text.trim().parse::<f64>().ok();
            let value = if outside {
                let found = driven.iter().find(|e| e["dimension"] == id.as_str());
                let Some(found) = found.and_then(|e| e["value"]["value"].as_f64()) else {
                    continue;
                };
                dropped += 1;
                let number = found_is_plain(driven, &id);
                Some(match (angle, number) {
                    (false, false) => format!("{} mm", tidy(found)),
                    (false, true) => format!("{} {}", tidy(found), units.0),
                    (true, false) => format!("{} deg", tidy(found.to_degrees())),
                    (true, true) => format!("{} {}", tidy(found), units.1),
                })
            } else {
                bare.map(|n| {
                    let unit = if angle { units.1 } else { units.0 };
                    format!("{} {unit}", tidy(n))
                })
            };
            if let Some(value) = value {
                dimension["value"] = Value::String(value);
            }
        }
    }
    let mut followed = Vec::new();
    if let Some(entities) = object.get_mut("entities").and_then(Value::as_array_mut) {
        for entity in entities {
            let Some(entity) = entity.as_object_mut() else {
                continue;
            };
            if entity.remove("reference").is_some() {
                dropped += 1;
                entity.insert("construction".to_owned(), Value::Bool(true));
                followed.extend(entity.get("id").and_then(Value::as_str).map(str::to_owned));
            }
        }
    }
    if let Some(constraints) = object.get_mut("constraints").and_then(Value::as_array_mut) {
        // "On edge" ties an entity to one that followed the model; neither does any more.
        constraints.retain(|c| {
            let tied = c["on_edge"].as_array().is_some_and(|of| {
                of.iter()
                    .filter_map(Value::as_str)
                    .any(|r| followed.iter().any(|f| f == r))
            });
            !tied
        });
    }
    dropped
}

/// True if the equation of dimension `id` came to a plain number, not a length or an angle.
fn found_is_plain(driven: &[&Value], id: &str) -> bool {
    driven
        .iter()
        .any(|e| e["dimension"] == id && e["value"]["dimension"] == "number")
}

/// `n` to nine decimals at most, without trailing zeros.
fn tidy(n: f64) -> String {
    let text = format!("{n:.9}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_owned()
}

impl App {
    /// Ctrl+C and Ctrl+V on a sketch, unless something is being typed or drawn. The system
    /// gives these keys to the window as Copy and Paste, not as key presses.
    pub(crate) fn clipboard_keys(&mut self, ui: &egui::Ui) {
        if ui.ctx().text_edit_focused()
            || self.model.sketch.active()
            || self.model.editing.is_some()
            || self.palette.is_open()
            || self.dialog_open()
        {
            return;
        }
        let (copy, paste) = ui.input(|input| {
            let copy = input.events.contains(&egui::Event::Copy);
            let paste = input.events.iter().find_map(|event| match event {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            });
            (copy, paste)
        });
        if copy && let Some(clip) = self.model.copy_sketch() {
            ui.ctx().copy_text(clip.clone());
            self.clip = Some(clip);
        }
        if let Some(text) = paste {
            self.model.paste_sketch(&text);
        }
    }

    /// Edit > Copy and Paste, for the sketch.
    pub(crate) fn clipboard_menu(&mut self, ui: &mut egui::Ui) {
        let free = self.model.editing.is_none() && !self.model.sketch.active();
        let sketch = free
            && self
                .model
                .selected_row()
                .is_some_and(|r| r.feature_type == SKETCH);
        let keys = |key: &str| {
            let command = if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            };
            format!("{command}+{key}")
        };
        let copy = egui::Button::new("Copy sketch").shortcut_text(keys("C"));
        if ui.add_enabled(sketch, copy).clicked()
            && let Some(clip) = self.model.copy_sketch()
        {
            ui.ctx().copy_text(clip.clone());
            self.clip = Some(clip);
            ui.close();
        }
        let paste = egui::Button::new("Paste sketch").shortcut_text(keys("V"));
        let can = free && self.model.session.is_some() && self.clip.is_some();
        if ui.add_enabled(can, paste).clicked()
            && let Some(clip) = self.clip.clone()
        {
            self.model.paste_sketch(&clip);
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_the_outside_are_replaced_by_what_they_came_to() {
        let mut definition = json!({
            "plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
                {"id": "e_r1", "line": {"from": [0, 0], "to": [40, 0]},
                 "reference": {"edge": {"between": ["f_a/side", "f_b/cap-end"]}}}
            ],
            "constraints": [
                {"id": "c_1", "on_edge": ["e_a1", "e_r1"]},
                {"id": "c_2", "horizontal": ["e_a1"]}
            ],
            "dimensions": [
                {"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "width / 2"},
                {"id": "c_d2", "radius": {"of": ["e_a1"]}, "value": "D1 * 2"},
                {"id": "c_d3", "angle": {"of": ["e_a1", "e_r1"]}, "value": "30"}
            ]
        });
        let width = json!({"dimension": "c_d1",
                           "value": {"value": 12.5, "dimension": "length"}});
        let dropped = stand_alone(&mut definition, &[&width], ("in", "deg"));
        assert_eq!(dropped, 2, "the parameter and the model edge");
        let values: Vec<&Value> = definition["dimensions"]
            .as_array()
            .expect("dimensions")
            .iter()
            .map(|d| &d["value"])
            .collect();
        assert_eq!(values, ["12.5 mm", "D1 * 2", "30 deg"]);
        assert_eq!(definition["entities"][1]["construction"], true);
        assert!(definition["entities"][1].get("reference").is_none());
        let kept = definition["constraints"].as_array().expect("constraints");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["id"], "c_2");
    }

    #[test]
    fn numbers_are_written_short() {
        assert_eq!(tidy(10.0), "10");
        assert_eq!(tidy(0.1 + 0.2), "0.3");
        assert_eq!(tidy(100.0), "100");
    }
}
