//! Profiles: the neutral description of what gets swept.

use crate::geom::P2;

/// A caller's label for one profile segment. The kernel hands it back in the history of every
/// face swept from that segment; `collet-rebuild` maps it to a sketch entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityTag(pub u32);

/// A curve in sketch coordinates.
#[derive(Debug, Clone, PartialEq)]
pub enum Curve2 {
    /// A straight segment.
    Line {
        /// Start.
        from: P2,
        /// End.
        to: P2,
    },
    /// A circular arc from `from` to `to` about `center`.
    Arc {
        /// Start.
        from: P2,
        /// End.
        to: P2,
        /// Centre.
        center: P2,
        /// True if the arc runs counter-clockwise from `from` to `to`.
        ccw: bool,
    },
    /// A full circle. It is a closed loop on its own.
    Circle {
        /// Centre.
        center: P2,
        /// Radius.
        radius: f64,
    },
    /// A full ellipse, counter-clockwise. It is a closed loop on its own.
    Ellipse {
        /// Centre.
        center: P2,
        /// From the centre to the end of one axis.
        major: P2,
        /// The other semi-axis, at a right angle to the first.
        minor: f64,
    },
    /// A chain of cubic Bézier spans that the kernel keeps as one edge.
    Spline {
        /// The spans: each starts where the one before ended.
        spans: Vec<[P2; 4]>,
    },
}

impl Curve2 {
    /// Where the curve starts and ends. A circle starts and ends at its rightmost point.
    pub fn ends(&self) -> (P2, P2) {
        match *self {
            Curve2::Line { from, to } | Curve2::Arc { from, to, .. } => (from, to),
            Curve2::Circle { center, radius } => {
                let p = [center[0] + radius, center[1]];
                (p, p)
            }
            Curve2::Ellipse { center, major, .. } => {
                let p = [center[0] + major[0], center[1] + major[1]];
                (p, p)
            }
            Curve2::Spline { ref spans } => (
                spans.first().map_or([0.0; 2], |b| b[0]),
                spans.last().map_or([0.0; 2], |b| b[3]),
            ),
        }
    }
}

/// One tagged piece of a loop.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// The label that comes back in the history.
    pub tag: EntityTag,
    /// The geometry.
    pub curve: Curve2,
}

/// A closed chain of segments: each starts where the one before ended, and the last ends
/// where the first started.
#[derive(Debug, Clone, PartialEq)]
pub struct Loop {
    /// The segments in order.
    pub segments: Vec<Segment>,
}

impl Loop {
    /// A closed polygon through `points`, tagged `first_tag`, `first_tag + 1`, ...
    pub fn polygon(points: &[P2], first_tag: u32) -> Loop {
        let segments = (0..points.len())
            .map(|i| Segment {
                tag: EntityTag(first_tag + i as u32),
                curve: Curve2::Line {
                    from: points[i],
                    to: points[(i + 1) % points.len()],
                },
            })
            .collect();
        Loop { segments }
    }

    /// A full circle as a loop.
    pub fn circle(center: P2, radius: f64, tag: u32) -> Loop {
        Loop {
            segments: vec![Segment {
                tag: EntityTag(tag),
                curve: Curve2::Circle { center, radius },
            }],
        }
    }

    /// True if the segments connect end to start within `tolerance`, all the way round.
    pub fn is_closed(&self, tolerance: f64) -> bool {
        let n = self.segments.len();
        n > 0
            && (0..n).all(|i| {
                let end = self.segments[i].curve.ends().1;
                let start = self.segments[(i + 1) % n].curve.ends().0;
                (end[0] - start[0]).hypot(end[1] - start[1]) <= tolerance
            })
    }
}

/// The area of the polygon through `points`, positive if they run counter-clockwise.
pub fn signed_area(points: &[P2]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// Twice the signed area of the triangle `a`, `b`, `c`: positive for a left turn at `b`.
pub fn turn(a: P2, b: P2, c: P2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// True if segments `ab` and `cd` cross or touch (they share no end point by index).
fn segments_meet(a: P2, b: P2, c: P2, d: P2) -> bool {
    let (d1, d2, d3, d4) = (turn(c, d, a), turn(c, d, b), turn(a, b, c), turn(a, b, d));
    if ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) && d1 != 0.0 && d2 != 0.0 {
        return true;
    }
    let on = |p: P2, q: P2, r: P2, t: f64| {
        t.abs() < 1e-12
            && r[0] >= p[0].min(q[0]) - 1e-12
            && r[0] <= p[0].max(q[0]) + 1e-12
            && r[1] >= p[1].min(q[1]) - 1e-12
            && r[1] <= p[1].max(q[1]) + 1e-12
    };
    on(c, d, a, d1) || on(c, d, b, d2) || on(a, b, c, d3) || on(a, b, d, d4)
}

/// True if the polygon through `points` neither crosses nor touches itself.
pub fn is_simple(points: &[P2]) -> bool {
    let n = points.len();
    for i in 0..n {
        for j in (i + 1)..n {
            // Neighbouring segments share an end point by construction.
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            if segments_meet(
                points[i],
                points[(i + 1) % n],
                points[j],
                points[(j + 1) % n],
            ) {
                return false;
            }
        }
    }
    true
}

impl Loop {
    /// The corners of the loop if it is made of straight segments only.
    pub fn corners(&self) -> Option<Vec<P2>> {
        self.segments
            .iter()
            .map(|s| match s.curve {
                Curve2::Line { from, .. } => Some(from),
                _ => None,
            })
            .collect()
    }
}

/// One connected area: an outer boundary and the holes in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    /// The outer boundary.
    pub outer: Loop,
    /// The holes, each inside the outer boundary and outside each other.
    pub holes: Vec<Loop>,
}

