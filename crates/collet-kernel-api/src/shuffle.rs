//! A kernel that numbers everything differently.
//!
//! [`Shuffled`] wraps any adapter and renumbers the faces, edges and vertices of every body
//! by a pseudo-random permutation, consistently across topology, history, meshes and edge
//! arguments. Geometry and history are untouched. Whatever is built on top must come out
//! the same, because nothing may depend on the order in which a kernel lists things
//! (naming invariant N1). For tests.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use crate::adapter::{
    BodyId, BoolOp, ChamferSpec, Distance, ExchangeFormat, Item, KResult, KernelAdapter,
    KernelError, KernelInfo, MassProps, OpOutput, SectionCurve, TessTol, Validity,
};
use crate::caps::Capabilities;
use crate::export::ExportDefinition;
use crate::geom::{Axis, P3, Plane, Transform};
use crate::history::Origin;
use crate::mesh::Mesh;
use crate::profile::{Extent, Profile};
use crate::project::{LineSource, Placed, Projection, View};
use crate::sheet::{BendRule, FlatPattern};
use crate::topology::{EdgeId, FaceId, Topology, VertexId};

/// For one kind of entity of one body: `inner[new]` is the wrapped kernel's index, and
/// `outer[old]` the index this wrapper shows.
#[derive(Debug, Clone, Default)]
struct Perm {
    inner: Vec<u32>,
    outer: Vec<u32>,
}

