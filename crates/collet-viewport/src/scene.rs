//! Display geometry: a kernel mesh turned into what the renderer draws.
//!
//! Triangles keep the number of the face they belong to and lines the number of their edge,
//! so that a pixel can be traced back to a face or an edge (picking) and one face or edge can
//! be drawn highlighted.

use std::collections::HashMap;

use collet_kernel_api::Mesh;
use glam::DVec3;

use crate::camera::Bounds;

/// A corner of a shaded triangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    /// Position, millimetres.
    pub position: [f32; 3],
    /// Unit normal, pointing out of the solid.
    pub normal: [f32; 3],
    /// The number of the face (`FaceId`) the triangle belongs to.
    pub face: u32,
}

/// An end of a line segment of an edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineVertex {
    /// Position, millimetres.
    pub position: [f32; 3],
    /// The number of the edge (`EdgeId`).
    pub edge: u32,
}

/// A vertex of the body, as a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointVertex {
    /// Position, millimetres.
    pub position: [f32; 3],
    /// The number of the vertex (`VertexId`).
    pub vertex: u32,
}

/// One body, ready to draw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BodyGeometry {
    /// Three vertices per triangle, counter-clockwise seen from outside.
    pub triangles: Vec<Vertex>,
    /// Two vertices per line segment.
    pub lines: Vec<LineVertex>,
    /// The body's vertices, for picking them. Empty unless given with
    /// [`BodyGeometry::with_vertices`].
    pub points: Vec<PointVertex>,
    /// The box around it; `None` for an empty mesh.
    pub bounds: Option<Bounds>,
    /// The faces (`FaceId`) drawn as a preview: what a feature being edited makes. Empty
    /// unless given with [`BodyGeometry::with_preview`].
    pub preview: Vec<u32>,
    /// The colour the whole body is drawn in (sRGB, 0 to 1); `None` for the view's own.
    pub colour: Option<[f32; 3]>,
    /// Colours of single faces by face number (`FaceId`), over [`BodyGeometry::colour`].
    pub face_colours: Vec<Option<[f32; 3]>>,
}

/// Faces whose neighbouring facets meet at less than this angle are shaded as one smooth
/// surface. Display meshes are fine enough (`TessTol::angular`) that a real crease inside one
/// face, which a kernel face cannot have anyway, would be far above it.
const SMOOTH_BELOW: f64 = 0.6;

fn narrow(p: DVec3) -> [f32; 3] {
    [p.x as f32, p.y as f32, p.z as f32]
}

impl BodyGeometry {
    /// The display geometry of `mesh`. Curved faces get smooth normals: the normal at a
    /// vertex is the mean of the facets of the same face around it.
    pub fn of(mesh: &Mesh) -> BodyGeometry {
        let point = |i: u32| {
            mesh.positions
                .get(i as usize)
                .map(|p| DVec3::from_array(*p))
        };
        let corners: Vec<Option<([DVec3; 3], DVec3)>> = mesh
            .triangles
            .iter()
            .map(|t| {
                let (a, b, c) = (point(t[0])?, point(t[1])?, point(t[2])?);
                Some(([a, b, c], (b - a).cross(c - a)))
            })
            .collect();

        // Per face and vertex, the facet normals around it weighted by the angle each facet
        // has at that vertex, so that the way a patch is cut into triangles does not matter.
        let mut sums: HashMap<(u32, u32), DVec3> = HashMap::new();
        let facets = mesh.triangles.iter().zip(&mesh.triangle_face).zip(&corners);
        for ((triangle, face), corner) in facets.clone() {
            let Some((points, weighted)) = corner else {
                continue;
            };
            let Some(flat) = weighted.try_normalize() else {
                continue;
            };
            for (k, index) in triangle.iter().enumerate() {
                let here = points[k];
                let angle = (points[(k + 1) % 3] - here).angle_between(points[(k + 2) % 3] - here);
                *sums.entry((face.0, *index)).or_insert(DVec3::ZERO) += flat * angle;
            }
        }

        let mut triangles = Vec::with_capacity(mesh.triangles.len() * 3);
        for ((triangle, face), corner) in
            mesh.triangles.iter().zip(&mesh.triangle_face).zip(&corners)
        {
            let Some((points, weighted)) = corner else {
                continue;
            };
            let Some(flat) = weighted.try_normalize() else {
                continue; // A facet without area shades nothing.
            };
            for (index, position) in triangle.iter().zip(points) {
                let smooth = sums
                    .get(&(face.0, *index))
                    .and_then(|sum| sum.try_normalize())
                    .filter(|n| n.angle_between(flat) < SMOOTH_BELOW)
                    .unwrap_or(flat);
                triangles.push(Vertex {
                    position: narrow(*position),
                    normal: narrow(smooth),
                    face: face.0,
                });
            }
        }

        let mut lines = Vec::new();
        for polyline in &mesh.edges {
            for pair in polyline.points.windows(2) {
                for p in pair {
                    lines.push(LineVertex {
                        position: narrow(DVec3::from_array(*p)),
                        edge: polyline.edge.0,
                    });
                }
            }
        }

        let all = mesh.positions.iter().copied().map(DVec3::from_array);
        let along = mesh
            .edges
            .iter()
            .flat_map(|e| e.points.iter().copied().map(DVec3::from_array));
        BodyGeometry {
            triangles,
            lines,
            points: Vec::new(),
            bounds: Bounds::of(all.chain(along)),
            preview: Vec::new(),
            colour: None,
            face_colours: Vec::new(),
        }
    }

