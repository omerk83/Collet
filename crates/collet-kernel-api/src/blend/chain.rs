//! Several edges at once: a full round, or blends that do not touch, one after another.

use crate::geom::{dot, sub};
use crate::{
    BodyId, Change, Curve, EdgeId, FaceHistory, FaceId, KResult, KernelAdapter, KernelError,
    OpOutput, Origin, Topology,
};

use super::{EPS, Section, blend_edge, norm, parallel, refuse, scale};

/// Two edges of one flat face, rounded at half its width: a full round.
fn as_full_round(topology: &Topology, edges: &[(EdgeId, f64)]) -> Option<(FaceId, [FaceId; 2])> {
    let [(a, ra), (b, rb)] = <[(EdgeId, f64); 2]>::try_from(edges).ok()?;
    let (ea, eb) = (topology.edge(a)?, topology.edge(b)?);
    let centre = *ea.faces.iter().find(|f| eb.faces.contains(f))?;
    let (Curve::Line { dir: da }, Curve::Line { dir: db }) = (ea.curve, eb.curve) else {
        return None;
    };
    let gap = sub(eb.midpoint, ea.midpoint);
    let width = norm(sub(gap, scale(da, dot(gap, da))));
    let half = (ra - width / 2.0).abs() < EPS && (rb - width / 2.0).abs() < EPS;
    let side = |e: &crate::Edge| e.faces.iter().find(|f| **f != centre).copied();
    (half && parallel(da, db)).then_some((centre, [side(ea)?, side(eb)?]))
}

/// The edge of `topology` that continues `edge` of the body before an operation whose
/// history is `faces`: the one between the faces that continue the edge's two faces.
fn same_edge(
    before: &Topology,
    after: &Topology,
    faces: &[FaceHistory],
    edge: EdgeId,
) -> Option<EdgeId> {
    let old = before.edge(edge)?;
    let continues = |new: &FaceId, old: FaceId| {
        faces.get(new.0 as usize).is_some_and(|h| {
            h.origins.contains(&Origin::InputFace {
                operand: 0,
                face: old,
            })
        })
    };
    let [a, b] = old.faces[..] else { return None };
    let mut found = (0..after.edges.len() as u32).map(EdgeId).filter(|id| {
        let new = &after.edges[id.0 as usize].faces;
        new.len() == 2
            && ((continues(&new[0], a) && continues(&new[1], b))
                || (continues(&new[0], b) && continues(&new[1], a)))
    });
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// What the kernel's own blend refused, built from swept sections: a full round, or edges
/// that do not touch each other, one after another. History as for
/// [`KernelAdapter::fillet`]; `body` is unchanged.
pub fn blend_edges(
    kernel: &mut dyn KernelAdapter,
    body: BodyId,
    edges: &[(EdgeId, Section)],
) -> KResult<OpOutput> {
    let original = kernel.topology(body)?;
    let radii: Option<Vec<(EdgeId, f64)>> = edges
        .iter()
        .map(|(e, s)| match s {
            Section::Fillet(r) => Some((*e, *r)),
            Section::Chamfer(..) => None,
        })
        .collect();
    if let Some((centre, sides)) = radii.and_then(|r| as_full_round(&original, &r)) {
        return kernel.full_round(body, centre, sides);
    }
    // Blends that share a corner need a corner patch, which sections cannot make.
    let mut used = Vec::new();
    for (edge, _) in edges {
        let Some(e) = original.edge(*edge) else {
            return Err(KernelError::StaleHandle);
        };
        if e.vertices.iter().any(|v| used.contains(v)) {
            return refuse("blends that meet at a corner cannot be built this way");
        }
        used.extend(e.vertices.iter().copied());
    }
    let mut now = body;
    let mut topology = original.clone();
    let mut history: Option<Vec<FaceHistory>> = None;
    let mut todo: Vec<(EdgeId, EdgeId, Section)> =
        edges.iter().map(|(e, s)| (*e, *e, *s)).collect();
    let mut out = OpOutput::default();
    while let Some((first, edge, size)) = todo.first().copied() {
        todo.remove(0);
        let step = blend_edge(kernel, now, edge, size);
        if now != body {
            kernel.release(now);
        }
        out = step?;
        let result = &out.bodies[0];
        now = result.id;
        let after = kernel.topology(now)?;
        // A blend surface trimmed by the next one means the two overlap, and no single
        // ball makes that shape.
        let overlaps = history.as_ref().is_some_and(|before| {
            result.history.faces.iter().any(|face| {
                face.change != Change::Kept
                    && face.origins.iter().any(|o| {
                        matches!(o, Origin::InputFace { face, .. }
                        if before.get(face.0 as usize).is_some_and(|h| {
                            h.change == Change::Generated
                        }))
                    })
            })
        });
        if overlaps {
            kernel.release(now);
            return refuse("the blends would run into each other");
        }
        let composed: Vec<FaceHistory> = result
            .history
            .faces
            .iter()
            .map(|face| compose(face, history.as_deref(), first))
            .collect();
        for entry in &mut todo {
            let Some(next) = same_edge(&topology, &after, &result.history.faces, entry.1) else {
                kernel.release(now);
                return refuse("an edge was lost while blending the others");
            };
            entry.1 = next;
        }
        history = Some(composed);
        topology = after;
    }
    if let (Some(faces), Some(body)) = (history, out.bodies.first_mut()) {
        body.history.faces = faces;
    }
    Ok(out)
}

/// A face's history in terms of the first body, given the history `before` of the body this
/// step started from and the edge of the first body this step blended.
fn compose(face: &FaceHistory, before: Option<&[FaceHistory]>, edge: EdgeId) -> FaceHistory {
    let Some(before) = before else {
        return face.clone();
    };
    let mut change = face.change;
    let mut origins = Vec::new();
    for origin in &face.origins {
        match origin {
            Origin::InputFace { face: f, .. } => {
                if let Some(old) = before.get(f.0 as usize) {
                    origins.extend(old.origins.iter().copied());
                    if old.change != Change::Kept {
                        change = if old.change == Change::Generated {
                            Change::Generated
                        } else if change == Change::Kept {
                            old.change
                        } else {
                            change
                        };
                    }
                }
            }
            Origin::InputEdge { operand, .. } => origins.push(Origin::InputEdge {
                operand: *operand,
                edge,
            }),
            other => origins.push(*other),
        }
    }
    FaceHistory { origins, change }
}
