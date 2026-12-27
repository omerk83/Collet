//! Hidden-line views of a body (ADR-0058): what a drawing view is made of.

use crate::adapter::BodyId;
use crate::geom::{P2, P3, Transform, V3};
use crate::topology::{EdgeId, FaceId};

/// A body as it stands in a view: alone, or one component of an assembly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The body.
    pub body: BodyId,
    /// The rigid motion from the body's own coordinates to the view's model coordinates;
    /// `None` if it stands where it is.
    pub placement: Option<Transform>,
}

impl Placed {
    /// A body where it is.
    pub fn at_rest(body: BodyId) -> Placed {
        Placed {
            body,
            placement: None,
        }
    }
}

/// An orthographic view. Sheet coordinates of a point `p` are `(p · right, p · up)` with
/// `up = toward × right`, so the model origin is the view's origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Unit direction from the model towards the viewer.
    pub toward: V3,
    /// Unit direction that runs to the right on the sheet, at right angles to `toward`.
    pub right: V3,
    /// Draw from a mesh of the body instead of its exact surfaces: straight segments only,
    /// for bodies the exact method is too slow on. Lines keep their sources.
    pub faceted: bool,
}

/// Why a line is in a view: which edge or face of its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LineSource {
    /// It is (part of) an edge of the body.
    Edge(EdgeId),
    /// It is where a curved face turns away from the viewer.
    Outline(FaceId),
}

/// A line's shape on the sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum FlatCurve {
    /// A straight segment.
    Line {
        /// One end.
        from: P2,
        /// The other.
        to: P2,
    },
    /// A circle or arc seen in its true shape.
    Arc {
        /// Centre.
        center: P2,
        /// Radius.
        radius: f64,
        /// The angle of the start, radians from the sheet's right.
        start: f64,
        /// The angle swept, counter-clockwise if positive; `±2π` is a full circle.
        sweep: f64,
    },
    /// Any other curve (a circle seen at a slant, a spline), as points along it.
    Polyline(Vec<P2>),
}

/// One visible or hidden stretch of a line. A model edge may come as several.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectedCurve {
    /// Which of the bodies given to the view it belongs to.
    pub part: usize,
    /// What it is.
    pub source: LineSource,
    /// False if the body hides it.
    pub visible: bool,
    /// The point of the body halfway along the stretch, in model coordinates (placed).
    pub middle: P3,
    /// Its shape on the sheet.
    pub curve: FlatCurve,
}

/// One view of some bodies, which hide one another.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Projection {
    /// The lines, in no particular order.
    pub curves: Vec<ProjectedCurve>,
    /// Kernel curves that could not be traced to an edge or face, and so were left out.
    pub untraced: usize,
}
