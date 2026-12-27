//! The mate panel (SolidWorks' Mate PropertyManager): the picks, a mate type, and OK. The
//! standard mates join two things; the advanced and mechanical ones take more, in the order
//! the panel asks for them.

use collet_app_core::DisplayBody;
use collet_app_core::measure::{Curve, Shape, Surface};
use collet_core::MateId;
use eframe::egui;
use serde_json::{Value, json};

use super::{State, copy_path};
use crate::Model;
use crate::property::widgets::{group, mark, selection_box};
use crate::view3d::Named;

/// The mate kinds with their names, in SolidWorks' order: the standard ones, then these.
const MORE: [(&str, &[(&str, &str)]); 2] = [
    (
        "Advanced mates",
        &[
            ("width", "Width"),
            ("symmetric", "Symmetric"),
            ("path", "Path"),
        ],
    ),
    (
        "Mechanical mates",
        &[
            ("cam", "Cam"),
            ("slot", "Slot"),
            ("hinge", "Hinge"),
            ("gear", "Gear"),
            ("rack_pinion", "Rack and pinion"),
            ("screw", "Screw"),
        ],
    ),
];

/// The mates of two things.
const KINDS: [(&str, &str); 8] = [
    ("coincident", "Coincident"),
    ("parallel", "Parallel"),
    ("perpendicular", "Perpendicular"),
    ("tangent", "Tangent"),
    ("concentric", "Concentric"),
    ("lock", "Lock"),
    ("distance", "Distance"),
    ("angle", "Angle"),
];

/// The name of a mate kind.
pub(super) fn kind_name(kind: &str) -> &str {
    KINDS
        .iter()
        .chain(MORE.iter().flat_map(|(_, kinds)| kinds.iter()))
        .find(|(id, _)| *id == kind)
        .map_or(kind, |(_, name)| name)
}

/// A distance on the far side of a face is stored as `-(10 mm)`: the value as typed, and
/// whether it is flipped.
pub(super) fn unflipped(value: &str) -> (&str, bool) {
    let inner = value.strip_prefix("-(").and_then(|v| v.strip_suffix(')'));
    inner.map_or((value, false), |inner| (inner, true))
}

/// The mate panel as the person has filled it in.
#[derive(Debug, Clone, Default)]
pub(crate) struct Panel {
    /// The mate being edited; `None` to make one.
    editing: Option<MateId>,
    /// What is to be mated, in the order it was picked.
    picks: Vec<Pick>,
    /// The kind, once chosen; until then the picks suggest it.
    kind: Option<String>,
    /// The distance or angle as typed.
    value: String,
    /// For the distance of a mate being edited: on the other side.
    flipped: bool,
    /// A distance or angle with a range, or a hinge with stops.
    limit: bool,
    /// The ends of the range as typed.
    min: String,
    max: String,
    /// Where a pin sits in its slot, in percent; empty to run free.
    percent: String,
    /// What a gear, rack or screw takes when its box is left empty, read from the picks.
    usual: Option<String>,
    /// `aligned` or `anti_aligned`; `None` lets the solver pick the nearer one.
    alignment: Option<&'static str>,
    /// Why OK was last refused, and the command it refused: shown until something changes.
    refused: Option<(Value, String)>,
}

