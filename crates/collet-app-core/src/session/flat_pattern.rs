//! Sheet metal laid flat: `part.export_flat`, and the same pattern for the window.
//!
//! The pattern is computed from the body each time and never stored (ADR-0069).

use std::cmp::Ordering;
use std::sync::Arc;

use collet_commands::builtin::flat::{EXPORT_FLAT, ExportFlat, ExportedBend, ExportedFlat};
use collet_commands::{BusError, CommandError};
use collet_core::DocId;
use collet_core::expr::Expr;
use collet_core::units::{Dim, Unit};
use collet_doc::{AnyName, Feature, Part, Project, Selection, parameter_values};
use collet_export::{flat_bounds, flat_dxf};
use collet_kernel_api::{BendRow, BendRule, BodyId, Face, FaceId, FlatPattern, Surface};
use collet_naming::{Presence, resolve_face};
use collet_rebuild::Body;
use serde_json::Value;

use super::{Session, write_atomically};
use crate::modeling::Modeler;

/// The id of the command this module runs.
pub(super) const COMMAND: &str = EXPORT_FLAT;

/// A flat pattern and the unit its part is drawn in.
#[derive(Debug, Clone)]
pub struct FlatSheet {
    /// The pattern, millimetres.
    pub pattern: FlatPattern,
    /// The project's length unit.
    pub unit: Unit,
}

fn rejected(message: impl Into<String>) -> CommandError {
    CommandError::Rejected(message.into())
}

/// The feature type whose definition holds a sheet part's K-factor.
const BASE_FLANGE: &str = "builtin/base_flange";
/// Its K-factor when the definition leaves it out.
const DEFAULT_K: f64 = 0.44;

/// The rule the parameters give; `None` if they give none.
fn rule_of(params: &ExportFlat) -> Result<Option<BendRule>, CommandError> {
    let table = params.table.as_ref().map(|rows| {
        BendRule::Table(
            rows.iter()
                .map(|r| BendRow {
                    thickness: r.thickness,
                    radius: r.radius,
                    angle: r.angle.to_radians(),
                    allowance: r.allowance,
                })
                .collect(),
        )
    });
    let mut given = [
        params.k_factor.map(BendRule::KFactor),
        params.allowance.map(BendRule::Allowance),
        params.deduction.map(BendRule::Deduction),
        table,
    ]
    .into_iter()
    .flatten();
    match (given.next(), given.next()) {
        (rule, None) => Ok(rule),
        _ => Err(CommandError::InvalidParams(
            "give only one of `k_factor`, `allowance`, `deduction` or `table`".to_owned(),
        )),
    }
}

/// The feature type that makes a sheet of a solid from elsewhere.
const CONVERT: &str = "builtin/convert_to_sheet";

/// The last conversion of `body` to sheet metal and the face it keeps, if there is one.
fn converted<'a>(
    part: &'a Part,
    body: &Arc<Body>,
    visible: &[BodyId],
) -> Option<(&'a Feature, FaceId)> {
    part.features
        .iter()
        .rev()
        .filter(|f| !f.suppressed && f.feature_type.as_str() == CONVERT)
        .find_map(|feature| {
            let face = feature.definition.get("face")?.get(0)?;
            let found = named_face(face, std::slice::from_ref(body), visible).ok()?;
            Some((&**feature, found.1))
        })
}

/// The K-factor of the sheet metal feature that says what a body is: the one that converted
/// it, or else the base flange that made it.
fn sheet_k(project: &Project, part: &Part, body: &Arc<Body>, visible: &[BodyId]) -> Option<f64> {
    let feature = match converted(part, body, visible) {
        Some((feature, _)) => feature,
        None => part
            .features
            .iter()
            .find(|f| f.id == body.key.feature && f.feature_type.as_str() == BASE_FLANGE)
            .map(|f| &**f)?,
    };
    match feature.definition.get("k_factor") {
        None => Some(DEFAULT_K),
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(text)) => Expr::parse(text)
            .ok()?
            .eval_in(
                &parameter_values(project, Some(part)),
                Dim::NONE,
                None,
                None,
            )
            .ok()
            .map(|q| q.value),
        Some(_) => None,
    }
}

/// Orders flat faces so that the choice never depends on the kernel's numbering: the larger,
/// then the one facing more upwards, then the one standing higher (by z, then y, then x).
fn preference(face: &Face) -> Option<[f64; 7]> {
    let Surface::Plane { normal, .. } = face.surface else {
        return None;
    };
    // Rounded, so that two sides of the same sheet tie on area.
    let area = (face.area * 1e3).round();
    let p = face.point;
    Some([area, normal[2], normal[1], normal[0], p[2], p[1], p[0]])
}

