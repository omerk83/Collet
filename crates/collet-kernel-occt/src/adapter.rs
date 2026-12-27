//! `KernelAdapter` on top of the shim.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};

use collet_kernel_api::blend::{Section, blend_edges};
use collet_kernel_api::geom::{dot, norm, sub, unit};
use collet_kernel_api::{
    Axis, BendRule, BodyId, BoolOp, Capabilities, ChamferSpec, Curve2, Distance, EdgeId,
    ExchangeFormat, ExportContent, ExportDefinition, Extent, FaceId, FlatPattern, HistoryLevel,
    Item, KResult, KernelAdapter, KernelError, KernelInfo, Loop, MassProps, Mesh, Op, OpOutput,
    OpSupport, PathSegment, Placed, Plane, Profile, ProfileSupport, Projection, ResultBody,
    SectionCurve, SweepOptions, SweepPath, TessTol, Threading, Topology, Transform, Validity, View,
};

use crate::ffi::{Refusal, Reply, Shim};
use crate::wire::{self, Cursor, Malformed};

// Operation numbers, as in `dispatch` in shim.cpp.
const VERSION: i32 = 0;
const EXTRUDE: i32 = 1;
const BOOLEAN: i32 = 2;
const FILLET: i32 = 3;
const CHAMFER: i32 = 4;
const TRANSFORM: i32 = 5;
const TOPOLOGY: i32 = 6;
const TESSELLATE: i32 = 7;
const MASS: i32 = 8;
const CHECK: i32 = 9;
const EXPORT_STEP: i32 = 10;
const IMPORT_STEP: i32 = 11;
/// The deepest nesting of brackets a STEP file may have; real ones stay in single figures.
const MAX_STEP_DEPTH: usize = 200;
const SAVE: i32 = 12;
const LOAD: i32 = 13;
const RELEASE: i32 = 14;
const REVOLVE: i32 = 15;
const SHELL: i32 = 16;
const DRAFT: i32 = 17;
const FULL_ROUND: i32 = 18;
const SPLIT: i32 = 19;
const SWEEP: i32 = 20;
const LOFT: i32 = 21;
const SECTION: i32 = 22;
const BOUNDS: i32 = 23;
const HELIX: i32 = 24;
const DISTANCE: i32 = 25;
const DELETE_FACES: i32 = 26;
const OFFSET_FACES: i32 = 27;
const MOVE_FACES: i32 = 28;
const EXPORT_ASSEMBLY: i32 = 29;
const PROJECT: i32 = 30;
const UNFOLD_SURVEY: i32 = 31;
const UNFOLD: i32 = 32;

/// OCCT's `Precision::Confusion()`: points closer than this are the same point.
const TOLERANCE: f64 = 1e-7;

/// The OpenCASCADE kernel.
pub struct OcctKernel {
    shim: Shim,
    version: String,
    capabilities: Capabilities,
    /// The description of every body held, made once when the body is.
    topologies: BTreeMap<BodyId, Topology>,
    /// Mass properties already measured. A body never changes, and a rebuild asks for the
    /// same one several times; on a long thread each measuring takes seconds.
    masses: Mutex<BTreeMap<BodyId, Vec<f64>>>,
    /// Whether a refused blend is tried again as a swept section.
    own_blends: bool,
}

fn refused(op: Op, refusal: Refusal) -> KernelError {
    match refusal.code {
        1 => KernelError::InvalidInput(refusal.message),
        3 => KernelError::StaleHandle,
        4 => KernelError::Cancelled,
        _ => KernelError::Failed {
            op,
            message: refusal.message,
        },
    }
}

fn malformed(op: Op) -> impl Fn(Malformed) -> KernelError {
    move |_| KernelError::Failed {
        op,
        message: "the kernel shim answered in an unexpected layout".to_owned(),
    }
}

fn finite(values: &[f64]) -> KResult<()> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(KernelError::InvalidInput(
            "a number is not finite".to_owned(),
        ))
    }
}