/// What a sweep sweeps: one or more areas that do not overlap.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// The areas.
    pub regions: Vec<Region>,
}

impl Profile {
    /// A profile of one area without holes.
    pub fn of(outer: Loop) -> Profile {
        Profile {
            regions: vec![Region {
                outer,
                holes: Vec::new(),
            }],
        }
    }

    /// A `width` by `height` rectangle with one corner at the origin, tagged 0 (bottom),
    /// 1 (right), 2 (top), 3 (left).
    pub fn rectangle(width: f64, height: f64) -> Profile {
        Profile::of(Loop::polygon(
            &[[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]],
            0,
        ))
    }

    /// The least and the greatest signed distance of the profile from the line through
    /// `point` along `dir` (sketch coordinates; `dir` need not be unit length), positive to
    /// the left of `dir`. Exact for every curve. `None` if the profile is empty
    /// or `dir` is zero.
    ///
    /// A revolve needs the profile on one side of its axis: `min >= 0` or `max <= 0`.
    pub fn distance_range(&self, point: P2, dir: P2) -> Option<(f64, f64)> {
        let len = dir[0].hypot(dir[1]);
        if !(len > 1e-12 && len.is_finite()) {
            return None;
        }
        let (dx, dy) = (dir[0] / len, dir[1] / len);
        // Left of `dir` is the direction (-dy, dx).
        let dist = |p: P2| (p[1] - point[1]) * dx - (p[0] - point[0]) * dy;
        let mut range: Option<(f64, f64)> = None;
        let mut take = |d: f64| {
            range = Some(range.map_or((d, d), |(lo, hi)| (lo.min(d), hi.max(d))));
        };
        let segments = self
            .regions
            .iter()
            .flat_map(|r| std::iter::once(&r.outer).chain(&r.holes))
            .flat_map(|lp| &lp.segments);
        for segment in segments {
            match segment.curve {
                Curve2::Ellipse {
                    center,
                    major,
                    minor,
                } => {
                    // The distance is `dist(center) + u cos t + v sin t`.
                    let a = major[0].hypot(major[1]);
                    let side = [-major[1] / a * minor, major[0] / a * minor];
                    let along = |p: P2| p[1] * dx - p[0] * dy;
                    let reach = along(major).hypot(along(side));
                    take(dist(center) - reach);
                    take(dist(center) + reach);
                }
                Curve2::Spline { ref spans } => {
                    for b in spans {
                        let d = [dist(b[0]), dist(b[1]), dist(b[2]), dist(b[3])];
                        take(d[0]);
                        take(d[3]);
                        for t in extrema(d) {
                            let s = 1.0 - t;
                            take(
                                s * s * s * d[0]
                                    + 3.0 * s * s * t * d[1]
                                    + 3.0 * s * t * t * d[2]
                                    + t * t * t * d[3],
                            );
                        }
                    }
                }
                Curve2::Line { from, to } => {
                    take(dist(from));
                    take(dist(to));
                }
                Curve2::Circle { center, radius } => {
                    take(dist(center) - radius.abs());
                    take(dist(center) + radius.abs());
                }
                Curve2::Arc {
                    from,
                    to,
                    center,
                    ccw,
                } => {
                    take(dist(from));
                    take(dist(to));
                    let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
                    // The two points of the circle nearest to and farthest from the line,
                    // where they lie on the arc.
                    let start = (from[1] - center[1]).atan2(from[0] - center[0]);
                    let end = (to[1] - center[1]).atan2(to[0] - center[0]);
                    let on_arc = |a: f64| {
                        let tau = std::f64::consts::TAU;
                        let (a0, a1) = if ccw { (start, end) } else { (end, start) };
                        let sweep = (a1 - a0).rem_euclid(tau);
                        (a - a0).rem_euclid(tau) <= sweep
                    };
                    let left = dx.atan2(-dy);
                    for a in [left, left + std::f64::consts::PI] {
                        if on_arc(a) {
                            take(dist([
                                center[0] + radius * a.cos(),
                                center[1] + radius * a.sin(),
                            ]));
                        }
                    }
                }
            }
        }
        range
    }

