//! A solidcore body described in the neutral terms of `collet-kernel-api`.
//!
//! Everything is read from the body's record (solidcore's own exchange form of a body, in
//! its canonical order) and from solidcore's measures. Neutral faces are the record's faces,
//! in the record's order. Seam edges (an edge with the same face on both sides, where a
//! cylinder closes on itself) are left out, as the OpenCASCADE adapter leaves them out, so
//! neutral edges and vertices are numbered on their own; [`Described`] keeps the way back.

use collet_kernel_api::geom::{add, cross, dot, norm, scale, sub, unit};
use collet_kernel_api::{
    Convexity, Curve, Edge, EdgeId, Face, FaceId, P3, Surface, Topology, V3, Vertex, VertexId,
};
use solidcore_ops::{Body, Order, PointClass};
use solidcore_record::brep as rec;

/// How exactly areas and lengths are integrated (solidcore clamps this to at least 1e-8).
const ACCURACY: f64 = 1e-8;

/// How far from an edge the test point for convexity is put, millimetres.
const PROBE: f64 = 1e-3;

/// Normals closer than this are the same: the faces meet smoothly.
const SMOOTH: f64 = 1e-6;

/// A body with its record and its neutral description.
pub(crate) struct Described {
    /// The body in the kernel.
    pub(crate) body: Body,
    /// Its record.
    pub(crate) record: rec::Brep,
    /// Which kernel entity each record index is.
    pub(crate) order: Order,
    /// The neutral description.
    pub(crate) topology: Topology,
    /// The record edge of each neutral edge.
    pub(crate) edges: Vec<usize>,
    /// Points inside each face, the first being the face's `point`.
    pub(crate) samples: Vec<Vec<P3>>,
}

/// Why a body could not be described.
pub(crate) type Refused = String;

fn frame_axis(frame: &rec::Frame) -> Option<V3> {
    unit(cross(frame.x_axis, frame.y_axis))
}

/// The record surface in neutral terms. `forward` says whether the face's outward normal is
/// the surface's natural one.
fn surface(s: &rec::Surface, forward: bool) -> Surface {
    let neutral = || -> Option<Surface> {
        Some(match s {
            rec::Surface::Plane {
                origin,
                u_axis,
                v_axis,
            } => {
                let n = unit(cross(*u_axis, *v_axis))?;
                Surface::Plane {
                    origin: *origin,
                    normal: if forward { n } else { scale(n, -1.0) },
                }
            }
            rec::Surface::PlaneThrough {
                origin,
                u_point,
                v_point,
            } => {
                let n = unit(cross(sub(*u_point, *origin), sub(*v_point, *origin)))?;
                Surface::Plane {
                    origin: *origin,
                    normal: if forward { n } else { scale(n, -1.0) },
                }
            }
            rec::Surface::Cylinder { frame, radius } => Surface::Cylinder {
                origin: frame.origin,
                axis: frame_axis(frame)?,
                radius: *radius,
            },
            rec::Surface::Cone {
                frame,
                radius_at_origin,
                half_angle,
            } => {
                let axis = frame_axis(frame)?;
                // solidcore writes the round of a straight edge as a cone that does not narrow.
                if half_angle.abs() < 1e-12 {
                    Surface::Cylinder {
                        origin: frame.origin,
                        axis,
                        radius: *radius_at_origin,
                    }
                } else {
                    let to_apex = -radius_at_origin / half_angle.tan();
                    Surface::Cone {
                        apex: add(frame.origin, scale(axis, to_apex)),
                        axis: if *half_angle > 0.0 {
                            axis
                        } else {
                            scale(axis, -1.0)
                        },
                        half_angle: half_angle.abs(),
                    }
                }
            }
            rec::Surface::Sphere { frame, radius } => Surface::Sphere {
                center: frame.origin,
                radius: *radius,
            },
            rec::Surface::Torus {
                frame,
                major_radius,
                minor_radius,
                ..
            } => Surface::Torus {
                center: frame.origin,
                axis: frame_axis(frame)?,
                major: *major_radius,
                minor: *minor_radius,
            },
            rec::Surface::BallPatch { center, radius } => Surface::Sphere {
                center: *center,
                radius: *radius,
            },
            _ => Surface::Other,
        })
    };
    neutral().unwrap_or(Surface::Other)
}