impl OcctKernel {
    /// A new kernel with no bodies. `None` if the shim could not start.
    pub fn new() -> Option<OcctKernel> {
        let shim = Shim::new()?;
        // Asked once: any call into the shim waits for whatever another kernel is doing.
        static VERSION_TEXT: OnceLock<String> = OnceLock::new();
        let version = match VERSION_TEXT.get() {
            Some(version) => version.clone(),
            None => {
                let text = String::from_utf8(shim.call(VERSION, &[], &[]).ok()?.bytes).ok()?;
                VERSION_TEXT.get_or_init(|| text).clone()
            }
        };
        let mut ops = BTreeMap::new();
        for op in [
            Op::Extrude,
            Op::Revolve,
            Op::Boolean,
            Op::Fillet,
            Op::Chamfer,
            Op::Shell,
            Op::Draft,
            Op::MoveFaces,
            Op::DeleteFaces,
            Op::FullRound,
            Op::Split,
            Op::Sweep,
            Op::Loft,
            Op::Transform,
            Op::Tessellate,
            Op::MassProperties,
            Op::Check,
            Op::Export,
            Op::NativeSerialization,
            Op::Project,
            Op::Unfold,
        ] {
            ops.insert(op, OpSupport::exact());
        }
        ops.insert(
            Op::Import,
            OpSupport {
                history: HistoryLevel::None,
                limits: "STEP solids only; imported faces have no history".to_owned(),
            },
        );
        Some(OcctKernel {
            shim,
            version,
            capabilities: Capabilities {
                ops,
                profiles: ProfileSupport {
                    arcs: true,
                    curves: true,
                    holes: true,
                },
                import: vec![ExchangeFormat::Step],
                export: vec![ExchangeFormat::Step],
                analytic_surfaces: true,
                exact_mass_properties: true,
                mirror: true,
                threading: Threading::SingleThread,
            },
            topologies: BTreeMap::new(),
            masses: Mutex::default(),
            own_blends: true,
        })
    }

    /// Leaves fillets and chamfers to OpenCASCADE alone, without
    /// [`collet_kernel_api::blend`]; for tests that compare the two.
    pub fn without_own_blends(mut self) -> OcctKernel {
        self.own_blends = false;
        self
    }

    /// How many bodies are held; lets tests check that nothing leaks.
    pub fn body_count(&self) -> usize {
        self.topologies.len()
    }

    fn call(&self, op: Op, code: i32, nums: &[f64], bytes: &[u8]) -> KResult<Reply> {
        finite(nums)?;
        self.shim
            .call(code, nums, bytes)
            .map_err(|refusal| refused(op, refusal))
    }

    fn known(&self, body: BodyId) -> KResult<&Topology> {
        self.topologies.get(&body).ok_or(KernelError::StaleHandle)
    }

    /// The shim's answer about the mass of `body`, measured once.
    fn mass(&self, body: BodyId) -> KResult<Vec<f64>> {
        self.known(body)?;
        let mut masses = self.masses.lock().unwrap_or_else(|held| held.into_inner());
        if let Some(mass) = masses.get(&body) {
            return Ok(mass.clone());
        }
        let reply = self.call(Op::MassProperties, MASS, &[body.0 as f64], &[])?;
        masses.insert(body, reply.nums.clone());
        Ok(reply.nums)
    }

    fn drop_in_shim(&self, id: u64) {
        // Releasing cannot fail in a way that matters: an unknown id is ignored.
        let _ = self.shim.call(RELEASE, &[id as f64], &[]);
    }

    /// Describes body `id` of the shim and keeps the description.
    fn adopt(&mut self, op: Op, id: u64) -> KResult<BodyId> {
        let described = self
            .call(op, TOPOLOGY, &[id as f64], &[])
            .and_then(|reply| wire::topology(&mut Cursor::new(&reply.nums)).map_err(malformed(op)))
            .and_then(|topology| {
                topology
                    .check_consistency()
                    .map(|()| topology)
                    .map_err(|message| KernelError::Failed { op, message })
            });
        match described {
            Ok(topology) => {
                self.topologies.insert(BodyId(id), topology);
                Ok(BodyId(id))
            }
            Err(error) => {
                self.drop_in_shim(id);
                Err(error)
            }
        }
    }

    /// Turns the shim's answer to an operation into bodies with their histories. If
    /// anything is wrong, every body of the answer is released again.
    fn results(&mut self, op: Op, reply: &Reply) -> KResult<OpOutput> {
        let mut cursor = Cursor::new(&reply.nums);
        let raw = wire::bodies(&mut cursor)
            .and_then(|raw| cursor.done().map(|()| raw))
            .map_err(malformed(op))?;
        let release_all = |kernel: &mut OcctKernel| {
            for body in &raw {
                kernel.topologies.remove(&BodyId(body.id));
                kernel.drop_in_shim(body.id);
            }
        };
        let Some(histories) = wire::histories(&raw) else {
            release_all(self);
            return Err(KernelError::Failed {
                op,
                message: "the kernel did not say where one of the resulting faces came from"
                    .to_owned(),
            });
        };
        let mut bodies = Vec::with_capacity(raw.len());
        for (body, history) in raw.iter().zip(histories) {
            let adopted = self.adopt(op, body.id).and_then(|id| {
                if self.topologies[&id].faces.len() == history.faces.len() {
                    Ok(id)
                } else {
                    Err(malformed(op)(Malformed))
                }
            });
            match adopted {
                Ok(id) => bodies.push(ResultBody { id, history }),
                Err(error) => {
                    release_all(self);
                    return Err(error);
                }
            }
        }
        Ok(OpOutput {
            bodies,
            warnings: Vec::new(),
        })
    }
}

