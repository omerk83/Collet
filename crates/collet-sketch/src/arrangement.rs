//! The planar arrangement of a sketch's curves: curves split where they cross or touch, and
//! the closed cycles that bound its faces.
//!
//! Everything is exact geometry on lines and circles (no polygons): intersections are solved
//! in closed form, faces are traced by turning at every node to the next curve clockwise (with
//! ties between curves that leave a node in the same direction broken by curvature), and
//! point-in-face tests cast a ray against the true curves.
//!
//! The order of work follows the order of the entities and nothing else, so the result is the
//! same on every run.

use std::cmp::Ordering;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::entity::P2;
use crate::freeform::Free;

/// Two tangent directions closer than this (radians) count as the same; curvature decides.
const SAME_ANGLE: f64 = 1e-9;

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn polar(center: P2, radius: f64, angle: f64) -> P2 {
    [
        center[0] + radius * angle.cos(),
        center[1] + radius * angle.sin(),
    ]
}

fn angle_of(center: P2, p: P2) -> f64 {
    (p[1] - center[1]).atan2(p[0] - center[0])
}

/// A curve of the sketch, with a parameter along it: `t` in 0..1 for a line, the angle
/// turned counter-clockwise from `start` for an arc (0..`sweep`) or circle (0..TAU).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Curve<'a> {
    Line {
        from: P2,
        to: P2,
    },
    Round {
        center: P2,
        radius: f64,
        start: f64,
        sweep: f64,
        /// The stored ends (an arc); a circle has none.
        ends: Option<(P2, P2)>,
    },
    /// An ellipse or a spline. It is never split.
    Free(&'a Free),
}

impl<'a> Curve<'a> {
    pub fn arc(center: P2, from: P2, to: P2) -> Curve<'a> {
        let start = angle_of(center, from);
        let sweep = (angle_of(center, to) - start).rem_euclid(TAU);
        Curve::Round {
            center,
            radius: dist(center, from),
            start,
            sweep: if sweep == 0.0 { TAU } else { sweep },
            ends: Some((from, to)),
        }
    }

    pub fn circle(center: P2, radius: f64) -> Curve<'a> {
        Curve::Round {
            center,
            radius,
            start: 0.0,
            sweep: TAU,
            ends: None,
        }
    }

    fn closed(&self) -> bool {
        match self {
            Curve::Round { ends, .. } => ends.is_none(),
            Curve::Free(free) => free.ends.is_none(),
            Curve::Line { .. } => false,
        }
    }

    /// A parameter step that moves about `tolerance` millimetres.
    fn param_tolerance(&self, tolerance: f64) -> f64 {
        match *self {
            Curve::Line { from, to } => tolerance / dist(from, to),
            Curve::Round { radius, .. } => tolerance / radius,
            Curve::Free(_) => 0.0,
        }
    }

    /// The parameter of a point on (or within `tolerance` of) the curve, if it lies within
    /// the curve's extent.
    fn param_of(&self, p: P2, tolerance: f64) -> Option<f64> {
        let slack = self.param_tolerance(tolerance);
        match *self {
            Curve::Free(_) => None,
            Curve::Line { from, to } => {
                let d = sub(to, from);
                let t =
                    (sub(p, from)[0] * d[0] + sub(p, from)[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]);
                (-slack..=1.0 + slack)
                    .contains(&t)
                    .then(|| t.clamp(0.0, 1.0))
            }
            Curve::Round {
                center,
                start,
                sweep,
                ends,
                ..
            } => {
                let u = (angle_of(center, p) - start).rem_euclid(TAU);
                if ends.is_none() {
                    return Some(u);
                }
                if u <= sweep + slack {
                    Some(u.min(sweep))
                } else if u >= TAU - slack {
                    Some(0.0)
                } else {
                    None
                }
            }
        }
    }

    /// The circle the curve lies on, if it is round.
    fn circle_of(&self) -> Option<(P2, f64)> {
        match *self {
            Curve::Round { center, radius, .. } => Some((center, radius)),
            Curve::Line { .. } | Curve::Free(_) => None,
        }
    }
}

