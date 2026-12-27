//! Relations and dimensions of the 3D sketch, in the left pane: what can be added to the
//! selection, and what it already has, with each dimension's value to type in.

use collet_sketch::space::{Constraint3, Entity3, Geom3, constraints_from_json, measure};
use eframe::egui;
use serde_json::{Value, json};

use super::space::{Held, held};
use crate::Model;
use crate::actions::Action;
use crate::sketch::Definition;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Point,
    Line,
    Arc,
}

fn kind(entities: &[Entity3], name: &str) -> Option<Kind> {
    if name == "origin" || name.contains('.') {
        return Some(Kind::Point);
    }
    let entity = entities.iter().find(|e| e.id.to_string() == name)?;
    Some(match entity.geom {
        Geom3::Point { .. } => Kind::Point,
        Geom3::Line { .. } => Kind::Line,
        Geom3::Arc { .. } => Kind::Arc,
    })
}

/// A relation that fits the selection: SolidWorks' name, the key and what it refers to.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The button.
    pub name: &'static str,
    key: &'static str,
    of: Vec<String>,
}

/// The relations that fit `selected`.
pub fn offers(entities: &[Entity3], selected: &[String]) -> Vec<Offer> {
    let kinds: Option<Vec<Kind>> = selected.iter().map(|s| kind(entities, s)).collect();
    let Some(kinds) = kinds else {
        return Vec::new();
    };
    // Points first, then lines, so that a relation refers to them in its own order.
    let mut picked: Vec<(Kind, &String)> = kinds.into_iter().zip(selected).collect();
    picked.sort_by_key(|(k, _)| match k {
        Kind::Point => 0,
        Kind::Line => 1,
        Kind::Arc => 2,
    });
    let of: Vec<String> = picked.iter().map(|(_, s)| (*s).clone()).collect();
    let kinds: Vec<Kind> = picked.iter().map(|(k, _)| *k).collect();
    let along = [
        ("Along X", "along_x"),
        ("Along Y", "along_y"),
        ("Along Z", "along_z"),
    ];
    let parallel = [
        ("Parallel XY", "parallel_xy"),
        ("Parallel YZ", "parallel_yz"),
        ("Parallel ZX", "parallel_zx"),
    ];
    let on = [("On XY", "on_xy"), ("On YZ", "on_yz"), ("On ZX", "on_zx")];
    let list: Vec<(&str, &str)> = match kinds[..] {
        [Kind::Point] => on.to_vec(),
        [Kind::Line] => along.into_iter().chain(parallel).chain(on).collect(),
        [Kind::Point, Kind::Point] => [("Coincident", "coincident")]
            .into_iter()
            .chain(along)
            .chain(parallel)
            .collect(),
        [Kind::Point, Kind::Line] => vec![("Coincident", "on"), ("Midpoint", "midpoint")],
        [Kind::Point, Kind::Arc] => vec![("Coincident", "on")],
        [Kind::Line, Kind::Line] => vec![
            ("Parallel", "parallel"),
            ("Perpendicular", "perpendicular"),
            ("Collinear", "collinear"),
            ("Equal", "equal"),
        ],
        [Kind::Line, Kind::Arc] => vec![("Tangent", "tangent")],
        [Kind::Arc, Kind::Arc] => vec![("Equal", "equal"), ("Tangent", "tangent")],
        _ => Vec::new(),
    };
    list.into_iter()
        .map(|(name, key)| Offer {
            name,
            key,
            of: of.clone(),
        })
        .collect()
}

