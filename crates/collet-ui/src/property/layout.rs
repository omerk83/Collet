//! Each feature's own panel: which inputs stand together, in what order, which are buttons
//! and which groups start closed. An input a layout does not name lands under Options, so a
//! new input is never lost.

use eframe::egui;
use serde_json::json;

use super::{Editing, direction, field, regions, widgets, words};
use crate::names::Names;
use collet_app_core::{Display, Param, ParamKind};

/// When a group is open the first time it is shown.
#[derive(Clone, Copy)]
enum Open {
    Always,
    /// Only if the input of this key is in use.
    IfUsed(&'static str),
}

struct Group {
    /// The words of the header; none for inputs that stand alone at their place.
    title: &'static str,
    keys: &'static [&'static str],
    open: Open,
}

const fn bare(keys: &'static [&'static str]) -> Group {
    Group {
        title: "",
        keys,
        open: Open::Always,
    }
}

const fn group(title: &'static str, keys: &'static [&'static str]) -> Group {
    Group {
        title,
        keys,
        open: Open::Always,
    }
}

const fn optional(title: &'static str, used: &'static str, keys: &'static [&'static str]) -> Group {
    Group {
        title,
        keys,
        open: Open::IfUsed(used),
    }
}

/// Choices shown as a row of buttons instead of a drop-down list.
const BUTTONS: [&str; 10] = [
    "kind",
    "operation",
    "direction",
    "style",
    "hand",
    "by",
    "repeat",
    "type",
    "side",
    "axis",
];