/// `p` moved onto `s`, for the surfaces where that is a closed form. A point taken from a
/// mesh stands off a curved surface by the mesh's sag.
fn onto(s: &Surface, p: P3) -> P3 {
    match *s {
        Surface::Plane { origin, normal } => sub(p, scale(normal, dot(sub(p, origin), normal))),
        Surface::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let along = dot(sub(p, origin), axis);
            let foot = add(origin, scale(axis, along));
            match unit(sub(p, foot)) {
                Some(out) => add(foot, scale(out, radius)),
                None => p,
            }
        }
        Surface::Sphere { center, radius } => match unit(sub(p, center)) {
            Some(out) => add(center, scale(out, radius)),
            None => p,
        },
        _ => p,
    }
}

fn curve(c: &rec::Curve) -> Curve {
    match c {
        rec::Curve::Line { start, end } => match unit(sub(*end, *start)) {
            Some(dir) => Curve::Line { dir },
            None => Curve::Other,
        },
        rec::Curve::Circle { frame, radius } => match frame_axis(frame) {
            Some(axis) => Curve::Circle {
                center: frame.origin,
                axis,
                radius: *radius,
            },
            None => Curve::Other,
        },
        _ => Curve::Other,
    }
}

/// True if both surfaces are the same surface in space, whichever way they face.
pub(crate) fn same_surface(a: &Surface, b: &Surface, tolerance: f64) -> bool {
    let near = |p: P3, q: P3| norm(sub(p, q)) <= tolerance;
    let parallel = |u: V3, v: V3| dot(u, v).abs() >= 1.0 - 1e-9;
    let on_axis = |p: P3, origin: P3, axis: V3| {
        let d = sub(p, origin);
        norm(sub(d, scale(axis, dot(d, axis)))) <= tolerance
    };
    match (*a, *b) {
        (
            Surface::Plane {
                origin: o1,
                normal: n1,
            },
            Surface::Plane {
                origin: o2,
                normal: n2,
            },
        ) => parallel(n1, n2) && dot(sub(o2, o1), n1).abs() <= tolerance,
        (
            Surface::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
            },
            Surface::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
            },
        ) => parallel(a1, a2) && (r1 - r2).abs() <= tolerance && on_axis(o2, o1, a1),
        (
            Surface::Cone {
                apex: p1,
                axis: a1,
                half_angle: h1,
            },
            Surface::Cone {
                apex: p2,
                axis: a2,
                half_angle: h2,
            },
        ) => near(p1, p2) && dot(a1, a2) >= 1.0 - 1e-9 && (h1 - h2).abs() <= 1e-9,
        (
            Surface::Sphere {
                center: c1,
                radius: r1,
            },
            Surface::Sphere {
                center: c2,
                radius: r2,
            },
        ) => near(c1, c2) && (r1 - r2).abs() <= tolerance,
        (
            Surface::Torus {
                center: c1,
                axis: a1,
                major: m1,
                minor: n1,
            },
            Surface::Torus {
                center: c2,
                axis: a2,
                major: m2,
                minor: n2,
            },
        ) => {
            near(c1, c2)
                && parallel(a1, a2)
                && (m1 - m2).abs() <= tolerance
                && (n1 - n2).abs() <= tolerance
        }
        (Surface::Other, Surface::Other) => true,
        _ => false,
    }
}

/// Whether each face's outward normal is its surface's natural normal.
fn forward_faces(record: &rec::Brep) -> Vec<bool> {
    let mut forward = vec![true; record.faces.len()];
    for shell in &record.shells {
        if let rec::Shell::Faces { faces, .. } = shell {
            for f in faces {
                if let Some(slot) = forward.get_mut(f.face as usize) {
                    *slot = f.forward;
                }
            }
        }
    }
    forward
}

