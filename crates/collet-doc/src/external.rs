//! The `reference` of a sketch entity that follows geometry of a neighbour in an assembly
//! (ADR-0052). The neighbour's shape is stored here, in the part's own coordinates.

use collet_core::{ComponentId, DocId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The key that marks a reference as external.
const KEY: &str = "external";

/// The captured shape of an edge, vertex or flat face, in the coordinates of the part that stores it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapturedShape {
    /// A vertex.
    Point([f64; 3]),
    /// A straight edge.
    Line {
        /// Its start.
        from: [f64; 3],
        /// Its end.
        to: [f64; 3],
    },
    /// A circular arc, counter-clockwise about `axis` from `from` to `to`.
    Arc {
        /// The centre.
        center: [f64; 3],
        /// Unit length.
        axis: [f64; 3],
        /// The start.
        from: [f64; 3],
        /// The end.
        to: [f64; 3],
    },
    /// A full circle.
    Circle {
        /// The centre.
        center: [f64; 3],
        /// Unit length.
        axis: [f64; 3],
        /// The radius.
        radius: f64,
    },
    /// A flat face, for the plane of a sketch. Never the shape of an entity.
    Plane {
        /// A point of the face.
        origin: [f64; 3],
        /// Outward, unit length.
        normal: [f64; 3],
    },
}

impl CapturedShape {
    fn check(&self) -> Result<(), String> {
        let fine = |v: &[f64]| v.iter().all(|x| x.is_finite());
        let finite = match self {
            CapturedShape::Point(p) => fine(p),
            CapturedShape::Line { from, to } => fine(from) && fine(to),
            CapturedShape::Arc {
                center,
                axis,
                from,
                to,
            } => fine(center) && fine(axis) && fine(from) && fine(to),
            CapturedShape::Circle {
                center,
                axis,
                radius,
            } => fine(center) && fine(axis) && radius.is_finite() && *radius > 0.0,
            CapturedShape::Plane { origin, normal } => {
                fine(origin) && fine(normal) && normal.iter().any(|x| *x != 0.0)
            }
        };
        if finite {
            Ok(())
        } else {
            Err("shape: not a finite shape".to_owned())
        }
    }
}

/// Where a captured shape came from, and the shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalReference {
    /// The assembly it was made in.
    pub assembly: DocId,
    /// The chain of component ids down to this part.
    pub own: Vec<ComponentId>,
    /// The chain of component ids down to the neighbour.
    pub component: Vec<ComponentId>,
    /// The neighbour's edge, vertex or face: an element of ADR-0049 without its component.
    pub element: Value,
    /// Where it was at the last update.
    pub shape: CapturedShape,
    /// True if updates leave it as it is.
    #[serde(default)]
    pub locked: bool,
}

impl ExternalReference {
    /// The external reference in a `reference` value; `None` if it is one of the part's own.
    pub fn read(reference: &Value) -> Option<Result<Self, String>> {
        let inner = reference.get(KEY)?;
        Some(
            serde_json::from_value::<Self>(inner.clone())
                .map_err(|e| e.to_string())
                .and_then(|r| r.shape.check().map(|()| r)),
        )
    }

    /// As a `reference` value.
    pub fn to_json(&self) -> Value {
        json!({KEY: self})
    }
}