/// The groups of a feature type's panel.
fn groups(type_name: &str) -> Option<&'static [Group]> {
    Some(match type_name.strip_prefix("builtin/")? {
        "extrude" => {
            &const {
                [
                    group("From", &["profile"]),
                    bare(&["operation"]),
                    group(
                        "Direction 1",
                        &[
                            "end",
                            "direction",
                            "depth",
                            "to",
                            "offset",
                            "draft",
                            "draft_outward",
                        ],
                    ),
                    optional("Second direction", "end2", &["end2", "depth2"]),
                    optional(
                        "Thin wall",
                        "thin",
                        &["thin", "thickness", "thickness2", "thin_flip"],
                    ),
                ]
            }
        }
        "fillet" => {
            &const {
                [
                    group("Items to fillet", &["edges", "radius"]),
                    optional("Second radius", "edges2", &["edges2", "radius2"]),
                ]
            }
        }
        "chamfer" => {
            &const {
                [
                    group("Items to chamfer", &["edges"]),
                    group("Size", &["style", "distance", "distance2", "angle"]),
                ]
            }
        }
        "face_fillet" => {
            &const {
                [
                    group("Face sets", &["first", "second"]),
                    group("Size", &["radius"]),
                ]
            }
        }
        "base_flange" => {
            &const {
                [
                    group("Profile", &["profile"]),
                    group(
                        "Sheet metal parameters",
                        &["thickness", "radius", "k_factor"],
                    ),
                    group("Direction", &["end", "direction", "depth", "flip"]),
                ]
            }
        }
        "edge_flange" => {
            &const {
                [
                    group("Flange", &["edge", "radius"]),
                    group("Angle", &["angle"]),
                    group("Flange length", &["length", "length_from"]),
                    group("Flange position", &["position", "reverse"]),
                ]
            }
        }
        "convert_to_sheet" => {
            &const {
                [group(
                    "Sheet metal parameters",
                    &["face", "radius", "k_factor"],
                )]
            }
        }
        "miter_flange" => {
            &const {
                [
                    group("Profile", &["profile"]),
                    group("Edges", &["edges"]),
                    group("Size", &["radius", "gap"]),
                ]
            }
        }
        "corner_relief" => {
            &const {
                [
                    group("Bends", &["bends"]),
                    group("Relief", &["type", "relief_size"]),
                ]
            }
        }
        "closed_corner" => &const { [group("Corner", &["bends", "gap"])] },
        "hem" => {
            &const {
                [
                    group("Edge", &["edge"]),
                    group(
                        "Type and size",
                        &["type", "length", "gap", "radius", "angle"],
                    ),
                    group("Position", &["position", "reverse"]),
                ]
            }
        }
        "jog" => {
            &const {
                [
                    group("Jog line", &["profile"]),
                    group("Offset", &["offset", "angle", "radius"]),
                    group("Side", &["move", "reverse"]),
                ]
            }
        }
        "sketched_bend" => {
            &const {
                [
                    group("Bend line", &["profile"]),
                    group("Bend", &["angle", "radius"]),
                    group("Side", &["move", "reverse"]),
                ]
            }
        }
        "full_round" => &const { [group("Face sets", &["centre", "sides"])] },
        "revolve" => {
            &const {
                [
                    group("From", &["profile", "axis"]),
                    bare(&["operation"]),
                    group("Direction 1", &["direction", "angle"]),
                ]
            }
        }
        "sweep" => {
            &const {
                [
                    group("From", &["profile", "path"]),
                    bare(&["operation"]),
                    optional("Guide", "guide", &["guide"]),
                    optional("Twisting", "twist", &["twist"]),
                ]
            }
        }
        "loft" => {
            &const {
                [
                    group("From", &["profile", "profile2", "profile3", "profile4"]),
                    bare(&["operation"]),
                    optional("Shape", "centreline", &["centreline"]),
                    group("Ends", &["ruled"]),
                ]
            }
        }
        "coil" => {
            &const {
                [
                    group("From", &["profile", "axis"]),
                    bare(&["operation"]),
                    group("Helix", &["pitch", "turns", "hand"]),
                ]
            }
        }
        "rib" => {
            &const {
                [
                    group("From", &["profile"]),
                    group("Wall", &["side", "thickness"]),
                    group("Growth", &["direction", "flip"]),
                ]
            }
        }
        "pattern" => {
            &const {
                [
                    bare(&["repeat", "kind"]),
                    group("To repeat", &["seed", "bodies"]),
                    group(
                        "Direction 1",
                        &[
                            "reference",
                            "direction",
                            "flip",
                            "spacing",
                            "equal",
                            "count",
                            "axis",
                            "angle",
                            "per_instance",
                        ],
                    ),
                    optional(
                        "Second direction",
                        "reference2",
                        &["count2", "reference2", "direction2", "flip2", "spacing2"],
                    ),
                    optional("Instances left out", "skip", &["skip"]),
                ]
            }
        }
        "mirror" => {
            &const {
                [
                    bare(&["repeat"]),
                    group("To mirror", &["seed", "bodies"]),
                    group("About", &["plane"]),
                    bare(&["merge"]),
                ]
            }
        }
        "shell" => {
            &const {
                [
                    group("Selections", &["faces"]),
                    group("Size", &["thickness"]),
                ]
            }
        }
        "draft" => {
            &const {
                [
                    group("Selections", &["neutral", "faces"]),
                    group("Tilt", &["angle", "flip"]),
                ]
            }
        }
        "thread" => {
            &const {
                [
                    group("Selections", &["face"]),
                    group("Size", &["pitch", "length", "hand", "flip"]),
                ]
            }
        }
        "plane" => {
            &const {
                [
                    bare(&["kind"]),
                    group("References", &["plane", "edge", "points"]),
                    group("Placement", &["distance", "angle", "flip"]),
                ]
            }
        }
        "axis" => {
            &const {
                [
                    bare(&["kind"]),
                    group("References", &["plane", "points", "faces", "edge"]),
                ]
            }
        }
        "point" => {
            &const {
                [
                    bare(&["kind"]),
                    group("References", &["points", "edge", "faces"]),
                    group("Placement", &["distance"]),
                ]
            }
        }
        "csys" => {
            &const {
                [
                    bare(&["kind"]),
                    group("References", &["plane", "points", "edge"]),
                ]
            }
        }
        "split" => &const { [bare(&["by"]), group("Cut with", &["plane", "profile"])] },
        "combine" => {
            &const {
                [
                    bare(&["operation"]),
                    group("Selections", &["main", "bodies"]),
                ]
            }
        }
        "delete_body" => &const { [bare(&["kind"]), group("Selections", &["bodies"])] },
        "move_body" => {
            &const {
                [
                    group("Selections", &["bodies", "copy", "count"]),
                    group("Move", &["dx", "dy", "dz"]),
                    group("Rotate", &["rx", "ry", "rz", "cx", "cy", "cz"]),
                ]
            }
        }
        "insert_part" => {
            &const {
                [
                    group("From", &["part"]),
                    group("Placement", &["dx", "dy", "dz"]),
                ]
            }
        }
        "move_face" => {
            &const {
                [
                    bare(&["type"]),
                    group("Selections", &["faces"]),
                    group("Placement", &["distance", "flip", "dx", "dy", "dz"]),
                ]
            }
        }
        "delete_face" => &const { [group("Selections", &["faces"])] },
        _ => return None,
    })
}