/// A dimension that fits the selection: what the button says and the item to store, without
/// its value.
pub fn dimension_offers(entities: &[Entity3], selected: &[String]) -> Vec<(&'static str, Value)> {
    let kinds: Option<Vec<Kind>> = selected.iter().map(|s| kind(entities, s)).collect();
    let item = |key: &str, of: &[&String], direction: Option<&str>| {
        let mut body = json!({"of": of});
        if let Some(direction) = direction {
            body["direction"] = json!(direction);
        }
        json!({ key: body })
    };
    let all: Vec<&String> = selected.iter().collect();
    match (kinds.as_deref(), &all[..]) {
        (Some([Kind::Line]), _) => vec![("Length", item("distance", &all, None))],
        (Some([Kind::Arc]), _) => vec![
            ("Radius", item("radius", &all, None)),
            ("Diameter", item("diameter", &all, None)),
        ],
        (Some([Kind::Point, Kind::Point]), _) => vec![
            ("Distance", item("distance", &all, None)),
            ("X distance", item("distance", &all, Some("x"))),
            ("Y distance", item("distance", &all, Some("y"))),
            ("Z distance", item("distance", &all, Some("z"))),
        ],
        (Some([Kind::Point, Kind::Line]), _) => {
            vec![("Distance", item("distance", &all, None))]
        }
        (Some([Kind::Line, Kind::Point]), [a, b]) => {
            vec![("Distance", item("distance", &[*b, *a], None))]
        }
        (Some([Kind::Line, Kind::Line]), _) => vec![("Angle", item("angle", &all, None))],
        _ => Vec::new(),
    }
}

/// The dimension `item` with the value it measures now, so that adding it moves nothing.
pub fn with_value(entities: &[Entity3], item: &Value) -> Option<Value> {
    let mut probe = item.clone();
    probe["id"] = json!("c_probe");
    probe["value"] = json!("0");
    let read: Vec<Constraint3> = constraints_from_json(&json!([probe]), "dimensions").ok()?;
    let measured = measure(entities, read.first()?)?;
    let tidy = |v: f64| (v * 1e4).round() / 1e4;
    let mut out = item.clone();
    out["value"] = json!(if item.get("angle").is_some() {
        format!("{} deg", tidy(measured.to_degrees()))
    } else {
        format!("{} mm", tidy(measured))
    });
    Some(out)
}

/// The names an item refers to.
fn refers(item: &Value) -> Vec<&str> {
    item.as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| *key != "id" && *key != "at")
        .find_map(|(_, value)| value.as_array().or_else(|| value["of"].as_array()))
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// True if `item` refers to `name`, or to a point of it.
fn touches(item: &Value, name: &str) -> bool {
    refers(item)
        .iter()
        .any(|r| *r == name || r.split_once('.').is_some_and(|(id, _)| id == name))
}

/// What a stored relation or dimension is called.
pub fn title(item: &Value) -> String {
    let key = item
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.as_str())
        .find(|key| !["id", "at", "name", "value", "driven"].contains(key))
        .unwrap_or_default();
    match key {
        "coincident" | "on" => "Coincident",
        "along_x" => "Along X",
        "along_y" => "Along Y",
        "along_z" => "Along Z",
        "parallel_xy" => "Parallel XY",
        "parallel_yz" => "Parallel YZ",
        "parallel_zx" => "Parallel ZX",
        "on_xy" => "On XY",
        "on_yz" => "On YZ",
        "on_zx" => "On ZX",
        "parallel" => "Parallel",
        "perpendicular" => "Perpendicular",
        "collinear" => "Collinear",
        "equal" => "Equal",
        "tangent" => "Tangent",
        "midpoint" => "Midpoint",
        "fix" => "Fix",
        "radius" => "Radius",
        "diameter" => "Diameter",
        "angle" => "Angle",
        _ => "Distance",
    }
    .to_owned()
}