fn best(a: &[f64; 7], b: &[f64; 7]) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(x, y)| x.total_cmp(y))
        .find(|o| o.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// The body and face a selection names.
fn named_face(
    face: &Value,
    bodies: &[Arc<Body>],
    visible: &[BodyId],
) -> Result<(Arc<Body>, FaceId), CommandError> {
    let Ok(Selection::Ref {
        name: AnyName::Face(name),
        body: picked,
        ..
    }) = Selection::from_json(face)
    else {
        return Err(CommandError::InvalidParams(
            "`face` must be a selection of one face by name".to_owned(),
        ));
    };
    let mut found = Vec::new();
    for body in bodies {
        let wanted = picked
            .as_ref()
            .is_none_or(|p| p.feature == body.key.feature && p.slot == body.key.slot);
        if wanted && visible.contains(&body.kernel) {
            let faces = resolve_face(&body.names, &name, &|_| Presence::Built).entities();
            found.extend(faces.into_iter().map(|f| (body.clone(), f)));
        }
    }
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(rejected("the face is not on a visible body of the part")),
        _ => Err(rejected("the name stands for several faces; pick one")),
    }
}

/// The sheet body and its largest flat face, when none was picked.
fn chosen_face(
    part: &Part,
    bodies: &[Arc<Body>],
    visible: &[BodyId],
) -> Result<(Arc<Body>, FaceId), CommandError> {
    let shown: Vec<&Arc<Body>> = bodies
        .iter()
        .filter(|b| visible.contains(&b.kernel))
        .collect();
    let sheets: Vec<&&Arc<Body>> = shown
        .iter()
        .filter(|b| {
            converted(part, b, visible).is_some()
                || part
                    .features
                    .iter()
                    .any(|f| f.id == b.key.feature && f.feature_type.as_str() == BASE_FLANGE)
        })
        .collect();
    let body = match (sheets.as_slice(), shown.as_slice()) {
        ([one], _) => **one,
        ([], [one]) => *one,
        _ => return Err(rejected("pick a face of the body to flatten")),
    };
    Ok((body.clone(), face_of(part, body, visible)?))
}

/// The face of a sheet body that stays when it is laid flat.
fn face_of(part: &Part, body: &Arc<Body>, visible: &[BodyId]) -> Result<FaceId, CommandError> {
    // A converted body says which face stays.
    if let Some((_, face)) = converted(part, body, visible) {
        return Ok(face);
    }
    let face = body
        .topology
        .faces
        .iter()
        .zip(0..)
        .filter_map(|(face, i)| Some((preference(face)?, FaceId(i))))
        .max_by(|a, b| best(&a.0, &b.0))
        .ok_or_else(|| rejected("the body has no flat face"))?;
    Ok(face.1)
}

/// Every visible sheet body of `part` laid flat: those of a base flange and the converted
/// ones.
pub(crate) fn unfold_sheets(
    modeler: &mut Modeler,
    project: &Project,
    part: &Part,
    bodies: &[Arc<Body>],
    visible: &[BodyId],
) -> Result<Vec<FlatPattern>, String> {
    bodies
        .iter()
        .filter(|b| visible.contains(&b.kernel))
        .filter(|b| {
            converted(part, b, visible).is_some()
                || part
                    .features
                    .iter()
                    .any(|f| f.id == b.key.feature && f.feature_type.as_str() == BASE_FLANGE)
        })
        .map(|body| {
            let from = face_of(part, body, visible).map_err(|e| e.to_string())?;
            unfold(modeler, project, part, body, from, None).map_err(|e| e.to_string())
        })
        .collect()
}

/// The flat pattern of the sheet body among `bodies`, seen from its largest flat face, by
/// `k_factor` or else the base flange's: what a flat pattern view shows.
pub(crate) fn unfold_part(
    modeler: &mut Modeler,
    project: &Project,
    part: &Part,
    bodies: &[Arc<Body>],
    k_factor: Option<f64>,
) -> Result<(BodyId, FlatPattern), String> {
    let visible: Vec<BodyId> = bodies.iter().map(|b| b.kernel).collect();
    let (body, from) = chosen_face(part, bodies, &visible).map_err(|e| e.to_string())?;
    let rule = k_factor.map(BendRule::KFactor);
    let pattern =
        unfold(modeler, project, part, &body, from, rule.as_ref()).map_err(|e| e.to_string())?;
    Ok((body.kernel, pattern))
}

