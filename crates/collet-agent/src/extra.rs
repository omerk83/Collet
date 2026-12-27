//! The tools that are not registry commands: `rebuild`, `undo`, `redo`, `save`,
//! `feature_schema`, `mass_properties`.

use collet_app_core::{EntityKind, KindInfo, Param, ParamKind, Session};
use serde_json::{Map, Value, json};

use crate::{Action, Tool, ToolResult, guide};

fn object_schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
        "required": required,
    })
}

/// The extra tools and how each is carried out.
pub(crate) fn tools(_kinds: &[KindInfo], saves: bool) -> Vec<(Tool, Action)> {
    let then = if saves { ", saves," } else { "" };
    let save = if saves {
        "Writes the project to its folder. Every change is already saved when its tool \
         returns; this is only needed after an error said `not saved`."
    } else {
        "Writes the project to its folder. In the window the user saves; call this only when \
         they ask you to."
    };
    let no_params = || object_schema(json!({}), &[]);
    vec![
        (
            Tool {
                name: "rebuild".into(),
                description: "Builds every part and returns the status of every feature (built, \
                              or error with its message) and the volume, area and validity of \
                              every body."
                    .into(),
                input_schema: no_params(),
                mutating: false,
            },
            Action::Rebuild,
        ),
        (
            Tool {
                name: "undo".into(),
                description: format!(
                    "Takes back the last change (one tool call is one step){then} and returns \
                     the rebuild status."
                ),
                input_schema: no_params(),
                mutating: true,
            },
            Action::Undo,
        ),
        (
            Tool {
                name: "redo".into(),
                description: format!(
                    "Does again the last change that `undo` took back{then} and returns the \
                     rebuild status."
                ),
                input_schema: no_params(),
                mutating: true,
            },
            Action::Redo,
        ),
        (
            Tool {
                name: "save".into(),
                description: save.into(),
                input_schema: no_params(),
                mutating: true,
            },
            Action::Save,
        ),
        (
            Tool {
                name: "feature_schema".into(),
                description: "The inputs of a feature type: what `definition` of \
                              `feature_create` holds. Without `type`, the list of feature \
                              types."
                    .into(),
                input_schema: object_schema(
                    json!({"type": {
                        "type": "string",
                        "description": "The feature type, such as `builtin/extrude` or a \
                                        script's `script/project/<id>@<version>`.",
                    }}),
                    &[],
                ),
                mutating: false,
            },
            Action::FeatureSchema,
        ),
        (
            Tool {
                name: "script_feature_write".into(),
                description: guide::SCRIPT_FEATURES.into(),
                input_schema: object_schema(
                    json!({
                        "name": {
                            "type": "string",
                            "pattern": "^[a-z0-9-]+\\.ts$",
                            "description": "The file in `scripts/`, such as `counterbore.ts`. \
                                            Writing a name again replaces the file.",
                        },
                        "source": {
                            "type": "string",
                            "description": "The whole TypeScript file.",
                        },
                    }),
                    &["name", "source"],
                ),
                mutating: true,
            },
            Action::ScriptWrite,
        ),
        (
            Tool {
                name: "mass_properties".into(),
                description: "Volume (mm³), surface area (mm²) and centre of mass (mm) of every \
                              body as last built, with totals per part; the mass comes from \
                              `density`, or else from the materials set on the part. Moments of inertia and the bounding box are not \
                              available yet."
                    .into(),
                input_schema: object_schema(
                    json!({
                        "part": {
                            "type": "string",
                            "description": "Only this part. Leave out for every part.",
                        },
                        "density": {
                            "type": "number",
                            "exclusiveMinimum": 0,
                            "description": "Density in g/cm³ (steel 7.85, aluminium 2.70, PLA 1.24).",
                        },
                    }),
                    &[],
                ),
                mutating: false,
            },
            Action::MassProperties,
        ),
        (
            Tool {
                name: "view_picture".into(),
                description: "A picture of the model as it is built now, from a standard view or \
                              a direction, with the same drawing as the window. Use it to look \
                              at what you made before you report, and after a change that \
                              could look wrong. Read-only."
                    .into(),
                input_schema: object_schema(
                    json!({
                        "view": {
                            "description": "A view name (front, back, left, right, top, \
                                            bottom, isometric) or the direction `[x, y, z]` \
                                            the camera looks along (Z is up). Default isometric.",
                            "anyOf": [{"type": "string"}, {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}],
                        },
                        "width": {"type": "integer", "minimum": 64, "maximum": 2048, "description": "Pixels; default 800."},
                        "height": {"type": "integer", "minimum": 64, "maximum": 2048, "description": "Pixels; default 600."},
                        "part": {"type": "string", "description": "Only this part. Leave out for every part."},
                    }),
                    &[],
                ),
                mutating: false,
            },
            Action::ViewPicture,
        ),
        (
            Tool {
                name: "section_picture".into(),
                description: "A picture of the model cut by a plane. The side the plane's normal \
                              points to is taken away and you look at the cut from there. Read-only."
                    .into(),
                input_schema: object_schema(
                    json!({
                        "plane": {
                            "type": "object",
                            "description": "`{\"axis\": \"z\", \"offset\": 10}` cuts at Z = 10 mm and \
                                            takes away the +Z side (`\"flip\": true` the other), or \
                                            `{\"point\": [x, y, z], \"normal\": [x, y, z]}`.",
                        },
                        "view": {
                            "description": "As in `view_picture`. Default: looking at the cut.",
                            "anyOf": [{"type": "string"}, {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}],
                        },
                        "width": {"type": "integer", "minimum": 64, "maximum": 2048},
                        "height": {"type": "integer", "minimum": 64, "maximum": 2048},
                        "part": {"type": "string", "description": "Only this part."},
                    }),
                    &["plane"],
                ),
                mutating: false,
            },
            Action::SectionPicture,
        ),
        (
            Tool {
                name: "selection".into(),
                description: "What the person has selected in the window's 3D view, as names: \
                              faces, edges and vertices with their `name` and `reference` (a \
                              selection that feature inputs take). Use it when they say \
                              \"this face\" or \"these edges\". Read-only."
                    .into(),
                input_schema: no_params(),
                mutating: false,
            },
            Action::Selection,
        ),
        (
            Tool {
                name: "measure".into(),
                description: "Measures the model as last built. `what`: `distance` (shortest, \
                              between any two of face, edge, vertex), `angle` (between flat \
                              faces or straight edges, degrees), `area` (a face, mm²), \
                              `volume` (all parts or one, mm³) and `thickness` (the wall between \
                              two faces, mm). Name faces and edges as in the tree or as \
                              `selection` gives them. Read-only."
                    .into(),
                input_schema: object_schema(
                    json!({
                        "what": {"type": "string", "enum": ["distance", "angle", "area", "volume", "thickness"]},
                        "a": {"description": "A face, edge or vertex: its name as text, or `{\"face\": name}`, or a `reference` from `selection`."},
                        "b": {"description": "The second one, for distance, angle and thickness."},
                        "part": {"type": "string", "description": "For `volume`: only this part."},
                    }),
                    &["what"],
                ),
                mutating: false,
            },
            Action::Measure,
        ),
    ]
}