impl OcctKernel {
    /// A blend OpenCASCADE refused, built as a swept section instead
    /// ([`collet_kernel_api::blend`]). If that cannot do it either, OpenCASCADE's reason
    /// stands: it describes the usual case better.
    fn own_blend(
        &mut self,
        body: BodyId,
        sections: &[(EdgeId, Section)],
        refused: KernelError,
    ) -> KResult<OpOutput> {
        if !self.own_blends {
            return Err(refused);
        }
        blend_edges(self, body, sections).map_err(|error| match error {
            KernelError::Cancelled => error,
            _ => refused,
        })
    }
}

fn invalid<T>(message: &str) -> KResult<T> {
    Err(KernelError::InvalidInput(message.to_owned()))
}

fn checked_plane(plane: &Plane) -> KResult<Plane> {
    Plane::new(plane.origin, plane.x, plane.normal)
        .map_or_else(|| invalid("the plane is degenerate"), Ok)
}

/// Every loop of `profile` is closed, and there is one.
fn checked_loops(profile: &Profile) -> KResult<()> {
    if profile.regions.is_empty() {
        return invalid("the profile is empty");
    }
    let loops = profile
        .regions
        .iter()
        .flat_map(|r| std::iter::once(&r.outer).chain(&r.holes));
    for lp in loops {
        if !lp.is_closed(TOLERANCE) {
            return invalid("a profile loop is not closed");
        }
    }
    Ok(())
}

fn put_plane(nums: &mut Vec<f64>, plane: &Plane) {
    nums.extend(plane.origin);
    nums.extend(plane.x);
    nums.extend(plane.normal);
}

impl OcctKernel {
    fn lofted(
        &mut self,
        sections: &[(Profile, Plane)],
        ruled: bool,
        path: Option<&SweepPath>,
    ) -> KResult<OpOutput> {
        if sections.len() < 2 {
            return invalid("a loft needs two sections at least");
        }
        let mut nums = vec![if ruled { 1.0 } else { 0.0 }, sections.len() as f64];
        match path {
            None => nums.push(0.0),
            Some(path) => {
                nums.push(1.0);
                put_path(&mut nums, path);
            }
        }
        for (profile, plane) in sections {
            let plane = checked_plane(plane)?;
            checked_loops(profile)?;
            put_plane(&mut nums, &plane);
            put_profile(&mut nums, profile);
        }
        let reply = self.call(Op::Loft, LOFT, &nums, &[])?;
        self.results(Op::Loft, &reply)
    }
}

fn put_path(nums: &mut Vec<f64>, path: &SweepPath) {
    nums.extend(path.from);
    nums.push(path.segments.len() as f64);
    for segment in &path.segments {
        match segment {
            PathSegment::Line { to } => {
                nums.push(0.0);
                nums.extend(to);
            }
            PathSegment::Arc { via, to } => {
                nums.push(1.0);
                nums.extend(via);
                nums.extend(to);
            }
        }
    }
}

fn put_profile(nums: &mut Vec<f64>, profile: &Profile) {
    nums.push(profile.regions.len() as f64);
    for region in &profile.regions {
        nums.push((1 + region.holes.len()) as f64);
        put_loop(nums, &region.outer);
        for hole in &region.holes {
            put_loop(nums, hole);
        }
    }
}

fn put_loop(nums: &mut Vec<f64>, lp: &Loop) {
    nums.push(lp.segments.len() as f64);
    for segment in &lp.segments {
        nums.push(f64::from(segment.tag.0));
        match segment.curve {
            Curve2::Ellipse {
                center,
                major,
                minor,
            } => nums.extend([3.0, center[0], center[1], major[0], major[1], minor]),
            Curve2::Spline { ref spans } => {
                nums.extend([4.0, spans.len() as f64]);
                nums.extend(spans.iter().flatten().flatten());
            }
            Curve2::Line { from, to } => nums.extend([0.0, from[0], from[1], to[0], to[1]]),
            Curve2::Arc {
                from,
                to,
                center,
                ccw,
            } => nums.extend([
                1.0,
                from[0],
                from[1],
                to[0],
                to[1],
                center[0],
                center[1],
                f64::from(u8::from(ccw)),
            ]),
            Curve2::Circle { center, radius } => nums.extend([2.0, center[0], center[1], radius]),
        }
    }
}

impl KernelAdapter for OcctKernel {
    fn info(&self) -> KernelInfo {
        KernelInfo {
            id: "occt".to_owned(),
            version: self.version.clone(),
            tolerance: TOLERANCE,
        }
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent) -> KResult<OpOutput> {
        let plane = checked_plane(plane)?;
        let height = extent.to - extent.from;
        if height.is_nan() || height <= TOLERANCE {
            return invalid("the extent must have a positive height");
        }
        checked_loops(profile)?;
        let mut nums = Vec::new();
        put_plane(&mut nums, &plane);
        nums.extend([extent.from, extent.to]);
        put_profile(&mut nums, profile);
        let reply = self.call(Op::Extrude, EXTRUDE, &nums, &[])?;
        self.results(Op::Extrude, &reply)
    }

