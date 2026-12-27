//! `KernelAdapter` on top of `solidcore-ops`.

use std::collections::{BTreeMap, BTreeSet};

use collet_kernel_api::geom::{add, cross, dot, scale, sub, unit};
use collet_kernel_api::{
    Axis, BodyId, BoolOp, CapEnd, Capabilities, ChamferSpec, Change, Curve2, EdgeId, EntityTag,
    ExchangeFormat, Extent, FaceHistory, FaceId, History, HistoryLevel, KResult, KernelAdapter,
    KernelError, KernelInfo, Loop, MassProps, Mesh, Op, OpOutput, OpSupport, Origin, P3, Plane,
    Polyline, Profile, ProfileSupport, Region, ResultBody, Surface, TessTol, Threading, Topology,
    Transform, V3, Validity,
};
use solidcore_ops::sweep::{Curve, DraftCorner};
use solidcore_ops::{Blend, BlendOptions, Body, BooleanOp, ChamferSecond, CheckLevel, Corners};
use solidcore_record::brep as rec;

use crate::derive::{self, BlendKind};
use crate::topo::{self, Described};

/// The commit of solidcore this adapter is built against (ADR-0002).
const PINNED: &str = "510e41d";

/// solidcore's modelling tolerance, millimetres.
const TOLERANCE: f64 = 1e-6;

/// How far apart the ends of two profile segments may be and still join.
const JOIN: f64 = 1e-7;

/// The solidcore kernel.
pub struct SolidcoreKernel {
    capabilities: Capabilities,
    bodies: BTreeMap<BodyId, Described>,
    next: u64,
}

fn invalid<T>(message: impl Into<String>) -> KResult<T> {
    Err(KernelError::InvalidInput(message.into()))
}

/// solidcore's refusal as a kernel error.
fn refused(op: Op) -> impl Fn(solidcore_ops::Error) -> KernelError {
    move |e| match e {
        solidcore_ops::Error::Argument => {
            KernelError::InvalidInput("solidcore refused the input".to_owned())
        }
        other => KernelError::Failed {
            op,
            message: other.to_string(),
        },
    }
}

fn failed(op: Op) -> impl Fn(String) -> KernelError {
    move |message| KernelError::Failed { op, message }
}

fn finite(values: &[f64]) -> KResult<()> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        invalid("a number is not finite")
    }
}

/// A profile segment as a curve in space, on `plane` lifted by `lift`.
fn in_space(curve: &Curve2, plane: &Plane, lift: f64) -> KResult<Curve> {
    let tau = std::f64::consts::TAU;
    match *curve {
        Curve2::Line { from, to } => {
            finite(&[from[0], from[1], to[0], to[1]])?;
            if (from[0] - to[0]).hypot(from[1] - to[1]) <= JOIN {
                return invalid("a profile line has no length");
            }
            Ok(Curve::Line {
                start: plane.point(from, lift),
                end: plane.point(to, lift),
            })
        }
        Curve2::Arc {
            from,
            to,
            center,
            ccw,
        } => {
            finite(&[from[0], from[1], to[0], to[1], center[0], center[1]])?;
            let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
            let other = (to[0] - center[0]).hypot(to[1] - center[1]);
            if radius <= JOIN || (radius - other).abs() > JOIN {
                return invalid("a profile arc's ends are not on one circle about its centre");
            }
            let a = (from[1] - center[1]).atan2(from[0] - center[0]);
            let b = (to[1] - center[1]).atan2(to[0] - center[0]);
            // solidcore's arcs run counter-clockwise about their axis; a clockwise arc is a
            // counter-clockwise one about the reversed normal, where angles change sign.
            let (axis, start, target) = if ccw {
                (plane.normal, a, b)
            } else {
                (scale(plane.normal, -1.0), -a, -b)
            };
            let sweep = (target - start).rem_euclid(tau);
            if sweep <= 1e-12 {
                return invalid("a profile arc has no length; use a circle for a full turn");
            }
            Ok(Curve::Arc {
                center: plane.point(center, lift),
                axis,
                reference: plane.x,
                radius,
                start,
                end: start + sweep,
            })
        }
        Curve2::Circle { center, radius } => {
            finite(&[center[0], center[1], radius])?;
            if radius <= JOIN {
                return invalid("a profile circle needs a positive radius");
            }
            Ok(Curve::Arc {
                center: plane.point(center, lift),
                axis: plane.normal,
                reference: plane.x,
                radius,
                start: 0.0,
                end: tau,
            })
        }
        Curve2::Ellipse { .. } | Curve2::Spline { .. } => Err(KernelError::Unsupported {
            op: Op::Extrude,
            reason: "solidcore profiles cannot have ellipses or splines".to_owned(),
        }),
    }
}