    /// The same with the body's vertices, numbered in the order given.
    pub fn with_vertices(mut self, positions: impl IntoIterator<Item = [f64; 3]>) -> BodyGeometry {
        self.points = positions
            .into_iter()
            .zip(0..)
            .map(|(p, vertex)| PointVertex {
                position: narrow(DVec3::from_array(p)),
                vertex,
            })
            .collect();
        self
    }

    /// The same drawn in `colour` instead of the view's own.
    pub fn with_colour(mut self, colour: Option<[f32; 3]>) -> BodyGeometry {
        self.colour = colour;
        self
    }

    /// The same with single faces in colours of their own, by face number.
    pub fn with_face_colours(mut self, colours: Vec<Option<[f32; 3]>>) -> BodyGeometry {
        self.face_colours = colours;
        self
    }

    /// The colour of `face` as the renderer takes it: `0` for the view's own, else the three
    /// channels as bytes with the top byte set.
    pub fn packed_colour(&self, face: u32) -> u32 {
        let own = self.face_colours.get(face as usize).copied().flatten();
        own.or(self.colour).map_or(0, |[r, g, b]| {
            let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
            byte(r) | byte(g) << 8 | byte(b) << 16 | 0xff << 24
        })
    }

    /// The same with `faces` drawn as a preview.
    pub fn with_preview(mut self, faces: impl IntoIterator<Item = u32>) -> BodyGeometry {
        self.preview = faces.into_iter().collect();
        self.preview.sort_unstable();
        self.preview.dedup();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collet_kernel_api::{EdgeId, FaceId, Polyline};

    /// A square in the XY plane (face 0) and a quarter of a cylinder of radius 1 about Z in
    /// `steps` flat strips (face 1).
    fn mesh(steps: u32) -> Mesh {
        let mut mesh = Mesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            triangle_face: vec![FaceId(0), FaceId(0)],
            edges: vec![Polyline {
                edge: EdgeId(7),
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            }],
        };
        for i in 0..=steps {
            let angle = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(steps);
            mesh.positions.push([angle.cos(), angle.sin(), 0.0]);
            mesh.positions.push([angle.cos(), angle.sin(), 1.0]);
        }
        for i in 0..steps {
            let low = 4 + 2 * i;
            mesh.triangles.push([low, low + 2, low + 1]);
            mesh.triangles.push([low + 2, low + 3, low + 1]);
            mesh.triangle_face.extend([FaceId(1), FaceId(1)]);
        }
        mesh
    }

    #[test]
    fn flat_faces_keep_their_normal_and_curved_ones_are_smooth() {
        let geometry = BodyGeometry::of(&mesh(8));
        assert_eq!(geometry.triangles.len(), (2 + 16) * 3);
        for vertex in &geometry.triangles {
            let [x, y, z] = vertex.position;
            let normal = vertex.normal;
            if vertex.face == 0 {
                assert_eq!(normal, [0.0, 0.0, 1.0]);
            } else {
                // On the cylinder the smooth normal is the radial direction, also at the
                // two ends of the quarter, to the accuracy of eight strips.
                let _ = z;
                let off = ((normal[0] - x).powi(2) + (normal[1] - y).powi(2)).sqrt();
                assert!(off < 0.11 && normal[2].abs() < 1e-6, "{vertex:?}");
            }
        }
        // Inside the quarter the mean of two strips is exact.
        let inside = geometry
            .triangles
            .iter()
            .filter(|v| v.face == 1 && v.position[0] > 0.1 && v.position[1] > 0.1);
        for vertex in inside {
            let off = (vertex.normal[0] - vertex.position[0]).abs()
                + (vertex.normal[1] - vertex.position[1]).abs();
            assert!(off < 1e-6, "{vertex:?}");
        }
    }

    #[test]
    fn a_sharp_fold_inside_a_face_is_not_smoothed() {
        // Two facets of one face at a right angle.
        let mesh = Mesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            triangles: vec![[0, 1, 2], [0, 3, 1]],
            triangle_face: vec![FaceId(0), FaceId(0)],
            edges: Vec::new(),
        };
        let geometry = BodyGeometry::of(&mesh);
        assert!(
            geometry.triangles[..3]
                .iter()
                .all(|v| v.normal == [0.0, 0.0, 1.0])
        );
        assert!(
            geometry.triangles[3..]
                .iter()
                .all(|v| v.normal == [0.0, 1.0, 0.0])
        );
    }

    #[test]
    fn lines_bounds_and_bad_input() {
        let geometry = BodyGeometry::of(&mesh(2));
        assert_eq!(geometry.lines.len(), 4, "two segments");
        assert!(geometry.lines.iter().all(|l| l.edge == 7));
        assert_eq!(geometry.lines[1].position, geometry.lines[2].position);
        let bounds = geometry.bounds.expect("not empty");
        assert_eq!(bounds.min, DVec3::ZERO);
        assert_eq!(bounds.max, DVec3::ONE);

        let with = geometry.with_vertices([[0.0; 3], [1.0, 0.0, 0.0]]);
        assert_eq!(with.points.len(), 2);
        assert_eq!(
            (with.points[1].vertex, with.points[1].position),
            (1, [1.0, 0.0, 0.0])
        );

        assert_eq!(BodyGeometry::of(&Mesh::default()), BodyGeometry::default());
        // An index out of range and a facet without area are left out, not drawn wrongly.
        let broken = Mesh {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0]],
            triangles: vec![[0, 1, 9], [0, 1, 1]],
            triangle_face: vec![FaceId(0), FaceId(0)],
            edges: Vec::new(),
        };
        assert!(BodyGeometry::of(&broken).triangles.is_empty());
    }
}
