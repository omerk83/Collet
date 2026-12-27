//! Where the faces of a result came from, worked out from exact geometric coincidence.
//!
//! solidcore carries application data through its operations (its provenance hook), but the
//! pinned version does not let an application attach that data through `solidcore-ops`. Until
//! it does, this adapter derives history the only honest way left: a result face comes from
//! an input face when it lies on that face's surface, inside that face. Everything here is
//! reported as `HistoryLevel::Derived`, so names built on it are marked unverified. Where
//! the geometry does not give one answer, no history is reported at all.

use std::collections::{BTreeMap, BTreeSet};

use collet_kernel_api::geom::{dot, sub};
use collet_kernel_api::{
    CapEnd, Change, Convexity, Curve2, EdgeId, EntityTag, Extent, FaceHistory, FaceId, History,
    HistoryLevel, Origin, P3, Plane, Region, Surface, VertexId,
};

use crate::topo::{Described, Refused, same_surface};

/// How far a point may be from a face and still be on it, millimetres.
const ON: f64 = 1e-6;

/// How far solidcore looks for a face near a point.
const REACH: f64 = 1e-4;

/// The input faces each result face lies on: `(operand, face)` pairs, sorted.
fn continued(
    result: &Described,
    inputs: &[&Described],
) -> Result<Vec<BTreeSet<(u32, u32)>>, Refused> {
    let mut points: Vec<P3> = Vec::new();
    let mut spans = Vec::with_capacity(result.samples.len());
    for list in &result.samples {
        spans.push((points.len(), list.len()));
        points.extend(list.iter().copied());
    }
    let mut out = vec![BTreeSet::new(); result.topology.faces.len()];
    for (operand, input) in inputs.iter().enumerate() {
        let rows = input
            .body
            .face_distances_within(&input.order, &points, REACH)
            .map_err(|e| e.to_string())?;
        for (face, row) in rows.iter().enumerate() {
            let Some(theirs) = input.topology.faces.get(face) else {
                continue;
            };
            for (i, (start, count)) in spans.iter().enumerate() {
                let ours = &result.topology.faces[i];
                if !same_surface(&ours.surface, &theirs.surface, ON) {
                    continue;
                }
                let on = row
                    .get(*start..start + count)
                    .unwrap_or(&[])
                    .iter()
                    .any(|d| d.is_some_and(|d| d <= ON));
                if on {
                    out[i].insert((operand as u32, face as u32));
                }
            }
        }
    }
    Ok(out)
}

/// What happened to a face that continues input faces.
fn change_of(
    origins: &BTreeSet<(u32, u32)>,
    uses: &BTreeMap<(u32, u32), u32>,
    area: f64,
    inputs: &[&Described],
) -> Change {
    let mut all = origins.iter();
    match (all.next(), all.next()) {
        (Some(one), None) => {
            if uses.get(one).copied().unwrap_or(0) > 1 {
                return Change::Split;
            }
            let before = inputs
                .get(one.0 as usize)
                .and_then(|input| input.topology.faces.get(one.1 as usize))
                .map(|f| f.area);
            match before {
                Some(before) if (before - area).abs() <= 1e-9 * before.abs().max(1.0) => {
                    Change::Kept
                }
                _ => Change::Modified,
            }
        }
        _ => Change::Merged,
    }
}

fn derived(faces: Vec<FaceHistory>) -> History {
    History {
        faces,
        level: HistoryLevel::Derived,
    }
}

/// Reported when the geometry does not say where a face came from.
pub(crate) fn unknown(result: &Described) -> History {
    History {
        faces: result
            .topology
            .faces
            .iter()
            .map(|_| FaceHistory {
                origins: Vec::new(),
                change: Change::Generated,
            })
            .collect(),
        level: HistoryLevel::None,
    }
}

