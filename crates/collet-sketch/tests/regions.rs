//! Regions of sketches whose curves cross, checked against closed forms, and the first
//! version's regions for sketches whose curves do not cross.

mod legacy;

use std::collections::BTreeSet;
use std::f64::consts::PI;

use collet_core::EntityId;
use collet_sketch::{Entity, Geom, P2, Path, Region, regions};
use proptest::prelude::*;

fn id(text: &str) -> EntityId {
    EntityId::parse(text).expect("valid id")
}

fn line(name: &str, from: P2, to: P2) -> Entity {
    Entity {
        id: id(name),
        geom: Geom::Line { from, to },
        construction: false,
        reference: None,
        follows: None,
    }
}

fn circle(name: &str, center: P2, radius: f64) -> Entity {
    Entity {
        id: id(name),
        geom: Geom::Circle { center, radius },
        construction: false,
        reference: None,
        follows: None,
    }
}

fn arc(name: &str, center: P2, from: P2, to: P2) -> Entity {
    Entity {
        id: id(name),
        geom: Geom::Arc { center, from, to },
        construction: false,
        reference: None,
        follows: None,
    }
}

fn rectangle(prefix: &str, x: f64, y: f64, w: f64, h: f64) -> Vec<Entity> {
    let p = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    (0..4)
        .map(|i| line(&format!("e_{prefix}{}", i + 1), p[i], p[(i + 1) % 4]))
        .collect()
}

fn outer(region: &Region) -> BTreeSet<String> {
    region
        .outer
        .segments
        .iter()
        .map(|s| s.entity.to_string())
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9 * (1.0 + b.abs())
}

/// The area of the cap a line at distance `d` from the centre cuts off a circle of radius `r`.
fn cap(r: f64, d: f64) -> f64 {
    r * r * (d / r).acos() - d * (r * r - d * d).sqrt()
}

/// Each segment starts where the one before it ended, all the way round.
fn closes(region: &Region) -> bool {
    let ends = |p: &Path| match p.clone() {
        Path::Line { from, to } | Path::Arc { from, to, .. } => Some((from, to)),
        Path::Circle { .. } | Path::Ellipse { .. } | Path::Spline { .. } => None,
    };
    [&region.outer].into_iter().chain(&region.holes).all(|lp| {
        let segments = &lp.segments;
        segments.len() == 1 && ends(&segments[0].path).is_none()
            || segments
                .iter()
                .zip(segments.iter().cycle().skip(1))
                .all(|(a, b)| match (ends(&a.path), ends(&b.path)) {
                    (Some((_, to)), Some((from, _))) => {
                        (to[0] - from[0]).hypot(to[1] - from[1]) < 1e-9
                    }
                    _ => false,
                })
    })
}

#[test]
fn two_crossing_rectangles_give_three_regions() {
    let mut entities = rectangle("a", 0.0, 0.0, 20.0, 10.0);
    entities.extend(rectangle("b", 10.0, 5.0, 20.0, 10.0));
    let found = regions(&entities, 1e-9).expect("closed");
    assert_eq!(found.len(), 3);
    let areas: Vec<f64> = found.iter().map(Region::area).collect();
    // A less B, the overlap, B less A; together the union, 200 + 200 - 50.
    assert!(
        near(areas[0], 150.0) && near(areas[1], 50.0) && near(areas[2], 150.0),
        "{areas:?}"
    );
    assert!(near(areas.iter().sum(), 350.0));
    assert_eq!(
        outer(&found[0]),
        set(&["e_a1", "e_a2", "e_a3", "e_a4", "e_b1", "e_b4"])
    );
    assert_eq!(outer(&found[1]), set(&["e_a2", "e_a3", "e_b1", "e_b4"]));
    assert_eq!(
        outer(&found[2]),
        set(&["e_a2", "e_a3", "e_b1", "e_b2", "e_b3", "e_b4"])
    );
    assert!(
        found
            .iter()
            .all(|r| r.depth == 0 && r.holes.is_empty() && closes(r))
    );
    // The overlap runs counter-clockwise.
    assert!(found[1].outer.area() > 0.0);
}

