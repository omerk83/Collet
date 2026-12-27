//! Stop at collision while dragging (18-1), worked out on the display meshes so that no step
//! of a drag asks the kernel anything.
//!
//! Two copies collide when a triangle of one passes through a triangle of the other. How
//! close that lets them come depends on how they stood when the movement began ([`Tier`]):
//! a drag stops just short of contact, so that a part parked by it never interferes; parts
//! already touching may stay and slide; and a pin that fits its hole exactly, whose two
//! meshes cross by up to the meshing tolerance, may still turn in it.

use std::collections::{BTreeMap, BTreeSet};

use collet_core::ComponentId;
use collet_doc::Pose;
use collet_kernel_api::geom::{P3, V3, add, cross, dot, norm, scale, sub};

use super::drag::{Mechanism, Motion};
use crate::measure::{Shape, Surface};
use crate::modeling::DisplayBody;

/// How far a mesh is drawn in where the other may cross it by its own faceting, mm: twice
/// the display meshes' tolerance.
const SLACK: f64 = 0.1;
/// How far short of contact a drag stops between flat faces, shared by the two, mm.
const GAP: f64 = 1e-3;
/// The same for a curved face, whose mesh may be inside the surface by the meshing
/// tolerance.
const CURVED_GAP: f64 = 0.05;
/// What makes one mesh of a pair smaller than the other, so that faces in one plane still
/// cross where the parts overlap, mm.
const HAIR: f64 = 1e-6;
/// Nearer to a plane than this is on it, mm.
const ON: f64 = 1e-7;
/// The most steps one movement of the pointer is cut into.
const STEPS: usize = 64;
/// Halvings that find where the contact is.
const HALVINGS: usize = 14;

type Triangle = [P3; 3];

/// One part copy, in its own coordinates: its mesh and the same with faces moved.
struct Solid {
    path: Vec<ComponentId>,
    mesh: Vec<Triangle>,
    /// Drawn in by a hair on flat faces and by [`SLACK`] on curved ones.
    tight: Vec<Triangle>,
    /// Drawn in by [`SLACK`].
    loose: Vec<Triangle>,
    /// Grown by half the gap, and the same less a hair.
    grown: [Vec<Triangle>; 2],
}

/// How near two copies may come, strictest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tier {
    /// Stop just short of contact.
    Gap,
    /// They are that near already: stop at overlap.
    Exact,
    /// Their meshes cross already (a fit): allow the meshing tolerance.
    Loose,
}

fn unit(v: V3) -> Option<V3> {
    let length = norm(v);
    (length > 1e-12).then(|| scale(v, 1.0 / length))
}

fn normal(t: &Triangle) -> Option<V3> {
    unit(cross(sub(t[1], t[0]), sub(t[2], t[0])))
}

/// A vertex's place among the others: faces have their own copies of shared points.
fn place(p: P3) -> [i64; 3] {
    p.map(|c| (c * 1e5).round() as i64)
}

/// `mesh` with every point moved out from each face that meets there: by `flat` for a flat
/// face and `curved` for any other (negative: inward). The flags say which is flat.
fn moved_faces(mesh: &[Triangle], is_flat: &[bool], flat: f64, curved: f64) -> Vec<Triangle> {
    let mut faces: BTreeMap<[i64; 3], Vec<(V3, f64)>> = BTreeMap::new();
    for (t, is_flat) in mesh.iter().zip(is_flat) {
        let Some(n) = normal(t) else {
            continue;
        };
        let by = if *is_flat { flat } else { curved };
        for p in t {
            let at = faces.entry(place(*p)).or_default();
            match at.iter_mut().find(|(m, _)| dot(*m, n) > 0.999) {
                Some(found) if by.abs() < found.1.abs() => found.1 = by,
                Some(_) => {}
                None => at.push((n, by)),
            }
        }
    }
    let shifts: BTreeMap<[i64; 3], V3> = faces
        .into_iter()
        .map(|(key, at)| {
            // The shortest shift with `n . d = by` for every face there, by rounds of
            // projection.
            let mut d = [0.0; 3];
            for _ in 0..40 {
                for (n, by) in &at {
                    d = add(d, scale(*n, by - dot(*n, d)));
                }
            }
            let most = 4.0 * at.iter().fold(0.0_f64, |m, (_, by)| m.max(by.abs()));
            let length = norm(d);
            if length > most {
                d = scale(d, most / length);
            }
            (key, d)
        })
        .collect();
    mesh.iter()
        .map(|t| t.map(|p| shifts.get(&place(p)).map_or(p, |d| add(p, *d))))
        .collect()
}

