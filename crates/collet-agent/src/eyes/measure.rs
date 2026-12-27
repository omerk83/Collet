//! `measure`: distance, angle, area, volume and wall thickness, on the meshes of the last
//! build. Measured on the display mesh, so a curved face is as exact as its tessellation
//! (`TessTol`, well under a hundredth of a millimetre on the sizes parts have).

use collet_app_core::{DisplayBody, Session};
use glam::DVec3;
use serde_json::{Value, json};

use crate::ToolResult;

/// What an entity is made of, for measuring.
enum Shape {
    Face(Vec<[DVec3; 3]>),
    Edge(Vec<[DVec3; 2]>),
    Point(DVec3),
}

struct Found {
    kind: &'static str,
    name: String,
    shape: Shape,
}

fn point(p: [f64; 3]) -> DVec3 {
    DVec3::from_array(p)
}

/// Finds the entity `wanted` names: its name as text, or `{"face"|"edge"|"vertex": <name>}`,
/// or the `reference` the `selection` tool gives.
fn find(bodies: &[DisplayBody], wanted: &Value, role: &str) -> Result<Found, ToolResult> {
    let missing = |what: String| {
        ToolResult::error(
            "not_found",
            format!(
                "`{role}`: {what}. Use a face, edge or vertex name from `selection` or from the tree."
            ),
        )
    };
    let (kind, name) = match wanted {
        Value::String(name) => (None, Some(name.as_str())),
        Value::Object(map) => ["face", "edge", "vertex"]
            .into_iter()
            .find_map(|k| {
                map.get(k)
                    .and_then(Value::as_str)
                    .map(|n| (Some(k), Some(n)))
            })
            .unwrap_or((None, None)),
        _ => (None, None),
    };
    for body in bodies {
        let by = |entity: &collet_app_core::Entity| {
            !entity.name.is_empty()
                && (name == Some(entity.name.as_str()) || entity.is_referred_to_by(wanted))
        };
        if kind.is_none_or(|k| k == "face")
            && let Some(id) = body.faces.iter().position(by)
        {
            let triangles = body
                .mesh
                .triangles
                .iter()
                .zip(&body.mesh.triangle_face)
                .filter(|(_, f)| f.0 as usize == id)
                .filter_map(|(t, _)| {
                    let p = |i: u32| body.mesh.positions.get(i as usize).copied().map(point);
                    Some([p(t[0])?, p(t[1])?, p(t[2])?])
                })
                .collect();
            return Ok(Found {
                kind: "face",
                name: body.faces[id].name.clone(),
                shape: Shape::Face(triangles),
            });
        }
        if kind.is_none_or(|k| k == "edge")
            && let Some(id) = body.edges.iter().position(by)
        {
            let segments = body
                .mesh
                .edges
                .iter()
                .filter(|l| l.edge.0 as usize == id)
                .flat_map(|l| l.points.windows(2).map(|w| [point(w[0]), point(w[1])]))
                .collect();
            return Ok(Found {
                kind: "edge",
                name: body.edges[id].name.clone(),
                shape: Shape::Edge(segments),
            });
        }
        if kind.is_none_or(|k| k == "vertex")
            && let Some((entity, position)) = body.vertices.iter().find(|(e, _)| by(e))
        {
            return Ok(Found {
                kind: "vertex",
                name: entity.name.clone(),
                shape: Shape::Point(point(*position)),
            });
        }
    }
    Err(missing(format!("nothing is named {wanted}")))
}

fn triangle_area(t: &[DVec3; 3]) -> f64 {
    (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0
}

/// The outward normal of a planar face; `None` if the face is not flat.
fn plane_normal(triangles: &[[DVec3; 3]]) -> Option<DVec3> {
    let weighted: DVec3 = triangles
        .iter()
        .map(|t| (t[1] - t[0]).cross(t[2] - t[0]) / 2.0)
        .sum();
    let normal = weighted.try_normalize()?;
    triangles
        .iter()
        .all(|t| {
            (t[1] - t[0])
                .cross(t[2] - t[0])
                .try_normalize()
                .is_none_or(|n| n.dot(normal) > 1.0 - 1e-6)
        })
        .then_some(normal)
}

/// The direction of a straight edge; `None` if it bends.
fn line_direction(segments: &[[DVec3; 2]]) -> Option<DVec3> {
    let first = segments.first()?;
    let direction = (first[1] - first[0]).try_normalize()?;
    segments
        .iter()
        .all(|s| {
            (s[1] - s[0])
                .try_normalize()
                .is_none_or(|d| d.dot(direction).abs() > 1.0 - 1e-6)
        })
        .then_some(direction)
}

/// The closest point of triangle `t` to `p` (Ericson, Real-Time Collision Detection).
fn closest_on_triangle(p: DVec3, t: &[DVec3; 3]) -> DVec3 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// The closest points of segments `p1 q1` and `p2 q2`.
fn closest_segments(p1: DVec3, q1: DVec3, p2: DVec3, q2: DVec3) -> (DVec3, DVec3) {
    let (d1, d2, r) = (q1 - p1, q2 - p2, p1 - p2);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (s, t);
    if a <= 1e-18 && e <= 1e-18 {
        return (p1, p2);
    }
    if a <= 1e-18 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1e-18 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s0 = if denom > 1e-18 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t0 = 0.0;
                s0 = (-c / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t0 = 1.0;
                s0 = ((b - c) / a).clamp(0.0, 1.0);
            }
            s = s0;
            t = t0;
        }
    }
    (p1 + d1 * s, p2 + d2 * t)
}

