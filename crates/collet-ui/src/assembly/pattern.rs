//! The component pattern panel: linear, circular and mirror, along the assembly's own axes
//! and planes. It makes a pattern or changes one.

use collet_app_core::{Pattern, PatternShape};
use collet_core::shown::Shown;
use collet_core::{ComponentId, PatternId};
use eframe::egui;
use serde_json::{Value, json};

use crate::Model;
use crate::property::widgets::{group, mark};

/// Which pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Linear,
    Circular,
    Mirror,
}

const AXES: [&str; 3] = ["X", "Y", "Z"];
/// The planes through the origin, each with the axis that is its normal.
const PLANES: [(&str, usize); 3] = [("YZ plane", 0), ("XZ plane", 1), ("XY plane", 2)];

/// An `axis` that is none of X, Y, Z: the edited pattern keeps its own direction.
const AS_IT_IS: usize = 3;

/// The panel as filled in.
#[derive(Debug, Clone)]
pub(crate) struct Panel {
    kind: Kind,
    /// The pattern being edited, as it was; `None` to make one.
    editing: Option<(PatternId, PatternShape)>,
    seed: ComponentId,
    /// The direction, axis or plane normal, as an index into X, Y, Z.
    axis: usize,
    spacing: f64,
    count: u32,
    angle: f64,
    /// Whether `angle` is spread over all instances, or lies between neighbours.
    equal: bool,
    /// How far the mirror plane is from the origin.
    offset: f64,
    /// The local axis of the part that a mirrored copy turns over.
    flip: usize,
}

pub(super) fn open(model: &mut Model, kind: Kind, seed: ComponentId) {
    if let Some(state) = &mut model.assembly {
        state.mate = None;
        state.explode = None;
        state.pattern = Some(Panel {
            kind,
            editing: None,
            equal: true,
            seed,
            axis: if kind == Kind::Circular { 2 } else { 0 },
            spacing: 50.0,
            count: if kind == Kind::Circular { 4 } else { 3 },
            angle: 360.0,
            offset: 0.0,
            flip: 0,
        });
    }
}

/// The panel filled in from `pattern`.
fn filled(pattern: &Pattern) -> Option<Panel> {
    let mut panel = Panel {
        kind: Kind::Linear,
        editing: Some((pattern.id.clone(), pattern.shape)),
        seed: pattern.seeds.first()?.clone(),
        axis: AS_IT_IS,
        spacing: 0.0,
        count: 2,
        angle: 360.0,
        equal: true,
        offset: 0.0,
        flip: 0,
    };
    let along = |v: [f64; 3]| (0..3).find(|&i| v == unit(i)).unwrap_or(AS_IT_IS);
    match pattern.shape {
        PatternShape::Linear { first, .. } => {
            panel.axis = along(first.direction);
            panel.spacing = first.spacing;
            panel.count = first.count;
        }
        PatternShape::Circular {
            axis,
            count,
            angle,
            equal,
            ..
        } => {
            panel.kind = Kind::Circular;
            panel.axis = along(axis);
            panel.count = count;
            panel.angle = angle;
            panel.equal = equal;
        }
        PatternShape::Mirror {
            point,
            normal,
            flip,
        } => {
            panel.kind = Kind::Mirror;
            panel.axis = PLANES
                .iter()
                .position(|p| normal == unit(p.1))
                .unwrap_or(AS_IT_IS);
            panel.offset = (0..3).map(|k| point[k] * normal[k]).sum();
            panel.flip = usize::from(flip);
        }
    }
    Some(panel)
}

/// Opens the panel on `pattern`.
fn edit(model: &mut Model, pattern: &Pattern) {
    if let Some(state) = &mut model.assembly
        && let Some(panel) = filled(pattern)
    {
        state.mate = None;
        state.explode = None;
        state.pattern = Some(panel);
    }
}

fn unit(axis: usize) -> [f64; 3] {
    let mut v = [0.0; 3];
    v[axis] = 1.0;
    v
}

/// What the panel says, with what it cannot show taken from the pattern being edited.
fn shape(panel: &Panel) -> Value {
    let was = panel.editing.as_ref().map(|(_, shape)| *shape);
    match panel.kind {
        Kind::Linear => {
            let (direction, second) = match was {
                Some(PatternShape::Linear { first, second }) if panel.axis == AS_IT_IS => {
                    (first.direction, second)
                }
                Some(PatternShape::Linear { second, .. }) => (unit(panel.axis), second),
                _ => (unit(panel.axis), None),
            };
            let mut shape = json!({"kind": "linear", "first": {
                "direction": direction, "spacing": panel.spacing, "count": panel.count}});
            if let Some(second) = second {
                shape["second"] = json!(second);
            }
            shape
        }
        Kind::Circular => {
            let (point, axis) = match was {
                Some(PatternShape::Circular { point, axis, .. }) if panel.axis == AS_IT_IS => {
                    (point, axis)
                }
                Some(PatternShape::Circular { point, .. }) => (point, unit(panel.axis)),
                _ => ([0.0; 3], unit(panel.axis)),
            };
            json!({"kind": "circular", "point": point, "axis": axis,
                "count": panel.count, "angle": panel.angle, "equal": panel.equal})
        }
        Kind::Mirror => {
            let (point, normal) = match was {
                Some(PatternShape::Mirror { point, normal, .. }) if panel.axis == AS_IT_IS => {
                    (point, normal)
                }
                _ => {
                    let normal = unit(PLANES[panel.axis].1);
                    (normal.map(|v| v * panel.offset), normal)
                }
            };
            json!({"kind": "mirror", "point": point, "normal": normal, "flip": panel.flip})
        }
    }
}

