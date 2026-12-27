//! Changing a project's units without changing the size of anything.
//!
//! A plain number in a length or angle field is read in the project's units, so every stored
//! expression that relies on that is rewritten to say its old unit: `40` becomes `40 mm`,
//! `width` (a plain number) becomes `width * 1 mm`. An expression that already has a unit,
//! and every parameter, stays as it is: parameters are plain numbers or say their unit, and
//! only the place that uses one gives it a unit.

use std::sync::Arc;

use collet_core::Expr;
use collet_core::expr::{BinOp, Scope};
use collet_core::units::{Dim, Unit};
use serde_json::Value;

use crate::equations::equations;
use crate::eval::parameter_values;
use crate::model::{Document, Object, Part, Project, Units};

/// The keys of a built-in feature's definition that hold a length, at any depth. A list
/// under one of them holds lengths too.
pub const LENGTH_KEYS: [&str; 32] = [
    "bore_depth",
    "bore_diameter",
    "cx",
    "cy",
    "cz",
    "depth",
    "depth2",
    "diameter",
    "distance",
    "distance2",
    "dx",
    "dy",
    "dz",
    "far_sink",
    "gap",
    "length",
    "near_sink",
    "offset",
    "pitch",
    "plug",
    "plug_fit",
    "radius",
    "radius2",
    "recess",
    "relief_size",
    "sink_diameter",
    "spacing",
    "spacing2",
    "thickness",
    "thickness2",
    "thread_depth",
    "weld_size",
];

/// The keys of a built-in feature's definition that hold an angle.
pub const ANGLE_KEYS: [&str; 11] = [
    "angle",
    "draft",
    "far_sink_angle",
    "near_sink_angle",
    "rotation",
    "rx",
    "ry",
    "rz",
    "sink_angle",
    "teardrop_angle",
    "twist",
];

/// The units a change moves away from, per dimension; `None` if that one stays.
#[derive(Clone, Copy)]
struct Old {
    length: Option<Unit>,
    angle: Option<Unit>,
}

impl Old {
    fn of(&self, dim: Dim) -> Option<Unit> {
        if dim == Dim::LENGTH {
            self.length
        } else if dim == Dim::ANGLE {
            self.angle
        } else {
            None
        }
    }
}

fn times(expr: Expr, unit: Unit) -> Expr {
    match expr {
        Expr::Num { value, unit: None } => Expr::Num {
            value,
            unit: Some(unit),
        },
        other => Expr::Bin {
            op: BinOp::Mul,
            lhs: Box::new(other),
            rhs: Box::new(Expr::Num {
                value: 1.0,
                unit: Some(unit),
            }),
        },
    }
}

/// Gives the plain side of a sum with a length or an angle its unit. Returns true if it did.
fn mend_sums(expr: &mut Expr, scope: &dyn Scope, old: Old) -> bool {
    match expr {
        Expr::Num { .. } | Expr::Ident(_) => false,
        Expr::Neg(inner) => mend_sums(inner, scope, old),
        Expr::Call { args, .. } => args
            .iter_mut()
            .fold(false, |done, a| mend_sums(a, scope, old) | done),
        Expr::Bin { op, lhs, rhs } => {
            let dims = matches!(op, BinOp::Add | BinOp::Sub)
                .then(|| Some((lhs.eval(scope).ok()?.dim, rhs.eval(scope).ok()?.dim)))
                .flatten();
            let mut done = mend_sums(lhs, scope, old) | mend_sums(rhs, scope, old);
            if let Some((a, b)) = dims {
                for (side, own, other) in [(lhs, a, b), (rhs, b, a)] {
                    if own.is_none()
                        && let Some(unit) = old.of(other)
                    {
                        let plain = std::mem::replace(side.as_mut(), Expr::Ident(String::new()));
                        **side = times(plain, unit);
                        done = true;
                    }
                }
            }
            done
        }
    }
}

/// `text`, which fills a field of dimension `dim`, rewritten so that it keeps its value
/// whatever the units are; `None` if it can stay as it is. Text that does not evaluate is
/// left alone.
fn rewrite(text: &str, dim: Dim, scope: &dyn Scope, old: Old) -> Option<String> {
    let mut expr = Expr::parse(text).ok()?;
    let value = expr.eval(scope).ok()?;
    let mended = mend_sums(&mut expr, scope, old);
    match old.of(dim) {
        Some(unit) if value.dim.is_none() && value.value != 0.0 => {
            let number = match &expr {
                Expr::Num { .. } => true,
                Expr::Neg(inner) => matches!(**inner, Expr::Num { .. }),
                _ => false,
            };
            Some(if number && !mended {
                format!("{} {}", text.trim(), unit.symbol())
            } else {
                times(expr, unit).to_string()
            })
        }
        _ => mended.then(|| expr.to_string()),
    }
}