    fn sweep(&mut self, profile: &Profile, plane: &Plane, path: &SweepPath) -> KResult<OpOutput> {
        self.sweep_with(profile, plane, path, &SweepOptions::default())
    }

    fn sweep_with(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        path: &SweepPath,
        options: &SweepOptions,
    ) -> KResult<OpOutput> {
        if !options.twist.is_finite() {
            return invalid("the twist is not a number");
        }
        if options.twist != 0.0 && options.guide.is_some() {
            return invalid("a sweep takes a twist or a guide curve, not both");
        }
        let plane = checked_plane(plane)?;
        checked_loops(profile)?;
        if path.segments.is_empty() {
            return invalid("the sweep path is empty");
        }
        let mut nums = Vec::new();
        put_plane(&mut nums, &plane);
        put_path(&mut nums, path);
        nums.push(options.twist);
        match &options.guide {
            None => nums.push(0.0),
            Some(guide) => {
                nums.push(1.0);
                put_path(&mut nums, guide);
            }
        }
        put_profile(&mut nums, profile);
        let reply = self.call(Op::Sweep, SWEEP, &nums, &[])?;
        self.results(Op::Sweep, &reply)
    }

    fn loft(&mut self, sections: &[(Profile, Plane)], ruled: bool) -> KResult<OpOutput> {
        self.lofted(sections, ruled, None)
    }

    fn loft_along(&mut self, sections: &[(Profile, Plane)], path: &SweepPath) -> KResult<OpOutput> {
        self.lofted(sections, false, Some(path))
    }

    fn revolve(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        axis: &Axis,
        angle: f64,
    ) -> KResult<OpOutput> {
        let plane = checked_plane(plane)?;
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
        let full = angle >= tau - 1e-9;
        checked_loops(profile)?;
        // In sketch coordinates the profile must stay on one side of the axis; touching it
        // is fine (a rectangle turned about one of its sides).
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
        let mut nums = Vec::new();
        put_plane(&mut nums, &plane);
        nums.extend(axis.origin);
        nums.extend(dir);
        nums.extend([angle, f64::from(u8::from(full))]);
        put_profile(&mut nums, profile);
        let reply = self.call(Op::Revolve, REVOLVE, &nums, &[])?;
        self.results(Op::Revolve, &reply)
    }

    fn boolean(&mut self, op: BoolOp, target: BodyId, tools: &[BodyId]) -> KResult<OpOutput> {
        self.known(target)?;
        for tool in tools {
            self.known(*tool)?;
        }
        if tools.contains(&target) {
            return Err(KernelError::InvalidInput(
                "a body cannot be combined with itself".to_owned(),
            ));
        }
        let mut nums = vec![
            match op {
                BoolOp::Union => 0.0,
                BoolOp::Subtract => 1.0,
                BoolOp::Intersect => 2.0,
            },
            target.0 as f64,
            tools.len() as f64,
        ];
        nums.extend(tools.iter().map(|t| t.0 as f64));
        let reply = self.call(Op::Boolean, BOOLEAN, &nums, &[])?;
        self.results(Op::Boolean, &reply)
    }

