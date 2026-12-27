//! What the agent needs to build assemblies (task 19-3): the how-to it is given when it makes
//! or reads one, the faces of a component to mate, the mate status that goes with every change,
//! and the checks that count interference and broken mates as failures.

use std::collections::BTreeSet;

use collet_app_core::{Actor, Session, transform_of};
use collet_core::DocId;
use collet_kernel_api::Surface;
use collet_kernel_api::geom::Transform;
use serde_json::{Map, Value, json};

use crate::{Tool, ToolResult};

/// Told to a model that makes or reads an assembly. It is not in the system prompt, so that
/// work on a single part pays nothing for it.
pub(crate) const GUIDE: &str = "\
How to build an assembly. 1) Make each different part with `part_create` and features (one \
part per distinct component; a copy of it is inserted again). Give it a material \
(`material_set`) when mass matters. 2) `component_insert` with `assembly` and `document` (the \
part's id or name); the first component is fixed. Give `pose` near where it belongs: \
{\"position\": [x, y, z], \"rotation\": [1, 0, 0, 0]} (quaternion w, x, y, z). 3) \
`component_faces` lists a component's faces with where they are; use a face's `element` as \
`a` or `b` of `mate_add`. The assembly's own planes are {\"component\": [], \"datum\": \
\"XY\"} (also \"XZ\", \"YZ\", \"origin\"). Kinds: coincident, concentric, parallel, \
perpendicular, tangent, distance (`value` \"5 mm\"), angle, lock. A pin in a hole is \
concentric (the two cylinder faces) and coincident (two flat faces). 4) Every change says \
whether the mates hold and the freedom left; `assembly_mate_status` gives it in full. 5) \
Before you report, `assembly_interference` must find nothing (unless the person wants an \
overlap, such as a press fit: then say so), and `assembly_mass_properties` gives the mass. \
ISO screws, nuts, washers, pins and bearings are not modelled by hand: use \
`component_insert_standard`, or `component_fasten` to fill holes with screws.";

/// The most faces `component_faces` lists.
const MAX_FACES: usize = 300;

/// The tool that lists the faces of a component.
pub(crate) fn tool() -> Tool {
    Tool {
        name: "component_faces".into(),
        description: "The faces of one component of an assembly, where they sit in the \
                      assembly: class (plane, cylinder, cone, sphere, torus), a point, the \
                      normal or axis, the radius and the area, and the `element` that names the \
                      face in `mate_add`. Read-only."
            .into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "component": {"type": "string", "description": "The component, by id or name."},
                "assembly": {"type": "string", "description": "The assembly, if there are several."},
                "surface": {"type": "string", "enum": ["plane", "cylinder", "cone", "sphere", "torus"],
                            "description": "Only faces of this class."},
            },
            "required": ["component"],
        }),
        mutating: false,
    }
}

/// The assembly named by `wanted` (id or name), else the project's only one.
pub(crate) fn assembly_id(session: &Session, wanted: Option<&str>) -> Result<DocId, String> {
    let project = &session.bus().working().project;
    let found: Vec<DocId> = project
        .assemblies()
        .filter(|a| wanted.is_none_or(|w| a.id.to_string() == w || a.name == w))
        .map(|a| a.id.clone())
        .collect();
    match found.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err("there is no such assembly".to_owned()),
        _ => Err("name the `assembly`; there is more than one".to_owned()),
    }
}

fn round(v: f64) -> Value {
    let r = (v * 1e4).round() / 1e4;
    json!(if r == 0.0 { 0.0 } else { r })
}

fn point(p: [f64; 3]) -> Value {
    Value::Array(p.into_iter().map(round).collect())
}

/// What a face is, carried into the assembly by `to`.
fn describe(surface: &Surface, at: [f64; 3], to: &Transform) -> (&'static str, Map<String, Value>) {
    let mut out = Map::new();
    out.insert("point".into(), point(to.point(at)));
    let class = match *surface {
        Surface::Plane { normal, .. } => {
            out.insert("normal".into(), point(to.direction(normal)));
            "plane"
        }
        Surface::Cylinder {
            origin,
            axis,
            radius,
        } => {
            out.insert("axis_point".into(), point(to.point(origin)));
            out.insert("axis".into(), point(to.direction(axis)));
            out.insert("radius".into(), round(radius));
            "cylinder"
        }
        Surface::Cone { apex, axis, .. } => {
            out.insert("apex".into(), point(to.point(apex)));
            out.insert("axis".into(), point(to.direction(axis)));
            "cone"
        }
        Surface::Sphere { center, radius } => {
            out.insert("center".into(), point(to.point(center)));
            out.insert("radius".into(), round(radius));
            "sphere"
        }
        Surface::Torus { center, axis, .. } => {
            out.insert("center".into(), point(to.point(center)));
            out.insert("axis".into(), point(to.direction(axis)));
            "torus"
        }
        Surface::Other => "other",
    };
    (class, out)
}

