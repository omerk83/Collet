//! The rebuild engine: a part's feature list in, named bodies out.
//!
//! - [`Engine`] evaluates the features of a part in order and returns a [`PartState`]: the
//!   status of every feature and the bodies after it, each with its name table.
//! - [`ModelingApi`] is everything a feature may do while it is built: read values and
//!   sketches, resolve selections, run kernel operations. Names are composed for it. Built-in
//!   features and scripts use this one interface and nothing else, so whatever a built-in
//!   can do, a script can do.
//! - [`FeatureKind`] is one type of feature; a [`FeatureSet`] is the types that exist.
//!
//! A feature that fails leaves the bodies as they were and the features after it are still
//! built. A feature that depends on something suppressed or after the rollback bar waits; it
//! is not an error.
//!
//! Results are cached. A feature is built again only if it changed, something before it
//! changed, or a value it read (an expression, the state of a feature it refers to) changed.

mod api;
mod builder;
mod cache;
mod cut;
mod engine;
mod feature;
mod state;

pub use api::{
    BOUNDS_SLACK, BodyRef, CylinderFace, ErrorKind, FaceRim, FeatureError, FlatEdge, FlatSide,
    Freedom, ModelShape, ModelingApi, Segment3, Selected, SheetShape, Sketch, model_shape,
};
pub use cut::{CUTS_NOTHING, cut};
pub use engine::{Cancelled, Engine, Options};
pub use feature::{FeatureKind, FeatureSet, Param, ParamKind};
pub use state::{Body, BodyKey, FeatureState, PartState, Reference, Status};

// The geometry types features need, so that they do not depend on the kernel interface.
pub use collet_kernel_api::{
    Axis, BoolOp, ChamferSpec, Curve2, Extent, P2, P3, Plane, Transform, V3, geom::Helix,
};
pub use collet_naming::{Entity, Outcome};