fn loop_in_space(l: &Loop, plane: &Plane, lift: f64, out: &mut Vec<Curve>) -> KResult<()> {
    if l.segments.is_empty() {
        return invalid("a profile loop is empty");
    }
    for s in &l.segments {
        out.push(in_space(&s.curve, plane, lift)?);
    }
    if !l.is_closed(JOIN) {
        return invalid("a profile loop is not closed");
    }
    // solidcore takes over a minute to refuse a polygon that crosses itself, so the plain
    // case is refused here. Loops with arcs are left to solidcore.
    if let Some(corners) = l.corners() {
        if !collet_kernel_api::profile::is_simple(&corners) {
            return invalid("a profile loop crosses or touches itself");
        }
        if collet_kernel_api::profile::signed_area(&corners).abs() <= JOIN {
            return invalid("a profile loop encloses no area");
        }
    }
    Ok(())
}

/// The record of one solid of `whole`: the material region `region` with the shells around
/// it, its faces, edges and vertices renumbered in their old order.
fn solid_of(whole: &rec::Brep, region: usize) -> Option<rec::Brep> {
    let material = whole.regions.get(region)?;
    let outer = *material.shells.first()?;
    // The voids inside this solid: regions whose outer shell is one of its inner shells.
    let voids: Vec<&rec::Region> = whole
        .regions
        .iter()
        .skip(1)
        .filter(|r| {
            r.void
                && r.shells
                    .first()
                    .is_some_and(|s| material.shells[1..].contains(s))
        })
        .collect();
    let mut shells: Vec<u32> = material.shells.clone();
    for v in &voids {
        for s in &v.shells {
            if !shells.contains(s) {
                shells.push(*s);
            }
        }
    }
    shells.sort_unstable();
    let shell_index = |s: u32| shells.iter().position(|x| *x == s).map(|i| i as u32);

    let mut keep_face = vec![false; whole.faces.len()];
    for s in &shells {
        match whole.shells.get(*s as usize)? {
            rec::Shell::Faces { faces, wires } if wires.is_empty() => {
                for f in faces {
                    *keep_face.get_mut(f.face as usize)? = true;
                }
            }
            _ => return None,
        }
    }
    let renumber = |keep: &[bool]| -> Vec<Option<u32>> {
        let mut next = 0;
        keep.iter()
            .map(|k| {
                k.then(|| {
                    next += 1;
                    next - 1
                })
            })
            .collect()
    };
    let face_index = renumber(&keep_face);
    let mut keep_edge = vec![false; whole.edges.len()];
    let mut keep_vertex = vec![false; whole.vertices.len()];
    for (f, _) in whole.faces.iter().zip(&keep_face).filter(|(_, k)| **k) {
        for l in &f.loops {
            match l {
                rec::Loop::Edges { edges } => {
                    for e in edges {
                        *keep_edge.get_mut(e.edge as usize)? = true;
                    }
                }
                rec::Loop::Vertex { vertex } => *keep_vertex.get_mut(*vertex as usize)? = true,
            }
        }
    }
    for (e, _) in whole.edges.iter().zip(&keep_edge).filter(|(_, k)| **k) {
        for v in e.vertices {
            *keep_vertex.get_mut(v as usize)? = true;
        }
    }
    let edge_index = renumber(&keep_edge);
    let vertex_index = renumber(&keep_vertex);

    let mut faces = Vec::new();
    for (f, _) in whole.faces.iter().zip(&keep_face).filter(|(_, k)| **k) {
        let mut face = f.clone();
        for l in &mut face.loops {
            match l {
                rec::Loop::Edges { edges } => {
                    for e in edges {
                        e.edge = (*edge_index.get(e.edge as usize)?)?;
                    }
                }
                rec::Loop::Vertex { vertex } => {
                    *vertex = (*vertex_index.get(*vertex as usize)?)?;
                }
            }
        }
        faces.push(face);
    }
    let mut edges = Vec::new();
    for (e, _) in whole.edges.iter().zip(&keep_edge).filter(|(_, k)| **k) {
        let mut edge = e.clone();
        for v in &mut edge.vertices {
            *v = (*vertex_index.get(*v as usize)?)?;
        }
        for u in &mut edge.uses {
            u.face = (*face_index.get(u.face as usize)?)?;
        }
        edges.push(edge);
    }
    let vertices = whole
        .vertices
        .iter()
        .zip(&keep_vertex)
        .filter(|(_, k)| **k)
        .map(|(v, _)| v.clone())
        .collect();
    let mut new_shells = Vec::new();
    for s in &shells {
        let rec::Shell::Faces { faces, .. } = whole.shells.get(*s as usize)? else {
            return None;
        };
        let mut list = Vec::new();
        for f in faces {
            list.push(rec::OrientedFace {
                face: (*face_index.get(f.face as usize)?)?,
                forward: f.forward,
            });
        }
        new_shells.push(rec::Shell::Faces {
            faces: list,
            wires: Vec::new(),
        });
    }
    let map_shells =
        |list: &[u32]| -> Option<Vec<u32>> { list.iter().map(|s| shell_index(*s)).collect() };
    let mut regions = vec![
        rec::Region {
            shells: vec![shell_index(outer)?],
            void: false,
        },
        rec::Region {
            shells: map_shells(&material.shells)?,
            void: false,
        },
    ];
    for v in voids {
        regions.push(rec::Region {
            shells: map_shells(&v.shells)?,
            void: true,
        });
    }
    Some(rec::Brep {
        version: whole.version,
        tolerance: whole.tolerance,
        regions,
        shells: new_shells,
        faces,
        edges,
        vertices,
    })
}