/// One of the two things a mate joins.
#[derive(Debug, Clone, PartialEq)]
enum Pick {
    /// Picked in the view.
    Geometry(Named),
    /// A plane or the origin of the assembly itself.
    Datum(&'static str),
}

/// The assembly's own references, under their SolidWorks names.
const DATUMS: [(&str, &str); 4] = [
    ("XZ", "Front Plane"),
    ("XY", "Top Plane"),
    ("YZ", "Right Plane"),
    ("origin", "Origin"),
];

/// Opens the panel to make a mate, with `first` picked already.
pub(super) fn open_with(model: &mut Model, first: Named) {
    open(model);
    model.selection.items.push(first);
}

/// Opens the panel to make a mate.
pub(super) fn open(model: &mut Model) {
    model.selection.items.clear();
    if let Some(state) = &mut model.assembly {
        state.mate = Some(Panel::default());
    }
}

/// Opens the panel on mate `id`: its kind, value and alignment can change.
pub(super) fn edit(model: &mut Model, id: &MateId) {
    let Some(mate) = model.assembly_document().and_then(|a| a.mate(id).cloned()) else {
        return;
    };
    let text = |v: &Option<String>| v.clone().unwrap_or_default();
    let (value, mut flipped) = {
        let value = text(&mate.value);
        let (inner, flipped) = unflipped(&value);
        (inner.to_owned(), flipped)
    };
    // A range on the far side is stored negated, its ends changed over.
    let (mut min, mut max) = (text(&mate.min), text(&mate.max));
    if let ((low, true), (high, true)) = (unflipped(&min), unflipped(&max)) {
        (min, max) = (high.to_owned(), low.to_owned());
        flipped = true;
    }
    let slot = mate.kind == "slot";
    let panel = Panel {
        picks: Vec::new(),
        editing: Some(id.clone()),
        kind: Some(mate.kind.clone()),
        percent: if slot { value.clone() } else { String::new() },
        value: if slot { String::new() } else { value },
        flipped,
        limit: mate.min.is_some(),
        usual: None,
        refused: None,
        min,
        max,
        alignment: Some(if mate.alignment == "aligned" {
            "aligned"
        } else {
            "anti_aligned"
        }),
    };
    model.selection.items.clear();
    if let Some(state) = &mut model.assembly {
        state.mate = Some(panel);
    }
}

/// What the picks of a kind are for, in order. The last of a width mate is optional.
fn roles(kind: &str, limit: bool) -> &'static [&'static str] {
    match kind {
        "width" => &[
            "Groove wall",
            "Other groove wall",
            "Tab face or pin",
            "Other tab face",
        ],
        "symmetric" => &["First", "Second", "Plane of symmetry"],
        "hinge" if limit => &[
            "Pin or hole",
            "Other pin or hole",
            "Touching face",
            "Other touching face",
            "Limit face",
            "Other limit face",
        ],
        "hinge" => &[
            "Pin or hole",
            "Other pin or hole",
            "Touching face",
            "Other touching face",
        ],
        "slot" => &["Pin", "One end of the slot", "Other end of the slot"],
        "gear" => &["First gear", "Second gear"],
        "rack_pinion" => &["Pinion", "Rack edge"],
        "screw" => &["Screw", "Nut"],
        "path" => &["Follower point", "Path edge"],
        "cam" => &["Follower", "Cam edge"],
        _ => &["First", "Second"],
    }
}

/// How many picks a kind takes at most: an outline takes its follower and up to 16 edges.
fn takes(kind: &str, limit: bool) -> usize {
    if outline(kind) {
        17
    } else {
        roles(kind, limit).len()
    }
}

fn outline(kind: &str) -> bool {
    kind == "cam" || kind == "path"
}

/// The kinds that tie movements together: they take a value and a direction.
fn coupled(kind: &str) -> bool {
    matches!(kind, "gear" | "rack_pinion" | "screw")
}

/// The radius of a round face or edge that was picked.
fn radius(model: &Model, pick: &Pick) -> Option<f64> {
    let Pick::Geometry(named) = pick else {
        return None;
    };
    match shape(model, named)? {
        Shape::Face {
            surface: Surface::Cylinder { radius, .. },
            ..
        }
        | Shape::Edge {
            curve: Curve::Circle { radius, .. },
            ..
        } => Some(radius),
        _ => None,
    }
}

/// What SolidWorks would fill in: the ratio of the two radii, the pinion's diameter, or one
/// millimetre a turn.
fn usual(model: &Model, kind: &str, picks: &[Pick]) -> Option<String> {
    let round = |i: usize| picks.get(i).and_then(|p| radius(model, p));
    let number = |v: f64| format!("{}", (v * 1e6).round() / 1e6);
    match kind {
        "gear" => Some(number(round(0)? / round(1)?)),
        "rack_pinion" => Some(format!("{} mm", number(2.0 * round(0)?))),
        "screw" => Some("1 mm".to_owned()),
        _ => None,
    }
}

/// Takes in what was picked in the view. Only as many picks as the kind takes are kept; an
/// earlier one drops out, as in SolidWorks.
pub(super) fn follow_picks(model: &mut Model) {
    let items = &mut model.selection.items;
    let Some(panel) = model.assembly.as_mut().and_then(|s| s.mate.as_mut()) else {
        return;
    };
    panel.picks.retain(|p| match p {
        Pick::Geometry(named) => items.contains(named),
        Pick::Datum(_) => true,
    });
    for named in items.iter() {
        let pick = Pick::Geometry(named.clone());
        if !panel.picks.contains(&pick) {
            panel.picks.push(pick);
        }
    }
    let takes = takes(panel.kind.as_deref().unwrap_or_default(), panel.limit);
    while panel.picks.len() > takes {
        // Of two, the older drops out; where each pick has its own role, the last is replaced.
        let out = if takes > 2 { takes - 1 } else { 0 };
        if let Pick::Geometry(gone) = panel.picks.remove(out) {
            items.retain(|n| *n != gone);
        }
    }
}