    fn fillet(&mut self, body: BodyId, edges: &[(EdgeId, f64)]) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        let mut nums = vec![body.0 as f64, edges.len() as f64];
        for (edge, radius) in edges {
            topology.edge(*edge).ok_or(KernelError::StaleHandle)?;
            nums.extend([f64::from(edge.0), *radius]);
        }
        match self.call(Op::Fillet, FILLET, &nums, &[]) {
            Ok(reply) => self.results(Op::Fillet, &reply),
            Err(refused @ KernelError::Failed { .. }) => {
                let sections: Vec<_> = edges
                    .iter()
                    .map(|(edge, radius)| (*edge, Section::Fillet(*radius)))
                    .collect();
                self.own_blend(body, &sections, refused)
            }
            Err(other) => Err(other),
        }
    }

    fn chamfer(&mut self, body: BodyId, edges: &[(EdgeId, ChamferSpec)]) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        let mut nums = vec![body.0 as f64, edges.len() as f64];
        for (edge, spec) in edges {
            topology.edge(*edge).ok_or(KernelError::StaleHandle)?;
            let (mode, first, second) = match *spec {
                ChamferSpec::Distance(d) => (0.0, d, d),
                ChamferSpec::TwoDistances(a, b) => (0.0, a, b),
                ChamferSpec::DistanceAngle(d, angle) => (1.0, d, angle),
            };
            nums.extend([f64::from(edge.0), mode, first, second]);
        }
        match self.call(Op::Chamfer, CHAMFER, &nums, &[]) {
            Ok(reply) => self.results(Op::Chamfer, &reply),
            Err(refused @ KernelError::Failed { .. }) => {
                let sections: Option<Vec<_>> = edges
                    .iter()
                    .map(|(edge, spec)| match *spec {
                        ChamferSpec::Distance(d) => Some((*edge, Section::Chamfer(d, d))),
                        ChamferSpec::TwoDistances(a, b) => Some((*edge, Section::Chamfer(a, b))),
                        ChamferSpec::DistanceAngle(..) => None,
                    })
                    .collect();
                match sections {
                    Some(sections) => self.own_blend(body, &sections, refused),
                    None => Err(refused),
                }
            }
            Err(other) => Err(other),
        }
    }

    fn distance(&self, a: (BodyId, Item), b: (BodyId, Item)) -> KResult<Distance> {
        let mut nums = Vec::with_capacity(6);
        for (body, item) in [a, b] {
            self.known(body)?;
            let (kind, index) = match item {
                Item::Body => (0, 0),
                Item::Face(f) => (1, f.0),
                Item::Edge(e) => (2, e.0),
                Item::Vertex(v) => (3, v.0),
            };
            nums.extend([body.0 as f64, f64::from(kind), f64::from(index)]);
        }
        let reply = self.call(Op::MassProperties, DISTANCE, &nums, &[])?;
        match reply.nums[..] {
            [value, x, y, z, u, v, w] => Ok(Distance {
                value,
                a: [x, y, z],
                b: [u, v, w],
            }),
            _ => Err(malformed(Op::MassProperties)(Malformed)),
        }
    }

    fn bounds(
        &self,
        body: BodyId,
    ) -> KResult<(collet_kernel_api::geom::P3, collet_kernel_api::geom::P3)> {
        self.known(body)?;
        let reply = self.call(Op::Tessellate, BOUNDS, &[body.0 as f64], &[])?;
        match reply.nums[..] {
            [a, b, c, d, e, f] => Ok(([a, b, c], [d, e, f])),
            _ => Err(KernelError::Failed {
                op: Op::Tessellate,
                message: "the kernel gave no box".to_owned(),
            }),
        }
    }

    fn helix(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        axis: &Axis,
        helix: &collet_kernel_api::geom::Helix,
    ) -> KResult<OpOutput> {
        let plane = checked_plane(plane)?;
        let Some(dir) = unit(axis.dir) else {
            return invalid("the axis has no direction");
        };
        if dot(dir, plane.normal).abs() > 1e-9
            || dot(sub(axis.origin, plane.origin), plane.normal).abs() > TOLERANCE
        {
            return invalid("the axis must lie in the sketch plane");
        }
        if !(helix.pitch > 1e-6 && helix.pitch.is_finite()) {
            return invalid("the pitch must be above zero");
        }
        if !(helix.turns > 1e-3 && helix.turns <= 200.0) {
            return invalid("the number of turns must be above zero and at most 200");
        }
        checked_loops(profile)?;
        let mut nums = Vec::new();
        put_plane(&mut nums, &plane);
        nums.extend(axis.origin);
        nums.extend(dir);
        nums.extend([helix.pitch, helix.turns, if helix.left { 1.0 } else { 0.0 }]);
        put_profile(&mut nums, profile);
        let reply = self.call(Op::Sweep, HELIX, &nums, &[])?;
        self.results(Op::Sweep, &reply)
    }

    fn section(&mut self, body: BodyId, face: FaceId, plane: &Plane) -> KResult<Vec<SectionCurve>> {
        self.known(body)?
            .face(face)
            .ok_or(KernelError::StaleHandle)?;
        let mut nums = vec![body.0 as f64, f64::from(face.0)];
        put_plane(&mut nums, plane);
        let reply = self.call(Op::Split, SECTION, &nums, &[])?;
        let mut at = Cursor::new(&reply.nums);
        wire::section(&mut at).map_err(malformed(Op::Split))
    }

    fn shell(&mut self, body: BodyId, open: &[FaceId], thickness: f64) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        if thickness <= 0.0 {
            return Err(KernelError::InvalidInput(
                "the wall thickness must be above zero".to_owned(),
            ));
        }
        let mut nums = vec![body.0 as f64, open.len() as f64, thickness];
        for face in open {
            topology.face(*face).ok_or(KernelError::StaleHandle)?;
            nums.push(f64::from(face.0));
        }
        let reply = self.call(Op::Shell, SHELL, &nums, &[])?;
        self.results(Op::Shell, &reply)
    }

    fn draft(
        &mut self,
        body: BodyId,
        faces: &[FaceId],
        neutral: &Plane,
        angle: f64,
    ) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        if faces.is_empty() {
            return Err(KernelError::InvalidInput("no faces to draft".to_owned()));
        }
        let mut nums = vec![body.0 as f64];
        nums.extend(neutral.origin);
        nums.extend(neutral.normal);
        nums.extend([angle, faces.len() as f64]);
        for face in faces {
            topology.face(*face).ok_or(KernelError::StaleHandle)?;
            nums.push(f64::from(face.0));
        }
        let reply = self.call(Op::Draft, DRAFT, &nums, &[])?;
        self.results(Op::Draft, &reply)
    }

    fn delete_faces(&mut self, body: BodyId, faces: &[FaceId]) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        if faces.is_empty() {
            return Err(KernelError::InvalidInput("no faces to delete".to_owned()));
        }
        let mut nums = vec![body.0 as f64, faces.len() as f64];
        for face in faces {
            topology.face(*face).ok_or(KernelError::StaleHandle)?;
            nums.push(f64::from(face.0));
        }
        let reply = self.call(Op::DeleteFaces, DELETE_FACES, &nums, &[])?;
        self.results(Op::DeleteFaces, &reply)
    }

    fn offset_faces(&mut self, body: BodyId, faces: &[(FaceId, f64)]) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        if faces.is_empty() {
            return Err(KernelError::InvalidInput("no faces to offset".to_owned()));
        }
        let mut nums = vec![body.0 as f64, faces.len() as f64];
        for (face, distance) in faces {
            topology.face(*face).ok_or(KernelError::StaleHandle)?;
            nums.extend([f64::from(face.0), *distance]);
        }
        let reply = self.call(Op::MoveFaces, OFFSET_FACES, &nums, &[])?;
        self.results(Op::MoveFaces, &reply)
    }

    fn move_faces(
        &mut self,
        body: BodyId,
        faces: &[FaceId],
        by: collet_kernel_api::geom::P3,
    ) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        if faces.is_empty() {
            return Err(KernelError::InvalidInput("no faces to move".to_owned()));
        }
        let mut nums = vec![body.0 as f64];
        nums.extend(by);
        nums.push(faces.len() as f64);
        for face in faces {
            topology.face(*face).ok_or(KernelError::StaleHandle)?;
            nums.push(f64::from(face.0));
        }
        let reply = self.call(Op::MoveFaces, MOVE_FACES, &nums, &[])?;
        self.results(Op::MoveFaces, &reply)
    }

    fn split(&mut self, body: BodyId, plane: &Plane) -> KResult<OpOutput> {
        self.known(body)?;
        let mut nums = vec![body.0 as f64];
        nums.extend(plane.origin);
        nums.extend(plane.normal);
        let reply = self.call(Op::Split, SPLIT, &nums, &[])?;
        self.results(Op::Split, &reply)
    }

    fn full_round(
        &mut self,
        body: BodyId,
        centre: FaceId,
        sides: [FaceId; 2],
    ) -> KResult<OpOutput> {
        let topology = self.known(body)?;
        let mut nums = vec![body.0 as f64];
        for face in [sides[0], centre, sides[1]] {
            topology.face(face).ok_or(KernelError::StaleHandle)?;
            nums.push(f64::from(face.0));
        }
        let reply = self.call(Op::FullRound, FULL_ROUND, &nums, &[])?;
        self.results(Op::FullRound, &reply)
    }

    fn project(&mut self, bodies: &[Placed], view: &View) -> KResult<Projection> {
        if bodies.is_empty() {
            return Ok(Projection::default());
        }
        for placed in bodies {
            self.known(placed.body)?;
            if placed.placement.is_some_and(|p| !p.is_rigid()) {
                return Err(KernelError::InvalidInput(
                    "a view places bodies by rigid motions only".to_owned(),
                ));
            }
        }
        let square = dot(view.toward, view.right).abs() < 1e-9
            && (norm(view.toward) - 1.0).abs() < 1e-9
            && (norm(view.right) - 1.0).abs() < 1e-9;
        if !square {
            return Err(KernelError::InvalidInput(
                "a view needs two unit directions at right angles".to_owned(),
            ));
        }
        let mut nums = vec![bodies.len() as f64];
        for placed in bodies {
            nums.push(placed.body.0 as f64);
            nums.push(f64::from(u8::from(placed.placement.is_some())));
            if let Some(p) = placed.placement {
                nums.extend(p.rotation.iter().flatten());
                nums.extend(p.translation);
            }
        }
        nums.extend(view.toward);
        nums.extend(view.right);
        nums.push(f64::from(u8::from(view.faceted)));
        let reply = self.call(Op::Project, PROJECT, &nums, &[])?;
        let mut at = Cursor::new(&reply.nums);
        wire::projection(&mut at).map_err(malformed(Op::Project))
    }

    fn unfold(&mut self, body: BodyId, from: FaceId, rule: &BendRule) -> KResult<FlatPattern> {
        self.known(body)?
            .face(from)
            .ok_or(KernelError::StaleHandle)?;
        let mut nums = vec![body.0 as f64, f64::from(from.0)];
        let reply = self.call(Op::Unfold, UNFOLD_SURVEY, &nums, &[])?;
        let (thickness, bends) =
            wire::survey(&mut Cursor::new(&reply.nums)).map_err(malformed(Op::Unfold))?;
        nums.push(bends.len() as f64);
        for bend in bends {
            // The rule is applied here, so that there is only one implementation of it.
            let allowance =
                rule.allowance(thickness, bend.radius, bend.angle)
                    .map_err(|error| {
                        KernelError::InvalidInput(format!(
                            "{error} (thickness {thickness:.3} mm, inside radius {:.3} mm, \
                         angle {:.3} degrees)",
                            bend.radius,
                            bend.angle.to_degrees()
                        ))
                    })?;
            nums.push(f64::from(bend.face));
            nums.push(allowance);
        }
        let reply = self.call(Op::Unfold, UNFOLD, &nums, &[])?;
        wire::flat_pattern(&mut Cursor::new(&reply.nums)).map_err(malformed(Op::Unfold))
    }

    fn transform(&mut self, body: BodyId, motion: &Transform) -> KResult<OpOutput> {
        self.known(body)?;
        // OpenCASCADE takes a mirror as well as a motion (gp_Trsf with a negative scale).
        if !motion.is_rigid() && !motion.is_mirror() {
            return Err(KernelError::InvalidInput(
                "the motion is neither rigid nor a mirror".to_owned(),
            ));
        }
        let mut nums = vec![body.0 as f64];
        nums.extend(motion.rotation.iter().flatten());
        nums.extend(motion.translation);
        let reply = self.call(Op::Transform, TRANSFORM, &nums, &[])?;
        self.results(Op::Transform, &reply)
    }

    fn topology(&self, body: BodyId) -> KResult<Topology> {
        self.known(body).cloned()
    }

    fn tessellate(&self, body: BodyId, tolerance: &TessTol) -> KResult<Mesh> {
        self.known(body)?;
        if !(tolerance.linear > 0.0 && tolerance.angular > 0.0) {
            return Err(KernelError::InvalidInput(
                "mesh tolerances must be above zero".to_owned(),
            ));
        }
        let nums = [body.0 as f64, tolerance.linear, tolerance.angular];
        let reply = self.call(Op::Tessellate, TESSELLATE, &nums, &[])?;
        wire::mesh(&mut Cursor::new(&reply.nums)).map_err(malformed(Op::Tessellate))
    }

    fn mass_properties(&self, body: BodyId) -> KResult<MassProps> {
        match self.mass(body)?[..] {
            [volume, area, x, y, z, ..] => Ok(MassProps {
                volume,
                area,
                centroid: [x, y, z],
            }),
            _ => Err(malformed(Op::MassProperties)(Malformed)),
        }
    }

    fn inertia(&self, body: BodyId) -> KResult<[f64; 6]> {
        match self.mass(body)?[..] {
            [_, _, _, _, _, xx, yy, zz, xy, xz, yz] => Ok([xx, yy, zz, xy, xz, yz]),
            _ => Err(malformed(Op::MassProperties)(Malformed)),
        }
    }

    fn check(&self, body: BodyId) -> KResult<Validity> {
        self.known(body)?;
        let reply = self.call(Op::Check, CHECK, &[body.0 as f64], &[])?;
        let [valid, closed] = reply.nums[..] else {
            return Err(malformed(Op::Check)(Malformed));
        };
        let (valid, closed) = (valid != 0.0, closed != 0.0);
        let mut issues = Vec::new();
        if !valid {
            issues.push("the kernel's checker found a defect in the body".to_owned());
        }
        if !closed {
            issues.push("the body has open edges: it does not enclose a volume".to_owned());
        }
        Ok(Validity {
            valid,
            closed,
            issues,
        })
    }

    fn import(&mut self, format: ExchangeFormat, bytes: &[u8]) -> KResult<Vec<BodyId>> {
        if format != ExchangeFormat::Step {
            return Err(KernelError::Unsupported {
                op: Op::Import,
                reason: "only STEP can be read".to_owned(),
            });
        }
        // OpenCASCADE reads nested lists by calling itself, with no limit: a file of
        // brackets ends the whole program with a stack overflow, which cannot be caught.
        if step_depth(bytes) > MAX_STEP_DEPTH {
            return Err(KernelError::Unsupported {
                op: Op::Import,
                reason: format!("the STEP file nests lists more than {MAX_STEP_DEPTH} deep"),
            });
        }
        let reply = self.call(Op::Import, IMPORT_STEP, &[], bytes)?;
        let mut cursor = Cursor::new(&reply.nums);
        let ids = (|| {
            let count = cursor.index()?;
            let ids = (0..count)
                .map(|_| cursor.id())
                .collect::<Result<Vec<_>, _>>()?;
            cursor.done().map(|()| ids)
        })()
        .map_err(malformed(Op::Import))?;
        let mut bodies = Vec::with_capacity(ids.len());
        for (i, id) in ids.iter().enumerate() {
            match self.adopt(Op::Import, *id) {
                Ok(body) => bodies.push(body),
                Err(error) => {
                    for body in bodies {
                        self.release(body);
                    }
                    for later in &ids[i + 1..] {
                        self.drop_in_shim(*later);
                    }
                    return Err(error);
                }
            }
        }
        Ok(bodies)
    }

    fn export(&self, format: ExchangeFormat, bodies: &[BodyId]) -> KResult<Vec<u8>> {
        if format != ExchangeFormat::Step {
            return Err(KernelError::Unsupported {
                op: Op::Export,
                reason: "only STEP can be written".to_owned(),
            });
        }
        let mut nums = vec![bodies.len() as f64];
        for body in bodies {
            self.known(*body)?;
            nums.push(body.0 as f64);
        }
        Ok(self.call(Op::Export, EXPORT_STEP, &nums, &[])?.bytes)
    }

    fn export_assembly(&self, definitions: &[ExportDefinition]) -> KResult<Vec<u8>> {
        let bad = |reason: &str| KernelError::InvalidInput(reason.to_owned());
        // Names travel as lines of the byte argument, in the order the numbers are read.
        let mut names = String::new();
        let mut name = |text: &str| {
            names.extend(text.chars().map(|c| if c.is_control() { ' ' } else { c }));
            names.push('\n');
        };
        let mut nums = vec![definitions.len() as f64];
        for (index, definition) in definitions.iter().enumerate() {
            name(&definition.name);
            match &definition.content {
                ExportContent::Part(bodies) => {
                    nums.extend([0.0, bodies.len() as f64]);
                    for body in bodies {
                        self.known(*body)?;
                        nums.push(body.0 as f64);
                    }
                }
                ExportContent::Assembly(instances) => {
                    nums.extend([1.0, instances.len() as f64]);
                    for instance in instances {
                        if instance.definition >= index {
                            return Err(bad("a product is used before it is listed"));
                        }
                        name(&instance.name);
                        nums.push(instance.definition as f64);
                        nums.extend(instance.placement.rotation.iter().flatten());
                        nums.extend(instance.placement.translation);
                    }
                }
            }
        }
        Ok(self
            .call(Op::Export, EXPORT_ASSEMBLY, &nums, names.as_bytes())?
            .bytes)
    }

    fn save_native(&self, body: BodyId) -> KResult<Vec<u8>> {
        self.known(body)?;
        Ok(self
            .call(Op::NativeSerialization, SAVE, &[body.0 as f64], &[])?
            .bytes)
    }

    fn load_native(&mut self, bytes: &[u8]) -> KResult<BodyId> {
        let reply = self.call(Op::NativeSerialization, LOAD, &[], bytes)?;
        let mut cursor = Cursor::new(&reply.nums);
        let id = cursor
            .id()
            .and_then(|id| cursor.done().map(|()| id))
            .map_err(malformed(Op::NativeSerialization))?;
        self.adopt(Op::NativeSerialization, id)
    }

    fn set_cancel_flag(&mut self, flag: Option<&AtomicBool>) {
        self.shim.set_cancel(flag);
    }

    fn release(&mut self, body: BodyId) {
        if self.topologies.remove(&body).is_some() {
            self.masses
                .get_mut()
                .unwrap_or_else(|held| held.into_inner())
                .remove(&body);
            self.drop_in_shim(body.0);
        }
    }
}

/// How deep the brackets of a STEP file nest, leaving out its strings and comments.
fn step_depth(text: &[u8]) -> usize {
    let (mut depth, mut deepest) = (0_usize, 0);
    let mut at = 0;
    while at < text.len() {
        match text[at] {
            // A quote inside a string is written twice, which reads as two strings.
            b'\'' => {
                at += 1;
                while at < text.len() && text[at] != b'\'' {
                    at += 1;
                }
            }
            b'/' if text.get(at + 1) == Some(&b'*') => {
                at += 2;
                while at + 1 < text.len() && !(text[at] == b'*' && text[at + 1] == b'/') {
                    at += 1;
                }
                at += 1;
            }
            b'(' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    deepest
}

#[cfg(test)]
mod step_depth_tests {
    use super::step_depth;

    #[test]
    fn brackets_in_strings_and_comments_do_not_count() {
        assert_eq!(step_depth(b"#1=X((1),'((((' /* (((( */,(2));"), 2);
        assert_eq!(step_depth("(".repeat(5000).as_bytes()), 5000);
    }
}