#[test]
fn a_circle_through_a_rectangle_edge() {
    // Centre 3 mm inside the right edge, radius 5: the edge cuts a cap off the circle.
    let mut entities = rectangle("a", 0.0, 0.0, 40.0, 20.0);
    entities.push(circle("e_c1", [37.0, 10.0], 5.0));
    let found = regions(&entities, 1e-9).expect("closed");
    assert_eq!(found.len(), 3);
    let disc = PI * 25.0;
    let outside = cap(5.0, 3.0);
    let by_outer = |names: &[&str]| {
        found
            .iter()
            .find(|r| outer(r) == set(names))
            .unwrap_or_else(|| panic!("no region bounded by {names:?}"))
            .area()
    };
    assert!(near(
        by_outer(&["e_a1", "e_a2", "e_a3", "e_a4", "e_c1"]),
        800.0 - (disc - outside)
    ));
    // The cap outside the rectangle and the part of the disc inside it are both bounded by
    // the circle and the edge (pieces of them): the same set of ids, told apart here by area.
    let both: Vec<f64> = found
        .iter()
        .filter(|r| outer(r) == set(&["e_a2", "e_c1"]))
        .map(Region::area)
        .collect();
    assert_eq!(both.len(), 2);
    assert!(both.iter().any(|a| near(*a, disc - outside)));
    assert!(both.iter().any(|a| near(*a, outside)));
    assert!(found.iter().all(closes));
}

#[test]
fn two_circles_crossing_make_a_lens() {
    let entities = vec![
        circle("e_c1", [0.0, 0.0], 5.0),
        circle("e_c2", [6.0, 0.0], 5.0),
    ];
    let found = regions(&entities, 1e-9).expect("closed");
    assert_eq!(found.len(), 3);
    let lens = 2.0 * cap(5.0, 3.0);
    let areas: Vec<f64> = found.iter().map(Region::area).collect();
    assert!(areas.iter().any(|a| near(*a, lens)), "{areas:?}");
    assert_eq!(
        areas.iter().filter(|a| near(**a, 25.0 * PI - lens)).count(),
        2
    );
    assert!(near(areas.iter().sum(), 50.0 * PI - lens));
    assert!(found.iter().all(closes));
}

#[test]
fn a_line_across_a_circle_and_a_rectangle_splits_them() {
    // The line sticks out on both sides; the ends that stick out bound nothing.
    let entities = vec![
        circle("e_c1", [0.0, 0.0], 5.0),
        line("e_l1", [-10.0, 3.0], [10.0, 3.0]),
    ];
    let found = regions(&entities, 1e-9).expect("closed");
    assert_eq!(found.len(), 2);
    let small = cap(5.0, 3.0);
    let areas: Vec<f64> = found.iter().map(Region::area).collect();
    assert!(
        areas.iter().any(|a| near(*a, small)) && areas.iter().any(|a| near(*a, 25.0 * PI - small)),
        "{areas:?}"
    );

    // A line from edge to edge of a rectangle (ends on the edges, not crossing them).
    let mut entities = rectangle("a", 0.0, 0.0, 40.0, 20.0);
    entities.push(line("e_l1", [15.0, 0.0], [15.0, 20.0]));
    let found = regions(&entities, 1e-9).expect("closed");
    assert_eq!(found.len(), 2);
    assert!(near(found[0].area(), 300.0) && near(found[1].area(), 500.0));
    assert_eq!(outer(&found[0]), set(&["e_a1", "e_a3", "e_a4", "e_l1"]));
    assert_eq!(outer(&found[1]), set(&["e_a1", "e_a2", "e_a3", "e_l1"]));
}