/// Points where two curves meet, with the parameter on each.
fn meet(a: &Curve, b: &Curve, tolerance: f64) -> Vec<(f64, f64, P2)> {
    let mut points: Vec<P2> = Vec::new();
    match (a, b) {
        // Free curves join others end to end only (checked before the arrangement).
        (Curve::Free(_), _) | (_, Curve::Free(_)) => {}
        (Curve::Line { from: p, to: q }, Curve::Line { from: r, to: s }) => {
            let (d1, d2) = (sub(*q, *p), sub(*s, *r));
            let denom = cross(d1, d2);
            let scale = d1[0].hypot(d1[1]) * d2[0].hypot(d2[1]);
            // Parallel lines meet only end to end (overlapping lines are not split).
            if denom.abs() > 1e-12 * scale {
                let t = cross(sub(*r, *p), d2) / denom;
                points.push([p[0] + t * d1[0], p[1] + t * d1[1]]);
            }
        }
        (Curve::Line { from, to }, round) | (round, Curve::Line { from, to }) => {
            let (center, radius) = round.circle_of().expect("round");
            let d = sub(*to, *from);
            let len = d[0].hypot(d[1]);
            let u = [d[0] / len, d[1] / len];
            let w = sub(center, *from);
            let foot = w[0] * u[0] + w[1] * u[1];
            let h = cross(u, w);
            if h.abs() <= radius + tolerance {
                let half = (radius * radius - h * h).max(0.0).sqrt();
                if half <= tolerance / 2.0 {
                    points.push([from[0] + foot * u[0], from[1] + foot * u[1]]);
                } else {
                    for along in [foot - half, foot + half] {
                        points.push([from[0] + along * u[0], from[1] + along * u[1]]);
                    }
                }
            }
        }
        (a, b) => {
            let ((c1, r1), (c2, r2)) =
                (a.circle_of().expect("round"), b.circle_of().expect("round"));
            let d = dist(c1, c2);
            if d > tolerance && d <= r1 + r2 + tolerance && d >= (r1 - r2).abs() - tolerance {
                let along = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
                let half = (r1 * r1 - along * along).max(0.0).sqrt();
                let u = [(c2[0] - c1[0]) / d, (c2[1] - c1[1]) / d];
                let base = [c1[0] + along * u[0], c1[1] + along * u[1]];
                if half <= tolerance / 2.0 {
                    points.push(base);
                } else {
                    points.push([base[0] - half * u[1], base[1] + half * u[0]]);
                    points.push([base[0] + half * u[1], base[1] - half * u[0]]);
                }
            }
        }
    }
    points
        .into_iter()
        .filter_map(|p| Some((a.param_of(p, tolerance)?, b.param_of(p, tolerance)?, p)))
        .collect()
}

/// A piece of one curve between two nodes of the arrangement.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Piece<'a> {
    /// Index of the curve.
    pub curve: usize,
    /// Position along the curve, and how many pieces the curve has.
    pub index: usize,
    pub count: usize,
    pub closed: bool,
    /// Parameters at the ends; for a round piece absolute angles, `a1 > a0`.
    pub u0: f64,
    pub u1: f64,
    pub from: P2,
    pub to: P2,
    pub nodes: [usize; 2],
    /// Centre and radius of a round piece.
    pub round: Option<(P2, f64)>,
    /// The ellipse or spline this piece is the whole of.
    pub free: Option<&'a Free>,
}

/// A piece run one way: `2 * piece` forward (as drawn), `2 * piece + 1` backward.
pub(crate) type Half = usize;

