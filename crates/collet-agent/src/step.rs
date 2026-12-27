//! Rebuilding an imported STEP file as features: the two read-only tools for it.
//!
//! `step_faces` lists the exact surfaces of a part's bodies, which is where the model reads the
//! sizes of an import. `step_compare` says how far a rebuilt part is from the import: the two
//! volumes and both differences (what the import has and the rebuild lacks, and the other way
//! round), made with the kernel's boolean on temporary bodies. Neither changes the document.

use collet_app_core::Session;
use collet_kernel_api::{
    BodyId, BoolOp, Curve, Face, FaceId, KernelAdapter, P3, Surface, TessTol, Topology,
};
use serde_json::{Map, Value, json};

use crate::{Tool, ToolResult};

/// The volume error and each difference must stay below this share of the import's volume.
pub const LIMIT_PERCENT: f64 = 0.1;

/// The most difference pieces listed per side.
const PIECES: usize = 5;

/// The most corner points and circles listed per face.
const CORNERS: usize = 32;

/// A mesh tolerance fine enough that a box around it is right to a thousandth of a millimetre.
const FINE: TessTol = TessTol {
    linear: 0.001,
    angular: 0.1,
};

/// The most faces `step_faces` lists.
const MAX_FACES: usize = 500;

/// The instructions a model needs to rebuild an import; part of the `step_compare` tool's text.
const HOW: &str = "Rebuild it in a new part with real features (sketch, extrude, revolve, \
                   holes, fillet, ...) and named parameters, in the same coordinates as the \
                   import; never copy the import. ";

/// The tools, without their actions.
pub(crate) fn tools() -> [Tool; 2] {
    let part_id = |description: &str| json!({"type": "string", "description": description});
    [
        Tool {
            name: "step_faces".into(),
            description: "The exact surfaces of a part's bodies, above all of an imported STEP \
                          file (`part_import_step`): each face's name, class (plane, cylinder, \
                          cone, sphere, torus, other), its axis, radius or normal, area, a point \
                          on it, its corner points and its circles, and each body's volume and \
                          bounding box, in mm. Read the sizes to rebuild from here, not from pictures. Read-only."
                .into(),
            input_schema: json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {"part": part_id("The part, by id or name.")},
                "required": ["part"],
            }),
            mutating: false,
        },
        Tool {
            name: "step_compare".into(),
            description: format!(
                "Compares a rebuilt part with an imported one: both volumes, the volume error, \
                 and what is `missing` from and `extra` in the rebuild (volume and the centre \
                 of each piece), in mm³ and percent of the import. {HOW}It matches when \
                 `within_limit` is true (all three under {LIMIT_PERCENT} %). If not, look at \
                 the pieces' centres, fix the features and compare again. Read-only."
            ),
            input_schema: json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "reference": part_id("The part with the import, by id or name."),
                    "rebuilt": part_id("The part built from features, by id or name."),
                },
                "required": ["reference", "rebuilt"],
            }),
            mutating: false,
        },
    ]
}

/// The bodies of one part as last built: their handles and topology.
struct Built {
    id: String,
    bodies: Vec<std::sync::Arc<collet_app_core::Body>>,
}

/// Builds the project and picks the part `wanted` (an id or a name) out of it.
fn built(session: &mut Session, arguments: &Value, key: &str) -> Result<Built, ToolResult> {
    let Some(wanted) = arguments.get(key).and_then(Value::as_str) else {
        return Err(ToolResult::error(
            "invalid_params",
            format!("`{key}` must be a part id or name"),
        ));
    };
    let snapshot = session.bus().working().clone();
    let found: Vec<_> = snapshot
        .project
        .parts()
        .filter(|p| p.id.to_string() == wanted || p.name == wanted)
        .map(|p| p.id.clone())
        .collect();
    let id = match found.as_slice() {
        [id] => id.clone(),
        [] => {
            return Err(ToolResult::error(
                "not_found",
                format!("there is no part `{wanted}`"),
            ));
        }
        _ => {
            return Err(ToolResult::error(
                "invalid_params",
                format!("several parts are named `{wanted}`; give the id"),
            ));
        }
    };
    let states = session.modeler().rebuild(&snapshot);
    let Some(state) = states.iter().find(|s| s.part == id) else {
        return Err(ToolResult::error("failed", "the part was not built"));
    };
    if let Some(failed) = state
        .features
        .iter()
        .find(|f| matches!(f.status, collet_app_core::Status::Error(_)))
    {
        return Err(ToolResult::error(
            "not_built",
            format!(
                "feature `{}` of `{wanted}` has an error; fix it first",
                failed.id
            ),
        ));
    }
    let bodies = state.bodies().to_vec();
    if bodies.is_empty() {
        return Err(ToolResult::error(
            "nothing_to_compare",
            format!("part `{wanted}` has no bodies"),
        ));
    }
    Ok(Built {
        id: id.to_string(),
        bodies,
    })
}