impl SolidcoreKernel {
    /// A new kernel with no bodies.
    pub fn new() -> SolidcoreKernel {
        let derived = |limits: &str| OpSupport {
            history: HistoryLevel::Derived,
            limits: limits.to_owned(),
        };
        let mut ops = BTreeMap::new();
        ops.insert(
            Op::Extrude,
            derived("history is derived from where the faces lie, not reported by the kernel"),
        );
        ops.insert(
            Op::Revolve,
            derived("history is derived from where the faces lie, not reported by the kernel"),
        );
        ops.insert(
            Op::Boolean,
            derived("history is derived from where the faces lie, not reported by the kernel"),
        );
        ops.insert(
            Op::Fillet,
            derived("history is derived; a blend the geometry cannot tie to one edge fails"),
        );
        ops.insert(
            Op::Chamfer,
            derived(
                "history is derived; unequal distances must be the same for every edge of a call",
            ),
        );
        for op in [
            Op::Transform,
            Op::Tessellate,
            Op::MassProperties,
            Op::Check,
            Op::NativeSerialization,
        ] {
            ops.insert(op, OpSupport::exact());
        }
        SolidcoreKernel {
            capabilities: Capabilities {
                ops,
                profiles: ProfileSupport {
                    arcs: true,
                    curves: false,
                    holes: true,
                },
                import: Vec::new(),
                export: Vec::new(),
                analytic_surfaces: true,
                exact_mass_properties: false,
                mirror: false,
                threading: Threading::SingleThread,
            },
            bodies: BTreeMap::new(),
            next: 1,
        }
    }

    /// How many bodies are held; lets tests check that nothing leaks.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    fn held(&self, body: BodyId) -> KResult<&Described> {
        self.bodies.get(&body).ok_or(KernelError::StaleHandle)
    }

    fn keep(&mut self, described: Described, history: History) -> ResultBody {
        let id = BodyId(self.next);
        self.next += 1;
        self.bodies.insert(id, described);
        ResultBody { id, history }
    }

    /// The solids of `body`, each described on its own.
    fn solids(op: Op, body: Body) -> KResult<Vec<Described>> {
        let whole = topo::describe(body).map_err(failed(op))?;
        let material: Vec<usize> = whole
            .record
            .regions
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, r)| !r.void)
            .map(|(i, _)| i)
            .collect();
        if material.len() <= 1 {
            return Ok(vec![whole]);
        }
        material
            .into_iter()
            .map(|region| {
                let record =
                    solid_of(&whole.record, region).ok_or_else(|| KernelError::Failed {
                        op,
                        message: "the result has several solids that could not be told apart"
                            .to_owned(),
                    })?;
                let (body, order) = Body::from_record(&record, true).map_err(refused(op))?;
                // Described from the kernel's own record of it, so that the description is
                // what a later operation sees.
                let _ = order;
                topo::describe(body).map_err(failed(op))
            })
            .collect()
    }

    fn extrude_region(
        region: &Region,
        plane: &Plane,
        extent: &Extent,
    ) -> KResult<(Described, History)> {
        let mut curves = Vec::new();
        loop_in_space(&region.outer, plane, extent.from, &mut curves)?;
        for hole in &region.holes {
            loop_in_space(hole, plane, extent.from, &mut curves)?;
        }
        let body = solidcore_ops::sweep::extrude(
            &curves,
            plane.normal,
            extent.to - extent.from,
            0.0,
            DraftCorner::Tangent,
            true,
        )
        .map_err(|e| match e {
            // solidcore's word for a profile it cannot make a solid of.
            solidcore_ops::Error::NotSolid | solidcore_ops::Error::Empty => {
                KernelError::InvalidInput(format!("the profile does not bound an area: {e}"))
            }
            other => refused(Op::Extrude)(other),
        })?;
        let described = topo::describe(body).map_err(failed(Op::Extrude))?;
        let history =
            derive::extrude(&described, region, plane, extent).map_err(failed(Op::Extrude))?;
        Ok((described, history))
    }

    fn revolve_region(
        region: &Region,
        plane: &Plane,
        axis_origin: P3,
        axis_dir: V3,
        side_dir: V3,
        angle: f64,
        full: bool,
    ) -> KResult<(Described, History)> {
        let mut curves = Vec::new();
        loop_in_space(&region.outer, plane, 0.0, &mut curves)?;
        for hole in &region.holes {
            loop_in_space(hole, plane, 0.0, &mut curves)?;
        }
        let turn = angle.min(std::f64::consts::TAU);
        let body = solidcore_ops::sweep::revolve(&curves, axis_origin, axis_dir, turn, true)
            .map_err(|e| match e {
                solidcore_ops::Error::NotSolid | solidcore_ops::Error::Empty => {
                    KernelError::InvalidInput(format!("the profile does not bound an area: {e}"))
                }
                other => refused(Op::Revolve)(other),
            })?;
        let mut described = topo::describe(body).map_err(failed(Op::Revolve))?;
        let history = derive_revolve(
            &mut described,
            region,
            plane,
            axis_origin,
            axis_dir,
            side_dir,
            turn,
            full,
        )
        .map_err(failed(Op::Revolve))?;
        Ok((described, history))
    }

    fn blended(
        &mut self,
        op: Op,
        body: BodyId,
        picked: Vec<(EdgeId, BlendKind)>,
        run: impl FnOnce(&Body, &solidcore_ops::Order, &[usize]) -> solidcore_ops::Result<Vec<String>>,
    ) -> KResult<OpOutput> {
        let input = self.held(body)?;
        if picked.is_empty() {
            return invalid("no edges were given");
        }
        let mut edges = Vec::with_capacity(picked.len());
        for (i, (edge, _)) in picked.iter().enumerate() {
            let record = *input
                .edges
                .get(edge.0 as usize)
                .ok_or(KernelError::StaleHandle)?;
            if picked[..i].iter().any(|(e, _)| e == edge) {
                return invalid("an edge was given twice");
            }
            edges.push(record);
        }
        let (copy, order) = input
            .body
            .copy_with_order(&input.order)
            .map_err(refused(op))?;
        let warnings = run(&copy, &order, &edges).map_err(refused(op))?;
        let result = topo::describe(copy).map_err(failed(op))?;
        let history = derive::blend(&result, input, &picked).map_err(failed(op))?;
        // Never return an unchanged or unblended body as if the blend succeeded:
        // every requested edge must produce at least one blend face.
        let blended_edges: BTreeSet<EdgeId> = history
            .faces
            .iter()
            .flat_map(|f| &f.origins)
            .filter_map(|o| match o {
                Origin::InputEdge { edge, .. } => Some(*edge),
                _ => None,
            })
            .collect();
        if let Some((edge, _)) = picked.iter().find(|(e, _)| !blended_edges.contains(e)) {
            let verb = if op == Op::Fillet { "round" } else { "bevel" };
            return Err(KernelError::Unsupported {
                op,
                reason: format!(
                    "solidcore could not {verb} edge {}; concave blends on revolved faces are not supported",
                    edge.0
                ),
            });
        }
        Ok(OpOutput {
            bodies: vec![self.keep(result, history)],
            warnings,
        })
    }
}