fn triangle_area(t: &[P3; 3]) -> f64 {
    norm(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0
}

/// Up to `count` points inside each face: the centres of its largest mesh triangles, moved
/// onto the surface. The mesh is solidcore's display mesh, which depends only on the record.
fn samples(
    record: &rec::Brep,
    surfaces: &[Surface],
    size: f64,
    count: usize,
) -> Result<Vec<Vec<P3>>, Refused> {
    let chord = (size * 1e-3).clamp(1e-3, 0.05);
    let tolerance = solidcore_tess::MeshTolerance::display(chord);
    let (plan, _) = solidcore_tess::plan(record, &tolerance, size).map_err(|e| e.to_string())?;
    let (mesh, refused) = plan.evaluate();
    if let Some(face) = refused.first() {
        return Err(format!(
            "face {} could not be meshed: {}",
            face.face, face.reason
        ));
    }
    let mut triangles: Vec<Vec<[P3; 3]>> = vec![Vec::new(); record.faces.len()];
    for (t, f) in mesh.triangles.iter().zip(&mesh.tri_face) {
        let corner = |i: u32| mesh.positions.get(i as usize).map(|p| [p.x, p.y, p.z]);
        let (Some(a), Some(b), Some(c)) = (corner(t[0]), corner(t[1]), corner(t[2])) else {
            continue;
        };
        if let Some(list) = triangles.get_mut(*f as usize) {
            list.push([a, b, c]);
        }
    }
    let mut out = Vec::with_capacity(record.faces.len());
    for (i, mut list) in triangles.into_iter().enumerate() {
        // Largest first. Areas are compared in steps of a millionth of the largest, so that
        // triangles of equal area keep the mesh's order (the same on every run, and the
        // same for a moved copy, where rounding changes the last digits of the areas).
        let largest = list.iter().map(triangle_area).fold(0.0, f64::max);
        let step = |t: &[P3; 3]| (triangle_area(t) / largest.max(f64::MIN_POSITIVE) * 1e6).round();
        list.sort_by(|a, b| step(b).total_cmp(&step(a)));
        let points: Vec<P3> = list
            .iter()
            .take(count)
            .map(|t| {
                let centre = scale(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
                onto(&surfaces[i], centre)
            })
            .collect();
        if points.is_empty() {
            return Err(format!("face {i} has no mesh"));
        }
        out.push(points);
    }
    Ok(out)
}

/// The size of the body: the diagonal of the box around its vertices, at least 1.
fn size_of(record: &rec::Brep) -> f64 {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in &record.vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v.point[k]);
            hi[k] = hi[k].max(v.point[k]);
        }
    }
    let diagonal = norm(sub(hi, lo));
    if diagonal.is_finite() {
        diagonal.max(1.0)
    } else {
        1.0
    }
}

/// Describes `body`.
pub(crate) fn describe(body: Body) -> Result<Described, Refused> {
    let (record, order) = body.to_record().map_err(|e| e.to_string())?;
    describe_as(body, record, order)
}