fn round(value: f64) -> f64 {
    // Six decimals: nanometres, without the noise of the last bits.
    let r = (value * 1e6).round() / 1e6;
    if r == 0.0 { 0.0 } else { r }
}

fn point(p: P3) -> Value {
    json!([round(p[0]), round(p[1]), round(p[2])])
}

fn surface(out: &mut Map<String, Value>, s: &Surface) {
    out.insert("class".into(), json!(s.class()));
    match *s {
        Surface::Plane { normal, .. } => {
            out.insert("normal".into(), point(normal));
        }
        Surface::Cylinder {
            origin,
            axis,
            radius,
        } => {
            out.insert("axis_point".into(), point(origin));
            out.insert("axis".into(), point(axis));
            out.insert("radius".into(), json!(round(radius)));
        }
        Surface::Cone {
            apex,
            axis,
            half_angle,
        } => {
            out.insert("apex".into(), point(apex));
            out.insert("axis".into(), point(axis));
            out.insert(
                "half_angle_deg".into(),
                json!(round(half_angle.to_degrees())),
            );
        }
        Surface::Sphere { center, radius } => {
            out.insert("center".into(), point(center));
            out.insert("radius".into(), json!(round(radius)));
        }
        Surface::Torus {
            center,
            axis,
            major,
            minor,
        } => {
            out.insert("center".into(), point(center));
            out.insert("axis".into(), point(axis));
            out.insert("major_radius".into(), json!(round(major)));
            out.insert("minor_radius".into(), json!(round(minor)));
        }
        Surface::Other => {}
    }
}

/// The corners of the box around the mesh of `body`.
fn bounds(kernel: &dyn KernelAdapter, body: BodyId) -> Option<(P3, P3)> {
    let mesh = kernel.tessellate(body, &FINE).ok()?;
    let mut positions = mesh.positions.iter();
    let first = *positions.next()?;
    Some(positions.fold((first, first), |(mut low, mut high), p| {
        for i in 0..3 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
        (low, high)
    }))
}

/// The vertices and circular edges that bound a face: where its profile's corners and its
/// holes are.
fn boundary(out: &mut Map<String, Value>, topology: &Topology, face: &Face) {
    let mut corners: Vec<P3> = Vec::new();
    let mut circles: Vec<(P3, f64)> = Vec::new();
    for edge in face.loops.iter().flatten() {
        let Some(edge) = topology.edges.get(edge.0 as usize) else {
            continue;
        };
        if let Curve::Circle { center, radius, .. } = edge.curve
            && !circles.contains(&(center, radius))
        {
            circles.push((center, radius));
        }
        for vertex in &edge.vertices {
            if let Some(v) = topology.vertices.get(vertex.0 as usize)
                && !corners.contains(&v.point)
            {
                corners.push(v.point);
            }
        }
    }
    if !corners.is_empty() {
        let listed: Vec<Value> = corners.iter().take(CORNERS).map(|p| point(*p)).collect();
        out.insert("corners".into(), Value::Array(listed));
    }
    if !circles.is_empty() {
        let listed: Vec<Value> = circles
            .iter()
            .take(CORNERS)
            .map(|(c, r)| json!({"center": point(*c), "radius": round(*r)}))
            .collect();
        out.insert("circles".into(), Value::Array(listed));
    }
}

/// `step_faces`.
pub(crate) fn faces(session: &mut Session, arguments: &Value) -> ToolResult {
    let part = match built(session, arguments, "part") {
        Ok(part) => part,
        Err(e) => return e,
    };
    let kernel = session.modeler().engine().kernel();
    let mut listed = 0;
    let mut total = 0;
    let mut bodies = Vec::new();
    for body in &part.bodies {
        let mut out = Map::new();
        out.insert("feature".into(), json!(body.key.feature.to_string()));
        if let Ok(m) = kernel.mass_properties(body.kernel) {
            out.insert("volume".into(), json!(round(m.volume)));
        }
        if let Some((low, high)) = bounds(kernel, body.kernel) {
            out.insert("box".into(), json!({"min": point(low), "max": point(high)}));
        }
        let mut faces = Vec::new();
        for (index, face) in body.topology.faces.iter().enumerate() {
            total += 1;
            if listed == MAX_FACES {
                continue;
            }
            listed += 1;
            let mut entry = Map::new();
            let name = u32::try_from(index)
                .ok()
                .and_then(|i| body.names.face_name(FaceId(i)));
            if let Some(name) = name {
                entry.insert("name".into(), json!(name.to_string()));
            }
            surface(&mut entry, &face.surface);
            entry.insert("area".into(), json!(round(face.area)));
            entry.insert("point".into(), point(face.point));
            boundary(&mut entry, &body.topology, face);
            faces.push(Value::Object(entry));
        }
        out.insert("faces".into(), Value::Array(faces));
        bodies.push(Value::Object(out));
    }
    let mut value = json!({"part": part.id, "units": "mm", "bodies": bodies});
    if total > listed {
        value["note"] = json!(format!("{listed} of {total} faces are listed"));
    }
    ToolResult::ok(value)
}