impl Default for SolidcoreKernel {
    fn default() -> Self {
        SolidcoreKernel::new()
    }
}

impl KernelAdapter for SolidcoreKernel {
    fn info(&self) -> KernelInfo {
        KernelInfo {
            id: "solidcore".to_owned(),
            version: format!("0.1.0+{PINNED}"),
            tolerance: TOLERANCE,
        }
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent) -> KResult<OpOutput> {
        finite(&plane.origin)?;
        finite(&[extent.from, extent.to])?;
        let plane = Plane::new(plane.origin, plane.x, plane.normal)
            .ok_or_else(|| KernelError::InvalidInput("the plane is degenerate".to_owned()))?;
        if extent.to - extent.from <= JOIN {
            return invalid("the sweep must end after it starts");
        }
        if profile.regions.is_empty() {
            return invalid("the profile has no area");
        }
        // Everything is built before anything is kept: a failure leaves the kernel as it was.
        let built = profile
            .regions
            .iter()
            .map(|region| Self::extrude_region(region, &plane, extent))
            .collect::<KResult<Vec<_>>>()?;
        Ok(OpOutput {
            bodies: built
                .into_iter()
                .map(|(described, history)| self.keep(described, history))
                .collect(),
            warnings: Vec::new(),
        })
    }

    fn revolve(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        axis: &Axis,
        angle: f64,
    ) -> KResult<OpOutput> {
        finite(&plane.origin)?;
        finite(&axis.origin)?;
        finite(&axis.dir)?;
        finite(&[angle])?;
        let plane = Plane::new(plane.origin, plane.x, plane.normal)
            .ok_or_else(|| KernelError::InvalidInput("the plane is degenerate".to_owned()))?;
        let Some(dir) = unit(axis.dir) else {
            return invalid("the axis has no direction");
        };
        if dot(dir, plane.normal).abs() > 1e-9
            || dot(sub(axis.origin, plane.origin), plane.normal).abs() > TOLERANCE
        {
            return invalid("the axis must lie in the sketch plane");
        }
        let tau = std::f64::consts::TAU;
        if !(angle > 1e-9 && angle <= tau + 1e-9) {
            return invalid("the angle must be above zero and at most a full turn");
        }
        if profile.regions.is_empty() {
            return invalid("the profile has no area");
        }
        let full = angle >= tau - 1e-9;
        let local = sub(axis.origin, plane.origin);
        let point = [dot(local, plane.x), dot(local, plane.y())];
        let along = [dot(dir, plane.x), dot(dir, plane.y())];
        let Some((low, high)) = profile.distance_range(point, along) else {
            return invalid("the profile is empty");
        };
        if low < -TOLERANCE && high > TOLERANCE {
            return invalid("the axis crosses the profile; it may only touch its edge");
        }
        if high - low <= TOLERANCE {
            return invalid("the profile lies on the axis");
        }
        let left = cross(plane.normal, dir);
        let side_dir = if high > TOLERANCE {
            left
        } else {
            scale(left, -1.0)
        };
        let built = profile
            .regions
            .iter()
            .map(|region| {
                Self::revolve_region(region, &plane, axis.origin, dir, side_dir, angle, full)
            })
            .collect::<KResult<Vec<_>>>()?;
        Ok(OpOutput {
            bodies: built
                .into_iter()
                .map(|(described, history)| self.keep(described, history))
                .collect(),
            warnings: Vec::new(),
        })
    }