/// Describes `body`, whose record and order are already known.
pub(crate) fn describe_as(
    body: Body,
    record: rec::Brep,
    order: Order,
) -> Result<Described, Refused> {
    let fail = |e: solidcore_ops::Error| e.to_string();
    let forward = forward_faces(&record);
    let surfaces: Vec<Surface> = record
        .faces
        .iter()
        .zip(&forward)
        .map(|(f, forward)| surface(&f.surface, *forward))
        .collect();

    // Edges: seams are left out.
    let mut neutral_edge: Vec<Option<u32>> = Vec::with_capacity(record.edges.len());
    let mut edges_back = Vec::new();
    for (i, e) in record.edges.iter().enumerate() {
        let mut faces: Vec<u32> = e.uses.iter().map(|u| u.face).collect();
        faces.dedup();
        let seam = e.uses.len() >= 2 && faces.len() == 1;
        if seam || e.uses.is_empty() {
            neutral_edge.push(None);
        } else {
            neutral_edge.push(Some(edges_back.len() as u32));
            edges_back.push(i);
        }
    }

    // Vertices: only those an edge that is kept ends at.
    let mut neutral_vertex: Vec<Option<u32>> = vec![None; record.vertices.len()];
    let mut vertices: Vec<Vertex> = Vec::new();
    for &i in &edges_back {
        let e = &record.edges[i];
        if e.vertices[0] == e.vertices[1] {
            continue;
        }
        for v in e.vertices {
            let Some(slot) = neutral_vertex.get_mut(v as usize) else {
                return Err("an edge names a vertex that does not exist".to_owned());
            };
            if slot.is_none() {
                *slot = Some(vertices.len() as u32);
                vertices.push(Vertex {
                    point: record.vertices[v as usize].point,
                    edges: Vec::new(),
                });
            }
        }
    }

    let samples = samples(&record, &surfaces, size_of(&record), 6)?;

    let mut faces = Vec::with_capacity(record.faces.len());
    for (i, f) in record.faces.iter().enumerate() {
        let loops: Vec<Vec<EdgeId>> = f
            .loops
            .iter()
            .filter_map(|l| match l {
                rec::Loop::Edges { edges } => {
                    let mut kept: Vec<EdgeId> = Vec::new();
                    for e in edges {
                        if let Some(Some(id)) = neutral_edge.get(e.edge as usize) {
                            // An edge the loop runs twice is listed once.
                            if !kept.contains(&EdgeId(*id)) {
                                kept.push(EdgeId(*id));
                            }
                        }
                    }
                    (!kept.is_empty()).then_some(kept)
                }
                rec::Loop::Vertex { .. } => None,
            })
            .collect();
        faces.push(Face {
            surface: surfaces[i],
            loops,
            area: body.face_area(&order, i, ACCURACY).map_err(fail)?,
            point: samples[i][0],
        });
    }

    let mut edges = Vec::with_capacity(edges_back.len());
    let mut probes = Vec::new();
    let mut probed = Vec::new();
    for (id, &i) in edges_back.iter().enumerate() {
        let e = &record.edges[i];
        let mut on: Vec<u32> = Vec::new();
        for u in &e.uses {
            if !on.contains(&u.face) {
                on.push(u.face);
            }
        }
        let ends: Vec<VertexId> = if e.vertices[0] == e.vertices[1] {
            Vec::new()
        } else {
            e.vertices
                .iter()
                .filter_map(|v| neutral_vertex.get(*v as usize).copied().flatten())
                .map(VertexId)
                .collect()
        };
        for v in &ends {
            vertices[v.0 as usize].edges.push(EdgeId(id as u32));
        }
        let midpoint = body.edge_middle(&order, i).map_err(fail)?;
        let mut convexity = None;
        if let [a, b] = on.as_slice() {
            let normal = |face: u32| body.face_normal_at_edge(&order, i, face as usize).ok();
            if let (Some(n1), Some(n2)) = (normal(*a), normal(*b)) {
                if norm(sub(n1.value, n2.value)) <= SMOOTH {
                    convexity = Some(Convexity::Smooth);
                } else {
                    // A point just off the edge, in front of the first face and behind the
                    // second: at an outside corner the material is behind both faces, so the
                    // point is outside it; at an inside corner the material is behind either,
                    // so the point is inside it.
                    probes.push(add(midpoint, scale(sub(n1.value, n2.value), PROBE)));
                    probed.push(id);
                }
            }
        }
        edges.push(Edge {
            curve: curve(&e.curve),
            faces: on.into_iter().map(FaceId).collect(),
            vertices: ends,
            length: body.edge_length(&order, i, ACCURACY).map_err(fail)?,
            midpoint,
            convexity,
        });
    }
    if !probes.is_empty() {
        let classes = body.classify_points(&probes).map_err(fail)?;
        for (id, class) in probed.into_iter().zip(classes) {
            edges[id].convexity = match class {
                Ok(PointClass::Outside) => Some(Convexity::Convex),
                Ok(PointClass::Inside) => Some(Convexity::Concave),
                _ => None,
            };
        }
    }

    let topology = Topology {
        faces,
        edges,
        vertices,
    };
    topology.check_consistency()?;
    Ok(Described {
        body,
        record,
        order,
        topology,
        edges: edges_back,
        samples,
    })
}