/// The corners and sides of a shape as points and segments, for distances.
fn pieces(shape: &Shape) -> (Vec<DVec3>, Vec<[DVec3; 2]>, &[[DVec3; 3]]) {
    match shape {
        Shape::Face(triangles) => {
            let points = triangles.iter().flatten().copied().collect();
            let sides = triangles
                .iter()
                .flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]])
                .collect();
            (points, sides, triangles)
        }
        Shape::Edge(segments) => (
            segments.iter().flatten().copied().collect(),
            segments.clone(),
            &[],
        ),
        Shape::Point(p) => (vec![*p], Vec::new(), &[]),
    }
}

/// The shortest distance between two shapes and the points that give it.
fn distance(a: &Shape, b: &Shape) -> Option<(f64, DVec3, DVec3)> {
    let (points_a, sides_a, tris_a) = pieces(a);
    let (points_b, sides_b, tris_b) = pieces(b);
    let mut best: Option<(f64, DVec3, DVec3)> = None;
    let mut offer = |on_a: DVec3, on_b: DVec3| {
        let d = on_a.distance(on_b);
        if best.is_none_or(|(m, _, _)| d < m) {
            best = Some((d, on_a, on_b));
        }
    };
    for p in &points_a {
        for t in tris_b {
            offer(*p, closest_on_triangle(*p, t));
        }
        for q in &points_b {
            offer(*p, *q);
        }
    }
    for q in &points_b {
        for t in tris_a {
            offer(closest_on_triangle(*q, t), *q);
        }
    }
    for s in &sides_a {
        for u in &sides_b {
            let (on_a, on_b) = closest_segments(s[0], s[1], u[0], u[1]);
            offer(on_a, on_b);
        }
    }
    best
}

/// Where the ray from `origin` along `direction` first meets a triangle, as a distance.
fn ray_hit(origin: DVec3, direction: DVec3, t: &[DVec3; 3]) -> Option<f64> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let h = direction.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let f = 1.0 / det;
    let s = origin - t[0];
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * direction.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let at = f * e2.dot(q);
    (at > 1e-6).then_some(at)
}

/// Samples taken on the first face of a thickness measurement.
const SAMPLES: usize = 400;

/// The wall between face `a` and face `b`: from points of `a`, straight into the material
/// (against its outward normal) to where `b` is met.
fn thickness(a: &[[DVec3; 3]], b: &[[DVec3; 3]]) -> Option<Vec<f64>> {
    let step = (a.len() / SAMPLES).max(1);
    let hits: Vec<f64> = a
        .iter()
        .step_by(step)
        .filter_map(|t| {
            let origin = (t[0] + t[1] + t[2]) / 3.0;
            let inward = -(t[1] - t[0]).cross(t[2] - t[0]).try_normalize()?;
            b.iter()
                .filter_map(|u| ray_hit(origin, inward, u))
                .min_by(f64::total_cmp)
        })
        .collect();
    (!hits.is_empty()).then_some(hits)
}

fn entity_json(found: &Found) -> Value {
    json!({"kind": found.kind, "name": found.name})
}

fn two(bodies: &[DisplayBody], arguments: &Value) -> Result<(Found, Found), ToolResult> {
    let get = |key: &str| {
        let value = arguments.get(key).filter(|v| !v.is_null()).ok_or_else(|| {
            ToolResult::error("invalid_params", format!("this measurement needs `{key}`"))
        })?;
        find(bodies, value, key)
    };
    Ok((get("a")?, get("b")?))
}