impl Solid {
    fn new(path: Vec<ComponentId>, mesh: Vec<Triangle>, flat: &[bool]) -> Solid {
        let moved = |f, c| moved_faces(&mesh, flat, f, c);
        Solid {
            tight: moved(-HAIR, -SLACK),
            loose: moved(-SLACK, -SLACK),
            grown: [moved(GAP, CURVED_GAP), moved(GAP - HAIR, CURVED_GAP - HAIR)],
            path,
            mesh,
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    low: P3,
    high: P3,
}

impl Bounds {
    fn of(points: impl IntoIterator<Item = P3>) -> Bounds {
        let mut out = Bounds {
            low: [f64::INFINITY; 3],
            high: [f64::NEG_INFINITY; 3],
        };
        for p in points {
            out.low = std::array::from_fn(|i| out.low[i].min(p[i]));
            out.high = std::array::from_fn(|i| out.high[i].max(p[i]));
        }
        out
    }

    fn meets(&self, other: &Bounds) -> bool {
        (0..3).all(|i| self.low[i] <= other.high[i] && other.low[i] <= self.high[i])
    }
}

/// The stretch of the line `along` that triangle `t` covers where it crosses a plane, given
/// its corners' heights over the plane.
fn stretch(t: &Triangle, heights: [f64; 3], along: V3) -> (f64, f64) {
    let mut ends = (f64::INFINITY, f64::NEG_INFINITY);
    let mut take = |x: f64| ends = (ends.0.min(x), ends.1.max(x));
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (a, b) = (heights[i], heights[j]);
        if a.abs() <= ON {
            take(dot(t[i], along));
        }
        if a > ON && b < -ON || a < -ON && b > ON {
            let at = a / (a - b);
            take(dot(add(t[i], scale(sub(t[j], t[i]), at)), along));
        }
    }
    ends
}

/// True if the two triangles pass through each other; touching is not enough.
fn crossing(a: &Triangle, b: &Triangle) -> bool {
    let heights = |t: &Triangle, n: V3, at: P3| t.map(|p| dot(n, sub(p, at)));
    let both_sides = |h: &[f64; 3]| h.iter().any(|h| *h > ON) && h.iter().any(|h| *h < -ON);
    let (Some(na), Some(nb)) = (normal(a), normal(b)) else {
        return false;
    };
    let of_b = heights(b, na, a[0]);
    let of_a = heights(a, nb, b[0]);
    if !both_sides(&of_a) || !both_sides(&of_b) {
        return false;
    }
    let Some(along) = unit(cross(na, nb)) else {
        return false;
    };
    let (a0, a1) = stretch(a, of_a, along);
    let (b0, b1) = stretch(b, of_b, along);
    a1.min(b1) - a0.max(b0) > ON
}

fn placed(mesh: &[Triangle], pose: &Pose) -> Vec<Triangle> {
    mesh.iter().map(|t| t.map(|p| pose.point(p))).collect()
}

/// True if any triangle of one passes through any of the other.
fn overlap(a: &[Triangle], b: &[Triangle]) -> bool {
    let (of_a, of_b) = (
        Bounds::of(a.iter().flatten().copied()),
        Bounds::of(b.iter().flatten().copied()),
    );
    if !of_a.meets(&of_b) {
        return false;
    }
    // Only triangles that reach the other's box, swept along X.
    let near = |mesh: &[Triangle], other: &Bounds| {
        let mut near: Vec<(Bounds, Triangle)> = mesh
            .iter()
            .map(|t| (Bounds::of(*t), *t))
            .filter(|(bounds, _)| bounds.meets(other))
            .collect();
        near.sort_by(|x, y| x.0.low[0].total_cmp(&y.0.low[0]));
        near
    };
    let (a, b) = (near(a, &of_b), near(b, &of_a));
    a.iter().any(|(bounds, t)| {
        b.iter()
            .take_while(|(other, _)| other.low[0] <= bounds.high[0])
            .any(|(other, u)| bounds.meets(other) && crossing(t, u))
    })
}

/// What a drag must not run into.
pub struct Collisions {
    solids: Vec<Solid>,
    /// Where every copy was when the drag started.
    start: BTreeMap<Vec<ComponentId>, Pose>,
    /// Pairs that already overlapped then; they are left alone.
    ignored: BTreeSet<(usize, usize)>,
    /// Half the smallest size of any copy: the longest safe step.
    step: f64,
}

/// Where a guarded movement ended.
pub struct Guarded {
    /// Where everything is.
    pub motion: Motion,
    /// The two copies that met, if the movement was stopped.
    pub stopped: Option<[Vec<ComponentId>; 2]>,
}

impl Collisions {
    /// Takes the copies and their bodies (in part coordinates) as they are when a drag starts
    /// at `start`.
    pub fn new<'a>(
        copies: impl IntoIterator<Item = (Vec<ComponentId>, &'a [DisplayBody])>,
        start: &BTreeMap<Vec<ComponentId>, Pose>,
    ) -> Collisions {
        let mut step = f64::INFINITY;
        let solids: Vec<Solid> = copies
            .into_iter()
            .map(|(path, bodies)| {
                let mut mesh: Vec<Triangle> = Vec::new();
                let mut flat = Vec::new();
                for body in bodies {
                    let points = &body.mesh.positions;
                    let faces = &body.mesh.triangle_face;
                    for (i, t) in body.mesh.triangles.iter().enumerate() {
                        let [Some(a), Some(b), Some(c)] = t.map(|p| points.get(p as usize)) else {
                            continue;
                        };
                        mesh.push([*a, *b, *c]);
                        flat.push(
                            faces
                                .get(i)
                                .and_then(|f| body.faces.get(f.0 as usize))
                                .is_some_and(|f| {
                                    matches!(
                                        f.shape,
                                        Shape::Face {
                                            surface: Surface::Plane { .. },
                                            ..
                                        }
                                    )
                                }),
                        );
                    }
                }
                let bounds = Bounds::of(mesh.iter().flatten().copied());
                for i in 0..3 {
                    let size = bounds.high[i] - bounds.low[i];
                    if size > SLACK {
                        step = step.min(size / 2.0);
                    }
                }
                Solid::new(path, mesh, &flat)
            })
            .collect();
        let mut out = Collisions {
            solids,
            start: start.clone(),
            ignored: BTreeSet::new(),
            step: if step.is_finite() { step } else { 1.0 },
        };
        for i in 0..out.solids.len() {
            for j in i + 1..out.solids.len() {
                if out.pair(i, j, start, Tier::Loose) {
                    out.ignored.insert((i, j));
                }
            }
        }
        out
    }

