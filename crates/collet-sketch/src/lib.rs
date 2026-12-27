//! Two-dimensional sketches.
//!
//! - [`Entity`]: a point, line, arc, circle, ellipse, spline or text with a stable id, and its JSON form.
//! - [`regions`]: the closed areas a set of entities encloses, which is what features sweep.
//! - [`solve`]: the constraint solver (architecture.md section 6) with its diagnosis.
//! - [`drag`]: one frame of dragging a point or entity while the constraints hold.
//! - [`tools`]: trim, extend, offset, mirror, fillet, slot and polygon, keeping ids stable.
//!
//! Units: millimetres. Sketch coordinates are `[x, y]` in the sketch plane.

mod arrangement;
mod constraint;
pub mod curve;
mod drag;
pub mod dual;
mod entity;
mod equation;
mod freeform;
pub mod linalg;
mod linked;
mod profile;
mod solve;
pub mod space;
mod spline_eq;
pub mod text;
pub mod tools;

pub use constraint::{
    Along, Constraint, Ref, Rule, Which, constraints_from_json, constraints_to_json,
};
pub use drag::{DragError, Dragged, drag};
pub use entity::{
    Entity, Follows, Geom, MAX_SPLINE_POINTS, P2, SHAPES, SketchError, entities_from_json,
    entities_to_json,
};
pub use profile::{Loop, Path, ProfileError, Region, Segment, regions};
pub use solve::{Solution, SolveError, State, solve};
pub use text::{Align, TextSpec};