    fn boolean(&mut self, op: BoolOp, target: BodyId, tools: &[BodyId]) -> KResult<OpOutput> {
        let mut inputs = vec![self.held(target)?];
        for tool in tools {
            inputs.push(self.held(*tool)?);
        }
        let which = match op {
            BoolOp::Union => BooleanOp::Union,
            BoolOp::Subtract => BooleanOp::Subtract,
            BoolOp::Intersect => BooleanOp::Intersect,
        };
        let fail = refused(Op::Boolean);
        // solidcore's boolean consumes its operands, so it gets copies.
        let mut result = inputs[0].body.copy().map_err(&fail)?;
        for tool in &inputs[1..] {
            let copy = tool.body.copy().map_err(&fail)?;
            match solidcore_ops::boolean::boolean(result, copy, which).map_err(&fail)? {
                Some(body) => result = body,
                None => return Ok(OpOutput::default()),
            }
        }
        let pieces = Self::solids(Op::Boolean, result)?;
        let histories = derive::boolean(&pieces, &inputs).map_err(failed(Op::Boolean))?;
        Ok(OpOutput {
            bodies: pieces
                .into_iter()
                .zip(histories)
                .map(|(described, history)| self.keep(described, history))
                .collect(),
            warnings: Vec::new(),
        })
    }

    fn fillet(&mut self, body: BodyId, edges: &[(EdgeId, f64)]) -> KResult<OpOutput> {
        for (_, radius) in edges {
            if !(radius.is_finite() && *radius > 0.0) {
                return invalid("a fillet radius must be positive");
            }
        }
        let sizes: Vec<f64> = edges.iter().map(|(_, r)| *r).collect();
        let picked = edges.iter().map(|(e, _)| (*e, BlendKind::Round)).collect();
        self.blended(Op::Fillet, body, picked, |copy, order, edges| {
            let done = solidcore_ops::blend_ordered(
                copy,
                order,
                Blend::Round,
                edges,
                &sizes,
                &[],
                Corners::Filled,
                BlendOptions::default(),
            )?;
            Ok(if done.dropped.iter().any(|d| *d) {
                vec!["a larger fillet removed an edge before it could be rounded".to_owned()]
            } else {
                Vec::new()
            })
        })
    }

    fn chamfer(&mut self, body: BodyId, edges: &[(EdgeId, ChamferSpec)]) -> KResult<OpOutput> {
        let mut equal = Vec::new();
        let mut unequal = Vec::new();
        for (_, spec) in edges {
            match *spec {
                ChamferSpec::Distance(d) if d.is_finite() && d > 0.0 => equal.push(d),
                ChamferSpec::TwoDistances(a, b)
                    if a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0 =>
                {
                    unequal.push([a, b]);
                }
                ChamferSpec::DistanceAngle(..) => {
                    return Err(KernelError::Unsupported {
                        op: Op::Chamfer,
                        reason: "a chamfer by distance and angle".to_owned(),
                    });
                }
                _ => return invalid("a chamfer distance must be positive"),
            }
        }
        let picked: Vec<(EdgeId, BlendKind)> = edges
            .iter()
            .map(|(e, spec)| {
                let distances = match *spec {
                    ChamferSpec::Distance(d) => [d, d],
                    ChamferSpec::TwoDistances(a, b) => [a, b],
                    // Refused above.
                    ChamferSpec::DistanceAngle(d, _) => [d, d],
                };
                (*e, BlendKind::Chamfer(distances))
            })
            .collect();
        if unequal.is_empty() {
            return self.blended(Op::Chamfer, body, picked, |copy, order, edges| {
                solidcore_ops::blend_ordered(
                    copy,
                    order,
                    Blend::Chamfer,
                    edges,
                    &equal,
                    &[],
                    Corners::Filled,
                    BlendOptions::default(),
                )
                .map(|_| Vec::new())
            });
        }
        let [first, second] = unequal[0];
        if !equal.is_empty() || unequal.iter().any(|d| *d != [first, second]) {
            return Err(KernelError::Unsupported {
                op: Op::Chamfer,
                reason: "solidcore takes one pair of distances for all the edges of a call"
                    .to_owned(),
            });
        }
        // The face the first distance is measured along: the first face of each edge.
        let input = self.held(body)?;
        let along = edges
            .iter()
            .map(|(e, _)| {
                input
                    .topology
                    .edge(*e)
                    .and_then(|edge| edge.faces.first())
                    .map(|f| f.0 as usize)
                    .ok_or(KernelError::StaleHandle)
            })
            .collect::<KResult<Vec<usize>>>()?;
        self.blended(Op::Chamfer, body, picked, |copy, order, edges| {
            solidcore_ops::chamfer_sides_ordered(
                copy,
                order,
                edges,
                &along,
                first,
                ChamferSecond::Distance(second),
            )
            .map(|()| Vec::new())
        })
    }

