//! `frame_from_loads`: a welded frame proposed from the loads it has to carry. The planning is
//! `collet_features::plan_frame`; this makes its parameters, 3D sketch and structural members
//! with ordinary registry commands, so the person can edit every one.

use collet_app_core::{FrameLoad, FramePlan, FrameSpec, Session, plan_frame};
use serde_json::{Value, json};

use crate::Tool;

/// The tool.
pub(crate) fn tool() -> Tool {
    Tool {
        name: "frame_from_loads".into(),
        description: "Proposes a welded frame for loads and builds it: four posts, a top frame \
                      and cross beams under the loads, one square tube sized by a hand \
                      calculation, as a 3D sketch and a structural member with parameters \
                      frame_length, frame_width and frame_height. Loads rest on top, all at one \
                      height; Z is up. Tell the person it is an estimate: static vertical loads \
                      only, no bracing, welds or sideways load."
            .into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "part": {"type": "string", "description": "Name for a new part, or an existing part's id or name."},
                "loads": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "at": {"type": "array", "items": {"type": "number"}, "description": "[x, y, z] in mm; z is the top of the frame."},
                            "mass_kg": {"type": "number"},
                        },
                        "required": ["at", "mass_kg"],
                    },
                },
                "floor_z": {"type": "number", "description": "Where the posts stand, mm (default 0)."},
                "outline": {"type": "array", "items": {"type": "number"}, "description": "[x0, y0, x1, y1] of the posts' centres, mm; default the box round the loads."},
                "size": {"type": "string", "description": "An SHS to use instead of the lightest that passes, such as `SHS 40x40x3`."},
            },
            "required": ["loads"],
        }),
        mutating: true,
    }
}

fn numbers<const N: usize>(value: &Value, what: &str) -> Result<[f64; N], String> {
    value
        .as_array()
        .and_then(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
        .and_then(|a| <[f64; N]>::try_from(a).ok())
        .ok_or_else(|| format!("`{what}` is {N} numbers"))
}

fn spec(arguments: &Value) -> Result<FrameSpec, String> {
    let loads = arguments["loads"]
        .as_array()
        .ok_or("`loads` is a list of {at, mass_kg}")?
        .iter()
        .map(|load| {
            Ok(FrameLoad {
                at: numbers(&load["at"], "at")?,
                mass_kg: load["mass_kg"].as_f64().ok_or("`mass_kg` is a number")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let floor = match &arguments["floor_z"] {
        Value::Null => 0.0,
        other => other.as_f64().ok_or("`floor_z` is a number")?,
    };
    let outline = match &arguments["outline"] {
        Value::Null => None,
        other => Some(numbers(other, "outline")?),
    };
    Ok(FrameSpec {
        loads,
        floor,
        outline,
        size: arguments["size"].as_str().map(str::to_owned),
        parameters: ["frame_length", "frame_width", "frame_height"].map(str::to_owned),
    })
}

fn execute(session: &mut Session, command: &str, params: Value) -> Result<Value, String> {
    session
        .execute(command, params)
        .map_err(|e| format!("{command}: {e}"))
}

/// The id of the part named or identified by `wanted`, made if there is none; and the names
/// its parameters already take.
fn open_part(session: &mut Session, wanted: Option<&str>) -> Result<(Value, Vec<String>), String> {
    let project = &session.bus().working().project;
    let found = match wanted {
        Some(w) => project
            .parts()
            .find(|p| p.id.to_string() == w || p.name.eq_ignore_ascii_case(w)),
        None => {
            let mut parts = project.parts();
            match (parts.next(), parts.next()) {
                (only, None) => only,
                _ => return Err("name the `part`; there is more than one".to_owned()),
            }
        }
    };
    let found = found.map(|p| {
        let names = p.parameters.iter().chain(&project.parameters);
        (
            json!(p.id.to_string()),
            names.map(|p| p.name.clone()).collect(),
        )
    });
    if let Some(found) = found {
        return Ok(found);
    }
    let taken = project.parameters.iter().map(|p| p.name.clone()).collect();
    let made = execute(
        session,
        "part.create",
        json!({"name": wanted.unwrap_or("Frame")}),
    )?;
    Ok((made["id"].clone(), taken))
}

fn report(plan: &FramePlan) -> Vec<Value> {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    plan.checks
        .iter()
        .map(|c| {
            json!({
                "member": c.member,
                "span_mm": round(c.span),
                "stress_mpa": round(c.stress),
                "sag_mm": round(c.sag),
                "used_of_limit": round(c.used),
            })
        })
        .collect()
}

/// Runs the tool inside the transaction open on `session`.
pub(crate) fn run(session: &mut Session, arguments: &Value) -> Result<Value, String> {
    let mut spec = spec(arguments)?;
    // Planned first, so that a frame that cannot be made changes nothing.
    plan_frame(&spec)?;
    let wanted = arguments["part"].as_str().map(str::trim);
    let (part, taken) = open_part(session, wanted.filter(|w| !w.is_empty()))?;
    for name in &mut spec.parameters {
        let stem = name.clone();
        let mut n = 2;
        while taken.contains(name) {
            *name = format!("{stem}{n}");
            n += 1;
        }
    }
    let plan = plan_frame(&spec)?;
    for (name, value) in spec.parameters.iter().zip(plan.values) {
        let expr = format!("{} mm", (value * 1000.0).round() / 1000.0);
        execute(
            session,
            "parameter.set",
            json!({"part": part, "name": name, "expr": expr}),
        )?;
    }
    let mut feature = |kind: &str, name: &str, definition: Value| {
        let params = json!({"part": part, "type": kind, "name": name, "definition": definition});
        execute(session, "feature.create", params)
    };
    let sketch = feature("builtin/sketch3d", "Frame lines", plan.sketch.clone())?;
    feature(
        "builtin/structural_member",
        "Frame",
        json!({"path": {"sketch": sketch["id"]}, "size": plan.size, "corner": "miter"}),
    )?;
    Ok(json!({
        "part": part,
        "size": plan.size,
        "passes": plan.passes,
        "cross_beams": plan.cross_beams,
        "steel_mass_kg": (plan.mass_kg * 100.0).round() / 100.0,
        "parameters": spec.parameters,
        "checks": report(&plan),
        "basis": "Estimate: S235, static vertical loads and own weight, stress to 157 MPa, beam \
                  sag to span/300, post buckling factor 3. Not checked: sideways loads, \
                  bracing, welds, connections, feet.",
    }))
}
