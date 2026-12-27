//! Three-dimensional sketches (ADR-0072): points, lines and arcs in space, with relations
//! to each other and to the part's axes and planes, and driving dimensions.
//!
//! The data has the same shape as a 2D sketch (`entities`, `constraints`, `dimensions`, the
//! same references such as `e_a1.end`), with three coordinates:
//!
//! ```json
//! {"id": "e_a1", "line": {"from": [0, 0, 0], "to": [400, 0, 0]}}
//! {"id": "e_a2", "point": {"at": [0, 0, 250]}, "construction": true}
//! {"id": "e_a3", "arc": {"center": [0, 0, 0], "from": [50, 0, 0], "to": [0, 0, 50], "normal": [0, -1, 0]}}
//! ```
//!
//! An arc runs counter-clockwise about `normal` from `from` to `to`. Coordinates are part
//! coordinates in millimetres.

mod constraint;
mod drag;
mod entity;
mod equation;
mod solve;

pub use constraint::{Axis, Constraint3, Rule3, constraints_from_json};
pub use drag::{drag, measure, point_of};
pub use entity::{Entity3, Geom3, P3, entities_from_json, entities_to_json};
pub use solve::{Solution3, solve};

#[cfg(test)]
mod tests;
