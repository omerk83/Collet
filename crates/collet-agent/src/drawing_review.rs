//! `design_review` (task 22-3): what in a part may be hard or costly to make, read from its
//! features. It is advice from rules of thumb for machining and printing, not a check the
//! part must pass.

use std::sync::Arc;

use collet_app_core::{Session, hole_dims};
use collet_core::{Expr, Unit};
use collet_doc::{Feature, Part, Project, parameter_values};
use serde_json::{Map, Value, json};

use crate::{Tool, ToolResult};

/// A hole deeper than this many diameters needs care; deeper than [`VERY_DEEP`], a special
/// drill.
const DEEP: f64 = 5.0;
const VERY_DEEP: f64 = 10.0;
/// The smallest hole, wall and round that are ordinary, in millimetres.
const SMALL_HOLE: f64 = 1.0;
const THIN_WALL: f64 = 0.8;
const SMALL_ROUND: f64 = 0.5;

/// The tool that reviews a design.
pub(crate) fn tool() -> Tool {
    Tool {
        name: "design_review".into(),
        description: "Reviews parts for features that are hard or costly to make (deep or \
                      tiny holes, taps with no run-out, flat-bottomed holes, thin walls, tiny \
                      rounds, no material). Read-only advice to report to the person."
            .into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "part": {"type": "string", "description": "Only this part, by id or name."},
            },
        }),
        mutating: false,
    }
}

/// The `design_review` tool.
pub(crate) fn review(session: &mut Session, arguments: &Value) -> ToolResult {
    let project: &Project = &session.bus().working().project;
    let wanted = arguments["part"].as_str();
    let parts: Vec<&Arc<Part>> = project
        .parts()
        .filter(|p| wanted.is_none_or(|w| p.id.to_string() == w || p.name == w))
        .collect();
    if parts.is_empty() {
        return ToolResult::error("not_found", "there is no such part");
    }
    let findings: Vec<Value> = parts
        .iter()
        .map(|part| json!({"part": part.name, "findings": part_findings(project, part)}))
        .collect();
    ToolResult::ok(json!({
        "parts": findings,
        "not_checked": "sharp internal corners, tool access, undercuts, draft",
    }))
}

/// The findings of one part.
pub(crate) fn part_findings(project: &Project, part: &Part) -> Vec<String> {
    let values = parameter_values(project, Some(part));
    let length = |value: Option<&Value>| -> Option<f64> {
        Expr::parse(value?.as_str()?)
            .ok()?
            .eval(&values)
            .ok()?
            .in_unit(Unit::Mm)
            .map(f64::abs)
    };
    let mut out = Vec::new();
    for feature in part.features.iter().filter(|f| !f.suppressed) {
        let definition: Map<String, Value> = feature.definition.clone().into_iter().collect();
        let name = &feature.name;
        match feature.feature_type.as_str() {
            "builtin/hole" => hole(feature, &definition, &length, &mut out),
            "builtin/shell" | "builtin/rib" => {
                thin(name, length(definition.get("thickness")), &mut out);
            }
            "builtin/extrude" => thin(name, length(definition.get("thickness")), &mut out),
            "builtin/fillet" | "builtin/face_fillet" => {
                for key in ["radius", "radius2"] {
                    if let Some(r) = length(definition.get(key))
                        && r < SMALL_ROUND
                    {
                        out.push(format!(
                            "`{name}` rounds to {r} mm, smaller than a usual tool or nozzle"
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    if part.material.is_none() {
        out.push("the part has no material, so the drawing cannot state one".to_owned());
    }
    out
}

fn thin(name: &str, thickness: Option<f64>, out: &mut Vec<String>) {
    if let Some(t) = thickness
        && t < THIN_WALL
    {
        out.push(format!(
            "`{name}` leaves a wall of {t} mm; under {THIN_WALL} mm is hard to machine or print"
        ));
    }
}

fn hole(
    feature: &Feature,
    definition: &Map<String, Value>,
    length: &dyn Fn(Option<&Value>) -> Option<f64>,
    out: &mut Vec<String>,
) {
    // The feature's own settings, then each hole that is changed from them.
    let mut specs = vec![definition.clone()];
    if let Some(overrides) = definition.get("overrides").and_then(Value::as_object) {
        for changed in overrides.values().filter_map(Value::as_object) {
            if changed.get("skip").and_then(Value::as_str) == Some("yes") {
                continue;
            }
            let mut spec = definition.clone();
            spec.extend(changed.clone());
            specs.push(spec);
        }
    }
    let mut said = Vec::new();
    for spec in specs {
        let word = |key: &str, default: &'static str| {
            spec.get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
                .to_owned()
        };
        let (kind, size, fit) = (
            word("kind", "simple"),
            word("size", "M6"),
            word("fit", "normal"),
        );
        let diameter = hole_dims(&kind, &size, &fit)
            .map(|d| d.diameter)
            .or_else(|| length(spec.get("diameter")));
        let Some(d) = diameter else { continue };
        let name = &feature.name;
        if d < SMALL_HOLE {
            said.push(format!(
                "`{name}` drills {d} mm, smaller than usual drills and printers"
            ));
        }
        if word("end", "through") != "blind" {
            continue;
        }
        let Some(depth) = length(spec.get("depth")) else {
            continue;
        };
        let ratio = depth / d;
        if ratio > VERY_DEEP {
            said.push(format!(
                "`{name}` is {ratio:.0} diameters deep: it needs a long or gun drill"
            ));
        } else if ratio > DEEP {
            said.push(format!(
                "`{name}` is {ratio:.0} diameters deep: expect peck drilling"
            ));
        }
        if word("point", "flat") == "flat" {
            said.push(format!(
                "`{name}` has a flat bottom; a drill leaves a 118° point, so choose `point` \
                 118 unless the flat is needed"
            ));
        }
        if kind == "tapped" && length(spec.get("thread_depth")).is_none_or(|t| t >= depth - 1e-9) {
            said.push(format!(
                "`{name}` is tapped to its full depth: leave room below the thread for the tap"
            ));
        }
    }
    said.sort();
    said.dedup();
    out.extend(said);
}