/// Rewrites the text or number in `value`, and every entry of a list.
fn field(value: &mut Value, dim: Dim, scope: &dyn Scope, old: Old) {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(list) => {
            for item in list {
                field(item, dim, scope, old);
            }
            return;
        }
        Value::Object(map) => return definition(map, scope, old),
        _ => return,
    };
    if let Some(new) = rewrite(&text, dim, scope, old) {
        *value = Value::String(new);
    }
}

/// A feature's definition, or a part of one.
fn definition(object: &mut Object, scope: &dyn Scope, old: Old) {
    for (key, value) in object.iter_mut() {
        if LENGTH_KEYS.contains(&key.as_str()) {
            field(value, Dim::LENGTH, scope, old);
        } else if ANGLE_KEYS.contains(&key.as_str()) {
            field(value, Dim::ANGLE, scope, old);
        } else {
            match value {
                Value::Object(inner) => definition(inner, scope, old),
                Value::Array(list) => {
                    for item in list {
                        if let Value::Object(inner) = item {
                            definition(inner, scope, old);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn dimension_of(item: &Value) -> Dim {
    if item.get("angle").is_some() {
        Dim::ANGLE
    } else {
        Dim::LENGTH
    }
}

/// A sketch's definition: only its dimensions hold expressions; its geometry is stored in
/// millimetres.
fn sketch(object: &mut Object, scope: &dyn Scope, old: Old) {
    let Some(items) = object.get_mut("dimensions").and_then(Value::as_array_mut) else {
        return;
    };
    for item in items {
        let dim = dimension_of(item);
        if let Some(value) = item.get_mut("value") {
            field(value, dim, scope, old);
        }
    }
}

fn part(project: &Project, part: &Part, old: Old) -> Result<Part, String> {
    if let Some(feature) = part
        .features
        .iter()
        .chain(&part.detached)
        .find(|f| !f.feature_type.as_str().starts_with("builtin/"))
    {
        return Err(format!(
            "`{}` in `{}` is a custom feature, whose numbers cannot be converted",
            feature.name, part.name
        ));
    }
    let parameters = parameter_values(project, Some(part));
    let dimensions = equations(project, part, &parameters);
    // The kind of each sketch dimension, for the configurations that change one.
    let kinds: std::collections::BTreeMap<&str, Dim> = part
        .features
        .iter()
        .chain(&part.detached)
        .filter_map(|f| f.definition.get("dimensions")?.as_array())
        .flatten()
        .filter_map(|item| Some((item.get("id")?.as_str()?, dimension_of(item))))
        .collect();
    let mut next = part.clone();
    let count = part.features.len();
    for (index, feature) in next
        .features
        .iter_mut()
        .chain(&mut next.detached)
        .enumerate()
    {
        let scope = dimensions.scope(&parameters, index.min(count));
        let feature = Arc::make_mut(feature);
        let drawn = crate::is_sketch(feature.feature_type.as_str());
        let change = if drawn { sketch } else { definition };
        change(&mut feature.definition, &scope, old);
        for configuration in &mut next.configurations {
            let Some(entry) = configuration.features.get_mut(&feature.id.to_string()) else {
                continue;
            };
            change(&mut entry.values, &scope, old);
            for (id, text) in &mut entry.dimensions {
                let dim = kinds.get(id.as_str()).copied().unwrap_or(Dim::LENGTH);
                if let Some(new) = rewrite(text, dim, &scope, old) {
                    *text = new;
                }
            }
        }
    }
    Ok(next)
}

/// `project` in `units`, with every number that was read in the old ones saying so.
///
/// # Errors
///
/// A part with a feature that is not built in: what its numbers mean is not known here.
pub fn convert_units(project: &Project, units: Units) -> Result<Project, String> {
    let old = Old {
        length: (units.length != project.units.length).then_some(project.units.length),
        angle: (units.angle != project.units.angle).then_some(project.units.angle),
    };
    let mut next = project.clone();
    next.units = units;
    if old.length.is_none() && old.angle.is_none() {
        return Ok(next);
    }
    let globals = parameter_values(project, None);
    for document in &mut next.documents {
        match document {
            Document::Part(p) => *p = Arc::new(part(project, p, old)?),
            Document::Assembly(a) => {
                let assembly = Arc::make_mut(a);
                for mate in &mut assembly.mates {
                    let dim = match mate.kind.as_str() {
                        "angle" | "hinge" => Dim::ANGLE,
                        "distance" | "rack_pinion" | "screw" => Dim::LENGTH,
                        _ => continue,
                    };
                    let mate = Arc::make_mut(mate);
                    for text in [&mut mate.value, &mut mate.min, &mut mate.max]
                        .into_iter()
                        .flatten()
                    {
                        if let Some(new) = rewrite(text, dim, &globals, old) {
                            *text = new;
                        }
                    }
                }
            }
            Document::Drawing(_) | Document::Other(_) => {}
        }
    }
    Ok(next)
}
