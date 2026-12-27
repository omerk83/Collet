//! A quick printed mass without a slicer (`print.mass_estimate`, ADR-0043): a solid shell of
//! walls, tops and bottoms around sparse infill, measured on the display mesh.

use std::collections::BTreeMap;

use collet_commands::builtin::print::Up;
use collet_kernel_api::Mesh;

use super::mesh::turned;

/// A mitre at a sharper edge than this (a knife edge) would take more than the faces have.
const MAX_TURN: f64 = 150.0;
/// Vertices closer than this (mm) are one: each face of a mesh has its own copies.
const WELD: f64 = 1e-6;

type P = [f64; 3];

/// What is solid in the print.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shell {
    /// Thickness of the walls, mm.
    pub wall: f64,
    /// Thickness of the solid tops and bottoms, mm.
    pub top_bottom: f64,
    /// Part of the inside that the infill fills, 0 to 1.
    pub infill: f64,
}

/// One body as printed, mm³.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Printed {
    /// Enclosed by the mesh.
    pub solid: f64,
    /// Walls, tops and bottoms.
    pub shell: f64,
}

impl Printed {
    /// Material used: the shell and the infill inside it.
    pub fn material(&self, infill: f64) -> f64 {
        self.shell + infill * (self.solid - self.shell)
    }
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// One side of an edge: the face's normal and shell thickness, and its third corner.
struct Side {
    n: P,
    t: f64,
    apex: P,
}

/// Each edge by its two welded ends: its length and the faces that meet there.
type Edges = BTreeMap<([i64; 3], [i64; 3]), (f64, Vec<Side>)>;

/// The volume of one closed body and of its shell, printed with `up` away from the bed.
///
/// Each triangle holds a layer of its area: a wall's thickness where it is upright, the
/// top and bottom thickness where it is flat, and in between whichever reaches further
/// into the body. Where two layers meet at an edge they overlap (or, at an inside corner,
/// leave a gap), and a mitre of `t1 * t2 * tan(turn / 2)` per mm of edge corrects that.
pub fn printed(mesh: &Mesh, up: Up, shell: Shell) -> Printed {
    let mut solid = 0.0;
    let mut layers = 0.0;
    let mut edges = Edges::new();
    let key = |p: P| p.map(|c| (c / WELD).round() as i64);
    for triangle in &mesh.triangles {
        let at = |i: u32| mesh.positions.get(i as usize).map(|p| turned(*p, up));
        let (Some(a), Some(b), Some(c)) = (at(triangle[0]), at(triangle[1]), at(triangle[2]))
        else {
            continue;
        };
        let v = [a, b, c];
        solid += dot(v[0], cross(v[1], v[2])) / 6.0;
        let n = cross(sub(v[1], v[0]), sub(v[2], v[0]));
        let length = dot(n, n).sqrt();
        if length <= 1e-12 {
            continue;
        }
        let n = n.map(|c| c / length);
        let flat = n[2].abs().min(1.0);
        let t = (shell.wall * (1.0 - flat * flat).sqrt()).max(shell.top_bottom * flat);
        layers += length / 2.0 * t;
        for i in 0..3 {
            let (p, q, apex) = (v[i], v[(i + 1) % 3], v[(i + 2) % 3]);
            let (kp, kq) = (key(p), key(q));
            let ends = if kp < kq { (kp, kq) } else { (kq, kp) };
            let length = dot(sub(q, p), sub(q, p)).sqrt();
            edges
                .entry(ends)
                .or_insert_with(|| (length, Vec::new()))
                .1
                .push(Side { n, t, apex });
        }
    }
    for ((start, _), (length, sides)) in &edges {
        let [a, b] = sides.as_slice() else {
            continue;
        };
        let turn = dot(a.n, b.n).clamp(-1.0, 1.0).acos();
        let turn = turn.min(MAX_TURN.to_radians());
        // Outward if the other face falls away behind this one.
        let start = start.map(|c| c as f64 * WELD);
        let sign = if dot(a.n, sub(b.apex, start)) < 0.0 {
            -1.0
        } else {
            1.0
        };
        layers += sign * a.t * b.t * (turn / 2.0).tan() * length;
    }
    let solid = solid.abs();
    Printed {
        solid,
        shell: layers.clamp(0.0, solid),
    }
}

#[cfg(test)]
mod tests {
    use collet_kernel_api::FaceId;