/// True if input `key` holds something other than "nothing".
fn used(editing: &Editing, key: &str) -> bool {
    let Some(at) = editing.kind.params.iter().position(|p| p.key == key) else {
        return false;
    };
    let value = &editing.values[at];
    match value.as_str() {
        Some(word) => !matches!(word, "" | "none"),
        None => value.as_array().is_some_and(|a| !a.is_empty()) || value.is_object(),
    }
}

/// False for an input that the chosen type or end condition has no use for.
fn applies(editing: &Editing, key: &str) -> bool {
    let is = |key: &str, words: &[&str]| words.contains(&word(editing, key));
    match editing.kind.type_name.as_str() {
        "builtin/extrude" => match key {
            "depth" => is("end", &["blind", "mid_plane"]),
            "to" => is("end", &["up_to_surface", "offset_from_surface"]),
            "offset" => is("end", &["offset_from_surface"]),
            "depth2" => is("end2", &["blind"]),
            "thickness" => !is("thin", &["none"]),
            "thickness2" => is("thin", &["two_sides"]),
            "thin_flip" => is("thin", &["one_side"]),
            _ => true,
        },
        "builtin/plane" => match key {
            "plane" => is("kind", &["offset", "angle", "parallel", "mid"]),
            "edge" => is("kind", &["angle", "normal"]),
            "points" => is("kind", &["points", "parallel", "normal"]),
            "distance" => is("kind", &["offset"]),
            "angle" => is("kind", &["angle"]),
            "flip" => is("kind", &["offset"]),
            _ => true,
        },
        "builtin/axis" => match key {
            "plane" => is("kind", &["planes"]),
            "points" => is("kind", &["points"]),
            "faces" => is("kind", &["cylinder"]),
            "edge" => is("kind", &["edge"]),
            _ => true,
        },
        "builtin/point" => match key {
            "points" => is("kind", &["vertex"]),
            "edge" => is("kind", &["arc_centre", "on_edge"]),
            "faces" => is("kind", &["face_centre"]),
            "distance" => is("kind", &["on_edge"]),
            _ => true,
        },
        "builtin/csys" => match key {
            "plane" => is("kind", &["plane"]),
            "points" | "edge" => is("kind", &["origin"]),
            _ => true,
        },
        "builtin/split" => match key {
            "plane" => is("by", &["plane"]),
            "profile" => is("by", &["sketch"]),
            _ => true,
        },
        "builtin/move_face" => match key {
            "distance" | "flip" => is("type", &["offset"]),
            "dx" | "dy" | "dz" => is("type", &["translate"]),
            _ => true,
        },
        "builtin/move_body" => key != "count" || is("copy", &["yes"]),
        _ => true,
    }
}

/// The value of input `key`, or its choice's default.
fn word<'a>(editing: &'a Editing, key: &str) -> &'a str {
    let Some(at) = editing.kind.params.iter().position(|p| p.key == key) else {
        return "";
    };
    let default = match &editing.kind.params[at].kind {
        ParamKind::Choice { default, .. } => default.as_str(),
        _ => "",
    };
    editing.values[at].as_str().unwrap_or(default)
}

fn visible(editing: &Editing, param: &Param) -> bool {
    editing.shown(param)
        && applies(editing, &param.key)
        && direction::shown(editing, &param.key)
        // The side a draft leans to means nothing without a draft.
        && (param.key != "draft_outward" || used(editing, "draft"))
}