/// `measure`.
pub(crate) fn measure(session: &mut Session, arguments: &Value) -> ToolResult {
    let what = arguments["what"].as_str().unwrap_or_default();
    let bodies = session.display().bodies;
    let basis = "measured on the display mesh of the last build";
    match what {
        "volume" => {
            let part = arguments["part"].as_str();
            let mut parts: Vec<(String, f64)> = Vec::new();
            for body in bodies.iter().filter(|b| part.is_none_or(|p| b.part == p)) {
                let volume = body.mesh.volume();
                match parts.iter_mut().find(|(p, _)| *p == body.part) {
                    Some((_, v)) => *v += volume,
                    None => parts.push((body.part.clone(), volume)),
                }
            }
            if parts.is_empty() {
                return ToolResult::error("not_found", "there is no such part or no body");
            }
            let total: f64 = parts.iter().map(|(_, v)| v).sum();
            ToolResult::ok(json!({
                "what": "volume", "volume_mm3": total, "basis": basis,
                "parts": parts.iter().map(|(p, v)| json!({"part": p, "volume_mm3": v})).collect::<Vec<_>>(),
            }))
        }
        "area" => {
            let Some(wanted) = arguments.get("a").filter(|v| !v.is_null()) else {
                return ToolResult::error("invalid_params", "`area` needs `a`, a face");
            };
            match find(&bodies, wanted, "a") {
                Ok(Found {
                    shape: Shape::Face(t),
                    name,
                    ..
                }) => {
                    let area: f64 = t.iter().map(triangle_area).sum();
                    ToolResult::ok(json!({
                        "what": "area", "area_mm2": area, "face": name,
                        "planar": plane_normal(&t).is_some(), "basis": basis,
                    }))
                }
                Ok(other) => ToolResult::error(
                    "invalid_params",
                    format!("`a` is {} `{}`, not a face", other.kind, other.name),
                ),
                Err(e) => e,
            }
        }
        "distance" => match two(&bodies, arguments) {
            Ok((a, b)) => match distance(&a.shape, &b.shape) {
                Some((d, on_a, on_b)) => ToolResult::ok(json!({
                    "what": "distance", "distance_mm": d, "a": entity_json(&a), "b": entity_json(&b),
                    "closest_points_mm": [on_a.to_array(), on_b.to_array()], "basis": basis,
                })),
                None => ToolResult::error("no_geometry", "one of them has no geometry to measure"),
            },
            Err(e) => e,
        },
        "angle" => match two(&bodies, arguments) {
            Ok((a, b)) => {
                let direction = |f: &Found| match &f.shape {
                    Shape::Face(t) => plane_normal(t).ok_or("is not flat"),
                    Shape::Edge(s) => line_direction(s).ok_or("is not straight"),
                    Shape::Point(_) => Err("is a vertex"),
                };
                match (direction(&a), direction(&b)) {
                    (Ok(da), Ok(db)) => {
                        let angle = da.angle_between(db).to_degrees();
                        ToolResult::ok(json!({
                            "what": "angle", "angle_deg": angle,
                            "acute_deg": angle.min(180.0 - angle),
                            "a": entity_json(&a), "b": entity_json(&b),
                            "note": "Between the face normals (outward) or edge directions; two \
                                     faces of a convex corner meet at 180 minus `angle_deg`.",
                            "basis": basis,
                        }))
                    }
                    (Err(why), _) => ToolResult::error("not_measurable", format!("`a` {why}")),
                    (_, Err(why)) => ToolResult::error("not_measurable", format!("`b` {why}")),
                }
            }
            Err(e) => e,
        },
        "thickness" => match two(&bodies, arguments) {
            Ok((
                a @ Found {
                    shape: Shape::Face(_),
                    ..
                },
                b @ Found {
                    shape: Shape::Face(_),
                    ..
                },
            )) => {
                let (Shape::Face(ta), Shape::Face(tb)) = (&a.shape, &b.shape) else {
                    unreachable!("matched as faces");
                };
                // Either way round: the wall is measured from the face that sees the other.
                let hits = thickness(ta, tb).or_else(|| thickness(tb, ta));
                match hits {
                    Some(hits) => {
                        let min = hits.iter().copied().fold(f64::INFINITY, f64::min);
                        let max = hits.iter().copied().fold(0.0, f64::max);
                        let mean = hits.iter().sum::<f64>() / hits.len() as f64;
                        ToolResult::ok(json!({
                            "what": "thickness", "thickness_mm": mean,
                            "min_mm": min, "max_mm": max, "samples": hits.len(),
                            "a": entity_json(&a), "b": entity_json(&b),
                            "note": "Measured along the normal of one face, into the material, \
                                     to the other face. min and max differ if the wall tapers.",
                            "basis": basis,
                        }))
                    }
                    None => ToolResult::error(
                        "no_wall",
                        "the faces do not look at each other through material: a line into \
                         the part from one never meets the other",
                    ),
                }
            }
            Ok(_) => ToolResult::error("invalid_params", "`thickness` needs two faces"),
            Err(e) => e,
        },
        _ => ToolResult::error(
            "invalid_params",
            "`what` is one of distance, angle, area, volume, thickness",
        ),
    }
}
