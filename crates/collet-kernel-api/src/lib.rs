//! The interface between Collet and a geometry kernel.
//!
//! Everything above this crate works with opaque handles, neutral descriptions of topology and
//! a neutral history. Only an adapter crate sees a concrete kernel.
//!
//! - [`KernelAdapter`]: the operations.
//! - [`History`]: for every face of a result, where it came from. Persistent naming is built
//!   on this and on nothing else.
//! - [`Capabilities`]: what an adapter can do, so the app can disable what it cannot.
//! - [`conformance`]: tests any adapter runs against itself in one line.
//! - [`mock`]: a tiny kernel (straight prisms only) for tests of the layers above.
//! - [`shuffle`]: any kernel with its faces, edges and vertices renumbered, to test that
//!   nothing depends on a kernel's numbering.
//!
//! Units: millimetres and radians, `f64`, everywhere.

pub mod adapter;
pub mod blend;
pub mod caps;
pub mod conformance;
pub mod export;
pub mod geom;
pub mod history;
pub mod mesh;
pub mod mock;
pub mod profile;
pub mod project;
pub mod sheet;
pub mod shuffle;
pub mod topology;

pub use adapter::{
    BodyId, BoolOp, ChamferSpec, Distance, ExchangeFormat, Item, KResult, KernelAdapter,
    KernelError, KernelInfo, MassProps, OpOutput, ResultBody, SectionCurve, TessTol, Validity,
};
pub use caps::{Capabilities, HistoryLevel, Op, OpSupport, ProfileSupport, Threading};
pub use export::{ExportContent, ExportDefinition, ExportInstance};
pub use geom::{Axis, P2, P3, PathSegment, Plane, SweepOptions, SweepPath, Transform, V3};
pub use history::{CapEnd, Change, FaceHistory, History, Origin};
pub use mesh::{Mesh, Polyline};
pub use profile::{Curve2, EntityTag, Extent, Loop, Profile, Region, Segment};
pub use project::{FlatCurve, LineSource, Placed, ProjectedCurve, Projection, View};
pub use sheet::{BendError, BendRow, BendRule, FlatBend, FlatBoundary, FlatEdge, FlatPattern};
pub use topology::{
    Convexity, Curve, Edge, EdgeId, Face, FaceId, Surface, Topology, Vertex, VertexId,
};