impl Piece<'_> {
    pub fn ends(&self, forward: bool) -> (P2, P2) {
        if forward {
            (self.from, self.to)
        } else {
            (self.to, self.from)
        }
    }

    /// The direction it leaves its start in (radians, 0..TAU) and how it bends (signed
    /// curvature, positive to the left).
    fn leaves(&self, forward: bool) -> (f64, f64) {
        let (angle, bend) = match (self.round, forward) {
            _ if self.free.is_some() => self.free.expect("checked").leaves(forward),
            (None, _) => {
                let (a, b) = self.ends(forward);
                ((b[1] - a[1]).atan2(b[0] - a[0]), 0.0)
            }
            (Some((_, r)), true) => (self.u0 + FRAC_PI_2, 1.0 / r),
            (Some((_, r)), false) => (self.u1 - FRAC_PI_2, -1.0 / r),
        };
        let angle = angle.rem_euclid(TAU);
        (if angle > TAU - SAME_ANGLE { 0.0 } else { angle }, bend)
    }

    /// Twice the signed area this piece adds to a closed loop it is run along.
    pub fn area2(&self, forward: bool) -> f64 {
        let (a, b) = self.ends(forward);
        let chord = cross(a, b);
        if let Some(free) = self.free {
            return if forward { free.area2 } else { -free.area2 };
        }
        match self.round {
            None => chord,
            Some((_, r)) => {
                let phi = if forward {
                    self.u1 - self.u0
                } else {
                    self.u0 - self.u1
                };
                chord + r * r * (phi - phi.sin())
            }
        }
    }

    /// A point inside the piece.
    pub fn middle(&self) -> P2 {
        if let Some(free) = self.free {
            return free.samples[free.samples.len() / 2 - 1];
        }
        match self.round {
            None => [
                (self.from[0] + self.to[0]) / 2.0,
                (self.from[1] + self.to[1]) / 2.0,
            ],
            Some((c, r)) => polar(c, r, (self.u0 + self.u1) / 2.0),
        }
    }

    /// How many times a ray from `p` towards +x crosses the piece (half-open in y, so that a
    /// ray through a joint counts once).
    pub fn crossings(&self, p: P2) -> usize {
        let line = |a: P2, b: P2, x_at: &dyn Fn() -> f64| -> usize {
            usize::from((a[1] > p[1]) != (b[1] > p[1]) && x_at() > p[0])
        };
        if let Some(free) = self.free {
            return free
                .samples
                .windows(2)
                .map(|w| {
                    let (a, b) = (w[0], w[1]);
                    line(a, b, &|| {
                        a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                    })
                })
                .sum();
        }
        match self.round {
            None => line(self.from, self.to, &|| {
                let (a, b) = (self.from, self.to);
                a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
            }),
            Some((c, r)) => {
                // Split where y turns (at a quarter and three quarters of a turn), so that each
                // part is monotone in y and crosses a horizontal line at most once.
                let mut cuts = vec![(self.u0, self.from)];
                let first = (self.u0 / PI - 0.5).floor() as i64 + 1;
                let mut k = first;
                loop {
                    let a = PI * (k as f64 + 0.5);
                    if a >= self.u1 {
                        break;
                    }
                    if a > self.u0 {
                        cuts.push((a, [c[0], c[1] + r * a.sin().signum()]));
                    }
                    k += 1;
                }
                cuts.push((self.u1, self.to));
                cuts.windows(2)
                    .map(|w| {
                        let ((a0, s), (a1, e)) = (w[0], w[1]);
                        let right = ((a0 + a1) / 2.0).cos() > 0.0;
                        line(s, e, &|| {
                            let dy = p[1] - c[1];
                            let dx = (r * r - dy * dy).max(0.0).sqrt();
                            if right { c[0] + dx } else { c[0] - dx }
                        })
                    })
                    .sum()
            }
        }
    }
}

/// The arrangement after splitting and pruning.
pub(crate) struct Arrangement<'a> {
    pub pieces: Vec<Piece<'a>>,
    /// The closed cycles of half pieces. Counter-clockwise ones (positive area) bound a face
    /// on their left; each connected part of the drawing also has one clockwise cycle, its
    /// outline seen from outside.
    pub cycles: Vec<Vec<Half>>,
    /// The connected part each cycle belongs to.
    pub part: Vec<usize>,
    /// The first free end, in entity order, before pruning (curve index and point).
    pub free_end: Option<(usize, P2)>,
}