#[test]
fn an_arc_and_a_line_crossing() {
    // A half disc (an arc closed by its diameter) crossed by a vertical line.
    let entities = vec![
        arc("e_r1", [0.0, 0.0], [5.0, 0.0], [-5.0, 0.0]),
        line("e_r2", [-5.0, 0.0], [5.0, 0.0]),
        line("e_l1", [3.0, -2.0], [3.0, 8.0]),
    ];
    let found = regions(&entities, 1e-9).expect("closed");
    assert_eq!(found.len(), 2);
    let areas: Vec<f64> = found.iter().map(Region::area).collect();
    let right = cap(5.0, 3.0) / 2.0;
    // Listed by where they meet the arc: the right part holds its start.
    assert!(
        near(areas[0], right) && near(areas[1], 12.5 * PI - right),
        "{areas:?}"
    );
    assert!(found.iter().all(closes));
}

#[test]
fn the_order_entities_come_in_does_not_change_the_faces() {
    let mut entities = rectangle("a", 0.0, 0.0, 20.0, 10.0);
    entities.extend(rectangle("b", 10.0, 5.0, 20.0, 10.0));
    entities.push(circle("e_c1", [20.0, 10.0], 3.0));
    let faces = |list: &[Entity]| {
        let mut out: Vec<(BTreeSet<String>, i64)> = regions(list, 1e-9)
            .expect("closed")
            .iter()
            .map(|r| (outer(r), (r.area() * 1e6).round() as i64))
            .collect();
        out.sort();
        out
    };
    let before = faces(&entities);
    entities.reverse();
    for e in &mut entities {
        if let Geom::Line { from, to } = e.geom {
            e.geom = Geom::Line { from: to, to: from };
        }
    }
    assert_eq!(faces(&entities), before);
}