/// Draws the panel of this feature type. False if the type has no layout of its own.
pub(super) fn show(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    names: &Names,
    display: Option<&Display>,
    revision: u64,
    unused: &[&str],
) -> bool {
    let Some(groups) = groups(&editing.kind.type_name) else {
        return false;
    };
    let keys: Vec<String> = editing.kind.params.iter().map(|p| p.key.clone()).collect();
    let others: Vec<&str> = keys
        .iter()
        .map(String::as_str)
        .filter(|key| !groups.iter().any(|g| g.keys.contains(key)))
        .collect();
    let feature = editing.feature.clone().unwrap_or_default();
    let body = |ui: &mut egui::Ui, editing: &mut Editing, title: &str, keys: &[&str]| {
        let keys: Vec<&str> = keys
            .iter()
            .copied()
            .filter(|key| !unused.contains(key))
            .collect();
        inputs(ui, editing, names, display, revision, title, &keys);
    };
    for g in groups {
        let any = g
            .keys
            .iter()
            .filter(|key| !unused.contains(key))
            .any(|key| {
                let param = editing.kind.params.iter().find(|p| p.key == *key);
                param.is_some_and(|p| visible(editing, p))
            });
        if !any {
            continue;
        }
        if g.title.is_empty() {
            body(ui, editing, g.title, g.keys);
            continue;
        }
        let open = match g.open {
            Open::Always => true,
            Open::IfUsed(key) => used(editing, key),
        };
        // Each feature remembers which of its cards are open.
        let owner = (editing.kind.type_name.clone(), feature.clone());
        ui.push_id(owner, |ui| {
            widgets::card(ui, g.title, open, |ui| body(ui, editing, g.title, g.keys));
        });
    }
    if !others.is_empty() {
        widgets::group(ui, "Options", |ui| body(ui, editing, "Options", &others));
    }
    true
}

/// The inputs of `keys` that matter now: fields in a grid, button rows across the panel.
fn inputs(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    names: &Names,
    display: Option<&Display>,
    revision: u64,
    title: &str,
    keys: &[&str],
) {
    let params: Vec<(usize, Param)> = keys
        .iter()
        .filter_map(|key| {
            let at = editing.kind.params.iter().position(|p| p.key == *key)?;
            Some((at, editing.kind.params[at].clone()))
        })
        .collect();
    let mut rest = params.as_slice();
    let mut run = 0;
    while let Some((index, param)) = rest.first() {
        if buttons(param) {
            if visible(editing, param) {
                choice_buttons(ui, editing, *index, param);
            }
            rest = &rest[1..];
            continue;
        }
        let end = rest
            .iter()
            .position(|(_, p)| buttons(p))
            .unwrap_or(rest.len());
        run += 1;
        egui::Grid::new(("feature panel", title, run))
            .num_columns(2)
            .show(ui, |ui| {
                for (index, param) in &rest[..end] {
                    if !visible(editing, param) {
                        continue;
                    }
                    if param.key == "draft" {
                        draft(ui, editing, *index);
                    }
                    if param.key != "draft" || used(editing, "draft") {
                        field(ui, editing, *index, param, names);
                    }
                    if matches!(param.kind, ParamKind::Profile) {
                        regions::rows(ui, editing, display, revision, *index);
                    }
                }
            });
        rest = &rest[end..];
    }
}

/// A choice short enough to show as buttons, for a feature with no layout of its own.
pub(super) fn few(param: &Param) -> bool {
    matches!(&param.kind, ParamKind::Choice { options, .. }
        if (2..=4).contains(&options.len()) && options != &["no", "yes"])
}

fn buttons(param: &Param) -> bool {
    matches!(&param.kind, ParamKind::Choice { options, .. } if options.len() <= 6)
        && BUTTONS.contains(&param.key.as_str())
}

pub(super) fn choice_buttons(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    index: usize,
    param: &Param,
) {
    let ParamKind::Choice { options, default } = &param.kind else {
        return;
    };
    let current = editing.values[index].as_str().unwrap_or(default).to_owned();
    ui.label(&param.label).on_hover_text(&param.help);
    let words: Vec<String> = options.iter().map(|o| words::option(o)).collect();
    let choices: Vec<(&str, &str)> = options
        .iter()
        .map(String::as_str)
        .zip(words.iter().map(String::as_str))
        .collect();
    let chosen = widgets::segmented(ui, &current, &choices).map(str::to_owned);
    editing.values[index] = json!(chosen.unwrap_or(current));
}

/// The tick that turns the draft on, with an angle to start from.
fn draft(ui: &mut egui::Ui, editing: &mut Editing, index: usize) {
    let mut on = used(editing, "draft");
    ui.label("");
    if widgets::check(ui, &mut on, "Draft").changed() {
        editing.values[index] = json!(if on { "3 deg" } else { "" });
        editing.picks_changed();
    }
    ui.end_row();
}