    fn transform(&mut self, body: BodyId, motion: &Transform) -> KResult<OpOutput> {
        let input = self.held(body)?;
        finite(&motion.translation)?;
        for row in &motion.rotation {
            finite(row)?;
        }
        if !motion.is_rigid() {
            return invalid("the motion is not rigid");
        }
        let fail = refused(Op::Transform);
        let (copy, before) = input.body.copy_with_order(&input.order).map_err(&fail)?;
        // solidcore multiplies a row vector from the left: the translation is the last row.
        let r = motion.rotation;
        let t = motion.translation;
        let matrix = [
            [r[0][0], r[1][0], r[2][0], 0.0],
            [r[0][1], r[1][1], r[2][1], 0.0],
            [r[0][2], r[1][2], r[2][2], 0.0],
            [t[0], t[1], t[2], 1.0],
        ];
        copy.transform(&matrix).map_err(&fail)?;
        let result = topo::describe(copy).map_err(failed(Op::Transform))?;
        // The copy's faces are the kernel's own faces before and after the motion, so this
        // history is the kernel's bookkeeping, not a derivation.
        let faces = result
            .order
            .faces
            .iter()
            .map(|kernel| {
                before
                    .faces
                    .iter()
                    .position(|f| f == kernel)
                    .map(|i| FaceHistory {
                        origins: vec![Origin::InputFace {
                            operand: 0,
                            face: FaceId(i as u32),
                        }],
                        change: Change::Kept,
                    })
            })
            .collect::<Option<Vec<_>>>();
        let history = match faces {
            Some(faces) => History {
                faces,
                level: HistoryLevel::Exact,
            },
            None => derive::unknown(&result),
        };
        Ok(OpOutput {
            bodies: vec![self.keep(result, history)],
            warnings: Vec::new(),
        })
    }

    fn topology(&self, body: BodyId) -> KResult<Topology> {
        self.held(body).map(|b| b.topology.clone())
    }

    fn tessellate(&self, body: BodyId, tolerance: &TessTol) -> KResult<Mesh> {
        let held = self.held(body)?;
        finite(&[tolerance.linear, tolerance.angular])?;
        if tolerance.linear <= 0.0 || tolerance.angular <= 0.0 {
            return invalid("mesh tolerances must be positive");
        }
        let fail = |message: String| KernelError::Failed {
            op: Op::Tessellate,
            message,
        };
        let spec = solidcore_tess::MeshTolerance {
            chord: tolerance.linear,
            angle: Some(tolerance.angular),
        };
        let (lo, hi) = held.body.bounds().map_err(refused(Op::Tessellate))?;
        let size = collet_kernel_api::geom::norm(collet_kernel_api::geom::sub(hi, lo)).max(1.0);
        let (plan, _) =
            solidcore_tess::plan(&held.record, &spec, size).map_err(|e| fail(e.to_string()))?;
        let (mesh, refused_faces) = plan.evaluate();
        if let Some(face) = refused_faces.first() {
            return Err(fail(format!(
                "face {} could not be meshed: {}",
                face.face, face.reason
            )));
        }
        let mut neutral: Vec<Option<EdgeId>> = vec![None; held.record.edges.len()];
        for (id, record) in held.edges.iter().enumerate() {
            neutral[*record] = Some(EdgeId(id as u32));
        }
        Ok(Mesh {
            positions: mesh.positions.iter().map(|p| [p.x, p.y, p.z]).collect(),
            triangles: mesh.triangles.clone(),
            triangle_face: mesh.tri_face.iter().map(|f| FaceId(*f)).collect(),
            edges: mesh
                .edges
                .iter()
                .enumerate()
                .filter_map(|(i, line)| {
                    Some(Polyline {
                        edge: (*neutral.get(i)?)?,
                        points: line.iter().map(|p| [p.x, p.y, p.z]).collect(),
                    })
                })
                .collect(),
        })
    }

    fn mass_properties(&self, body: BodyId) -> KResult<MassProps> {
        let held = self.held(body)?;
        let fail = refused(Op::MassProperties);
        let measured = held.body.mass_properties(1e-8).map_err(&fail)?;
        Ok(MassProps {
            volume: held.body.volume(1e-9).map_err(&fail)?,
            area: measured.area,
            centroid: measured.centroid,
        })
    }

