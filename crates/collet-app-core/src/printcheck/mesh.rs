//! The geometry of the print checks, on triangle meshes: no kernel, no session.

use collet_commands::builtin::print::{BedFit, Up};
use collet_kernel_api::Mesh;

type P = [f64; 3];

/// Most wall samples taken per body.
const MAX_SAMPLES: usize = 40_000;
/// Two surfaces count as the two sides of a wall when their normals are within 60 degrees of
/// opposite.
const OPPOSED: f64 = -0.5;
/// A vertex this close to the lowest point rests on the bed, mm.
const ON_BED: f64 = 0.01;

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `p` in print coordinates, where `up` is +Z. A rotation, never a mirror.
pub fn turned(p: P, up: Up) -> P {
    let [x, y, z] = p;
    match up {
        Up::Z => [x, y, z],
        Up::MinusZ => [x, -y, -z],
        Up::X => [-z, y, x],
        Up::MinusX => [z, y, -x],
        Up::Y => [x, -z, y],
        Up::MinusY => [x, z, -y],
    }
}

/// A triangle with its unit normal, area and face number.
#[derive(Debug, Clone, Copy)]
struct Tri {
    v: [P; 3],
    n: P,
    area: f64,
    face: u32,
}

fn triangles(mesh: &Mesh, up: Up) -> Vec<Tri> {
    mesh.triangles
        .iter()
        .zip(&mesh.triangle_face)
        .filter_map(|(t, face)| {
            let p = |i: u32| mesh.positions.get(i as usize).map(|p| turned(*p, up));
            let v = [p(t[0])?, p(t[1])?, p(t[2])?];
            let n = cross(sub(v[1], v[0]), sub(v[2], v[0]));
            let length = dot(n, n).sqrt();
            (length > 1e-12).then(|| Tri {
                v,
                n: n.map(|c| c / length),
                area: length / 2.0,
                face: face.0,
            })
        })
        .collect()
}

/// The overhanging area of one face and its steepest angle from vertical, degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceOverhang {
    /// Face number.
    pub face: u32,
    /// mm².
    pub area: f64,
    /// Degrees from vertical.
    pub angle: f64,
}

/// The faces of one body that overhang by more than `limit` degrees from vertical. What rests
/// on the bed (the body's lowest level) does not count: a slicer drops each body onto it.
pub fn overhangs(mesh: &Mesh, up: Up, limit: f64) -> Vec<FaceOverhang> {
    let tris = triangles(mesh, up);
    let bed = tris
        .iter()
        .flat_map(|t| t.v.map(|p| p[2]))
        .fold(f64::INFINITY, f64::min);
    let mut faces: std::collections::BTreeMap<u32, FaceOverhang> = Default::default();
    for t in &tris {
        let angle = (-t.n[2]).clamp(-1.0, 1.0).asin().to_degrees();
        // A face exactly at the limit prints: allow for rounding.
        if angle <= limit + 0.05 || t.v.iter().all(|p| p[2] - bed <= ON_BED) {
            continue;
        }
        let entry = faces.entry(t.face).or_insert(FaceOverhang {
            face: t.face,
            area: 0.0,
            angle: 0.0,
        });
        entry.area += t.area;
        entry.angle = entry.angle.max(angle);
    }
    faces.into_values().collect()
}

/// The thinnest wall of one body.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Thinnest {
    /// Thickness, place (model coordinates of the turned mesh undone) and face number.
    pub min: Option<(f64, P, u32)>,
    /// Surface area with a wall thinner than the limit, mm².
    pub thin_area: f64,
}

/// A box tree over triangles, for ray casts.
struct Tree {
    lo: P,
    hi: P,
    items: Vec<usize>,
    children: Option<Box<[Tree; 2]>>,
}