/// Splits `curves` at every point where two of them meet, removes the pieces that hang free,
/// and traces the cycles. Points closer than `tolerance` are one node.
pub(crate) fn arrange<'a>(curves: &[Curve<'a>], tolerance: f64) -> Arrangement<'a> {
    let mut nodes: Vec<P2> = Vec::new();
    let mut node = |p: P2| match nodes.iter().position(|n| dist(*n, p) <= tolerance) {
        Some(i) => i,
        None => {
            nodes.push(p);
            nodes.len() - 1
        }
    };
    let end_nodes: Vec<Option<[usize; 2]>> = curves
        .iter()
        .map(|c| match *c {
            Curve::Line { from, to }
            | Curve::Round {
                ends: Some((from, to)),
                ..
            } => Some([node(from), node(to)]),
            Curve::Free(free) => free.ends.map(|(from, to)| [node(from), node(to)]),
            Curve::Round { ends: None, .. } => None,
        })
        .collect();
    let mut splits: Vec<Vec<(f64, usize)>> = vec![Vec::new(); curves.len()];
    for i in 0..curves.len() {
        for j in i + 1..curves.len() {
            for (ui, uj, p) in meet(&curves[i], &curves[j], tolerance) {
                let n = node(p);
                for (c, u) in [(i, ui), (j, uj)] {
                    if !end_nodes[c].is_some_and(|ends| ends.contains(&n)) {
                        splits[c].push((u, n));
                    }
                }
            }
        }
    }
    // A circle that meets nothing still needs one node to start and end at.
    for (c, curve) in curves.iter().enumerate() {
        if !curve.closed() || !splits[c].is_empty() {
            continue;
        }
        match *curve {
            Curve::Round { center, radius, .. } => {
                splits[c].push((0.0, node(polar(center, radius, 0.0))));
            }
            Curve::Free(free) => splits[c].push((0.0, node(free.samples[0]))),
            Curve::Line { .. } => {}
        }
    }

    let mut pieces: Vec<Piece> = Vec::new();
    for (c, curve) in curves.iter().enumerate() {
        let list = &mut splits[c];
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        list.dedup_by_key(|s| s.1);
        if curve.closed() && list.len() > 1 && list[0].1 == list[list.len() - 1].1 {
            list.pop();
        }
        // (parameter, node, point) along the curve, ends included.
        let mut stops: Vec<(f64, usize, P2)> = Vec::new();
        match (*curve, end_nodes[c]) {
            (Curve::Free(free), Some([a, b])) => {
                let (from, to) = free.ends.expect("an open curve");
                stops.push((0.0, a, from));
                stops.push((1.0, b, to));
            }
            (Curve::Line { from, to }, Some([a, b])) => {
                stops.push((0.0, a, from));
                stops.extend(list.iter().map(|(u, n)| (*u, *n, nodes[*n])));
                stops.push((1.0, b, to));
            }
            (
                Curve::Round {
                    sweep,
                    ends: Some((from, to)),
                    ..
                },
                Some([a, b]),
            ) => {
                stops.push((0.0, a, from));
                stops.extend(list.iter().map(|(u, n)| (*u, *n, nodes[*n])));
                stops.push((sweep, b, to));
            }
            _ => {
                stops.extend(list.iter().map(|(u, n)| (*u, *n, nodes[*n])));
                let (u, n, p) = stops[0];
                stops.push((u + TAU, n, p));
            }
        }
        let count = stops.len() - 1;
        let (round, start) = match *curve {
            Curve::Round {
                center,
                radius,
                start,
                ..
            } => (Some((center, radius)), start),
            Curve::Line { .. } | Curve::Free(_) => (None, 0.0),
        };
        let free = match *curve {
            Curve::Free(free) => Some(free),
            _ => None,
        };
        for (k, w) in stops.windows(2).enumerate() {
            let ((u0, n0, p0), (u1, n1, p1)) = (w[0], w[1]);
            pieces.push(Piece {
                curve: c,
                index: k,
                count,
                closed: curve.closed(),
                u0: u0 + start,
                u1: u1 + start,
                from: p0,
                to: p1,
                nodes: [n0, n1],
                round,
                free,
            });
        }
    }

    // The first free end in node order, for the error when nothing closes.
    let degree = |pieces: &[Piece], alive: &[bool]| {
        let mut degree = vec![0usize; nodes.len()];
        for (p, piece) in pieces.iter().enumerate() {
            if alive[p] {
                degree[piece.nodes[0]] += 1;
                degree[piece.nodes[1]] += 1;
            }
        }
        degree
    };
    let mut alive = vec![true; pieces.len()];
    let free_end = {
        let d = degree(&pieces, &alive);
        (0..nodes.len()).find(|n| d[*n] == 1).and_then(|n| {
            pieces
                .iter()
                .find(|p| p.nodes.contains(&n))
                .map(|p| (p.curve, nodes[n]))
        })
    };

    loop {
        // Prune pieces that hang free, then trace; a piece run both ways by one cycle is a
        // bridge between two outlines and is removed too.
        loop {
            let d = degree(&pieces, &alive);
            let mut changed = false;
            for (p, piece) in pieces.iter().enumerate() {
                if alive[p] && (d[piece.nodes[0]] == 1 || d[piece.nodes[1]] == 1) {
                    alive[p] = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let cycles = trace(&nodes, &pieces, &alive);
        let mut on_cycle = vec![usize::MAX; 2 * pieces.len()];
        for (i, cycle) in cycles.iter().enumerate() {
            for h in cycle {
                on_cycle[*h] = i;
            }
        }
        let mut bridge = false;
        for p in 0..pieces.len() {
            if alive[p] && on_cycle[2 * p] == on_cycle[2 * p + 1] {
                alive[p] = false;
                bridge = true;
            }
        }
        if bridge {
            continue;
        }
        // Connected parts: union of the nodes each piece joins.
        let mut parent: Vec<usize> = (0..nodes.len()).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        for (p, piece) in pieces.iter().enumerate() {
            if alive[p] {
                let (a, b) = (
                    root(&mut parent, piece.nodes[0]),
                    root(&mut parent, piece.nodes[1]),
                );
                parent[a.max(b)] = a.min(b);
            }
        }
        let part = cycles
            .iter()
            .map(|cycle| root(&mut parent, pieces[cycle[0] / 2].nodes[0]))
            .collect();
        return Arrangement {
            pieces,
            cycles,
            part,
            free_end,
        };
    }
}

/// Traces every cycle: from each half piece, at the node it arrives at, turn onto the next
/// piece clockwise from the way back. Faces then lie to the left of their cycles.
fn trace(nodes: &[P2], pieces: &[Piece<'_>], alive: &[bool]) -> Vec<Vec<Half>> {
    let start = |h: Half| pieces[h / 2].nodes[h % 2];
    let end = |h: Half| pieces[h / 2].nodes[1 - h % 2];
    let mut out: Vec<Vec<Half>> = vec![Vec::new(); nodes.len()];
    for (p, _) in pieces.iter().enumerate().filter(|(p, _)| alive[*p]) {
        out[start(2 * p)].push(2 * p);
        out[start(2 * p + 1)].push(2 * p + 1);
    }
    let compare = |a: &Half, b: &Half| {
        let (ta, ka) = pieces[a / 2].leaves(a.is_multiple_of(2));
        let (tb, kb) = pieces[b / 2].leaves(b.is_multiple_of(2));
        if (ta - tb).abs() > SAME_ANGLE {
            ta.total_cmp(&tb)
        } else {
            match ka.total_cmp(&kb) {
                Ordering::Equal => a.cmp(b),
                other => other,
            }
        }
    };
    let mut position = vec![0usize; 2 * pieces.len()];
    for list in &mut out {
        list.sort_by(compare);
        for (i, h) in list.iter().enumerate() {
            position[*h] = i;
        }
    }
    let next = |h: Half| {
        let twin = h ^ 1;
        let list = &out[end(h)];
        list[(position[twin] + list.len() - 1) % list.len()]
    };
    let mut seen = vec![false; 2 * pieces.len()];
    let mut cycles = Vec::new();
    for first in 0..2 * pieces.len() {
        if seen[first] || !alive[first / 2] {
            continue;
        }
        let mut cycle = Vec::new();
        let mut h = first;
        while !seen[h] {
            seen[h] = true;
            cycle.push(h);
            h = next(h);
        }
        cycles.push(cycle);
    }
    cycles
}

/// Twice the signed area of a cycle.
pub(crate) fn cycle_area2(pieces: &[Piece], cycle: &[Half]) -> f64 {
    cycle.iter().map(|h| pieces[h / 2].area2(h % 2 == 0)).sum()
}

/// True if `p` is inside the closed cycle (by the even-odd rule).
pub(crate) fn cycle_contains(pieces: &[Piece], cycle: &[Half], p: P2) -> bool {
    cycle
        .iter()
        .map(|h| pieces[h / 2].crossings(p))
        .sum::<usize>()
        % 2
        == 1
}