    fn check(&self, body: BodyId) -> KResult<Validity> {
        let held = self.held(body)?;
        let fail = refused(Op::Check);
        let report = held.body.check(CheckLevel::All).map_err(&fail)?;
        let closed = held.body.is_manifold_solid().map_err(&fail)?;
        let mut issues: Vec<String> = report.text.lines().map(str::to_owned).collect();
        if report.is_valid() {
            issues.clear();
        }
        if !closed {
            issues.push("the body is not a closed solid".to_owned());
        }
        Ok(Validity {
            valid: report.is_valid() && closed,
            closed,
            issues,
        })
    }

    fn import(&mut self, _format: ExchangeFormat, _bytes: &[u8]) -> KResult<Vec<BodyId>> {
        Err(KernelError::Unsupported {
            op: Op::Import,
            reason: "the solidcore adapter does not read exchange files yet".to_owned(),
        })
    }

    fn save_native(&self, body: BodyId) -> KResult<Vec<u8>> {
        let held = self.held(body)?;
        serde_json::to_vec(&held.record).map_err(|e| KernelError::Failed {
            op: Op::NativeSerialization,
            message: e.to_string(),
        })
    }

    fn load_native(&mut self, bytes: &[u8]) -> KResult<BodyId> {
        let record: rec::Brep = serde_json::from_slice(bytes)
            .map_err(|e| KernelError::InvalidInput(format!("not a solidcore body: {e}")))?;
        let (body, _) = Body::from_record(&record, false).map_err(|e| {
            KernelError::InvalidInput(format!("solidcore refused the saved body: {e}"))
        })?;
        let described = topo::describe(body).map_err(failed(Op::NativeSerialization))?;
        let history = derive::unknown(&described);
        Ok(self.keep(described, history).id)
    }

    fn release(&mut self, body: BodyId) {
        self.bodies.remove(&body);
    }
}

/// How far a point may be from a face and still be on it, millimetres.
const ON: f64 = 1e-6;

/// How far solidcore looks for a face near a point.
const REACH: f64 = 1e-4;

fn segment_middle(curve: &Curve2) -> [f64; 2] {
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
        Curve2::Circle { center, radius } => [
            center[0] + radius * 2.0_f64.cos(),
            center[1] + radius * 2.0_f64.sin(),
        ],
        // Refused by `in_space` before anything asks.
        Curve2::Ellipse { .. } | Curve2::Spline { .. } => curve.ends().0,
    }
}

fn rotate_vec(v: V3, axis: V3, angle: f64) -> V3 {
    let (s, c) = angle.sin_cos();
    let k_cross_v = cross(axis, v);
    let k_dot_v = dot(axis, v);
    [
        v[0] * c + k_cross_v[0] * s + axis[0] * k_dot_v * (1.0 - c),
        v[1] * c + k_cross_v[1] * s + axis[1] * k_dot_v * (1.0 - c),
        v[2] * c + k_cross_v[2] * s + axis[2] * k_dot_v * (1.0 - c),
    ]
}

fn rotate_about(p: P3, origin: P3, axis: V3, angle: f64) -> P3 {
    add(origin, rotate_vec(sub(p, origin), axis, angle))
}

fn revolved_surface(
    curve: &Curve2,
    plane: &Plane,
    axis_origin: P3,
    axis_dir: V3,
    side_dir: V3,
) -> Option<Surface> {
    match *curve {
        Curve2::Line { from, to } => {
            let p_from = plane.point(from, 0.0);
            let p_to = plane.point(to, 0.0);
            let r_from = dot(sub(p_from, axis_origin), side_dir).abs();
            let r_to = dot(sub(p_to, axis_origin), side_dir).abs();
            let z_from = dot(sub(p_from, axis_origin), axis_dir);
            let z_to = dot(sub(p_to, axis_origin), axis_dir);
            let dr = r_to - r_from;
            let dz = z_to - z_from;
            if dr.abs() <= TOLERANCE && r_from > TOLERANCE {
                Some(Surface::Cylinder {
                    origin: axis_origin,
                    axis: axis_dir,
                    radius: r_from,
                })
            } else if dz.abs() > TOLERANCE && dr.abs() > TOLERANCE {
                let z_apex = z_from - r_from * (dz / dr);
                Some(Surface::Cone {
                    apex: add(axis_origin, scale(axis_dir, z_apex)),
                    axis: if dr / dz > 0.0 {
                        axis_dir
                    } else {
                        scale(axis_dir, -1.0)
                    },
                    half_angle: (dr / dz).abs().atan(),
                })
            } else {
                None
            }
        }
        Curve2::Circle { center, radius } => {
            let p_c = plane.point(center, 0.0);
            let r_c = dot(sub(p_c, axis_origin), side_dir).abs();
            let z_c = dot(sub(p_c, axis_origin), axis_dir);
            let on_axis = add(axis_origin, scale(axis_dir, z_c));
            if r_c <= TOLERANCE {
                Some(Surface::Sphere {
                    center: on_axis,
                    radius,
                })
            } else if r_c > radius + TOLERANCE {
                Some(Surface::Torus {
                    center: on_axis,
                    axis: axis_dir,
                    major: r_c,
                    minor: radius,
                })
            } else {
                None
            }
        }
        Curve2::Arc { from, center, .. } => {
            let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
            let p_c = plane.point(center, 0.0);
            let r_c = dot(sub(p_c, axis_origin), side_dir).abs();
            let z_c = dot(sub(p_c, axis_origin), axis_dir);
            let on_axis = add(axis_origin, scale(axis_dir, z_c));
            if r_c <= TOLERANCE {
                Some(Surface::Sphere {
                    center: on_axis,
                    radius,
                })
            } else if r_c > radius + TOLERANCE {
                Some(Surface::Torus {
                    center: on_axis,
                    axis: axis_dir,
                    major: r_c,
                    minor: radius,
                })
            } else {
                None
            }
        }
        Curve2::Ellipse { .. } | Curve2::Spline { .. } => None,
    }
}