impl Tree {
    fn build(tris: &[Tri], mut items: Vec<usize>) -> Tree {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &i in &items {
            for p in tris[i].v {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        if items.len() <= 8 {
            return Tree {
                lo,
                hi,
                items,
                children: None,
            };
        }
        let size = sub(hi, lo);
        let axis = (0..3)
            .max_by(|&a, &b| size[a].total_cmp(&size[b]))
            .unwrap_or(0);
        let centre = |i: usize| tris[i].v.iter().map(|p| p[axis]).sum::<f64>();
        items.sort_by(|&a, &b| centre(a).total_cmp(&centre(b)));
        let right = items.split_off(items.len() / 2);
        Tree {
            lo,
            hi,
            items: Vec::new(),
            children: Some(Box::new([
                Tree::build(tris, items),
                Tree::build(tris, right),
            ])),
        }
    }

    /// True if the ray meets this box before `limit`.
    fn hit_box(&self, o: P, d: P, limit: f64) -> bool {
        let (mut near, mut far) = (0.0_f64, limit);
        for k in 0..3 {
            let (lo, hi) = (self.lo[k] - 1e-9, self.hi[k] + 1e-9);
            if d[k].abs() < 1e-12 {
                if o[k] < lo || o[k] > hi {
                    return false;
                }
                continue;
            }
            let (a, b) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        near <= far
    }

    /// The nearest triangle the ray leaves the solid through: distance and index.
    fn exit(&self, tris: &[Tri], o: P, d: P, skip: usize, best: &mut Option<(f64, usize)>) {
        let limit = best.map_or(f64::INFINITY, |b| b.0);
        if !self.hit_box(o, d, limit) {
            return;
        }
        if let Some(children) = &self.children {
            for child in children.iter() {
                child.exit(tris, o, d, skip, best);
            }
            return;
        }
        for &i in &self.items {
            let t = &tris[i];
            if i == skip || dot(t.n, d) <= 0.0 {
                continue;
            }
            if let Some(distance) = ray_triangle(o, d, t)
                && best.is_none_or(|b| distance < b.0)
            {
                *best = Some((distance, i));
            }
        }
    }
}

/// Möller-Trumbore: the distance along `d` at which the ray from `o` meets the triangle.
fn ray_triangle(o: P, d: P, t: &Tri) -> Option<f64> {
    let (e1, e2) = (sub(t.v[1], t.v[0]), sub(t.v[2], t.v[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-14 {
        return None;
    }
    let s = sub(o, t.v[0]);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    // A little slack so a ray along a shared edge does not slip between two triangles.
    if u < -1e-9 || v < -1e-9 || u + v > 1.0 + 1e-9 {
        return None;
    }
    let distance = dot(e2, q) / det;
    (distance > 1e-7).then_some(distance)
}

/// How many cells each side of a triangle is cut into for samples `spacing` apart.
fn divisions(t: &Tri, spacing: f64) -> usize {
    let longest = (0..3)
        .map(|k| {
            let e = sub(t.v[(k + 1) % 3], t.v[k]);
            dot(e, e).sqrt()
        })
        .fold(0.0, f64::max);
    ((longest / spacing).ceil() as usize).clamp(1, 200)
}

/// Sample points of a triangle: the centroids of its `n * n` equal sub-triangles.
fn samples(t: &Tri, n: usize) -> impl Iterator<Item = P> + '_ {
    let at = move |a: f64, b: f64| {
        let (a, b) = (a / n as f64, b / n as f64);
        [0, 1, 2].map(|k| t.v[0][k] + a * (t.v[1][k] - t.v[0][k]) + b * (t.v[2][k] - t.v[0][k]))
    };
    (0..n).flat_map(move |i| {
        (0..n - i).flat_map(move |j| {
            let up = at(i as f64 + 1.0 / 3.0, j as f64 + 1.0 / 3.0);
            let down = (i + j + 1 < n).then(|| at(i as f64 + 2.0 / 3.0, j as f64 + 2.0 / 3.0));
            std::iter::once(up).chain(down)
        })
    })
}

/// The thinnest wall of one body: from sample points on its surface, straight into the
/// material to the other side. `limit` is the wall that counts as too thin.
pub fn walls(mesh: &Mesh, limit: f64) -> Thinnest {
    let tris = triangles(mesh, Up::Z);
    let mut found = Thinnest::default();
    if tris.is_empty() {
        return found;
    }
    let tree = Tree::build(&tris, (0..tris.len()).collect());
    let diagonal = {
        let size = sub(tree.hi, tree.lo);
        dot(size, size).sqrt()
    };
    let mut spacing = (diagonal / 100.0).max(0.2);
    let total = |s: f64| tris.iter().map(|t| divisions(t, s).pow(2)).sum::<usize>();
    while total(spacing) > MAX_SAMPLES && tris.iter().any(|t| divisions(t, spacing) > 1) {
        spacing *= 1.5;
    }
    for (index, t) in tris.iter().enumerate() {
        let n = divisions(t, spacing);
        let inward = t.n.map(|c| -c);
        for p in samples(t, n) {
            let mut hit = None;
            tree.exit(&tris, p, inward, index, &mut hit);
            let Some((distance, other)) = hit else {
                continue;
            };
            if dot(tris[other].n, t.n) > OPPOSED {
                continue;
            }
            if distance < limit - 1e-6 {
                found.thin_area += t.area / (n * n) as f64;
            }
            if found.min.is_none_or(|m| distance < m.0) {
                found.min = Some((distance, p, t.face));
            }
        }
    }
    found
}

/// Whether the bodies, taken together as modelled, fit the build volume `bed`.
pub fn bed_fit<'a>(meshes: impl Iterator<Item = &'a Mesh>, up: Up, bed: P) -> BedFit {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for mesh in meshes {
        for p in &mesh.positions {
            let p = turned(*p, up);
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let size = [0, 1, 2].map(|k| (hi[k] - lo[k]).max(0.0));
    let within = |a: f64, b: f64| a <= b + 1e-6;
    let tall = within(size[2], bed[2]);
    BedFit {
        bed,
        size,
        fits: tall && within(size[0], bed[0]) && within(size[1], bed[1]),
        fits_turned: tall && within(size[1], bed[0]) && within(size[0], bed[1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collet_kernel_api::FaceId;

    /// A box as 12 triangles, faces 0..6 = -x +x -y +y -z +z. `inward` turns it into a void.
    pub(crate) fn cuboid(lo: P, hi: P, inward: bool) -> Mesh {
        let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 1 { hi[k] } else { lo[k] });
        let quads = [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ];
        let mut mesh = Mesh {
            positions: (0..8).map(corner).collect(),
            ..Mesh::default()
        };
        for (face, q) in quads.iter().enumerate() {
            for mut t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                if inward {
                    t.swap(1, 2);
                }
                mesh.triangles.push(t.map(|i: usize| i as u32));
                mesh.triangle_face.push(FaceId(face as u32));
            }
        }
        mesh
    }

    fn join(mut a: Mesh, b: Mesh) -> Mesh {
        let offset = a.positions.len() as u32;
        a.positions.extend(b.positions);
        a.triangles
            .extend(b.triangles.iter().map(|t| t.map(|i| i + offset)));
        a.triangle_face
            .extend(b.triangle_face.iter().map(|f| FaceId(f.0 + 6)));
        a
    }

    #[test]
    fn the_box_helper_is_a_closed_solid() {
        let mesh = cuboid([0.0; 3], [10.0, 20.0, 30.0], false);
        assert!(mesh.check_watertight(1e-6).is_ok());
        assert!((mesh.volume() - 6000.0).abs() < 1e-9);
    }

    #[test]
    fn a_solid_box_is_as_thick_as_its_smallest_side_and_has_no_overhang() {
        let mesh = cuboid([0.0; 3], [10.0, 20.0, 30.0], false);
        let w = walls(&mesh, 0.8);
        assert!((w.min.expect("walls").0 - 10.0).abs() < 1e-9);
        assert_eq!(w.thin_area, 0.0);
        assert!(overhangs(&mesh, Up::Z, 45.0).is_empty());
    }

    #[test]
    fn a_shelled_box_has_the_shell_thickness() {
        let mesh = join(
            cuboid([0.0; 3], [20.0, 20.0, 20.0], false),
            cuboid([0.5; 3], [19.5; 3], true),
        );
        let w = walls(&mesh, 0.8);
        assert!((w.min.expect("walls").0 - 0.5).abs() < 1e-9);
        // Both skins are thin over the area that faces the other: 6 x (19² + the outer
        // face less its rim), and samples make that approximate.
        assert!(w.thin_area > 6.0 * 19.0 * 19.0 && w.thin_area <= 6.0 * (400.0 + 361.0));
        // The void's ceiling is a 19 x 19 overhang.
        let over = overhangs(&mesh, Up::Z, 45.0);
        assert_eq!(over.len(), 1);
        assert!((over[0].area - 361.0).abs() < 1e-9 && (over[0].angle - 90.0).abs() < 1e-9);
    }

    #[test]
    fn a_slope_counts_only_past_the_limit() {
        // One downward triangle at 60 degrees from vertical, raised off the bed by a floor.
        let (s, c) = 60f64.to_radians().sin_cos();
        let mesh = Mesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 5.0],
                [0.0, 1.0, 5.0],
                [s, 0.0, 5.0 + c],
            ],
            triangles: vec![[0, 2, 1], [3, 4, 5]],
            triangle_face: vec![FaceId(0), FaceId(1)],
            ..Mesh::default()
        };
        let steep = overhangs(&mesh, Up::Z, 45.0);
        assert_eq!(steep.len(), 1);
        assert_eq!(steep[0].face, 1);
        assert!((steep[0].angle - 60.0).abs() < 1e-9, "{}", steep[0].angle);
        assert!(overhangs(&mesh, Up::Z, 60.0).is_empty());
    }

    #[test]
    fn turning_and_bed_fit() {
        let mesh = cuboid([0.0; 3], [300.0, 100.0, 10.0], false);
        let bed = [220.0, 320.0, 250.0];
        let flat = bed_fit(std::iter::once(&mesh), Up::Z, bed);
        assert!(!flat.fits && flat.fits_turned);
        assert_eq!(flat.size, [300.0, 100.0, 10.0]);
        let standing = bed_fit(std::iter::once(&mesh), Up::X, bed);
        assert_eq!(standing.size, [10.0, 100.0, 300.0]);
        assert!(!standing.fits);
        for up in [Up::X, Up::MinusX, Up::Y, Up::MinusY, Up::Z, Up::MinusZ] {
            let turned = [
                turned([1.0, 0.0, 0.0], up),
                turned([0.0, 1.0, 0.0], up),
                turned([0.0, 0.0, 1.0], up),
            ];
            // Right-handed: x cross y is z.
            assert_eq!(cross(turned[0], turned[1]), turned[2], "{up:?}");
        }
    }
}