    use super::*;

    /// A closed prism: a polygon (counter-clockwise, triangulated as a fan from its first
    /// corner) extruded to `height`, every face with its own vertices.
    fn prism(outline: &[[f64; 2]], height: f64) -> Mesh {
        let mut mesh = Mesh::default();
        let mut triangle = |a: P, b: P, c: P| {
            let n = mesh.positions.len() as u32;
            mesh.positions.extend([a, b, c]);
            mesh.triangles.push([n, n + 1, n + 2]);
            mesh.triangle_face.push(FaceId(0));
        };
        let at = |i: usize, z: f64| [outline[i][0], outline[i][1], z];
        let count = outline.len();
        for i in 1..count - 1 {
            triangle(at(0, height), at(i, height), at(i + 1, height));
            triangle(at(0, 0.0), at(i + 1, 0.0), at(i, 0.0));
        }
        for i in 0..count {
            let j = (i + 1) % count;
            triangle(at(i, 0.0), at(j, 0.0), at(j, height));
            triangle(at(i, 0.0), at(j, height), at(i, height));
        }
        mesh
    }

    const SHELL: Shell = Shell {
        wall: 0.9,
        top_bottom: 0.8,
        infill: 0.15,
    };

    #[test]
    fn a_block_is_close_to_the_exact_shell() {
        let block = prism(&[[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]], 10.0);
        let got = printed(&block, Up::Z, SHELL);
        assert!((got.solid - 8000.0).abs() < 1e-9);
        let exact = 8000.0 - (40.0 - 1.8) * (20.0 - 1.8) * (10.0 - 1.6);
        assert!((got.shell - exact).abs() < 0.005 * exact, "{}", got.shell);
        assert!((got.material(0.15) - (got.shell + 0.15 * (8000.0 - got.shell))).abs() < 1e-9);
        // On its side the large faces are walls.
        let side = printed(&block, Up::X, SHELL);
        let exact = 8000.0 - (40.0 - 1.6) * (20.0 - 1.8) * (10.0 - 1.8);
        assert!((side.shell - exact).abs() < 0.005 * exact, "{}", side.shell);
    }

    #[test]
    fn an_inside_corner_adds_what_the_two_walls_miss() {
        // An L: 20 x 20 with a 10 x 10 corner removed, fanned from the inside corner.
        let l = [
            [10.0, 10.0],
            [10.0, 20.0],
            [0.0, 20.0],
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 10.0],
        ];
        let got = printed(
            &prism(&l, 30.0),
            Up::Z,
            Shell {
                wall: 1.0,
                top_bottom: 0.0,
                infill: 0.0,
            },
        );
        // The inner outline: an L of 18 x 18 less a 10 x 10 corner.
        let exact = (300.0 - (18.0 * 18.0 - 10.0 * 10.0)) * 30.0;
        assert!((got.shell - exact).abs() < 1e-6, "{} {exact}", got.shell);
    }

    #[test]
    fn a_cylinder_has_an_annulus() {
        let (r, n) = (10.0, 90);
        let circle: Vec<[f64; 2]> = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let shell = Shell {
            wall: 1.0,
            top_bottom: 0.0,
            infill: 0.0,
        };
        let got = printed(&prism(&circle, 20.0), Up::Z, shell);
        let exact = std::f64::consts::PI * (100.0 - 81.0) * 20.0;
        assert!(
            (got.shell - exact).abs() < 0.005 * exact,
            "{} {exact}",
            got.shell
        );
    }

    #[test]
    fn a_thin_plate_is_all_shell() {
        let plate = prism(&[[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]], 1.0);
        let got = printed(&plate, Up::Z, SHELL);
        assert!((got.shell - 800.0).abs() < 1e-9 && (got.material(0.15) - 800.0).abs() < 1e-9);
    }
}