    /// The same profile with a hole in its first area.
    pub fn with_hole(mut self, hole: Loop) -> Profile {
        if let Some(region) = self.regions.first_mut() {
            region.holes.push(hole);
        }
        self
    }
}

/// The parameters inside (0, 1) where the cubic Bézier with ordinates `d` turns: the roots
/// of its derivative.
fn extrema(d: [f64; 4]) -> Vec<f64> {
    let (p, q, r) = (d[1] - d[0], d[2] - d[1], d[3] - d[2]);
    let (a, b, c) = (p - 2.0 * q + r, 2.0 * (q - p), p);
    let mut roots = Vec::new();
    if a.abs() < 1e-12 {
        if b.abs() > 1e-12 {
            roots.push(-c / b);
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            roots.extend([
                (-b + disc.sqrt()) / (2.0 * a),
                (-b - disc.sqrt()) / (2.0 * a),
            ]);
        }
    }
    roots.retain(|t| *t > 0.0 && *t < 1.0);
    roots
}

/// How far a sweep goes along the plane normal: from `from` to `to`, both measured from the
/// sketch plane. `from < to`. A blind extrude of 10 is `0..10`; a symmetric one is `-5..5`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    /// Where the sweep starts.
    pub from: f64,
    /// Where it ends.
    pub to: f64,
}

impl Extent {
    /// From the sketch plane to `distance` along the normal.
    pub fn blind(distance: f64) -> Extent {
        Extent {
            from: 0.0,
            to: distance,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_range_of_lines_arcs_and_circles() {
        // A 10 by 4 rectangle against the Y axis (dir +Y: left is -X).
        let rect = Profile::rectangle(10.0, 4.0);
        assert_eq!(
            rect.distance_range([0.0, 0.0], [0.0, 1.0]),
            Some((-10.0, 0.0))
        );
        // The same line pointing down: the sides swap.
        assert_eq!(
            rect.distance_range([0.0, 7.0], [0.0, -3.0]),
            Some((0.0, 10.0))
        );
        // A circle of radius 2 about (5, 0) against the X axis (left is +Y).
        let circle = Profile::of(Loop::circle([5.0, 1.0], 2.0, 0));
        let (lo, hi) = circle
            .distance_range([0.0, 0.0], [1.0, 0.0])
            .expect("a range");
        assert!(
            (lo + 1.0).abs() < 1e-12 && (hi - 3.0).abs() < 1e-12,
            "{lo} {hi}"
        );
        // A half disc above the X axis: the arc from (2, 0) counter-clockwise to (-2, 0)
        // reaches y = 2 at its top, which neither end shows.
        let half = Profile::of(Loop {
            segments: vec![
                Segment {
                    tag: EntityTag(0),
                    curve: Curve2::Arc {
                        from: [2.0, 0.0],
                        to: [-2.0, 0.0],
                        center: [0.0, 0.0],
                        ccw: true,
                    },
                },
                Segment {
                    tag: EntityTag(1),
                    curve: Curve2::Line {
                        from: [-2.0, 0.0],
                        to: [2.0, 0.0],
                    },
                },
            ],
        });
        let (lo, hi) = half
            .distance_range([0.0, 0.0], [1.0, 0.0])
            .expect("a range");
        assert!(lo.abs() < 1e-12 && (hi - 2.0).abs() < 1e-12, "{lo} {hi}");
        // Measured from the line y = 1 pointing -X (left is -Y): the top is 1 to the right.
        let (lo, hi) = half
            .distance_range([0.0, 1.0], [-1.0, 0.0])
            .expect("a range");
        assert!(
            (lo + 1.0).abs() < 1e-12 && (hi - 1.0).abs() < 1e-12,
            "{lo} {hi}"
        );
        // Clockwise, the same arc runs below the axis instead.
        let mut below = half.clone();
        below.regions[0].outer.segments[0].curve = Curve2::Arc {
            from: [2.0, 0.0],
            to: [-2.0, 0.0],
            center: [0.0, 0.0],
            ccw: false,
        };
        let (lo, hi) = below
            .distance_range([0.0, 0.0], [1.0, 0.0])
            .expect("a range");
        assert!((lo + 2.0).abs() < 1e-12 && hi.abs() < 1e-12, "{lo} {hi}");
        assert_eq!(rect.distance_range([0.0, 0.0], [0.0, 0.0]), None);
    }
}