/// The shape of what `named` picked in the bodies shown.
fn shape(model: &Model, named: &Named) -> Option<Shape> {
    let bodies: &[DisplayBody] = &model.display.as_ref()?.bodies;
    let body = bodies.iter().filter(|b| !b.hidden).nth(named.body)?;
    body.faces
        .iter()
        .chain(&body.edges)
        .chain(body.vertices.iter().map(|(e, _)| e))
        .find(|e| e.reference == named.reference)
        .map(|e| e.shape)
}

/// The words for a pick: what it is and which component it is on.
fn words(model: &Model, named: &Named) -> String {
    let what = match shape(model, named) {
        Some(Shape::Face { surface, .. }) => match surface {
            Surface::Plane { .. } => "Flat face",
            Surface::Cylinder { .. } => "Cylindrical face",
            _ => "Face",
        },
        Some(Shape::Edge { curve, .. }) => match curve {
            Curve::Line { .. } => "Straight edge",
            Curve::Circle { .. } => "Circular edge",
            Curve::Other => "Edge",
        },
        Some(Shape::Point(_)) => "Vertex",
        _ => "Geometry",
    };
    let component = Model::component_of_copy(&named.part)
        .and_then(|id| model.assembly_document()?.component(&id).cloned())
        .map_or_else(|| "?".to_owned(), |c| c.name.clone());
    format!("{what} of {component}")
}

/// The kind the picks suggest: two round things share an axis, anything else lies together.
fn suggested(model: &Model, picks: &[Pick]) -> &'static str {
    let round = |pick: &Pick| {
        let Pick::Geometry(named) = pick else {
            return false;
        };
        matches!(
            shape(model, named),
            Some(Shape::Face {
                surface: Surface::Cylinder { .. },
                ..
            }) | Some(Shape::Edge {
                curve: Curve::Circle { .. },
                ..
            })
        )
    };
    if !picks.is_empty() && picks.iter().all(round) {
        "concentric"
    } else {
        "coincident"
    }
}

/// A pick as a mate stores it.
fn element(pick: &Pick) -> Value {
    match pick {
        Pick::Geometry(named) => {
            let mut element = named.reference.clone();
            element["component"] = json!(copy_path(&named.part));
            element
        }
        Pick::Datum(datum) => json!({"component": [], "datum": datum}),
    }
}

fn datum_name(datum: &str) -> &'static str {
    DATUMS
        .iter()
        .find(|(id, _)| *id == datum)
        .map_or("?", |(_, name)| name)
}

fn needs_value(kind: &str) -> bool {
    kind == "distance" || kind == "angle"
}

/// The role of the pick a refusal calls `more[i]`, in the panel's own words.
fn named_in(error: String, kind: &str, limit: bool) -> String {
    let roles = roles(kind, limit);
    (0..16).fold(error, |text, i| {
        let at = match kind {
            "width" => 2 * i + 1,
            _ => i + 2,
        };
        let role = roles.get(at).copied().unwrap_or("A further edge");
        text.replace(&format!("`more[{i}]`"), role)
    })
}

/// What keeps OK grey, or would give a mate that cannot be meant.
fn wanting(model: &Model, panel: &Panel, kind: &str) -> Option<String> {
    // Slots and hinges turn about round things; a straight edge is no pin.
    let round = match kind {
        "slot" => 3,
        "hinge" => 2,
        _ => 0,
    };
    let roles = roles(kind, panel.limit);
    for (pick, role) in panel.picks.iter().zip(roles).take(round) {
        if let Pick::Geometry(named) = pick
            && matches!(
                shape(model, named),
                Some(Shape::Edge {
                    curve: Curve::Line { .. },
                    ..
                }) | Some(Shape::Point(_))
            )
        {
            return Some(format!("{role}: pick a round face or edge."));
        }
    }
    let empty = |text: &str| text.trim().is_empty();
    let limited = panel.limit && matches!(kind, "distance" | "angle" | "hinge");
    if limited && (empty(&panel.min) || empty(&panel.max)) {
        Some("Type a minimum and a maximum.".to_owned())
    } else if !limited && needs_value(kind) && empty(&panel.value) {
        Some(format!("Type the {kind}."))
    } else {
        None
    }
}

