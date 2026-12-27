//! A neutral description of a body's faces, edges and vertices.

use crate::geom::{P3, V3};

/// A face of one body state. An index into [`Topology::faces`]; meaningless for any other
/// body, and never stored in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceId(pub u32);

/// An edge of one body state. An index into [`Topology::edges`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeId(pub u32);

/// A vertex of one body state. An index into [`Topology::vertices`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VertexId(pub u32);

/// The surface a face lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    /// A plane. `normal` points out of the material.
    Plane {
        /// A point on the plane.
        origin: P3,
        /// The outward unit normal.
        normal: V3,
    },
    /// A cylinder.
    Cylinder {
        /// A point on the axis.
        origin: P3,
        /// The axis direction, unit length.
        axis: V3,
        /// The radius.
        radius: f64,
    },
    /// A cone.
    Cone {
        /// The apex.
        apex: P3,
        /// The axis direction from the apex into the cone, unit length.
        axis: V3,
        /// The angle between the axis and the surface, radians.
        half_angle: f64,
    },
    /// A sphere.
    Sphere {
        /// The centre.
        center: P3,
        /// The radius.
        radius: f64,
    },
    /// A torus.
    Torus {
        /// The centre.
        center: P3,
        /// The axis direction, unit length.
        axis: V3,
        /// The radius of the ring.
        major: f64,
        /// The radius of the tube.
        minor: f64,
    },
    /// Anything else (splines, offsets, swept surfaces).
    Other,
}

impl Surface {
    /// A short word for the class: `plane`, `cylinder`, ...
    pub fn class(&self) -> &'static str {
        match self {
            Surface::Plane { .. } => "plane",
            Surface::Cylinder { .. } => "cylinder",
            Surface::Cone { .. } => "cone",
            Surface::Sphere { .. } => "sphere",
            Surface::Torus { .. } => "torus",
            Surface::Other => "other",
        }
    }
}

/// The curve an edge lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Curve {
    /// A straight line.
    Line {
        /// The direction, unit length.
        dir: V3,
    },
    /// A circle or circular arc.
    Circle {
        /// The centre.
        center: P3,
        /// The axis direction, unit length.
        axis: V3,
        /// The radius.
        radius: f64,
    },
    /// Anything else.
    Other,
}

/// Whether the material bends outward or inward along an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Convexity {
    /// An outside corner.
    Convex,
    /// An inside corner.
    Concave,
    /// The faces meet tangentially.
    Smooth,
}

/// One face.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// Its surface.
    pub surface: Surface,
    /// Its boundary loops; the first is the outer one.
    pub loops: Vec<Vec<EdgeId>>,
    /// Its area.
    pub area: f64,
    /// A point on the face (not on its boundary).
    pub point: P3,
}

/// One edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// Its curve.
    pub curve: Curve,
    /// The faces it bounds: two in a solid; one for a seam or the rim of a sheet.
    pub faces: Vec<FaceId>,
    /// Its end vertices: two, or none for a closed edge such as a full circle.
    pub vertices: Vec<VertexId>,
    /// Its length.
    pub length: f64,
    /// The point halfway along it.
    pub midpoint: P3,
    /// How its faces meet, if the adapter can tell.
    pub convexity: Option<Convexity>,
}

/// One vertex.
#[derive(Debug, Clone, PartialEq)]
pub struct Vertex {
    /// Where it is.
    pub point: P3,
    /// The edges that end there.
    pub edges: Vec<EdgeId>,
}

/// The faces, edges and vertices of one body state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Topology {
    /// Faces, indexed by [`FaceId`].
    pub faces: Vec<Face>,
    /// Edges, indexed by [`EdgeId`].
    pub edges: Vec<Edge>,
    /// Vertices, indexed by [`VertexId`].
    pub vertices: Vec<Vertex>,
}

impl Topology {
    /// The face `id`, if it exists.
    pub fn face(&self, id: FaceId) -> Option<&Face> {
        self.faces.get(id.0 as usize)
    }

    /// The edge `id`, if it exists.
    pub fn edge(&self, id: EdgeId) -> Option<&Edge> {
        self.edges.get(id.0 as usize)
    }

    /// The edges of face `id`, over all its loops.
    pub fn edges_of(&self, id: FaceId) -> Vec<EdgeId> {
        self.face(id)
            .map(|f| f.loops.iter().flatten().copied().collect())
            .unwrap_or_default()
    }

    /// Checks that every index points at something and that faces and edges agree about each
    /// other. Returns the first problem found.
    pub fn check_consistency(&self) -> Result<(), String> {
        for (i, face) in self.faces.iter().enumerate() {
            for edge in face.loops.iter().flatten() {
                let Some(e) = self.edge(*edge) else {
                    return Err(format!(
                        "face {i} names edge {} which does not exist",
                        edge.0
                    ));
                };
                if !e.faces.contains(&FaceId(i as u32)) {
                    return Err(format!(
                        "face {i} lists edge {} but not the reverse",
                        edge.0
                    ));
                }
            }
        }
        for (i, edge) in self.edges.iter().enumerate() {
            for face in &edge.faces {
                if !self.edges_of(*face).contains(&EdgeId(i as u32)) {
                    return Err(format!(
                        "edge {i} lists face {} but not the reverse",
                        face.0
                    ));
                }
            }
            for vertex in &edge.vertices {
                match self.vertices.get(vertex.0 as usize) {
                    Some(v) if v.edges.contains(&EdgeId(i as u32)) => {}
                    Some(_) => {
                        return Err(format!(
                            "edge {i} lists vertex {} but not the reverse",
                            vertex.0
                        ));
                    }
                    None => return Err(format!("edge {i} names a vertex that does not exist")),
                }
            }
        }
        Ok(())
    }
}