    fn pair(
        &self,
        i: usize,
        j: usize,
        poses: &BTreeMap<Vec<ComponentId>, Pose>,
        tier: Tier,
    ) -> bool {
        let (a, b) = (&self.solids[i], &self.solids[j]);
        let (of_a, of_b) = match tier {
            Tier::Gap => (&a.grown[0], &b.grown[1]),
            Tier::Exact => (&a.mesh, &b.tight),
            Tier::Loose => (&a.mesh, &b.loose),
        };
        match (poses.get(&a.path), poses.get(&b.path)) {
            (Some(at_a), Some(at_b)) => overlap(&placed(of_a, at_a), &placed(of_b, at_b)),
            _ => false,
        }
    }

    /// Two copies that have met at `poses`, coming from `entry`. Only copies that have moved
    /// against each other since the drag started are compared; `tiers` keeps how near each
    /// pair may come in this movement.
    fn met(
        &self,
        entry: &BTreeMap<Vec<ComponentId>, Pose>,
        poses: &BTreeMap<Vec<ComponentId>, Pose>,
        tiers: &mut BTreeMap<(usize, usize), Tier>,
    ) -> Option<[Vec<ComponentId>; 2]> {
        let relative = |of: &BTreeMap<Vec<ComponentId>, Pose>, i: usize, j: usize| {
            let a = of.get(&self.solids[i].path)?;
            Some(a.relative(of.get(&self.solids[j].path)?))
        };
        let same = |a: &Pose, b: &Pose| {
            let near = |x: &[f64], y: &[f64]| x.iter().zip(y).all(|(x, y)| (x - y).abs() < 1e-7);
            near(&a.position, &b.position) && near(&a.rotation, &b.rotation)
        };
        for i in 0..self.solids.len() {
            for j in i + 1..self.solids.len() {
                if self.ignored.contains(&(i, j)) {
                    continue;
                }
                let moved = match (relative(&self.start, i, j), relative(poses, i, j)) {
                    (Some(then), Some(now)) => !same(&then, &now),
                    _ => false,
                };
                if !moved {
                    continue;
                }
                let tier = *tiers.entry((i, j)).or_insert_with(|| {
                    [Tier::Gap, Tier::Exact]
                        .into_iter()
                        .find(|tier| !self.pair(i, j, entry, *tier))
                        .unwrap_or(Tier::Loose)
                });
                if self.pair(i, j, poses, tier) {
                    return Some([self.solids[i].path.clone(), self.solids[j].path.clone()]);
                }
            }
        }
        None
    }

