//! The adapter trait.

use std::sync::atomic::AtomicBool;

use crate::caps::{Capabilities, Op};
use crate::export::ExportDefinition;
use crate::geom::{Axis, Helix, P3, Plane, SweepOptions, SweepPath, Transform, V3};
use crate::history::History;
use crate::mesh::Mesh;
use crate::profile::{Extent, Profile};
use crate::project::{Placed, Projection, View};
use crate::sheet::{BendRule, FlatPattern};
use crate::topology::{EdgeId, FaceId, Topology, VertexId};

/// A body held by an adapter. Valid for that adapter instance until released. It never reaches
/// a document or a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId(pub u64);

/// Why a kernel call failed. The adapter's state is unchanged.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum KernelError {
    /// The adapter does not implement this operation, or not for this input.
    #[error("the kernel does not support {op:?}: {reason}")]
    Unsupported {
        /// The operation.
        op: Op,
        /// What exactly is missing.
        reason: String,
    },
    /// The input is wrong in a way the caller can fix (an open profile, a zero radius).
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The kernel tried and failed (a fillet too large for its edge, a boolean that broke).
    #[error("{op:?} failed: {message}")]
    Failed {
        /// The operation.
        op: Op,
        /// The kernel's message.
        message: String,
    },
    /// A body, face or edge handle that this adapter does not hold.
    #[error("unknown or released handle")]
    StaleHandle,
    /// The caller set the cancel flag. The operation stopped and kept no body.
    #[error("cancelled")]
    Cancelled,
}

/// The result type of every kernel call.
pub type KResult<T> = Result<T, KernelError>;

/// Which kernel this is.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelInfo {
    /// A short stable id, such as `occt`. Part of every cache key.
    pub id: String,
    /// The kernel's version. Part of every cache key.
    pub version: String,
    /// The kernel's modelling tolerance in millimetres: geometry closer than this is the same.
    pub tolerance: f64,
}

/// One body an operation produced, with the history of its faces.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultBody {
    /// The new body.
    pub id: BodyId,
    /// Where each of its faces came from.
    pub history: History,
}

/// What an operation produced. Input bodies are never changed or released by an operation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OpOutput {
    /// The resulting bodies. Empty if nothing is left (a cut that removes everything).
    pub bodies: Vec<ResultBody>,
    /// Things that worked but deserve a note.
    pub warnings: Vec<String>,
}

/// A boolean operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoolOp {
    /// Target plus tools.
    Union,
    /// Target minus tools.
    Subtract,
    /// What target and tools have in common.
    Intersect,
}

/// The size of a chamfer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChamferSpec {
    /// The same distance on both faces.
    Distance(f64),
    /// Different distances on the two faces of the edge, in the order `Edge::faces` lists
    /// them.
    TwoDistances(f64, f64),
    /// A distance on the first face `Edge::faces` lists and an angle from that face, radians
    /// (SolidWorks' "angle distance").
    DistanceAngle(f64, f64),
}

/// How fine a mesh should be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TessTol {
    /// The largest allowed distance between the mesh and the surface, millimetres.
    pub linear: f64,
    /// The largest allowed angle between neighbouring facets on a curved surface, radians.
    pub angular: f64,
}

impl Default for TessTol {
    fn default() -> Self {
        TessTol {
            linear: 0.05,
            angular: 0.35,
        }
    }
}

/// Volume, area and centre of a body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MassProps {
    /// Volume, mm³.
    pub volume: f64,
    /// Surface area, mm².
    pub area: f64,
    /// Centre of volume.
    pub centroid: P3,
}

/// What a distance is measured from: a whole body or one of its faces, edges or vertices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// The whole solid. A point inside it is at distance zero.
    Body,
    /// One face.
    Face(FaceId),
    /// One edge.
    Edge(EdgeId),
    /// One vertex.
    Vertex(VertexId),
}

/// The least distance between two items.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    /// Millimetres; zero where they touch or overlap.
    pub value: f64,
    /// The closest point on the first.
    pub a: P3,
    /// The closest point on the second.
    pub b: P3,
}

/// Whether a body is a proper solid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validity {
    /// True if the kernel's own checker finds nothing wrong.
    pub valid: bool,
    /// True if the body encloses a volume (no free edges).
    pub closed: bool,
    /// What is wrong, if anything.
    pub issues: Vec<String>,
}

