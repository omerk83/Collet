//! Display and export meshes.

use crate::geom::{P3, cross, dot, sub};
use crate::topology::{EdgeId, FaceId};

/// The polyline of one edge, for drawing and picking edges.
#[derive(Debug, Clone, PartialEq)]
pub struct Polyline {
    /// The edge.
    pub edge: EdgeId,
    /// Points along it, in order.
    pub points: Vec<P3>,
}

/// A triangle mesh of one body.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mesh {
    /// Vertex positions.
    pub positions: Vec<P3>,
    /// Triangles as indices into `positions`, counter-clockwise seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// The face each triangle belongs to; same length as `triangles`.
    pub triangle_face: Vec<FaceId>,
    /// Edge polylines.
    pub edges: Vec<Polyline>,
}

impl Mesh {
    fn corners(&self, triangle: &[u32; 3]) -> Option<[P3; 3]> {
        let p = |i: u32| self.positions.get(i as usize).copied();
        Some([p(triangle[0])?, p(triangle[1])?, p(triangle[2])?])
    }

    /// The volume the mesh encloses (positive if triangles face outward). Only meaningful for
    /// a watertight mesh.
    pub fn volume(&self) -> f64 {
        self.triangles
            .iter()
            .filter_map(|t| self.corners(t))
            .map(|[a, b, c]| dot(a, cross(b, c)) / 6.0)
            .sum()
    }

    /// The total area of the triangles of `face`, or of all triangles.
    pub fn area(&self, face: Option<FaceId>) -> f64 {
        self.triangles
            .iter()
            .zip(&self.triangle_face)
            .filter(|(_, f)| face.is_none_or(|wanted| **f == wanted))
            .filter_map(|(t, _)| self.corners(t))
            .map(|[a, b, c]| {
                let n = cross(sub(b, a), sub(c, a));
                dot(n, n).sqrt() / 2.0
            })
            .sum()
    }

    /// Checks that the mesh is a closed, consistently oriented surface: every triangle edge is
    /// used exactly once in each direction. Vertices at the same position (within `tolerance`)
    /// count as one, because kernels mesh face by face.
    pub fn check_watertight(&self, tolerance: f64) -> Result<(), String> {
        if self.triangles.len() != self.triangle_face.len() {
            return Err("triangles and triangle_face differ in length".to_owned());
        }
        // Weld by position.
        let key = |p: P3| p.map(|c| (c / tolerance.max(1e-12)).round() as i64);
        let mut welded = std::collections::BTreeMap::new();
        let mut index = Vec::with_capacity(self.positions.len());
        for p in &self.positions {
            let next = welded.len();
            index.push(*welded.entry(key(*p)).or_insert(next));
        }
        let mut directed = std::collections::BTreeMap::new();
        for (t, triangle) in self.triangles.iter().enumerate() {
            let mut ids = [0usize; 3];
            for (slot, i) in ids.iter_mut().zip(triangle) {
                *slot = *index
                    .get(*i as usize)
                    .ok_or_else(|| format!("triangle {t} names a missing vertex"))?;
            }
            if ids[0] == ids[1] || ids[1] == ids[2] || ids[2] == ids[0] {
                return Err(format!("triangle {t} is degenerate"));
            }
            for k in 0..3 {
                *directed.entry((ids[k], ids[(k + 1) % 3])).or_insert(0u32) += 1;
            }
        }
        for (&(a, b), &count) in &directed {
            if count != 1 {
                return Err(format!("an edge is used {count} times in one direction"));
            }
            if directed.get(&(b, a)) != Some(&1) {
                return Err("an edge has no partner in the opposite direction (a gap)".to_owned());
            }
        }
        Ok(())
    }
}