/// `feature_schema`: the inputs of one feature type as a JSON Schema of its definition.
pub(crate) fn feature_schema(kinds: &[KindInfo], arguments: &Value) -> ToolResult {
    let types = || -> Vec<Value> {
        kinds
            .iter()
            .map(|k| json!({"type": k.type_name, "label": k.label}))
            .collect()
    };
    let wanted = match arguments.get("type") {
        None | Some(Value::Null) => return ToolResult::ok(json!({"types": types()})),
        Some(Value::String(wanted)) => wanted,
        Some(_) => {
            return ToolResult::error("invalid_params", "`type` must be a feature type name");
        }
    };
    let Some(kind) = kinds.iter().find(|k| &k.type_name == wanted) else {
        return ToolResult {
            value: json!({
                "error": format!("there is no feature type `{wanted}`"),
                "code": "not_found",
                "types": types(),
            }),
            is_error: true,
            images: Vec::new(),
        };
    };
    if kind.type_name == "builtin/sketch" {
        return ToolResult::ok(json!({
            "type": kind.type_name,
            "label": kind.label,
            "definition": guide::SKETCH,
        }));
    }
    if kind.type_name == "builtin/sketch3d" {
        return ToolResult::ok(json!({
            "type": kind.type_name,
            "label": kind.label,
            "definition": guide::SKETCH3D,
        }));
    }
    let mut properties = Map::new();
    let mut required = Vec::new();
    for param in &kind.params {
        properties.insert(param.key.clone(), param_schema(param));
        if param.required {
            required.push(param.key.as_str());
        }
    }
    ToolResult::ok(json!({
        "type": kind.type_name,
        "label": kind.label,
        "definition": object_schema(Value::Object(properties), &required),
    }))
}