/// One curve of a section.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SectionCurve {
    /// A straight segment.
    Line {
        /// Start.
        from: P3,
        /// End.
        to: P3,
    },
    /// A circular arc, counter-clockwise about `axis` from `from` to `to`.
    Arc {
        /// Centre.
        center: P3,
        /// Unit axis.
        axis: V3,
        /// Start.
        from: P3,
        /// End.
        to: P3,
    },
    /// A full circle.
    Circle {
        /// Centre.
        center: P3,
        /// Unit axis.
        axis: V3,
        /// Radius.
        radius: f64,
    },
    /// Any other curve (an ellipse, a spline).
    Other,
}

/// A file format for exchanging geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExchangeFormat {
    /// STEP (ISO 10303-21).
    Step,
    /// IGES.
    Iges,
}

fn unsupported<T>(op: Op) -> KResult<T> {
    Err(KernelError::Unsupported {
        op,
        reason: "not implemented by this kernel".to_owned(),
    })
}

/// A geometry kernel.
///
/// Rules for implementors:
/// - No call may panic or abort on bad input; return an error.
/// - Operations never modify or release their inputs; they return new bodies.
/// - [`FaceId`]/[`EdgeId`] are indices into the [`Topology`] of the body they are used with,
///   and `topology` of an unchanged body always returns the same description.
/// - History must be what the kernel knows. If an operation's history is derived or missing,
///   say so in [`Capabilities`] and in [`History::level`]; never fill it in by position.
/// - The same call on the same inputs gives the same topology description (determinism).
///
/// Operations an adapter does not have keep their default, which returns
/// [`KernelError::Unsupported`], and must not be listed in its capabilities.
pub trait KernelAdapter: Send {
    /// Which kernel this is.
    fn info(&self) -> KernelInfo;

    /// What it can do.
    fn capabilities(&self) -> &Capabilities;

    // ---- Construction ----