/// A small deterministic generator for the property tests.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Outlines that do not cross: shapes nested in cells of a grid inside one another, drawn in
/// random directions, from random corners, listed in random order.
fn nested(seed: u64) -> Vec<Entity> {
    let mut rng = Lcg(seed);
    let mut out = Vec::new();
    let mut count = 0;
    fn shape(
        rng: &mut Lcg,
        out: &mut Vec<Entity>,
        count: &mut usize,
        x: f64,
        y: f64,
        size: f64,
        level: usize,
    ) {
        *count += 1;
        let name = |k: usize| format!("e_n{}x{k}", *count);
        match rng.below(3) {
            0 => {
                let p = [[x, y], [x + size, y], [x + size, y + size], [x, y + size]];
                let first = rng.below(4) as usize;
                for k in 0..4 {
                    let (a, b) = (p[(first + k) % 4], p[(first + k + 1) % 4]);
                    let (a, b) = if rng.below(2) == 0 { (a, b) } else { (b, a) };
                    out.push(line(&name(k), a, b));
                }
            }
            1 => out.push(circle(
                &name(0),
                [x + size / 2.0, y + size / 2.0],
                size / 2.0,
            )),
            _ => {
                // A slot: two lines and two half circles.
                let (r, cy) = (size / 4.0, y + size / 2.0);
                let (x0, x1) = (x + r, x + size - r);
                out.push(line(&name(0), [x0, cy - r], [x1, cy - r]));
                out.push(arc(&name(1), [x1, cy], [x1, cy - r], [x1, cy + r]));
                out.push(line(&name(2), [x1, cy + r], [x0, cy + r]));
                out.push(arc(&name(3), [x0, cy], [x0, cy + r], [x0, cy - r]));
            }
        }
        if level < 3 && rng.below(3) > 0 {
            // Up to four children in the middle half of the shape, which every shape contains.
            let inner = size / 2.0;
            let cell = inner / 2.0;
            for k in 0..4 {
                if rng.below(2) == 0 {
                    let cx = x + size / 4.0 + cell * (k % 2) as f64;
                    let cy = y + size / 4.0 + cell * (k / 2) as f64;
                    shape(
                        rng,
                        out,
                        count,
                        cx + cell * 0.1,
                        cy + cell * 0.1,
                        cell * 0.8,
                        level + 1,
                    );
                }
            }
        }
    }
    for k in 0..1 + rng.below(3) {
        shape(
            &mut rng,
            &mut out,
            &mut count,
            300.0 * k as f64,
            0.0,
            256.0,
            0,
        );
    }
    // Shuffle.
    for i in (1..out.len()).rev() {
        let j = rng.below(i as u64 + 1) as usize;
        out.swap(i, j);
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// For outlines that do not cross, the faces at even depth are exactly what the first
    /// version gave: the same loops, starting at the same entity, in the same order. So
    /// existing sketches keep their regions and the names swept from them.
    #[test]
    fn outlines_that_do_not_cross_keep_their_regions(seed in any::<u64>()) {
        let entities = nested(seed);
        let before = legacy::regions(&entities, 1e-9).expect("the old version closes");
        let after: Vec<Region> = regions(&entities, 1e-9)
            .expect("closes")
            .into_iter()
            .filter(|r| r.depth % 2 == 0)
            .collect();
        prop_assert_eq!(before.len(), after.len());
        for (b, a) in before.iter().zip(&after) {
            prop_assert_eq!(&b.outer, &a.outer);
            prop_assert_eq!(&b.holes, &a.holes);
        }
    }

    /// Rectangles crossing as they please: the faces split what the outlines enclose without
    /// gaps or overlaps, so their areas add up to it.
    #[test]
    fn faces_of_crossing_rectangles_add_up_to_the_union(seed in any::<u64>()) {
        let mut rng = Lcg(seed);
        let mut entities = Vec::new();
        let mut boxes = Vec::new();
        for k in 0..2 + rng.below(4) {
            let (x, y) = (
                rng.below(10) as f64 + 0.1 * k as f64,
                rng.below(10) as f64 + 0.07 * k as f64,
            );
            let (w, h) = (1.0 + rng.below(8) as f64 + 0.5, 1.0 + rng.below(8) as f64 + 0.25);
            boxes.push([x, y, x + w, y + h]);
            entities.extend(rectangle(&format!("r{k}x"), x, y, w, h));
        }
        // Lines that overlap along a stretch are not split against each other; the offsets
        // above keep any two edges from lying on one line.
        let found = regions(&entities, 1e-9).expect("closed");
        let total: f64 = found.iter().map(Region::area).sum();
        // What the outlines enclose, on the grid of their coordinates: every cell inside a
        // rectangle, and every empty cell walled in by them (a gap between rectangles is a
        // face of the drawing too). Empty cells reach the outside through other empty cells.
        let mut xs: Vec<f64> = boxes.iter().flat_map(|b| [b[0], b[2]]).collect();
        let mut ys: Vec<f64> = boxes.iter().flat_map(|b| [b[1], b[3]]).collect();
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        let (nx, ny) = (xs.len() - 1, ys.len() - 1);
        let filled = |i: usize, j: usize| {
            let (cx, cy) = ((xs[i] + xs[i + 1]) / 2.0, (ys[j] + ys[j + 1]) / 2.0);
            boxes.iter().any(|b| b[0] < cx && cx < b[2] && b[1] < cy && cy < b[3])
        };
        let mut outside = vec![vec![false; ny]; nx];
        let mut todo: Vec<(usize, usize)> = (0..nx)
            .flat_map(|i| [(i, 0), (i, ny - 1)])
            .chain((0..ny).flat_map(|j| [(0, j), (nx - 1, j)]))
            .collect();
        while let Some((i, j)) = todo.pop() {
            if outside[i][j] || filled(i, j) {
                continue;
            }
            outside[i][j] = true;
            if i > 0 { todo.push((i - 1, j)); }
            if i + 1 < nx { todo.push((i + 1, j)); }
            if j > 0 { todo.push((i, j - 1)); }
            if j + 1 < ny { todo.push((i, j + 1)); }
        }
        let mut union = 0.0;
        for i in 0..nx {
            for j in 0..ny {
                if !outside[i][j] {
                    union += (xs[i + 1] - xs[i]) * (ys[j + 1] - ys[j]);
                }
            }
        }
        prop_assert!((total - union).abs() < 1e-6, "{} faces: {} against {}", found.len(), total, union);
        for r in &found {
            prop_assert!(r.area() > 0.0);
            prop_assert!(closes(r));
        }
    }
}