/// `component_faces`.
pub(crate) fn faces(session: &mut Session, arguments: &Value) -> ToolResult {
    let Some(wanted) = arguments["component"].as_str() else {
        return ToolResult::error("invalid_params", "`component` must be an id or name");
    };
    let id = match assembly_id(session, arguments["assembly"].as_str()) {
        Ok(id) => id,
        Err(e) => return ToolResult::error("not_found", e),
    };
    let surface = arguments["surface"].as_str();
    let components: Vec<(String, String)> = session
        .bus()
        .working()
        .project
        .assembly(&id)
        .map(|a| {
            a.components
                .iter()
                .map(|c| (c.id.to_string(), c.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let Some((chosen, name)) = components
        .iter()
        .find(|(i, n)| i == wanted || n == wanted)
        .cloned()
    else {
        return ToolResult {
            value: json!({
                "error": format!("there is no component `{wanted}`"),
                "code": "not_found",
                "components": components.iter().map(|(i, n)| json!({"id": i, "name": n})).collect::<Vec<_>>(),
            }),
            is_error: true,
            images: Vec::new(),
        };
    };
    let display = match session.assembly_display(&id) {
        Ok(display) => display,
        Err(e) => return ToolResult::error("failed", e),
    };
    let mut list = Vec::new();
    let mut more = 0;
    let mut seen = BTreeSet::new();
    for (instance, bodies) in display.state.instances.iter().zip(&display.bodies) {
        if instance.path.first().map(ToString::to_string) != Some(chosen.clone()) {
            continue;
        }
        let chain: Vec<String> = instance.path.iter().map(ToString::to_string).collect();
        let to = transform_of(&instance.pose);
        for body in bodies.iter() {
            for face in &body.faces {
                let collet_app_core::measure::Shape::Face {
                    surface: on,
                    area,
                    point: at,
                } = &face.shape
                else {
                    continue;
                };
                let Some(named) = face.reference.get("face") else {
                    continue;
                };
                let (class, mut entry) = describe(on, *at, &to);
                if surface.is_some_and(|s| s != class)
                    || !seen.insert((chain.clone(), face.name.clone()))
                {
                    continue;
                }
                if list.len() == MAX_FACES {
                    more += 1;
                    continue;
                }
                let mut element = json!({"component": chain, "face": named});
                if let Some(pick) = face.reference.get("body") {
                    element["body"] = pick.clone();
                }
                entry.insert("surface".into(), json!(class));
                entry.insert("area".into(), round(*area));
                entry.insert("element".into(), element);
                list.push(Value::Object(entry));
            }
        }
    }
    let mut value = json!({"component": name, "faces": list});
    if more > 0 {
        value["not_listed"] = json!(more);
    }
    ToolResult::ok(value)
}

/// What goes with the result of a change to an assembly: whether the mates hold, the freedom
/// left and whatever is wrong, short enough to read every time.
pub(crate) fn summary(session: &mut Session, id: &DocId) -> Option<Value> {
    let status = session.mate_report(id)?;
    let problems: Vec<Value> = status
        .mates
        .iter()
        .filter(|m| !matches!(m.status.as_str(), "satisfied" | "suspended"))
        .map(|m| serde_json::to_value(m).unwrap_or_default())
        .collect();
    let components: Map<String, Value> = status
        .components
        .iter()
        .map(|c| (c.name.clone(), json!(c.state)))
        .collect();
    let mut out = json!({
        "mates_hold": status.ok,
        "degrees_of_freedom": status.degrees_of_freedom,
        "components": components,
    });
    if !problems.is_empty() {
        out["problems"] = json!(problems);
    }
    Some(out)
}

/// One thing wrong with an assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// What it is, without the numbers, to know it again.
    pub key: String,
    /// The sentence for the model and the person.
    pub line: String,
}

/// Mates that do not hold and components that overlap, in every assembly of the working copy.
pub fn findings(session: &mut Session) -> Vec<Finding> {
    let assemblies: Vec<(DocId, String, usize)> = session
        .bus()
        .working()
        .project
        .assemblies()
        .map(|a| (a.id.clone(), a.name.clone(), a.components.len()))
        .collect();
    let mut out = Vec::new();
    for (id, name, count) in assemblies {
        if count == 0 {
            out.push(Finding {
                key: format!("empty {id}"),
                line: format!("{name}: the assembly has no components"),
            });
            continue;
        }
        if let Some(status) = session.mate_report(&id) {
            for mate in &status.mates {
                if matches!(
                    mate.status.as_str(),
                    "conflicting" | "dangling" | "unsupported"
                ) {
                    let why = mate.why.clone().unwrap_or_else(|| mate.with.join(", "));
                    out.push(Finding {
                        key: format!("mate {id} {} {}", mate.id, mate.status),
                        line: format!("{name}: mate {} is {} ({why})", mate.name, mate.status),
                    });
                }
            }
        }
        if count < 2 {
            continue;
        }
        let Ok(result) = session.run(
            Actor::Agent,
            "assembly.interference",
            json!({"assembly": id.to_string()}),
        ) else {
            continue;
        };
        for pair in result["interferences"].as_array().into_iter().flatten() {
            let (a, b) = (
                pair["a"]["name"].as_str().unwrap_or("?"),
                pair["b"]["name"].as_str().unwrap_or("?"),
            );
            out.push(Finding {
                key: format!("overlap {id} {a} {b}"),
                line: format!(
                    "{name}: {a} and {b} overlap by {:.3} mm3 around {}",
                    pair["volume"].as_f64().unwrap_or(0.0),
                    point_of(&pair["centre"]),
                ),
            });
        }
    }
    out
}

/// How many parts the working copy has.
pub fn part_count(session: &Session) -> usize {
    session.bus().working().project.parts().count()
}

/// For a request that asked for an assembly: two or more parts were made since `before`,
/// but nothing was put together.
pub fn unassembled(session: &Session, before: usize) -> Option<Finding> {
    let project = &session.bus().working().project;
    let assembled = project.assemblies().any(|a| !a.components.is_empty());
    (!assembled && project.parts().count() >= before + 2).then(|| Finding {
        key: "unassembled".to_owned(),
        line: "the parts are built but no assembly holds them".to_owned(),
    })
}

fn point_of(value: &Value) -> String {
    let parts: Vec<String> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .map(|v| format!("{v:.2}"))
        .collect();
    format!("[{}]", parts.join(", "))
}