/// The command the panel stands for, once it has all it needs.
fn command(panel: &Panel, kind: &str) -> Option<(&'static str, Value)> {
    let value = panel.value.trim();
    let limited = panel.limit && matches!(kind, "distance" | "angle" | "hinge");
    let mut params = json!({"kind": kind});
    if limited {
        let (min, max) = (panel.min.trim(), panel.max.trim());
        if min.is_empty() || max.is_empty() {
            return None;
        }
        (params["min"], params["max"]) = if panel.flipped && kind == "distance" {
            (json!(format!("-({max})")), json!(format!("-({min})")))
        } else {
            (json!(min), json!(max))
        };
    } else if needs_value(kind) {
        if value.is_empty() {
            return None;
        }
        params["value"] = if panel.flipped && kind == "distance" {
            json!(format!("-({value})"))
        } else {
            json!(value)
        };
    }
    if coupled(kind) {
        let typed = (!value.is_empty()).then_some(value);
        params["value"] = json!(typed.or(panel.usual.as_deref())?);
    }
    if kind == "slot" && !panel.percent.trim().is_empty() {
        params["value"] = json!(panel.percent.trim());
    }
    let alignment = panel.alignment.filter(|_| !outline(kind));
    if let Some(alignment) = alignment {
        params["alignment"] = json!(alignment);
    }
    if let Some(id) = &panel.editing {
        params["mate"] = json!(id);
        return Some(("mate.edit", params));
    }
    let picks: Vec<Value> = panel.picks.iter().map(element).collect();
    let on = |i: usize| picks.get(i).map(|p: &Value| &p["component"]);
    let (a, b, more) = match (kind, picks.as_slice()) {
        // Either tab face may be left out.
        ("width", [w1, w2, tab, rest @ ..]) => {
            let mut more = vec![w2.clone()];
            more.extend(rest.first().cloned());
            (w1.clone(), tab.clone(), more)
        }
        ("symmetric", [a, b, plane]) => (a.clone(), b.clone(), vec![plane.clone()]),
        ("hinge", [a, b, rest @ ..]) if rest.len() + 2 == roles(kind, limited).len() => {
            // Each pair of faces may be picked in either order.
            let mut more = rest.to_vec();
            for pair in 0..more.len() / 2 {
                if on(2 + 2 * pair) != on(0) {
                    more.swap(2 * pair, 2 * pair + 1);
                }
            }
            (a.clone(), b.clone(), more)
        }
        ("slot", [pin, end, other]) => (pin.clone(), end.clone(), vec![other.clone()]),
        ("path" | "cam", [follower, first, rest @ ..]) => {
            (follower.clone(), first.clone(), rest.to_vec())
        }
        ("width" | "symmetric" | "hinge" | "slot" | "path" | "cam", _) => return None,
        (_, [a, b]) => (a.clone(), b.clone(), Vec::new()),
        _ => return None,
    };
    params["a"] = a;
    params["b"] = b;
    if !more.is_empty() {
        params["more"] = Value::Array(more);
    }
    Some(("mate.add", params))
}

fn radios(ui: &mut egui::Ui, panel: &mut Panel, kind: &str, kinds: &[(&str, &str)]) {
    for (id, name) in kinds {
        if ui.radio(kind == *id, *name).clicked() && kind != *id {
            if coupled(kind) || coupled(id) {
                // A distance typed before is no ratio, and the direction means another thing.
                panel.value.clear();
                panel.alignment = None;
            }
            panel.kind = Some((*id).to_owned());
            panel.limit = false;
        }
    }
}

/// A labelled one-line box.
fn field(ui: &mut egui::Ui, name: &str, hint: &str, text: &mut String) {
    let label = ui.label(name);
    // An id of its own: a line appearing above must not take the keyboard away.
    ui.add(
        egui::TextEdit::singleline(text)
            .id(egui::Id::unique(("mate box", name)))
            .hint_text(hint),
    )
    .labelled_by(label.id);
}