/// The pane's part for relations and dimensions: what the selection can take and has, then
/// every dimension of the sketch with its value.
pub(super) fn panel(ui: &mut egui::Ui, model: &mut Model, held: &Held) {
    let Some(editor) = &model.sketch.space else {
        return;
    };
    let selected = editor.selected.clone();
    let mut add: Option<(&str, Value)> = None;
    let mut remove: Option<String> = None;
    let mut set: Option<(String, String)> = None;

    let relations = offers(&held.entities, &selected);
    if !relations.is_empty() {
        crate::property::widgets::group(ui, "Add Relations", |ui| {
            ui.horizontal_wrapped(|ui| {
                for offer in &relations {
                    let there = held
                        .stored
                        .iter()
                        .any(|c| c.get(offer.key).is_some() && refers(c) == offer.of);
                    if ui
                        .add_enabled(!there, egui::Button::new(offer.name))
                        .clicked()
                    {
                        add = Some(("constraints", json!({ offer.key: offer.of })));
                    }
                }
            });
        });
    }
    let dimensions = dimension_offers(&held.entities, &selected);
    if !dimensions.is_empty() {
        crate::property::widgets::group(ui, "Add Dimension", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, item) in &dimensions {
                    if ui.button(*name).clicked()
                        && let Some(item) = with_value(&held.entities, item)
                    {
                        add = Some(("dimensions", item));
                    }
                }
            });
        });
    }
    let on_selection: Vec<&Value> = held
        .stored
        .iter()
        .filter(|c| c.get("value").is_none() && selected.iter().any(|s| touches(c, s)))
        .collect();
    if !on_selection.is_empty() {
        crate::property::widgets::group(ui, "Relations", |ui| {
            for item in on_selection {
                ui.horizontal(|ui| {
                    ui.label(title(item));
                    if ui.small_button("Delete").clicked() {
                        remove = item["id"].as_str().map(str::to_owned);
                    }
                });
            }
        });
    }
    let values: Vec<&Value> = held
        .stored
        .iter()
        .filter(|c| c.get("value").is_some())
        .collect();
    if !values.is_empty() {
        ui.add_space(6.0);
        ui.strong("Dimensions");
        let Some(editor) = &mut model.sketch.space else {
            return;
        };
        for item in values {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            let name = item["name"].as_str().unwrap_or(id);
            let stored = item["value"]
                .as_str()
                .map_or_else(|| item["value"].to_string(), str::to_owned);
            ui.horizontal(|ui| {
                let label = ui.label(format!("{name} {}", title(item)));
                let typed = editor.typing.as_ref().filter(|(of, _)| of == id);
                let mut text = typed.map_or_else(|| stored.clone(), |(_, t)| t.clone());
                let field = ui
                    .add(egui::TextEdit::singleline(&mut text).desired_width(100.0))
                    .labelled_by(label.id);
                if field.changed() {
                    editor.typing = Some((id.to_owned(), text.clone()));
                }
                if field.lost_focus() && editor.typing.as_ref().is_some_and(|(of, _)| of == id) {
                    editor.typing = None;
                    if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && text != stored {
                        set = Some((id.to_owned(), text.clone()));
                    }
                }
                if ui.small_button("Delete").clicked() {
                    remove = Some(id.to_owned());
                }
            });
        }
    }

    if let Some((list, item)) = add {
        model.command_3d("sketch.add", json!({ list: [item] }));
        model.warn_over_defined_3d();
    } else if let Some((id, value)) = set {
        set_value(model, &id, &value);
    } else if let Some(id) = remove {
        model.command_3d("sketch.remove", json!({ "ids": [id] }));
    }
}

/// Gives a dimension a new value. A value that breaks the sketch by itself (not a length,
/// not greater than zero) is taken back, with the reason.
fn set_value(model: &mut Model, id: &str, value: &str) {
    let was_over = over_defined(model).is_some();
    model.command_3d("sketch.set_dimension", json!({"id": id, "value": value}));
    let Some(why) = over_defined(model) else {
        return;
    };
    if was_over || why.contains("cannot be") {
        model.warn_over_defined_3d();
        return;
    }
    let why = crate::names::readable(model, &why);
    if model.apply(Action::Undo).is_ok() {
        model.say(format!("{value} was not accepted. {why}"), true);
    }
}

/// Why the sketch is over defined, if it is.
fn over_defined(model: &mut Model) -> Option<String> {
    held(model)
        .filter(|held| held.definition == Some(Definition::Over))
        .map(|held| held.message.unwrap_or_default())
}