/// One side of the difference: what is left of each of `from` after taking `take` away.
struct Difference {
    volume: f64,
    pieces: Vec<(f64, P3)>,
}

fn difference(
    kernel: &mut dyn KernelAdapter,
    from: &[BodyId],
    take: &[BodyId],
) -> Result<Difference, String> {
    let mut out = Difference {
        volume: 0.0,
        pieces: Vec::new(),
    };
    for &body in from {
        let made = kernel
            .boolean(BoolOp::Subtract, body, take)
            .map_err(|e| e.to_string())?;
        let mut failure = None;
        for result in &made.bodies {
            match kernel.mass_properties(result.id) {
                Ok(m) => {
                    // Boundary noise of the boolean is not a piece.
                    if m.volume.abs() > 1e-6 {
                        out.volume += m.volume;
                        out.pieces.push((m.volume, m.centroid));
                    }
                }
                Err(e) => failure = Some(e.to_string()),
            }
        }
        // The inputs belong to the rebuild cache; only what the boolean made is dropped.
        for result in made.bodies {
            if !from.contains(&result.id) && !take.contains(&result.id) {
                kernel.release(result.id);
            }
        }
        if let Some(message) = failure {
            return Err(message);
        }
    }
    out.pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(out)
}

fn volume(kernel: &dyn KernelAdapter, bodies: &[BodyId]) -> Result<f64, String> {
    bodies.iter().try_fold(0.0, |sum, &body| {
        kernel
            .mass_properties(body)
            .map(|m| sum + m.volume)
            .map_err(|e| e.to_string())
    })
}

fn compare_bodies(
    kernel: &mut dyn KernelAdapter,
    reference: &[BodyId],
    rebuilt: &[BodyId],
) -> Result<Value, String> {
    let want = volume(kernel, reference)?;
    let have = volume(kernel, rebuilt)?;
    if want <= 0.0 {
        return Err("the reference has no volume".to_owned());
    }
    let missing = difference(kernel, reference, rebuilt)?;
    let extra = difference(kernel, rebuilt, reference)?;
    let percent = |v: f64| round(v / want * 100.0);
    let error = percent((have - want).abs());
    let side = |d: &Difference| {
        json!({
            "volume": round(d.volume),
            "percent": percent(d.volume),
            "count": d.pieces.len(),
            "largest": d.pieces.iter().take(PIECES).map(|(v, c)| {
                json!({"volume": round(*v), "centre": point(*c)})
            }).collect::<Vec<_>>(),
        })
    };
    Ok(json!({
        "reference_volume": round(want),
        "rebuilt_volume": round(have),
        "volume_error_percent": error,
        "missing": side(&missing),
        "extra": side(&extra),
        "within_limit": error < LIMIT_PERCENT
            && percent(missing.volume) < LIMIT_PERCENT
            && percent(extra.volume) < LIMIT_PERCENT,
    }))
}

/// `step_compare`.
pub(crate) fn compare(session: &mut Session, arguments: &Value) -> ToolResult {
    let reference = match built(session, arguments, "reference") {
        Ok(part) => part,
        Err(e) => return e,
    };
    let rebuilt = match built(session, arguments, "rebuilt") {
        Ok(part) => part,
        Err(e) => return e,
    };
    if reference.id == rebuilt.id {
        return ToolResult::error(
            "invalid_params",
            "`reference` and `rebuilt` are the same part; rebuild in a new part",
        );
    }
    let ids = |part: &Built| part.bodies.iter().map(|b| b.kernel).collect::<Vec<_>>();
    let (old, new) = (ids(&reference), ids(&rebuilt));
    match compare_bodies(session.modeler().kernel_mut(), &old, &new) {
        Ok(value) => ToolResult::ok(value),
        Err(message) => ToolResult::error("compare_failed", message),
    }
}