/// The boxes under the mate types, as the chosen kind needs them.
fn inputs(ui: &mut egui::Ui, panel: &mut Panel, kind: &str) {
    let (name, hint) = match kind {
        "distance" => ("distance", "10 mm"),
        "angle" | "hinge" => ("angle", "45 deg"),
        _ => ("", ""),
    };
    if !name.is_empty() {
        let limits = if kind == "hinge" {
            "Angle limits"
        } else {
            "Limit"
        };
        crate::property::widgets::check(ui, &mut panel.limit, limits);
        if panel.limit {
            let none = if kind == "distance" {
                "e.g. 0 mm"
            } else {
                "e.g. 0 deg"
            };
            field(ui, "Minimum", none, &mut panel.min);
            field(ui, "Maximum", &format!("e.g. {hint}"), &mut panel.max);
        } else if kind != "hinge" {
            let label = if kind == "angle" {
                "Angle value"
            } else {
                "Distance value"
            };
            field(ui, label, &format!("e.g. {hint}"), &mut panel.value);
        }
        if panel.editing.is_some() && kind == "distance" {
            crate::property::widgets::check(ui, &mut panel.flipped, "Flip dimension");
        }
    }
    if coupled(kind) {
        let label = match kind {
            "gear" => "Ratio",
            "rack_pinion" => "Pinion pitch diameter",
            _ => "Travel per turn",
        };
        let hint = panel.usual.clone().unwrap_or_default();
        field(ui, label, &hint, &mut panel.value);
        let mut reverse = panel.alignment == Some("anti_aligned");
        if crate::property::widgets::check(ui, &mut reverse, "Reverse").changed() {
            panel.alignment = Some(if reverse { "anti_aligned" } else { "aligned" });
        }
    }
    if kind == "slot" {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(panel.percent.is_empty(), "Free")
                .clicked()
            {
                panel.percent.clear();
            }
            if ui
                .selectable_label(panel.percent == "50", "Centred")
                .clicked()
            {
                panel.percent = "50".to_owned();
            }
        });
        field(ui, "Percent along the slot", "free", &mut panel.percent);
    }
}

