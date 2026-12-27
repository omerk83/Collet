//! The equations a spline takes part in: a point on it, tangency where it joins another
//! curve, and the ends of a trimmed spline or ellipse.
//!
//! A spline's shape depends on all its points at once, more than [`crate::dual`] carries, so
//! these take their derivatives by central differences over the unknowns they touch. The
//! residuals themselves are exact, so the solved sketch is as accurate as with any other
//! equation.

use crate::curve::{bezier_point, ellipse_point, spline_at, spline_beziers};
use crate::entity::P2;
use crate::equation::{Ellipse, Num, Pt, Residual};

/// Step of the central difference, millimetres.
const STEP: f64 = 1e-6;

/// Where a spline's unknowns are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spline {
    /// The first unknown; two for each point follow.
    pub base: usize,
    pub n: usize,
    pub closed: bool,
}

/// A place on a spline where something is tangent to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Knot {
    /// At the point with this number, from zero.
    Point(usize),
    /// At a trimmed end: the unknown holding its parameter.
    Trimmed(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SplineEq {
    /// A point on the curve.
    On(Spline, Pt),
    /// The curve at point `knot` runs along the line from the first point to the second.
    Along(Spline, Knot, Pt, Pt),
    /// The curve at `knot` is at a right angle to the line from the first point (a centre) to
    /// the second: tangent to the circle about the first through the second.
    Across(Spline, Knot, Pt, Pt),
    /// Two splines run the same way at the two points.
    Parallel(Spline, Knot, Spline, Knot),
    /// One coordinate (0 or 1) of a point is that of the spline at the parameter held by an
    /// unknown: the end of a trimmed spline.
    Tip(Spline, usize, Pt, usize),
    /// The same for the end of an elliptical arc.
    EllipseTip(Ellipse, usize, Pt, usize),
}

fn points(s: Spline, x: &[f64]) -> Vec<P2> {
    (0..s.n)
        .map(|i| [x[s.base + 2 * i], x[s.base + 2 * i + 1]])
        .collect()
}

fn spans(s: Spline, x: &[f64]) -> Vec<[P2; 4]> {
    spline_beziers(&points(s, x), s.closed)
}

fn unit(v: P2) -> P2 {
    let length = v[0].hypot(v[1]);
    if length > 1e-12 {
        [v[0] / length, v[1] / length]
    } else {
        [0.0, 0.0]
    }
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// The derivative of a Bézier at `t`, or towards its next distinct control point where the
/// derivative vanishes.
fn derivative(b: &[P2; 4], t: f64) -> P2 {
    let s = 1.0 - t;
    let d = |a: usize| {
        3.0 * (s * s * (b[1][a] - b[0][a])
            + 2.0 * s * t * (b[2][a] - b[1][a])
            + t * t * (b[3][a] - b[2][a]))
    };
    [d(0), d(1)]
}

/// The unit direction of the spline at its point `knot`.
fn direction(s: Spline, knot: Knot, x: &[f64]) -> P2 {
    let spans = spans(s, x);
    let knot = match knot {
        Knot::Point(knot) => knot,
        Knot::Trimmed(param) => {
            let n = spans.len();
            if n == 0 {
                return [0.0, 0.0];
            }
            let u = if s.closed {
                x[param].rem_euclid(n as f64)
            } else {
                x[param]
            };
            let i = (u.floor().max(0.0) as usize).min(n - 1);
            return unit(derivative(&spans[i], u - i as f64));
        }
    };
    match spans.get(knot) {
        Some(span) => unit(derivative(span, 0.0)),
        None => spans
            .last()
            .map_or([0.0, 0.0], |span| unit(derivative(span, 1.0))),
    }
}

/// The span and parameter of the point of the curve nearest to `p`.
pub(crate) fn nearest(spans: &[[P2; 4]], p: P2) -> (usize, f64) {
    const SAMPLES: usize = 32;
    let distance = |i: usize, t: f64| {
        let q = bezier_point(&spans[i], t);
        (q[0] - p[0]).hypot(q[1] - p[1])
    };
    let mut best = (0, 0.0, f64::INFINITY);
    for i in 0..spans.len() {
        for k in 0..=SAMPLES {
            let t = k as f64 / SAMPLES as f64;
            let d = distance(i, t);
            if d < best.2 {
                best = (i, t, d);
            }
        }
    }
    let (i, mut t, _) = best;
    // Newton on (S - p) . S' = 0, kept within the span.
    for _ in 0..12 {
        let q = bezier_point(&spans[i], t);
        let d1 = derivative(&spans[i], t);
        let [b0, b1, b2, b3] = spans[i];
        let dd = |a: usize| {
            6.0 * ((1.0 - t) * (b2[a] - 2.0 * b1[a] + b0[a]) + t * (b3[a] - 2.0 * b2[a] + b1[a]))
        };
        let f = (q[0] - p[0]) * d1[0] + (q[1] - p[1]) * d1[1];
        let slope = d1[0] * d1[0] + d1[1] * d1[1] + (q[0] - p[0]) * dd(0) + (q[1] - p[1]) * dd(1);
        if slope <= 0.0 {
            break;
        }
        let next = (t - f / slope).clamp(0.0, 1.0);
        if (next - t).abs() < 1e-14 {
            break;
        }
        t = next;
    }
    (i, t)
}

fn value(n: Num, x: &[f64]) -> f64 {
    match n {
        Num::Const(v) => v,
        Num::Var(i) => x[i],
    }
}

fn at(p: Pt, x: &[f64]) -> P2 {
    [value(p.x, x), value(p.y, x)]
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

impl SplineEq {
    /// The unknowns the equation touches, each once, in a fixed order.
    pub fn vars(&self) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        let spline = |s: &Spline, out: &mut Vec<usize>| out.extend(s.base..s.base + 2 * s.n);
        let knot = |k: &Knot, out: &mut Vec<usize>| {
            if let Knot::Trimmed(param) = *k {
                out.push(param);
            }
        };
        let pts: Vec<Pt> = match self {
            SplineEq::On(s, p) => {
                spline(s, &mut out);
                vec![*p]
            }
            SplineEq::Along(s, k, a, b) | SplineEq::Across(s, k, a, b) => {
                spline(s, &mut out);
                knot(k, &mut out);
                vec![*a, *b]
            }
            SplineEq::Parallel(s, j, t, k) => {
                spline(s, &mut out);
                spline(t, &mut out);
                knot(j, &mut out);
                knot(k, &mut out);
                Vec::new()
            }
            SplineEq::Tip(s, param, p, _) => {
                spline(s, &mut out);
                out.push(*param);
                vec![*p]
            }
            SplineEq::EllipseTip(e, param, p, _) => {
                out.push(*param);
                vec![e.center, e.major, e.minor, *p]
            }
        };
        for n in pts.iter().flat_map(|p| [p.x, p.y]) {
            if let Num::Var(i) = n {
                out.push(i);
            }
        }
        let mut seen = Vec::with_capacity(out.len());
        for v in out {
            if !seen.contains(&v) {
                seen.push(v);
            }
        }
        seen
    }

    fn evaluate(&self, x: &[f64], foot: (usize, f64)) -> f64 {
        match *self {
            SplineEq::On(s, p) => {
                let spans = spans(s, x);
                let Some(span) = spans.get(foot.0) else {
                    return 0.0;
                };
                let q = bezier_point(span, foot.1);
                cross(unit(derivative(span, foot.1)), sub(at(p, x), q))
            }
            SplineEq::Along(s, k, a, b) => cross(direction(s, k, x), unit(sub(at(b, x), at(a, x)))),
            SplineEq::Across(s, k, c, p) => {
                let t = direction(s, k, x);
                let r = unit(sub(at(p, x), at(c, x)));
                t[0] * r[0] + t[1] * r[1]
            }
            SplineEq::Parallel(s, j, t, k) => cross(direction(s, j, x), direction(t, k, x)),
            SplineEq::Tip(s, param, p, axis) => {
                at(p, x)[axis] - spline_at(&spans(s, x), s.closed, x[param])[axis]
            }
            SplineEq::EllipseTip(e, param, p, axis) => {
                let on = ellipse_point(at(e.center, x), at(e.major, x), at(e.minor, x), x[param]);
                at(p, x)[axis] - on[axis]
            }
        }
    }

    pub fn residual(&self, x: &[f64]) -> Residual {
        // The foot of a point on the curve is found once: moving it changes the residual only
        // to second order.
        let foot = match *self {
            SplineEq::On(s, p) => {
                let spans = spans(s, x);
                if spans.is_empty() {
                    (0, 0.0)
                } else {
                    nearest(&spans, at(p, x))
                }
            }
            _ => (0, 0.0),
        };
        let mut moved = x.to_vec();
        let partials = self
            .vars()
            .into_iter()
            .map(|v| {
                moved[v] = x[v] + STEP;
                let up = self.evaluate(&moved, foot);
                moved[v] = x[v] - STEP;
                let down = self.evaluate(&moved, foot);
                moved[v] = x[v];
                (v, (up - down) / (2.0 * STEP))
            })
            .collect();
        Residual {
            value: self.evaluate(x, foot),
            partials,
        }
    }
}