fn param_schema(param: &Param) -> Value {
    let about = |more: &str| {
        let mut text = format!("{}: {}", param.label, param.help);
        if !more.is_empty() {
            text = format!("{text} {more}");
        }
        for (key, words) in &param.when {
            text = format!("{text} Only with `{key}` = {}.", words.join(" or "));
        }
        text
    };
    match &param.kind {
        ParamKind::Length { default } => {
            let mut schema = json!({
                "type": "string",
                "description": about("A length expression with units, such as `10 mm` or `width / 2`."),
            });
            // An empty default means the input is left out.
            if !default.is_empty() {
                schema["default"] = json!(default);
            }
            schema
        }
        ParamKind::Number { default } => json!({
            "type": "string",
            "description": about("A number expression without units, such as `6`."),
            "default": default,
        }),
        ParamKind::Feature => json!({
            "type": "string",
            "description": about("The id of a feature of this part."),
        }),
        ParamKind::Part => json!({
            "type": "string",
            "description": about("The id of another part of the project."),
        }),
        ParamKind::Angle { default } => json!({
            "type": "string",
            "description": about("An angle expression with units, such as `360 deg` or `turn / 2`."),
            "default": default,
        }),
        ParamKind::SketchLine { profile } => json!({
            "type": "object",
            "description": about(&format!(
                "`{{\"line\": <entity id>}}`: a line entity of the sketch named in `{profile}`, \
                 by its id (as `feature_get` on the sketch lists its entities)."
            )),
            "properties": {"line": {"type": "string"}},
            "required": ["line"],
        }),
        ParamKind::Choice { options, default } => json!({
            "type": "string",
            "enum": options,
            "description": about(""),
            "default": default,
        }),
        ParamKind::Profile => json!({
            "type": "object",
            "description": about(guide::PROFILE),
            "properties": {
                "sketch": {"type": "string"},
                "regions": {"type": "array", "items": {"type": "array", "items": {"type": "string"}}},
            },
            "required": ["sketch"],
        }),
        ParamKind::Instances => json!({
            "type": "array",
            "items": {"anyOf": [
                {"type": "integer", "minimum": 1},
                {"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2},
            ]},
            "description": about("`i` for the first row, `[i, j]` in a grid; the seed is 0."),
        }),
        ParamKind::Select { entity, .. } => {
            let what = match entity {
                EntityKind::Face => "faces",
                EntityKind::Edge => "edges",
                EntityKind::Vertex => "vertices",
            };
            json!({
                "type": "array",
                "items": {"type": "object"},
                "minItems": 1,
                "description": about(&format!("Picks {what}. {}", guide::SELECTION)),
            })
        }
    }
}

/// `mass_properties`: what the kernel measures on the bodies of the last build.
pub(crate) fn mass_properties(session: &mut Session, arguments: &Value) -> ToolResult {
    let part = match arguments.get("part") {
        None | Some(Value::Null) => None,
        Some(Value::String(part)) => Some(part.clone()),
        Some(_) => return ToolResult::error("invalid_params", "`part` must be a part id"),
    };
    let density = match arguments.get("density") {
        None | Some(Value::Null) => None,
        Some(value) => match value.as_f64() {
            Some(d) if d.is_finite() && d > 0.0 => Some(d),
            _ => return ToolResult::error("invalid_params", "`density` must be above 0"),
        },
    };
    let snapshot = session.bus().working().clone();
    let states = session.modeler().rebuild(&snapshot);
    let project = snapshot.effective_project();
    if let Some(part) = &part
        && !states.iter().any(|s| &s.part.to_string() == part)
    {
        return ToolResult::error("not_found", format!("part `{part}` does not exist"));
    }
    let kernel = session.modeler().engine().kernel();
    let mut parts = Vec::new();
    for state in &states {
        let id = state.part.to_string();
        if part.as_ref().is_some_and(|p| p != &id) {
            continue;
        }
        let mut bodies = Vec::new();
        let (mut volume, mut area, mut moment) = (0.0, 0.0, [0.0; 3]);
        // Grams, and whether every body had a density.
        let (mut grams, mut weighed) = (0.0, true);
        for body in state.bodies() {
            match kernel.mass_properties(body.kernel) {
                Ok(m) => {
                    volume += m.volume;
                    area += m.area;
                    for (sum, c) in moment.iter_mut().zip(m.centroid) {
                        *sum += c * m.volume;
                    }
                    let mut out = json!({
                        "feature": body.key.feature.to_string(),
                        "volume": m.volume,
                        "area": m.area,
                        "centre_of_mass": m.centroid,
                    });
                    let own = project.part(&state.part).and_then(|p| {
                        let key = collet_doc::body_key(&body.key.feature, body.key.slot);
                        p.material_of(&key).map(|m| m.density)
                    });
                    if let Some(d) = density.or(own) {
                        // g/cm³ × mm³ = 1e-3 g.
                        out["mass_g"] = json!(m.volume * d * 1e-3);
                        grams += m.volume * d * 1e-3;
                    } else {
                        weighed = false;
                    }
                    bodies.push(out);
                }
                Err(e) => bodies.push(json!({
                    "feature": body.key.feature.to_string(),
                    "error": e.to_string(),
                })),
            }
        }
        let mut total = json!({"volume": volume, "area": area});
        if volume > 0.0 {
            total["centre_of_mass"] = json!(moment.map(|m| m / volume));
        }
        if weighed && !bodies.is_empty() {
            total["mass_g"] = json!(grams);
        }
        parts.push(json!({"part": id, "bodies": bodies, "total": total}));
    }
    ToolResult::ok(json!({"units": {"length": "mm"}, "parts": parts}))
}

/// `script_feature_write`: writes the file, loads it, and says what feature type it made, with
/// the inputs `feature_create` takes, or the error with its line.
pub(crate) fn script_write(session: &mut Session, arguments: &Value) -> ToolResult {
    let (Some(name), Some(source)) = (
        arguments.get("name").and_then(Value::as_str),
        arguments.get("source").and_then(Value::as_str),
    ) else {
        return ToolResult::error("invalid_params", "`name` and `source` must be text");
    };
    let info = match session.script_write(name, source) {
        Ok(info) => info,
        Err(e) => return ToolResult::error("script_refused", e),
    };
    if let Some(error) = info.error {
        return ToolResult::error(
            "script_error",
            format!(
                "{error}\nThe file was written; fix the error and write `{name}` again. A \
                 feature type the file declared before keeps working until then."
            ),
        );
    }
    let Some(type_name) = info.type_name else {
        return ToolResult::error("script_error", format!("`{name}` declares no feature"));
    };
    let schema = feature_schema(&session.kinds(), &json!({"type": type_name}));
    ToolResult::ok(json!({
        "written": format!("scripts/{name}"),
        "type": type_name,
        "next": "Place it with `feature_create` (type above, named parameters for the \
                 inputs) and check the rebuild status.",
        "schema": schema.value,
    }))
}