/// The history of a revolved region: a side face is swept from the segment whose middle lies on
/// it at half the turn; a flat face in the start or end plane with no segment on it is a cap.
/// When solidcore records a revolved analytic face as a NURBS (`Surface::Other`), its exact
/// analytic class is filled in from the segment that swept it.
#[allow(clippy::too_many_arguments)]
fn derive_revolve(
    result: &mut Described,
    region: &Region,
    plane: &Plane,
    axis_origin: P3,
    axis_dir: V3,
    side_dir: V3,
    angle: f64,
    full: bool,
) -> Result<History, topo::Refused> {
    let segments: Vec<_> = std::iter::once(&region.outer)
        .chain(&region.holes)
        .flat_map(|l| &l.segments)
        .filter(|s| {
            // A line segment that lies on the axis degenerates to a line and sweeps no face.
            let p = plane.point(segment_middle(&s.curve), 0.0);
            let off_axis = dot(sub(p, axis_origin), side_dir).abs();
            !(matches!(s.curve, Curve2::Line { .. }) && off_axis <= TOLERANCE)
        })
        .collect();
    let half = angle / 2.0;
    let points: Vec<P3> = segments
        .iter()
        .map(|s| {
            rotate_about(
                plane.point(segment_middle(&s.curve), 0.0),
                axis_origin,
                axis_dir,
                half,
            )
        })
        .collect();
    let rows = result
        .body
        .face_distances_within(&result.order, &points, REACH)
        .map_err(|e| e.to_string())?;
    let end_normal = rotate_vec(plane.normal, axis_dir, angle);
    let end_side = rotate_vec(side_dir, axis_dir, angle);
    let mut faces = Vec::with_capacity(result.topology.faces.len());
    let mut named: BTreeSet<EntityTag> = BTreeSet::new();
    let mut classified: Vec<(usize, Surface)> = Vec::new();
    for (i, face) in result.topology.faces.iter().enumerate() {
        let swept: Vec<_> = rows
            .get(i)
            .map(|row| {
                row.iter()
                    .zip(&segments)
                    .filter(|(d, _)| d.is_some_and(|d| d <= ON))
                    .map(|(_, s)| *s)
                    .collect()
            })
            .unwrap_or_default();
        let origins: Vec<Origin> = if swept.is_empty() {
            if full {
                return Ok(derive::unknown(result));
            }
            let Surface::Plane { origin, normal } = face.surface else {
                return Ok(derive::unknown(result));
            };
            let on_start = dot(normal, plane.normal).abs() >= 1.0 - 1e-9
                && dot(sub(origin, axis_origin), plane.normal).abs() <= ON
                && dot(sub(face.point, axis_origin), side_dir) > ON;
            let on_end = dot(normal, end_normal).abs() >= 1.0 - 1e-9
                && dot(sub(origin, axis_origin), end_normal).abs() <= ON
                && dot(sub(face.point, axis_origin), end_side) > ON;
            let end = match (on_start, on_end) {
                (true, false) => CapEnd::Start,
                (false, true) => CapEnd::End,
                _ => return Ok(derive::unknown(result)),
            };
            vec![Origin::Cap { end }]
        } else {
            if matches!(face.surface, Surface::Other)
                && let [only] = swept.as_slice()
                && let Some(analytic) =
                    revolved_surface(&only.curve, plane, axis_origin, axis_dir, side_dir)
            {
                classified.push((i, analytic));
            }
            named.extend(swept.iter().map(|s| s.tag));
            swept
                .into_iter()
                .map(|s| Origin::ProfileSegment { tag: s.tag })
                .collect()
        };
        faces.push(FaceHistory {
            origins,
            change: Change::Generated,
        });
    }
    if segments.iter().any(|s| !named.contains(&s.tag)) {
        return Ok(derive::unknown(result));
    }
    for (i, analytic) in classified {
        result.topology.faces[i].surface = analytic;
    }
    Ok(History {
        faces,
        level: HistoryLevel::Derived,
    })
}