impl Perm {
    fn new(n: usize, mut state: u64) -> Perm {
        let mut inner: Vec<u32> = (0..n as u32).collect();
        // Fisher-Yates with a fixed generator: the same body always gets the same order.
        for i in (1..n).rev() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let j = ((state >> 33) as usize) % (i + 1);
            inner.swap(i, j);
        }
        let mut outer = vec![0; n];
        for (new, old) in inner.iter().enumerate() {
            outer[*old as usize] = new as u32;
        }
        Perm { inner, outer }
    }

    fn out(&self, old: u32) -> u32 {
        self.outer.get(old as usize).copied().unwrap_or(old)
    }

    fn reorder<T: Clone>(&self, items: &[T]) -> Vec<T> {
        self.inner
            .iter()
            .filter_map(|old| items.get(*old as usize).cloned())
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
struct Numbering {
    faces: Perm,
    edges: Perm,
    vertices: Perm,
}

/// An adapter that shows the wrapped adapter's bodies with their faces, edges and vertices
/// in another order.
pub struct Shuffled {
    inner: Box<dyn KernelAdapter>,
    seed: u64,
    bodies: BTreeMap<BodyId, Numbering>,
}

impl Shuffled {
    /// Wraps `inner`. Different seeds give different orders.
    pub fn new(inner: Box<dyn KernelAdapter>, seed: u64) -> Self {
        Shuffled {
            inner,
            seed,
            bodies: BTreeMap::new(),
        }
    }

    fn numbering(&self, body: BodyId) -> KResult<&Numbering> {
        self.bodies.get(&body).ok_or(KernelError::StaleHandle)
    }

    fn adopt(&mut self, body: BodyId) -> KResult<()> {
        let topology = self.inner.topology(body)?;
        // By the body's size, not its handle: the same call must describe its result the
        // same way every time, and a saved body must load with the numbering it had.
        let size = (topology.faces.len() * 961
            + topology.edges.len() * 31
            + topology.vertices.len()) as u64;
        let seed = self.seed ^ size.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.bodies.insert(
            body,
            Numbering {
                faces: Perm::new(topology.faces.len(), seed ^ 1),
                edges: Perm::new(topology.edges.len(), seed ^ 2),
                vertices: Perm::new(topology.vertices.len(), seed ^ 3),
            },
        );
        Ok(())
    }

    /// Renumbers the result of an operation whose operands were `operands`.
    fn renumber(&mut self, mut output: OpOutput, operands: &[BodyId]) -> KResult<OpOutput> {
        for body in &mut output.bodies {
            self.adopt(body.id)?;
            let own = self.numbering(body.id)?.faces.clone();
            let mut faces = own.reorder(&body.history.faces);
            for face in &mut faces {
                for origin in &mut face.origins {
                    let of = |operand: u32| {
                        operands
                            .get(operand as usize)
                            .and_then(|id| self.bodies.get(id))
                    };
                    match origin {
                        Origin::InputFace { operand, face }
                        | Origin::OffsetOf { operand, face } => {
                            if let Some(n) = of(*operand) {
                                face.0 = n.faces.out(face.0);
                            }
                        }
                        Origin::InputEdge { operand, edge } => {
                            if let Some(n) = of(*operand) {
                                edge.0 = n.edges.out(edge.0);
                            }
                        }
                        Origin::InputVertex { operand, vertex } => {
                            if let Some(n) = of(*operand) {
                                vertex.0 = n.vertices.out(vertex.0);
                            }
                        }
                        Origin::ProfileSegment { .. } | Origin::Cap { .. } => {}
                    }
                }
                face.origins.sort();
            }
            body.history.faces = faces;
        }
        Ok(output)
    }

    fn inner_face(&self, body: BodyId, face: FaceId) -> KResult<FaceId> {
        self.numbering(body)?
            .faces
            .inner
            .get(face.0 as usize)
            .map(|old| FaceId(*old))
            .ok_or(KernelError::StaleHandle)
    }

    fn inner_edge(&self, body: BodyId, edge: EdgeId) -> KResult<EdgeId> {
        self.numbering(body)?
            .edges
            .inner
            .get(edge.0 as usize)
            .map(|old| EdgeId(*old))
            .ok_or(KernelError::StaleHandle)
    }
}

impl KernelAdapter for Shuffled {
    fn info(&self) -> KernelInfo {
        self.inner.info()
    }

    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }

    fn set_cancel_flag(&mut self, flag: Option<&AtomicBool>) {
        self.inner.set_cancel_flag(flag);
    }

    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent) -> KResult<OpOutput> {
        let output = self.inner.extrude(profile, plane, extent)?;
        self.renumber(output, &[])
    }

    fn sweep(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        path: &crate::geom::SweepPath,
    ) -> KResult<OpOutput> {
        let output = self.inner.sweep(profile, plane, path)?;
        self.renumber(output, &[])
    }

    fn sweep_with(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        path: &crate::geom::SweepPath,
        options: &crate::geom::SweepOptions,
    ) -> KResult<OpOutput> {
        let output = self.inner.sweep_with(profile, plane, path, options)?;
        self.renumber(output, &[])
    }

    fn distance(&self, a: (BodyId, Item), b: (BodyId, Item)) -> KResult<Distance> {
        let inner = |(body, item): (BodyId, Item)| -> KResult<(BodyId, Item)> {
            Ok((
                body,
                match item {
                    Item::Body => Item::Body,
                    Item::Face(f) => Item::Face(self.inner_face(body, f)?),
                    Item::Edge(e) => Item::Edge(self.inner_edge(body, e)?),
                    Item::Vertex(v) => Item::Vertex(
                        self.numbering(body)?
                            .vertices
                            .inner
                            .get(v.0 as usize)
                            .map(|old| VertexId(*old))
                            .ok_or(KernelError::StaleHandle)?,
                    ),
                },
            ))
        };
        self.inner.distance(inner(a)?, inner(b)?)
    }

    fn bounds(&self, body: BodyId) -> KResult<(crate::geom::P3, crate::geom::P3)> {
        self.inner.bounds(body)
    }

    fn helix(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        axis: &crate::geom::Axis,
        helix: &crate::geom::Helix,
    ) -> KResult<OpOutput> {
        let output = self.inner.helix(profile, plane, axis, helix)?;
        self.renumber(output, &[])
    }

    fn loft_along(
        &mut self,
        sections: &[(Profile, Plane)],
        path: &crate::geom::SweepPath,
    ) -> KResult<OpOutput> {
        let output = self.inner.loft_along(sections, path)?;
        self.renumber(output, &[])
    }

    fn loft(&mut self, sections: &[(Profile, Plane)], ruled: bool) -> KResult<OpOutput> {
        let output = self.inner.loft(sections, ruled)?;
        self.renumber(output, &[])
    }

    fn revolve(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        axis: &Axis,
        angle: f64,
    ) -> KResult<OpOutput> {
        let output = self.inner.revolve(profile, plane, axis, angle)?;
        self.renumber(output, &[])
    }

    fn boolean(&mut self, op: BoolOp, target: BodyId, tools: &[BodyId]) -> KResult<OpOutput> {
        let output = self.inner.boolean(op, target, tools)?;
        let mut operands = vec![target];
        operands.extend_from_slice(tools);
        self.renumber(output, &operands)
    }

    fn fillet(&mut self, body: BodyId, edges: &[(EdgeId, f64)]) -> KResult<OpOutput> {
        let inner: Vec<(EdgeId, f64)> = edges
            .iter()
            .map(|(e, r)| Ok((self.inner_edge(body, *e)?, *r)))
            .collect::<KResult<_>>()?;
        let output = self.inner.fillet(body, &inner)?;
        self.renumber(output, &[body])
    }

    fn shell(&mut self, body: BodyId, open: &[FaceId], thickness: f64) -> KResult<OpOutput> {
        let inner: Vec<FaceId> = open
            .iter()
            .map(|face| self.inner_face(body, *face))
            .collect::<KResult<_>>()?;
        let output = self.inner.shell(body, &inner, thickness)?;
        self.renumber(output, &[body])
    }

    fn section(&mut self, body: BodyId, face: FaceId, plane: &Plane) -> KResult<Vec<SectionCurve>> {
        let inner = self.inner_face(body, face)?;
        self.inner.section(body, inner, plane)
    }

    fn chamfer(&mut self, body: BodyId, edges: &[(EdgeId, ChamferSpec)]) -> KResult<OpOutput> {
        let inner: Vec<(EdgeId, ChamferSpec)> = edges
            .iter()
            .map(|(e, s)| Ok((self.inner_edge(body, *e)?, *s)))
            .collect::<KResult<_>>()?;
        let output = self.inner.chamfer(body, &inner)?;
        self.renumber(output, &[body])
    }

    fn delete_faces(&mut self, body: BodyId, faces: &[FaceId]) -> KResult<OpOutput> {
        let inner: Vec<FaceId> = faces
            .iter()
            .map(|face| self.inner_face(body, *face))
            .collect::<KResult<_>>()?;
        let output = self.inner.delete_faces(body, &inner)?;
        self.renumber(output, &[body])
    }

    fn offset_faces(&mut self, body: BodyId, faces: &[(FaceId, f64)]) -> KResult<OpOutput> {
        let inner: Vec<(FaceId, f64)> = faces
            .iter()
            .map(|(face, distance)| Ok((self.inner_face(body, *face)?, *distance)))
            .collect::<KResult<_>>()?;
        let output = self.inner.offset_faces(body, &inner)?;
        self.renumber(output, &[body])
    }

    fn move_faces(&mut self, body: BodyId, faces: &[FaceId], by: P3) -> KResult<OpOutput> {
        let inner: Vec<FaceId> = faces
            .iter()
            .map(|face| self.inner_face(body, *face))
            .collect::<KResult<_>>()?;
        let output = self.inner.move_faces(body, &inner, by)?;
        self.renumber(output, &[body])
    }

    fn draft(
        &mut self,
        body: BodyId,
        faces: &[FaceId],
        neutral: &Plane,
        angle: f64,
    ) -> KResult<OpOutput> {
        let inner: Vec<FaceId> = faces
            .iter()
            .map(|face| self.inner_face(body, *face))
            .collect::<KResult<_>>()?;
        let output = self.inner.draft(body, &inner, neutral, angle)?;
        self.renumber(output, &[body])
    }

    fn split(&mut self, body: BodyId, plane: &Plane) -> KResult<OpOutput> {
        let output = self.inner.split(body, plane)?;
        self.renumber(output, &[body])
    }

    fn full_round(
        &mut self,
        body: BodyId,
        centre: FaceId,
        sides: [FaceId; 2],
    ) -> KResult<OpOutput> {
        let centre = self.inner_face(body, centre)?;
        let sides = [
            self.inner_face(body, sides[0])?,
            self.inner_face(body, sides[1])?,
        ];
        let output = self.inner.full_round(body, centre, sides)?;
        self.renumber(output, &[body])
    }

    fn transform(&mut self, body: BodyId, motion: &Transform) -> KResult<OpOutput> {
        let output = self.inner.transform(body, motion)?;
        self.renumber(output, &[body])
    }

    fn unfold(&mut self, body: BodyId, from: FaceId, rule: &BendRule) -> KResult<FlatPattern> {
        let inner = self.inner_face(body, from)?;
        let mut out = self.inner.unfold(body, inner, rule)?;
        let n = self.numbering(body)?;
        for edge in &mut out.edges {
            edge.source = EdgeId(n.edges.out(edge.source.0));
        }
        for bend in &mut out.bends {
            bend.face = FaceId(n.faces.out(bend.face.0));
        }
        // The order is nobody's to rely on either.
        out.edges.reverse();
        out.bends.reverse();
        Ok(out)
    }

    fn project(&mut self, bodies: &[Placed], view: &View) -> KResult<Projection> {
        let mut out = self.inner.project(bodies, view)?;
        for curve in &mut out.curves {
            let body = bodies.get(curve.part).ok_or(KernelError::StaleHandle)?;
            let n = self.numbering(body.body)?;
            curve.source = match curve.source {
                LineSource::Edge(e) => LineSource::Edge(EdgeId(n.edges.out(e.0))),
                LineSource::Outline(f) => LineSource::Outline(FaceId(n.faces.out(f.0))),
            };
        }
        // The order is nobody's to rely on either.
        out.curves.reverse();
        Ok(out)
    }

    fn topology(&self, body: BodyId) -> KResult<Topology> {
        let n = self.numbering(body)?;
        let inner = self.inner.topology(body)?;
        let mut faces = n.faces.reorder(&inner.faces);
        for face in &mut faces {
            for edge in face.loops.iter_mut().flatten() {
                edge.0 = n.edges.out(edge.0);
            }
        }
        let mut edges = n.edges.reorder(&inner.edges);
        for edge in &mut edges {
            edge.faces = edge
                .faces
                .iter()
                .map(|f| FaceId(n.faces.out(f.0)))
                .collect();
            edge.vertices = edge
                .vertices
                .iter()
                .map(|v| VertexId(n.vertices.out(v.0)))
                .collect();
        }
        let mut vertices = n.vertices.reorder(&inner.vertices);
        for vertex in &mut vertices {
            vertex.edges = vertex
                .edges
                .iter()
                .map(|e| EdgeId(n.edges.out(e.0)))
                .collect();
        }
        Ok(Topology {
            faces,
            edges,
            vertices,
        })
    }

    fn tessellate(&self, body: BodyId, tolerance: &TessTol) -> KResult<Mesh> {
        let n = self.numbering(body)?;
        let mut mesh = self.inner.tessellate(body, tolerance)?;
        for face in &mut mesh.triangle_face {
            face.0 = n.faces.out(face.0);
        }
        for line in &mut mesh.edges {
            line.edge.0 = n.edges.out(line.edge.0);
        }
        Ok(mesh)
    }

    fn mass_properties(&self, body: BodyId) -> KResult<MassProps> {
        self.inner.mass_properties(body)
    }

    fn inertia(&self, body: BodyId) -> KResult<[f64; 6]> {
        self.inner.inertia(body)
    }

    fn check(&self, body: BodyId) -> KResult<Validity> {
        self.inner.check(body)
    }

    fn import(&mut self, format: ExchangeFormat, bytes: &[u8]) -> KResult<Vec<BodyId>> {
        let bodies = self.inner.import(format, bytes)?;
        for body in &bodies {
            self.adopt(*body)?;
        }
        Ok(bodies)
    }

    fn export(&self, format: ExchangeFormat, bodies: &[BodyId]) -> KResult<Vec<u8>> {
        self.inner.export(format, bodies)
    }

    fn export_assembly(&self, definitions: &[ExportDefinition]) -> KResult<Vec<u8>> {
        self.inner.export_assembly(definitions)
    }

    fn save_native(&self, body: BodyId) -> KResult<Vec<u8>> {
        self.inner.save_native(body)
    }

    fn load_native(&mut self, bytes: &[u8]) -> KResult<BodyId> {
        let body = self.inner.load_native(bytes)?;
        self.adopt(body)?;
        Ok(body)
    }

    fn release(&mut self, body: BodyId) {
        self.bodies.remove(&body);
        self.inner.release(body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conformance;
    use crate::mock::MockKernel;

    #[test]
    fn a_shuffled_kernel_is_still_a_conforming_kernel() {
        for seed in [1, 2, 3] {
            let report = conformance::run(&mut || {
                Box::new(Shuffled::new(Box::new(MockKernel::new()), seed))
            });
            assert!(report.failed.is_empty(), "{report}");
        }
    }

    #[test]
    fn the_order_really_changes() {
        let mut plain = MockKernel::new();
        let mut shuffled = Shuffled::new(Box::new(MockKernel::new()), 7);
        let profile = Profile::rectangle(4.0, 3.0);
        let a = plain
            .extrude(&profile, &Plane::XY, &Extent::blind(2.0))
            .expect("extrudes");
        let b = shuffled
            .extrude(&profile, &Plane::XY, &Extent::blind(2.0))
            .expect("extrudes");
        let (ta, tb) = (
            plain.topology(a.bodies[0].id).expect("topology"),
            shuffled.topology(b.bodies[0].id).expect("topology"),
        );
        assert_ne!(ta, tb);
        assert_ne!(a.bodies[0].history, b.bodies[0].history);
        assert!(tb.check_consistency().is_ok());
    }
}