    /// Sweeps `profile`, drawn in `plane`, along the plane normal over `extent`. One body per
    /// area of the profile. History: side faces name their profile segment, caps their end.
    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent) -> KResult<OpOutput>;

    /// Revolves `profile`, drawn in `plane`, about `axis` (which lies in the plane and does not
    /// cross the profile) by `angle` radians; `2π` is a full turn without caps.
    fn revolve(
        &mut self,
        _profile: &Profile,
        _plane: &Plane,
        _axis: &Axis,
        _angle: f64,
    ) -> KResult<OpOutput> {
        unsupported(Op::Revolve)
    }

    /// Sweeps `profile`, drawn in `plane` (which should be square to the path at its start),
    /// along `path`. One body per area of the profile (no holes yet). History: side faces name
    /// their profile segment, caps their end, as for [`KernelAdapter::extrude`].
    fn sweep(
        &mut self,
        _profile: &Profile,
        _plane: &Plane,
        _path: &SweepPath,
    ) -> KResult<OpOutput> {
        unsupported(Op::Sweep)
    }

    /// [`KernelAdapter::sweep`] with the profile turned or grown on the way. One of the two
    /// options at most.
    fn sweep_with(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        path: &SweepPath,
        options: &SweepOptions,
    ) -> KResult<OpOutput> {
        if *options == SweepOptions::default() {
            self.sweep(profile, plane, path)
        } else {
            unsupported(Op::Sweep)
        }
    }

    /// A smooth [`KernelAdapter::loft`] whose sections follow `path` (the centreline) from
    /// each to the next. The path starts in the first section's plane and passes through the
    /// others in order. Named as a loft.
    fn loft_along(&mut self, sections: &[(Profile, Plane)], path: &SweepPath) -> KResult<OpOutput> {
        let _ = (sections, path);
        unsupported(Op::Loft)
    }

    /// Carries `profile`, drawn in `plane`, along a helix about `axis`, which lies in the
    /// plane: it climbs `pitch` a turn for `turns` turns, right-handed about the axis unless
    /// `left`. One body per area (no holes). Named as a sweep.
    fn helix(
        &mut self,
        profile: &Profile,
        plane: &Plane,
        axis: &Axis,
        helix: &Helix,
    ) -> KResult<OpOutput> {
        let _ = (profile, plane, axis, helix);
        unsupported(Op::Sweep)
    }

    /// Joins `sections` (each an outline in its plane, in order) into one solid; `ruled`
    /// makes the sides straight between sections. History: sides name the segment of the
    /// first section they grow from, caps their end. An error if the sections cross.
    fn loft(&mut self, _sections: &[(Profile, Plane)], _ruled: bool) -> KResult<OpOutput> {
        unsupported(Op::Loft)
    }

    // ---- Combination and modification ----

    /// Combines `target` with `tools`. Operand 0 in the history is the target; operand `i + 1`
    /// is `tools[i]`.
    fn boolean(&mut self, _op: BoolOp, _target: BodyId, _tools: &[BodyId]) -> KResult<OpOutput> {
        unsupported(Op::Boolean)
    }

    /// Rounds `edges` of `body`, each with its radius. History: every new face names the edge
    /// (or vertex) it replaced; every other face names the input face it continues.
    fn fillet(&mut self, _body: BodyId, _edges: &[(EdgeId, f64)]) -> KResult<OpOutput> {
        unsupported(Op::Fillet)
    }

    /// Bevels `edges` of `body`. History as for [`KernelAdapter::fillet`].
    fn chamfer(&mut self, _body: BodyId, _edges: &[(EdgeId, ChamferSpec)]) -> KResult<OpOutput> {
        unsupported(Op::Chamfer)
    }

    /// Rounds the planar `centre` face of `body` with the half-cylinder of radius half the gap
    /// between the two parallel planar `sides` (a "full round"), which consumes the centre
    /// face. The sides must face away from each other, be square to the centre face, and the
    /// centre face must run from one to the other. History: the cylindrical face is `Modified`
    /// from the centre face; the other faces continue their input faces.
    fn full_round(
        &mut self,
        _body: BodyId,
        _centre: FaceId,
        _sides: [FaceId; 2],
    ) -> KResult<OpOutput> {
        unsupported(Op::FullRound)
    }

    /// Hollows `body`, removing the faces `open`, leaving walls of `thickness`. With no open
    /// face the result is a closed hollow body, or a refusal.
    fn shell(&mut self, _body: BodyId, _open: &[FaceId], _thickness: f64) -> KResult<OpOutput> {
        unsupported(Op::Shell)
    }

    /// Tilts `faces` of `body` by `angle` radians about the line where each crosses `neutral`,
    /// so that the body narrows along `neutral`'s normal (the pull direction) for a positive
    /// angle. History: each drafted face is `Modified` from the face it was; others are kept
    /// or modified.
    fn draft(
        &mut self,
        _body: BodyId,
        _faces: &[FaceId],
        _neutral: &Plane,
        _angle: f64,
    ) -> KResult<OpOutput> {
        unsupported(Op::Draft)
    }

    /// Removes `faces` and closes the gap by extending the faces around it: a hole, a boss or
    /// a blend goes away. Refused if the neighbours do not meet. History: faces left are
    /// `Unchanged` or `Modified` from themselves; removed faces leave nothing.
    fn delete_faces(&mut self, _body: BodyId, _faces: &[FaceId]) -> KResult<OpOutput> {
        unsupported(Op::DeleteFaces)
    }

    /// Pushes each face along its outward normal by its distance (negative: into the body),
    /// the faces around extending or shortening to follow. History: each offset face is
    /// `Modified` from the face it was; others are kept or modified.
    fn offset_faces(&mut self, _body: BodyId, _faces: &[(FaceId, f64)]) -> KResult<OpOutput> {
        unsupported(Op::MoveFaces)
    }

    /// Moves `faces` by `by`. Flat faces only are pushed along their normals by the part of
    /// `by` that lies along each. With a curved face among them they are one feature (a
    /// hole, a boss, a slot) that is taken out and put back at the new place. History: each
    /// moved face is `Modified` from the face it was.
    fn move_faces(&mut self, _body: BodyId, _faces: &[FaceId], _by: P3) -> KResult<OpOutput> {
        unsupported(Op::MoveFaces)
    }

    /// The least distance between two things, and the point on each where it is found. Where
    /// many pairs are equally close (two parallel faces) it gives one of them.
    fn distance(&self, _a: (BodyId, Item), _b: (BodyId, Item)) -> KResult<Distance> {
        unsupported(Op::MassProperties)
    }

    /// The smallest and largest corner of a box around `body`, from its exact surfaces (never
    /// short of a face; on free-form faces it may be a little larger). Cheap next to meshing.
    fn bounds(&self, _body: BodyId) -> KResult<(P3, P3)> {
        unsupported(Op::Tessellate)
    }

    /// The curves where `face` of `body` crosses `plane`, in the part's coordinates; none if
    /// they do not meet. Makes no body.
    fn section(
        &mut self,
        _body: BodyId,
        _face: FaceId,
        _plane: &Plane,
    ) -> KResult<Vec<SectionCurve>> {
        unsupported(Op::Split)
    }

    /// The hidden-line view of `bodies`, which hide one another: every edge and silhouette as
    /// the viewer sees it, each naming the body (by its place in the list) and the edge or
    /// face it comes from. Makes no body.
    fn project(&mut self, _bodies: &[Placed], _view: &View) -> KResult<Projection> {
        unsupported(Op::Project)
    }

    /// `body`, a sheet of one thickness made of flat faces and cylindrical bends, laid flat from
    /// the side of its planar face `from`, which stays in place around the origin. Makes no body.
    /// An error that says why if the body cannot unfold: another kind of face on that side, faces
    /// that close into a loop, or a flat that would lie over itself.
    fn unfold(&mut self, _body: BodyId, _from: FaceId, _rule: &BendRule) -> KResult<FlatPattern> {
        unsupported(Op::Unfold)
    }

    /// Cuts `body` along `plane` (the whole plane, not only the part near its origin). The
    /// pieces come back as separate bodies. History: every face continues a face of `body`;
    /// the new face on each piece is a `Cap { end: End }` (the plane's cut). An error if the
    /// plane does not cross the body.
    fn split(&mut self, _body: BodyId, _plane: &Plane) -> KResult<OpOutput> {
        unsupported(Op::Split)
    }

    /// A moved copy of `body`. Every face is `Kept` from the same face of the input. A motion
    /// whose rotation is a mirror ([`Transform::is_mirror`]) gives the mirror image; an adapter
    /// that cannot mirror refuses it with `InvalidInput`.
    fn transform(&mut self, _body: BodyId, _motion: &Transform) -> KResult<OpOutput> {
        unsupported(Op::Transform)
    }

    // ---- Interrogation ----

    /// The faces, edges and vertices of `body`.
    fn topology(&self, body: BodyId) -> KResult<Topology>;

    /// A mesh of `body`: triangles tagged with their face, polylines tagged with their edge.
    fn tessellate(&self, _body: BodyId, _tolerance: &TessTol) -> KResult<Mesh> {
        unsupported(Op::Tessellate)
    }

    /// Volume, area and centroid of `body`.
    fn mass_properties(&self, _body: BodyId) -> KResult<MassProps> {
        unsupported(Op::MassProperties)
    }

    /// The tensor of inertia of `body` about its centre of mass for a density of one
    /// (mm⁵): `[xx, yy, zz, xy, xz, yz]`, the terms as in a symmetric matrix (so `xy` is minus
    /// the product of inertia).
    fn inertia(&self, _body: BodyId) -> KResult<[f64; 6]> {
        unsupported(Op::MassProperties)
    }

    /// Whether `body` is a valid closed solid.
    fn check(&self, _body: BodyId) -> KResult<Validity> {
        unsupported(Op::Check)
    }

    // ---- Exchange and persistence ----

    /// Reads bodies from a file's bytes. Imported faces have no history.
    fn import(&mut self, _format: ExchangeFormat, _bytes: &[u8]) -> KResult<Vec<BodyId>> {
        unsupported(Op::Import)
    }

    /// Writes `bodies` in an exchange format.
    fn export(&self, _format: ExchangeFormat, _bodies: &[BodyId]) -> KResult<Vec<u8>> {
        unsupported(Op::Export)
    }

    /// Writes an assembly as a STEP file that keeps its tree: the last of `definitions` is
    /// the top assembly, and a product used twice is written once.
    fn export_assembly(&self, _definitions: &[ExportDefinition]) -> KResult<Vec<u8>> {
        unsupported(Op::Export)
    }

    /// The kernel's own serialisation of `body`, for the rebuild cache only. Loading it back
    /// with [`KernelAdapter::load_native`] gives a body with the same topology description.
    fn save_native(&self, _body: BodyId) -> KResult<Vec<u8>> {
        unsupported(Op::NativeSerialization)
    }

    /// Reads what [`KernelAdapter::save_native`] wrote.
    fn load_native(&mut self, _bytes: &[u8]) -> KResult<BodyId> {
        unsupported(Op::NativeSerialization)
    }

    /// Forgets `body`. Releasing an unknown body does nothing.
    fn release(&mut self, body: BodyId);

    /// Watches `flag` during the next calls. Another thread may set it; this kernel only
    /// reads it, and a long operation then stops with [`KernelError::Cancelled`] and keeps
    /// no body. `None` clears the watch. The flag must stay alive until then. Kernels that
    /// cannot stop mid-call leave this empty: the caller still checks the flag between calls.
    fn set_cancel_flag(&mut self, _flag: Option<&AtomicBool>) {}
}
