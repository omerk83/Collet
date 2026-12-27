//! The geometry of ellipses and splines (ADR-0034).
//!
//! A spline runs through its points: the natural cubic spline (open) or the periodic cubic
//! spline (closed) parameterised by chord length, so it has continuous curvature. Each span
//! is exactly a cubic Bézier, which is what drawing, and later the kernel, work from.

use std::f64::consts::TAU;

use crate::entity::P2;
use crate::linalg::{Matrix, solve_spd};

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The cubic Bézier spans of the spline through `points`: one between each pair of
/// neighbours, plus the closing one when `closed`. Empty for fewer than two points (three
/// for a closed spline).
pub fn spline_beziers(points: &[P2], closed: bool) -> Vec<[P2; 4]> {
    let n = points.len();
    if n < 2 || (closed && n < 3) {
        return Vec::new();
    }
    let spans = if closed { n } else { n - 1 };
    // Chord lengths. Two points dragged onto each other keep a tiny length, so that nothing
    // divides by zero.
    let h: Vec<f64> = (0..spans)
        .map(|i| dist(points[i], points[(i + 1) % n]).max(1e-9))
        .collect();
    let slope: Vec<P2> = (0..spans)
        .map(|i| {
            let d = sub(points[(i + 1) % n], points[i]);
            [d[0] / h[i], d[1] / h[i]]
        })
        .collect();
    // The second derivative at each point: a symmetric positive definite system. An open
    // spline has none at its ends.
    let unknown: Vec<usize> = if closed {
        (0..n).collect()
    } else {
        (1..n - 1).collect()
    };
    let mut second = vec![[0.0; 2]; n];
    if !unknown.is_empty() {
        let m = unknown.len();
        let mut a = Matrix::zeros(m, m);
        let mut rhs = [vec![0.0; m], vec![0.0; m]];
        for (row, &i) in unknown.iter().enumerate() {
            let before = if i == 0 { spans - 1 } else { i - 1 };
            let after = i;
            *a.at_mut(row, row) += 2.0 * (h[before] + h[after]);
            for (j, length) in [((i + n - 1) % n, h[before]), ((i + 1) % n, h[after])] {
                if let Some(col) = unknown.iter().position(|u| *u == j) {
                    *a.at_mut(row, col) += length;
                }
            }
            for axis in 0..2 {
                rhs[axis][row] = 6.0 * (slope[after][axis] - slope[before][axis]);
            }
        }
        for axis in 0..2 {
            if let Some(x) = solve_spd(&a, &rhs[axis]) {
                for (row, &i) in unknown.iter().enumerate() {
                    second[i][axis] = x[row];
                }
            }
        }
    }
    (0..spans)
        .map(|i| {
            let (p, q) = (points[i], points[(i + 1) % n]);
            let (m0, m1) = (second[i], second[(i + 1) % n]);
            let k = h[i];
            let start = |a: usize| slope[i][a] - k * (2.0 * m0[a] + m1[a]) / 6.0;
            let end = |a: usize| slope[i][a] + k * (m0[a] + 2.0 * m1[a]) / 6.0;
            [
                p,
                [p[0] + k / 3.0 * start(0), p[1] + k / 3.0 * start(1)],
                [q[0] - k / 3.0 * end(0), q[1] - k / 3.0 * end(1)],
                q,
            ]
        })
        .collect()
}

/// The point at `t` (0 to 1) of a cubic Bézier.
pub fn bezier_point(b: &[P2; 4], t: f64) -> P2 {
    let s = 1.0 - t;
    let w = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
    let at = |a: usize| (0..4).map(|i| w[i] * b[i][a]).sum();
    [at(0), at(1)]
}

/// The two parts of a cubic Bézier before and after `t`, each a cubic Bézier itself.
pub fn split(b: &[P2; 4], t: f64) -> ([P2; 4], [P2; 4]) {
    let mix = |p: P2, q: P2| [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])];
    let (ab, bc, cd) = (mix(b[0], b[1]), mix(b[1], b[2]), mix(b[2], b[3]));
    let (abc, bcd) = (mix(ab, bc), mix(bc, cd));
    let m = mix(abc, bcd);
    ([b[0], ab, abc, m], [m, bcd, cd, b[3]])
}

/// The point of a spline at `u`, counted in spans from its first point. On a closed spline
/// `u` runs on round the loop; past the ends of an open one it follows the end span's cubic.
pub fn spline_at(spans: &[[P2; 4]], closed: bool, u: f64) -> P2 {
    let n = spans.len();
    if n == 0 {
        return [0.0, 0.0];
    }
    let u = if closed { u.rem_euclid(n as f64) } else { u };
    let i = (u.floor().max(0.0) as usize).min(n - 1);
    bezier_point(&spans[i], u - i as f64)
}

/// The Bézier spans of the part of a spline from `from` to `to`, in spans (see [`spline_at`]):
/// exactly the same curve. On a closed spline `to` may run past the last span.
pub fn spline_piece(spans: &[[P2; 4]], from: f64, to: f64) -> Vec<[P2; 4]> {
    // Slivers this short, from rounding at a point, are left out.
    const SHORT: f64 = 1e-9;
    let n = spans.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let mut i = from.floor().max(0.0) as usize;
    while (i as f64) < to - SHORT {
        let (a, b) = ((from - i as f64).max(0.0), (to - i as f64).min(1.0));
        if b - a > SHORT {
            let mut span = spans[i % n];
            if b < 1.0 {
                span = split(&span, b).0;
            }
            if a > 0.0 {
                span = split(&span, a / b).1;
            }
            out.push(span);
        }
        i += 1;
    }
    out
}