/// `body` laid flat about its face `from`.
fn unfold(
    modeler: &mut Modeler,
    project: &Project,
    part: &Part,
    body: &Arc<Body>,
    from: FaceId,
    rule: Option<&BendRule>,
) -> Result<FlatPattern, CommandError> {
    let rule = match rule {
        Some(rule) => rule.clone(),
        None => {
            BendRule::KFactor(sheet_k(project, part, body, &[body.kernel]).ok_or_else(|| {
                rejected(
                    "the body has no base flange and was not converted to sheet metal; give \
                 `k_factor` or another bend rule",
                )
            })?)
        }
    };
    let unit = project.units.length;
    modeler
        .engine_mut()
        .kernel_mut()
        .unfold(body.kernel, from, &rule)
        .map_err(|e| {
            rejected(format!(
                "the body cannot be laid flat: {}",
                in_unit(&e.to_string(), unit)
            ))
        })
}

/// A kernel message with its millimetre values written in the part's unit.
fn in_unit(message: &str, unit: Unit) -> String {
    if unit == Unit::Mm {
        return message.to_owned();
    }
    let mut words: Vec<String> = message.split(' ').map(str::to_owned).collect();
    for i in 1..words.len() {
        let after = words[i].strip_prefix("mm");
        let Some(after) = after.filter(|a| a.chars().all(|c| !c.is_alphanumeric())) else {
            continue;
        };
        let number = words[i - 1].trim_start_matches('(');
        let Ok(value) = number.parse::<f64>() else {
            continue;
        };
        let open = &words[i - 1][..words[i - 1].len() - number.len()];
        let after = format!("{}{after}", unit.symbol());
        words[i - 1] = format!("{open}{:.4}", value / unit.scale());
        words[i] = after;
    }
    words.join(" ")
}

impl Session {
    /// A body of `part` laid flat as the working copy stands. `part` is the project's only
    /// part if left out; `face` the largest flat face of the sheet body; `rule` the base
    /// flange's K-factor.
    pub fn flat_pattern(
        &mut self,
        part: Option<&DocId>,
        face: Option<&Value>,
        rule: Option<&BendRule>,
    ) -> Result<FlatSheet, CommandError> {
        let snapshot = self.bus().working().clone();
        let project = snapshot.effective_project();
        let unit = project.units.length;
        let part = match part {
            Some(id) => project.part(id),
            None => {
                let mut all = project.parts();
                match (all.next(), all.next()) {
                    (Some(only), None) => Some(only),
                    _ => None,
                }
            }
        }
        .ok_or_else(|| rejected("say which `part`"))?;
        let modeler = self.modeler();
        let (state, visible) = modeler.step_bodies(&snapshot, &part.id).map_err(rejected)?;
        let (body, from) = match face {
            Some(face) => named_face(face, state.bodies(), &visible)?,
            None => chosen_face(part, state.bodies(), &visible)?,
        };
        let pattern = unfold(modeler, &project, part, &body, from, rule)?;
        Ok(FlatSheet { pattern, unit })
    }

    pub(super) fn export_flat(&mut self, params: Value) -> Result<Value, BusError> {
        let params: ExportFlat = serde_json::from_value(params)
            .map_err(|e| CommandError::InvalidParams(e.to_string()))?;
        let rule = rule_of(&params)?;
        let sheet = self.flat_pattern(params.part.as_ref(), params.face.as_ref(), rule.as_ref())?;
        let target = crate::export::resolve(self, &params.path);
        let bytes = flat_dxf(&sheet.pattern, sheet.unit).map_err(|e| rejected(e.to_string()))?;
        write_atomically(&target, &bytes)
            .map_err(|e| rejected(format!("cannot write `{}`: {e}", target.display())))?;
        let (low, high) = flat_bounds(&sheet.pattern).unwrap_or_default();
        let result = ExportedFlat {
            path: target.display().to_string(),
            units: sheet.unit.symbol().to_owned(),
            thickness: sheet.pattern.thickness,
            width: high[0] - low[0],
            height: high[1] - low[1],
            bends: sheet
                .pattern
                .bends
                .iter()
                .map(|b| ExportedBend {
                    angle: b.angle.abs().to_degrees(),
                    up: b.angle >= 0.0,
                    radius: b.radius,
                    allowance: b.allowance,
                })
                .collect(),
            bytes: bytes.len() as u64,
        };
        Ok(serde_json::to_value(result).map_err(|e| rejected(e.to_string()))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_lengths_are_told_in_the_parts_unit() {
        let message = "no line (thickness 25.400 mm, inside radius 2.540 mm, angle 90 degrees)";
        assert_eq!(in_unit(message, Unit::Mm), message);
        assert_eq!(
            in_unit(message, Unit::In),
            "no line (thickness 1.0000 in, inside radius 0.1000 in, angle 90 degrees)"
        );
    }
}