/// Draws the panel. It stays open after OK for the next mate, as SolidWorks' does.
pub(super) fn show(ui: &mut egui::Ui, model: &mut Model) {
    follow_picks(model);
    let Some(mut panel) = model.assembly.as_ref().and_then(|s| s.mate.clone()) else {
        return;
    };
    let editing = panel.editing.clone();
    let kind = panel
        .kind
        .clone()
        .unwrap_or_else(|| suggested(model, &panel.picks).to_owned());
    panel.usual = usual(model, &kind, &panel.picks);
    let holds = model.preview_mate(command(&panel, &kind));
    let wanting = wanting(model, &panel, &kind);
    let ready = wanting.is_none() && command(&panel, &kind).is_some();
    let now = command(&panel, &kind).map(|(_, params)| params);
    if panel.refused.as_ref().map(|(p, _)| Some(p)) != Some(now.as_ref()) {
        panel.refused = None;
    }
    let title = if editing.is_some() {
        "Edit mate"
    } else {
        "Mate"
    };
    ui.add(egui::Label::new(
        egui::RichText::new(title).strong().size(15.0),
    ));
    let (mut accept, mut cancel) = (false, false);
    ui.horizontal(|ui| {
        accept = mark(ui, true, "OK", ready, 28.0);
        cancel = mark(ui, false, "Cancel", true, 28.0);
    });
    let typing = ui.ctx().egui_wants_keyboard_input();
    ui.input(|i| {
        accept |= ready && i.key_pressed(egui::Key::Enter);
        cancel |= !typing && i.key_pressed(egui::Key::Escape);
    });
    if let Some((_, why)) = &panel.refused {
        crate::property::widgets::banner(ui, why);
    } else if !holds {
        crate::copy::error(ui, "This mate cannot be met with the others.");
    }
    if let Some(wanting) = &wanting {
        ui.add(egui::Label::new(egui::RichText::new(wanting).weak()).wrap());
    }
    ui.separator();
    if editing.is_none() {
        group(ui, "Mate selections", |ui| {
            selection_box(ui, true, |ui| {
                let roles = roles(&kind, panel.limit);
                if panel.picks.is_empty() && roles.len() == 2 {
                    ui.weak("Pick a face, edge or vertex on each of two components.");
                }
                let mut remove = None;
                for (index, pick) in panel.picks.iter().enumerate() {
                    let text = match pick {
                        Pick::Geometry(named) => words(model, named),
                        Pick::Datum(datum) => datum_name(datum).to_owned(),
                    };
                    let named = roles.len() > 2 || outline(&kind) || coupled(&kind);
                    let text = match roles.get(index) {
                        Some(role) if named => format!("{role}: {text}"),
                        None => format!("Further edge: {text}"),
                        _ => text,
                    };
                    ui.horizontal(|ui| {
                        if ui.small_button("×").on_hover_text("Remove").clicked() {
                            remove = Some(index);
                        }
                        // A long name wraps, so that it does not widen the whole panel.
                        ui.add(egui::Label::new(text).wrap());
                    });
                }
                if let Some(index) = remove
                    && let Pick::Geometry(gone) = panel.picks.remove(index)
                {
                    model.selection.items.retain(|n| *n != gone);
                }
                if outline(&kind) && panel.picks.len() >= 2 {
                    ui.weak("Pick the other edges of the outline, then OK.");
                } else if (roles.len() > 2 || outline(&kind) || coupled(&kind))
                    && let Some(next) = roles.get(panel.picks.len())
                {
                    let optional = kind == "width" && panel.picks.len() == 3;
                    let may = if optional { " (optional)" } else { "" };
                    ui.weak(format!("Now pick: {next}{may}"));
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (datum, name) in DATUMS {
                    let chosen = panel.picks.contains(&Pick::Datum(datum));
                    let button = ui.selectable_label(chosen, name);
                    if button.on_hover_text("Of the assembly itself").clicked() {
                        // A mate joins the assembly to a component: one of these at most.
                        panel.picks.retain(|p| !matches!(p, Pick::Datum(_)));
                        if !chosen {
                            panel.picks.push(Pick::Datum(datum));
                        }
                    }
                }
            });
        });
    }
    group(ui, "Mate type", |ui| {
        // An existing mate keeps the elements it has, so only kinds that use the same.
        let fixed = editing
            .as_ref()
            .map(|_| !KINDS.iter().any(|(id, _)| *id == kind));
        if fixed != Some(true) {
            radios(ui, &mut panel, &kind, &KINDS);
            if KINDS.iter().any(|(id, _)| *id == kind) {
                inputs(ui, &mut panel, &kind);
            }
        }
        let aligns = !outline(&kind) && !coupled(&kind);
        if aligns {
            ui.label("Alignment");
        }
        ui.horizontal_wrapped(|ui| {
            for (value, name) in [
                (None, "Nearest"),
                (Some("aligned"), "Aligned"),
                (Some("anti_aligned"), "Anti-aligned"),
            ] {
                // An existing mate keeps one or the other.
                if !aligns || value.is_none() && editing.is_some() {
                    continue;
                }
                if ui
                    .selectable_label(panel.alignment == value, name)
                    .clicked()
                {
                    panel.alignment = value;
                }
            }
        });
        // The other two of SolidWorks' sections, folded away until wanted.
        for (heading, kinds) in MORE {
            let here = kinds.iter().any(|(id, _)| *id == kind);
            if fixed == Some(false) || fixed == Some(true) && !here {
                continue;
            }
            crate::property::widgets::held_card(ui, heading, here, |ui| {
                // Side by side, so that the boxes below stay in sight.
                ui.horizontal_wrapped(|ui| radios(ui, &mut panel, &kind, kinds));
                if here {
                    inputs(ui, &mut panel, &kind);
                }
            });
        }
        // A kind that takes fewer picks keeps the first ones.
        let takes = takes(panel.kind.as_deref().unwrap_or(&kind), panel.limit);
        while takes > 2 && panel.picks.len() > takes {
            if let Some(Pick::Geometry(gone)) = panel.picks.pop() {
                model.selection.items.retain(|n| *n != gone);
            }
        }
    });

    if cancel {
        model.selection.items.clear();
        model.preview_mate(None);
        close(model);
        return;
    }
    if accept && let Some((name, params)) = command(&panel, &kind) {
        match model.assembly_run(name, params.clone()) {
            Ok(_) if editing.is_some() => close(model),
            Ok(_) => {
                model.selection.items.clear();
                set(model, Panel::default());
            }
            // The picks and what was typed stay, to be put right.
            Err(why) => {
                panel.refused = Some((params, named_in(why, &kind, panel.limit)));
                set(model, panel);
            }
        }
        return;
    }
    set(model, panel);
}

fn set(model: &mut Model, panel: Panel) {
    if let Some(State { mate, .. }) = model.assembly.as_deref_mut() {
        *mate = Some(panel);
    }
}

fn close(model: &mut Model) {
    if let Some(state) = &mut model.assembly {
        state.mate = None;
    }
}