fn choice(ui: &mut egui::Ui, names: &[&str], chosen: &mut usize) {
    ui.horizontal_wrapped(|ui| {
        for (i, name) in names.iter().enumerate() {
            ui.selectable_value(chosen, i, *name);
        }
    });
}

fn number(ui: &mut egui::Ui, label: &str, value: egui::DragValue<'_>) {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add(value).labelled_by(label.id);
    });
}

pub(super) fn show(ui: &mut egui::Ui, model: &mut Model) {
    let shown = Shown(model.length_unit());
    let Some(mut panel) = model.assembly.as_ref().and_then(|s| s.pattern.clone()) else {
        return;
    };
    let seed = model
        .assembly_document()
        .and_then(|a| a.component(&panel.seed).map(|c| c.name.clone()));
    let Some(seed) = seed else {
        close(model);
        return;
    };
    let title = match panel.kind {
        _ if panel.editing.is_some() => "Edit component pattern",
        Kind::Linear => "Linear component pattern",
        Kind::Circular => "Circular component pattern",
        Kind::Mirror => "Mirror components",
    };
    ui.add(egui::Label::new(
        egui::RichText::new(title).strong().size(15.0),
    ));
    let (mut accept, mut cancel) = (false, false);
    ui.horizontal(|ui| {
        accept = mark(ui, true, "OK", true, 28.0);
        cancel = mark(ui, false, "Cancel", true, 28.0);
    });
    cancel |= ui.input(|i| i.key_pressed(egui::Key::Escape));
    ui.separator();
    ui.label(format!("Component: {seed}"));
    match panel.kind {
        Kind::Linear => group(ui, "Direction", |ui| {
            choice(ui, &AXES, &mut panel.axis);
            let spacing = crate::lengths::drag(&mut panel.spacing, shown);
            number(ui, "Spacing", spacing);
            let count = egui::DragValue::new(&mut panel.count).range(2..=200);
            number(ui, "Instances", count);
        }),
        Kind::Circular => group(ui, "Axis", |ui| {
            choice(ui, &AXES, &mut panel.axis);
            let angle = egui::DragValue::new(&mut panel.angle)
                .range(-360.0..=360.0)
                .suffix("°");
            let label = if panel.equal {
                "Total angle"
            } else {
                "Angle between"
            };
            number(ui, label, angle);
            crate::property::widgets::check(ui, &mut panel.equal, "Equal spacing");
            let count = egui::DragValue::new(&mut panel.count).range(2..=200);
            number(ui, "Instances", count);
        }),
        Kind::Mirror => group(ui, "Mirror plane", |ui| {
            choice(ui, &PLANES.map(|p| p.0), &mut panel.axis);
            if panel.axis != AS_IT_IS {
                let offset = crate::lengths::drag(&mut panel.offset, shown);
                number(ui, "Offset", offset);
            }
            ui.label("Turn the copy over across the part's");
            choice(ui, &AXES, &mut panel.flip);
            ui.weak("The copy is the same part. An opposite-hand part needs a mirrored part.");
        }),
    }
    if accept {
        match &panel.editing {
            Some((id, _)) => {
                let params = json!({"pattern": id, "shape": shape(&panel)});
                model.assembly_command("component.pattern_edit", params);
            }
            None => {
                let params = json!({"components": [panel.seed], "shape": shape(&panel)});
                model.assembly_command("component.pattern", params);
            }
        }
        close(model);
    } else if cancel {
        close(model);
    } else if let Some(state) = &mut model.assembly {
        state.pattern = Some(panel);
    }
}

fn close(model: &mut Model) {
    if let Some(state) = &mut model.assembly {
        state.pattern = None;
    }
}

/// A pattern's row in the assembly tree.
pub(super) fn row(ui: &mut egui::Ui, model: &mut Model, pattern: &Pattern) {
    let row = ui.selectable_label(false, &pattern.name);
    if row.double_clicked() {
        edit(model, pattern);
    }
    crate::keys::context_menu(&row, |ui| {
        if ui.button("Edit Pattern").clicked() {
            edit(model, pattern);
            ui.close();
        }
        if ui.button("Delete").clicked() {
            model.assembly_command("component.pattern_delete", json!({"pattern": pattern.id}));
            ui.close();
        }
    });
}
