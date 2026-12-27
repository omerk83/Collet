//! What the sheet metal features ask of a body's shape.

use collet_kernel_api::geom::{dot, sub, unit};
use collet_kernel_api::{BendRule, BodyId, Curve, FaceId, KernelAdapter, Plane, Surface, Topology};

use std::sync::Arc;

use collet_doc::Feature;

use super::{Builder, Named, Presence};
use crate::api::{BodyRef, FeatureError, FlatEdge, FlatSide, SheetShape};

/// See [`crate::ModelingApi::sheet_shape`].
pub(super) fn shape(
    kernel: &mut dyn KernelAdapter,
    body: BodyId,
    face: FaceId,
    k: f64,
) -> Result<SheetShape, FeatureError> {
    let flat = kernel
        .unfold(body, face, &BendRule::KFactor(k))
        .map_err(|e| FeatureError::kernel(format!("the body cannot be laid flat: {e}")))?;
    Ok(SheetShape {
        thickness: flat.thickness,
        radius: flat.bends.iter().map(|b| b.radius).reduce(f64::min),
    })
}

/// See [`crate::ModelingApi::flat_edge`].
pub(super) fn flat_edge(
    topology: &Topology,
    (body, entity): (BodyRef, Named),
) -> Result<FlatEdge, FeatureError> {
    let Named::Edge(id) = entity else {
        return Err(FeatureError::invalid("pick an edge"));
    };
    let edge = topology
        .edge(id)
        .ok_or_else(|| FeatureError::kernel("an edge that is not there"))?;
    if !matches!(edge.curve, Curve::Line { .. }) {
        return Err(FeatureError::invalid("the edge is not straight"));
    }
    let ends: Vec<[f64; 3]> = edge
        .vertices
        .iter()
        .filter_map(|v| topology.vertices.get(v.0 as usize).map(|v| v.point))
        .collect();
    let (&[from, to], &[first, second]) = (&ends[..], &edge.faces[..]) else {
        return Err(FeatureError::invalid(
            "the edge does not lie between two faces",
        ));
    };
    let normal = |face| match topology.face(face).map(|f| &f.surface) {
        Some(Surface::Plane { normal, .. }) => unit(*normal),
        _ => None,
    };
    let (Some(n1), Some(n2)) = (normal(first), normal(second)) else {
        return Err(FeatureError::invalid("both faces at the edge must be flat"));
    };
    // How far the face's corners lie behind the other face's plane through the edge.
    let reach = |face, other: [f64; 3]| {
        topology
            .edges_of(face)
            .into_iter()
            .filter_map(|e| topology.edge(e))
            .flat_map(|e| &e.vertices)
            .filter_map(|v| topology.vertices.get(v.0 as usize))
            .map(|v| -dot(sub(v.point, from), other))
            .fold(0.0_f64, f64::max)
    };
    Ok(FlatEdge {
        body,
        from,
        to,
        faces: [
            FlatSide {
                normal: n1,
                reach: reach(first, n2),
            },
            FlatSide {
                normal: n2,
                reach: reach(second, n1),
            },
        ],
    })
}

/// True if a flat face of `topology` lies in `plane` and faces along its normal.
pub(super) fn faces_out_of(topology: &Topology, plane: &Plane) -> bool {
    topology.faces.iter().any(|face| {
        let Surface::Plane { origin, normal } = face.surface else {
            return false;
        };
        unit(normal).is_some_and(|n| dot(n, plane.normal) > 1.0 - 1e-9)
            && dot(sub(origin, plane.origin), plane.normal).abs() < 1e-6
    })
}

/// See [`crate::ModelingApi::end_faces`].
pub(super) fn end_faces(
    topology: &Topology,
    origin: [f64; 3],
    normal: [f64; 3],
    along: [f64; 3],
) -> Vec<(f64, f64)> {
    let mut found = Vec::new();
    for (i, face) in topology.faces.iter().enumerate() {
        let Surface::Plane {
            origin: at,
            normal: n,
        } = face.surface
        else {
            continue;
        };
        if unit(n).is_none_or(|n| dot(n, normal) < 1.0 - 1e-9)
            || dot(sub(at, origin), normal).abs() > 1e-6
        {
            continue;
        }
        let mut run = (f64::INFINITY, f64::NEG_INFINITY);
        for edge in topology.edges_of(FaceId(i as u32)) {
            for vertex in topology.edge(edge).map_or(&[][..], |e| &e.vertices) {
                if let Some(v) = topology.vertices.get(vertex.0 as usize) {
                    let d = dot(sub(v.point, origin), along);
                    run = (run.0.min(d), run.1.max(d));
                }
            }
        }
        found.push(run);
    }
    found
}

impl Builder<'_> {
    /// The first feature before this one that `wanted` takes and that was built.
    pub(super) fn earlier_built(&self, wanted: impl Fn(&Feature) -> bool) -> Option<Arc<Feature>> {
        let order = self.site.order;
        order[..order.len().saturating_sub(1)]
            .iter()
            .find_map(|id| {
                let (feature, _) = (self.site.seeds)(id)?;
                (wanted(&feature) && self.presence(id) == Presence::Built).then_some(feature)
            })
    }
}