/// Cubic Bézier spans following an ellipse from parameter `from` to `to` (radians). No
/// Bézier is exactly an elliptical arc; with spans of a thirty-second of a turn the two
/// differ by about one part in a billion of the size of the ellipse.
pub fn ellipse_beziers(center: P2, major: P2, minor: P2, from: f64, to: f64) -> Vec<[P2; 4]> {
    let (u, v) = (sub(major, center), sub(minor, center));
    let count = ((to - from).abs() / (TAU / 32.0)).ceil().max(1.0) as usize;
    let step = (to - from) / count as f64;
    let handle = 4.0 / 3.0 * (step / 4.0).tan();
    let map = |x: f64, y: f64| {
        [
            center[0] + x * u[0] + y * v[0],
            center[1] + x * u[1] + y * v[1],
        ]
    };
    (0..count)
        .map(|i| {
            let a = from + step * i as f64;
            let (s0, c0) = a.sin_cos();
            let (s1, c1) = (a + step).sin_cos();
            [
                map(c0, s0),
                map(c0 - handle * s0, s0 + handle * c0),
                map(c1 + handle * s1, s1 - handle * c1),
                map(c1, s1),
            ]
        })
        .collect()
}

/// Points along the spline through `points`, `per_span` straight pieces to a span.
pub fn spline_polyline(points: &[P2], closed: bool, per_span: usize) -> Vec<P2> {
    let spans = spline_beziers(points, closed);
    let mut out: Vec<P2> = spans.first().map(|b| b[0]).into_iter().collect();
    for b in &spans {
        out.extend((1..=per_span).map(|i| bezier_point(b, i as f64 / per_span as f64)));
    }
    out
}

/// The point of an ellipse at parameter `t` (radians): `t = 0` is `major`, `t = π/2` is
/// `minor`.
pub fn ellipse_point(center: P2, major: P2, minor: P2, t: f64) -> P2 {
    let (u, v) = (sub(major, center), sub(minor, center));
    [
        center[0] + t.cos() * u[0] + t.sin() * v[0],
        center[1] + t.cos() * u[1] + t.sin() * v[1],
    ]
}

/// Points round an ellipse, `steps` straight pieces, the last the same as the first.
pub fn ellipse_polyline(center: P2, major: P2, minor: P2, steps: usize) -> Vec<P2> {
    (0..=steps)
        .map(|i| ellipse_point(center, major, minor, TAU * i as f64 / steps as f64))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P2, b: P2) -> bool {
        dist(a, b) < 1e-9
    }

    /// First and second derivative of a span with respect to chord length, at an end.
    fn derivatives(b: &[P2; 4], h: f64, at_end: bool) -> (P2, P2) {
        let [p0, p1, p2, p3] = *b;
        let pair = |a: P2, b: P2, k: f64| [(b[0] - a[0]) * k, (b[1] - a[1]) * k];
        let (first, x, y, z) = if at_end {
            (pair(p2, p3, 3.0 / h), p3, p2, p1)
        } else {
            (pair(p0, p1, 3.0 / h), p0, p1, p2)
        };
        let k = 6.0 / (h * h);
        let second = [
            (x[0] - 2.0 * y[0] + z[0]) * k,
            (x[1] - 2.0 * y[1] + z[1]) * k,
        ];
        (first, second)
    }

    fn check_c2(points: &[P2], closed: bool) {
        let spans = spline_beziers(points, closed);
        let n = points.len();
        let h = |i: usize| dist(points[i], points[(i + 1) % n]);
        let joints = if closed { spans.len() } else { spans.len() - 1 };
        for i in 0..joints {
            let j = (i + 1) % spans.len();
            assert!(close(spans[i][3], spans[j][0]));
            let (a1, a2) = derivatives(&spans[i], h(i), true);
            let (b1, b2) = derivatives(&spans[j], h(j), false);
            assert!(close(a1, b1), "slope at joint {i}: {a1:?} {b1:?}");
            assert!(close(a2, b2), "curvature at joint {i}: {a2:?} {b2:?}");
        }
    }

    #[test]
    fn a_spline_passes_through_its_points_with_continuous_curvature() {
        let points = [[0.0, 0.0], [10.0, 8.0], [25.0, 6.0], [30.0, -4.0]];
        let spans = spline_beziers(&points, false);
        assert_eq!(spans.len(), 3);
        for (i, span) in spans.iter().enumerate() {
            assert!(close(span[0], points[i]) && close(span[3], points[i + 1]));
        }
        check_c2(&points, false);
        check_c2(&points, true);
        assert_eq!(spline_beziers(&points, true).len(), 4);
        // Natural ends: no curvature there.
        let (_, start) = derivatives(&spans[0], dist(points[0], points[1]), false);
        assert!(close(start, [0.0, 0.0]));
    }

    #[test]
    fn points_in_line_give_a_straight_spline() {
        let line = spline_polyline(&[[0.0, 0.0], [1.0, 1.0], [5.0, 5.0]], false, 8);
        assert!(line.iter().all(|p| (p[0] - p[1]).abs() < 1e-9));
        assert!(spline_beziers(&[[0.0, 0.0]], false).is_empty());
        assert!(spline_beziers(&[[0.0, 0.0], [1.0, 0.0]], true).is_empty());
    }

    #[test]
    fn an_ellipse_passes_through_its_axis_ends() {
        let (c, u, v) = ([1.0, 2.0], [6.0, 2.0], [1.0, 4.0]);
        assert!(close(ellipse_point(c, u, v, 0.0), u));
        assert!(close(ellipse_point(c, u, v, TAU / 4.0), v));
        let line = ellipse_polyline(c, u, v, 64);
        assert!(close(line[0], line[64]));
    }
}