/// The histories of the bodies a boolean left: every face lies on faces of the operands.
pub(crate) fn boolean(
    results: &[Described],
    inputs: &[&Described],
) -> Result<Vec<History>, Refused> {
    let per_body = results
        .iter()
        .map(|r| continued(r, inputs))
        .collect::<Result<Vec<_>, _>>()?;
    let mut uses: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for origin in per_body.iter().flatten().flatten() {
        *uses.entry(*origin).or_insert(0) += 1;
    }
    Ok(results
        .iter()
        .zip(&per_body)
        .map(|(result, origins)| {
            if origins.iter().any(BTreeSet::is_empty) {
                return unknown(result);
            }
            derived(
                origins
                    .iter()
                    .zip(&result.topology.faces)
                    .map(|(from, face)| FaceHistory {
                        origins: from
                            .iter()
                            .map(|(operand, face)| Origin::InputFace {
                                operand: *operand,
                                face: FaceId(*face),
                            })
                            .collect(),
                        change: change_of(from, &uses, face.area, inputs),
                    })
                    .collect(),
            )
        })
        .collect())
}

/// A point in the middle of a profile segment.
fn middle(curve: &Curve2) -> [f64; 2] {
    match *curve {
        Curve2::Line { from, to } => [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
        Curve2::Arc {
            from,
            to,
            center,
            ccw,
        } => {
            let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
            let a = (from[1] - center[1]).atan2(from[0] - center[0]);
            let b = (to[1] - center[1]).atan2(to[0] - center[0]);
            let tau = std::f64::consts::TAU;
            let sweep = if ccw {
                (b - a).rem_euclid(tau)
            } else {
                -(a - b).rem_euclid(tau)
            };
            let mid = a + sweep / 2.0;
            [
                center[0] + radius * mid.cos(),
                center[1] + radius * mid.sin(),
            ]
        }
        // Away from where the circle starts and ends, in case the wall has a seam there.
        Curve2::Circle { center, radius } => [
            center[0] + radius * 2.0_f64.cos(),
            center[1] + radius * 2.0_f64.sin(),
        ],
        // The adapter refuses these before anything asks.
        Curve2::Ellipse { .. } | Curve2::Spline { .. } => curve.ends().0,
    }
}

/// The history of an extruded region: a side face is swept from the segment whose middle
/// lies on it at half height; a flat face square to the sweep with no segment on it is a cap.
pub(crate) fn extrude(
    result: &Described,
    region: &Region,
    plane: &Plane,
    extent: &Extent,
) -> Result<History, Refused> {
    let half = (extent.from + extent.to) / 2.0;
    let segments: Vec<_> = std::iter::once(&region.outer)
        .chain(&region.holes)
        .flat_map(|l| &l.segments)
        .collect();
    let points: Vec<P3> = segments
        .iter()
        .map(|s| plane.point(middle(&s.curve), half))
        .collect();
    let rows = result
        .body
        .face_distances_within(&result.order, &points, REACH)
        .map_err(|e| e.to_string())?;
    let mut faces = Vec::with_capacity(result.topology.faces.len());
    let mut named: BTreeSet<EntityTag> = BTreeSet::new();
    for (i, face) in result.topology.faces.iter().enumerate() {
        let swept: Vec<EntityTag> = rows
            .get(i)
            .map(|row| {
                row.iter()
                    .zip(&segments)
                    .filter(|(d, _)| d.is_some_and(|d| d <= ON))
                    .map(|(_, s)| s.tag)
                    .collect()
            })
            .unwrap_or_default();
        let origins: Vec<Origin> = if swept.is_empty() {
            let Surface::Plane { origin, normal } = face.surface else {
                return Ok(unknown(result));
            };
            let along = dot(normal, plane.normal);
            let height = dot(sub(origin, plane.origin), plane.normal);
            let end = if along >= 1.0 - 1e-9 && (height - extent.to).abs() <= ON {
                CapEnd::End
            } else if along <= -1.0 + 1e-9 && (height - extent.from).abs() <= ON {
                CapEnd::Start
            } else {
                return Ok(unknown(result));
            };
            vec![Origin::Cap { end }]
        } else {
            named.extend(swept.iter().copied());
            swept
                .into_iter()
                .map(|tag| Origin::ProfileSegment { tag })
                .collect()
        };
        faces.push(FaceHistory {
            origins,
            change: Change::Generated,
        });
    }
    // Every segment sweeps a face; if one is missing the wall was built some other way.
    if segments.iter().any(|s| !named.contains(&s.tag)) {
        return Ok(unknown(result));
    }
    Ok(derived(faces))
}

/// How the blend of one edge is recognised among the new faces.
pub(crate) enum BlendKind {
    /// A round: tangent to both faces of its edge.
    Round,
    /// A chamfer: it meets each face of its edge this far from the edge, in the order
    /// `Edge::faces` lists them.
    Chamfer([f64; 2]),
}

/// The history of a blended body. A face that lies on an input face continues it. A new
/// face is the blend of the picked edge whose two faces it runs along (tangent to both for
/// a round, at the chamfer's distances for a chamfer), or the corner patch of the vertex
/// where the blends around it meet.
pub(crate) fn blend(
    result: &Described,
    input: &Described,
    picked: &[(EdgeId, BlendKind)],
) -> Result<History, Refused> {
    let on = continued(result, &[input])?;
    let mut uses: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for origin in on.iter().flatten() {
        *uses.entry(*origin).or_insert(0) += 1;
    }
    let topology = &result.topology;
    let mut blend_of: Vec<Option<EdgeId>> = vec![None; topology.faces.len()];
    for (i, from) in on.iter().enumerate() {
        if !from.is_empty() {
            continue;
        }
        let mut found: Vec<EdgeId> = Vec::new();
        for (edge, kind) in picked {
            let Some(old) = input.topology.edge(*edge) else {
                continue;
            };
            let [a, b] = old.faces.as_slice() else {
                continue;
            };
            let mut runs_along = [false, false];
            for id in topology.edges_of(FaceId(i as u32)) {
                let Some(shared) = topology.edge(id) else {
                    continue;
                };
                for other in shared.faces.iter().filter(|f| f.0 as usize != i) {
                    for (side, face) in [a, b].into_iter().enumerate() {
                        if !on[other.0 as usize].contains(&(0, face.0)) {
                            continue;
                        }
                        runs_along[side] |= match kind {
                            BlendKind::Round => shared.convexity == Some(Convexity::Smooth),
                            BlendKind::Chamfer(distances) => input
                                .body
                                .edge_closest_point(
                                    &input.order,
                                    input.edges[edge.0 as usize],
                                    shared.midpoint,
                                )
                                .map_err(|e| e.to_string())?
                                .is_some_and(|c| (c.distance - distances[side]).abs() <= ON),
                        };
                    }
                }
            }
            if runs_along == [true, true] {
                found.push(*edge);
            }
        }
        match found.as_slice() {
            [one] => blend_of[i] = Some(*one),
            [] => {}
            _ => return Ok(unknown(result)),
        }
    }

    let mut faces = Vec::with_capacity(topology.faces.len());
    for (i, from) in on.iter().enumerate() {
        if !from.is_empty() {
            faces.push(FaceHistory {
                origins: from
                    .iter()
                    .map(|(_, face)| Origin::InputFace {
                        operand: 0,
                        face: FaceId(*face),
                    })
                    .collect(),
                change: change_of(from, &uses, topology.faces[i].area, &[input]),
            });
            continue;
        }
        if let Some(edge) = blend_of[i] {
            faces.push(FaceHistory {
                origins: vec![Origin::InputEdge { operand: 0, edge }],
                change: Change::Generated,
            });
            continue;
        }
        // A corner patch: the one input vertex every blend around it ends at.
        let mut around: BTreeSet<EdgeId> = BTreeSet::new();
        for id in topology.edges_of(FaceId(i as u32)) {
            let Some(shared) = topology.edge(id) else {
                continue;
            };
            for other in &shared.faces {
                if let Some(edge) = blend_of[other.0 as usize] {
                    around.insert(edge);
                }
            }
        }
        let mut corners: Option<BTreeSet<VertexId>> = None;
        for edge in &around {
            let ends: BTreeSet<VertexId> = input
                .topology
                .edge(*edge)
                .map(|e| e.vertices.iter().copied().collect())
                .unwrap_or_default();
            corners = Some(match corners {
                Some(common) => common.intersection(&ends).copied().collect(),
                None => ends,
            });
        }
        let corner = corners.filter(|_| around.len() >= 2).and_then(|common| {
            let mut all = common.into_iter();
            match (all.next(), all.next()) {
                (Some(vertex), None) => Some(vertex),
                _ => None,
            }
        });
        let Some(vertex) = corner else {
            return Ok(unknown(result));
        };
        faces.push(FaceHistory {
            origins: vec![Origin::InputVertex { operand: 0, vertex }],
            change: Change::Generated,
        });
    }
    Ok(derived(faces))
}