    /// The size of the copy at `path`: how far a point of it can be from where it is held.
    pub fn size(&self, path: &[ComponentId]) -> f64 {
        let found = self.solids.iter().find(|s| s.path == path);
        found.map_or(0.0, |s| {
            let bounds = Bounds::of(s.mesh.iter().flatten().copied());
            norm(sub(bounds.high, bounds.low)).max(0.0)
        })
    }

    /// Moves `mechanism` through a movement `length` mm long, stopping at the first contact.
    /// `go(mechanism, from, to)` takes it from the fraction `from` of the movement to `to`.
    pub fn guard(
        &self,
        mechanism: &mut Mechanism,
        length: f64,
        mut go: impl FnMut(&mut Mechanism, f64, f64) -> Motion,
    ) -> Guarded {
        let steps = ((length / self.step).ceil() as usize).clamp(1, STEPS);
        let mut motion = mechanism.motion();
        let entry = motion.copies.clone();
        let mut tiers = BTreeMap::new();
        let mut done = 0.0;
        for n in 1..=steps {
            let next = n as f64 / steps as f64;
            let held = mechanism.held();
            let tried = go(mechanism, done, next);
            let Some(mut pair) = self.met(&entry, &tried.copies, &mut tiers) else {
                (motion, done) = (tried, next);
                continue;
            };
            // Somewhere between `done` and `next`: halve until the contact is found.
            let (mut free, mut hit) = (done, next);
            let mut good = held;
            for _ in 0..HALVINGS {
                let mid = (free + hit) / 2.0;
                mechanism.restore(&good);
                let tried = go(mechanism, free, mid);
                match self.met(&entry, &tried.copies, &mut tiers) {
                    Some(met) => (hit, pair) = (mid, met),
                    None => {
                        (free, motion) = (mid, tried);
                        good = mechanism.held();
                    }
                }
            }
            mechanism.restore(&good);
            return Guarded {
                motion,
                stopped: Some(pair),
            };
        }
        Guarded {
            motion,
            stopped: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The twelve triangles of a box, faces outward.
    fn cuboid(low: P3, high: P3) -> Vec<Triangle> {
        let p = |i: usize| -> P3 {
            std::array::from_fn(|k| if i >> k & 1 == 1 { high[k] } else { low[k] })
        };
        [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ]
        .iter()
        .flat_map(|[a, b, c, d]| [[p(*a), p(*b), p(*c)], [p(*a), p(*c), p(*d)]])
        .collect()
    }

    fn meet(a: &[Triangle], b: &[Triangle], tier: Tier) -> bool {
        let solid = |mesh: &[Triangle]| Solid::new(Vec::new(), mesh.to_vec(), &[true; 12]);
        let (a, b) = (solid(a), solid(b));
        match tier {
            Tier::Gap => overlap(&a.grown[0], &b.grown[1]),
            Tier::Exact => overlap(&a.mesh, &b.tight),
            Tier::Loose => overlap(&a.mesh, &b.loose),
        }
    }

    #[test]
    fn boxes_collide_by_how_near_they_may_come() {
        let a = cuboid([0.0; 3], [10.0; 3]);
        let at = |x: f64, y: f64| cuboid([x, y, 0.0], [x + 10.0, y + 10.0, 10.0]);
        for tier in [Tier::Gap, Tier::Exact, Tier::Loose] {
            assert!(!meet(&a, &at(12.0, 0.0), tier), "apart: {tier:?}");
            assert!(
                meet(&a, &at(9.0, 0.0), tier),
                "flush sides, 1 mm in: {tier:?}"
            );
            assert!(meet(&a, &at(5.0, 5.0), tier), "a corner in: {tier:?}");
        }
        for y in [0.0, 4.0] {
            assert!(meet(&a, &at(10.0, y), Tier::Gap), "touching is too near");
            assert!(!meet(&a, &at(10.0, y), Tier::Exact), "but not overlapping");
            assert!(!meet(&a, &at(10.003, y), Tier::Gap), "3 um off is clear");
            assert!(meet(&a, &at(9.999, y), Tier::Exact), "1 um in is not");
        }
    }
}
