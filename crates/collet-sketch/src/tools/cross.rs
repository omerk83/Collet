//! Where a line or circle meets an ellipse or a spline.

use super::geom::{Carrier, cross, dist, sub};
use super::offset_curve::{Curve, curve_of};
use crate::entity::{Geom, P2};

/// Places looked at along each span of the curve.
const SAMPLES: usize = 64;
/// A curve this close to a line or circle (millimetres) touches it.
const TOUCH: f64 = 1e-6;

/// Signed distance of `p` from the carrier.
fn signed(carrier: Carrier, p: P2) -> f64 {
    match carrier {
        Carrier::Line { at, dir } => cross(dir, sub(p, at)),
        Carrier::Circle { center, radius } => dist(p, center) - radius,
    }
}

/// The parameter between `lo` and `hi`, where `f` has opposite signs, at which it is zero.
fn bisect(f: &impl Fn(f64) -> f64, mut lo: f64, mut hi: f64) -> f64 {
    let low = f(lo) > 0.0;
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if (f(mid) > 0.0) == low {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn roots(curve: &Curve, carrier: Carrier) -> Vec<f64> {
    let f = |s: f64| signed(carrier, curve.point(s));
    let n = SAMPLES * curve.spans;
    let at = |i: usize| i as f64 / SAMPLES as f64;
    let values: Vec<f64> = (0..=n).map(|i| f(at(i))).collect();
    let mut out = Vec::new();
    for i in 0..=n {
        let v = values[i];
        if v == 0.0 {
            out.push(at(i));
            continue;
        }
        if i < n && v * values[i + 1] < 0.0 {
            out.push(bisect(&f, at(i), at(i + 1)));
        }
        // A closest approach without a sign change: a touch, or two crossings between
        // neighbouring samples.
        let before = match i {
            0 if curve.closed => Some((values[n - 1], -1.0 / SAMPLES as f64)),
            0 => None,
            _ => Some((values[i - 1], at(i - 1))),
        };
        let after = (i < n).then(|| (values[i + 1], at(i + 1)));
        let nearest = [before, after]
            .iter()
            .flatten()
            .all(|(w, _)| w * v > 0.0 && v.abs() <= w.abs());
        if !nearest || (i == n && curve.closed) {
            continue;
        }
        let wrap = |s: f64| {
            if curve.closed {
                s.rem_euclid(curve.spans as f64)
            } else {
                s.clamp(0.0, curve.spans as f64)
            }
        };
        let side = v.signum();
        let g = |s: f64| side * f(wrap(s));
        let mut lo = before.map_or(at(i), |b| b.1);
        let mut hi = after.map_or(at(i), |a| a.1);
        let (start, end) = (lo, hi);
        for _ in 0..80 {
            let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if g(a) < g(b) {
                hi = b;
            } else {
                lo = a;
            }
        }
        let s = 0.5 * (lo + hi);
        if g(s) < -TOUCH {
            out.push(wrap(bisect(&g, start, s)));
            out.push(wrap(bisect(&g, s, end)));
        } else if g(s) <= TOUCH {
            out.push(wrap(s));
        }
    }
    out
}

/// Where the ellipse or spline `geom` meets `carrier`; nothing for other entities.
pub(super) fn meet_curve(geom: &Geom, carrier: Carrier) -> Vec<P2> {
    let Some(curve) = curve_of(geom) else {
        return Vec::new();
    };
    let mut out: Vec<P2> = Vec::new();
    for s in roots(&curve, carrier) {
        let p = curve.point(s);
        if out.iter().all(|q| dist(p, *q) > 10.0 * TOUCH) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ellipse() -> Geom {
        Geom::Ellipse {
            center: [0.0, 0.0],
            major: [20.0, 0.0],
            minor: [0.0, 10.0],
            trim: None,
        }
    }

    fn line(at: P2, dir: P2) -> Carrier {
        Carrier::Line { at, dir }
    }

    #[test]
    fn a_line_crosses_touches_or_misses_an_ellipse() {
        let across = meet_curve(&ellipse(), line([12.0, 0.0], [0.0, 1.0]));
        assert_eq!(across.len(), 2);
        for p in across {
            assert!((p[0] - 12.0).abs() < 1e-9 && (p[1].abs() - 8.0).abs() < 1e-9);
        }
        // Touching at a sample, between samples, and two crossings very close together.
        for x in [20.0, -20.0] {
            assert_eq!(meet_curve(&ellipse(), line([x, 0.0], [0.0, 1.0])).len(), 1);
        }
        let (s, c) = 0.3f64.sin_cos();
        let touch = line([20.0 * c, 10.0 * s], unit([-20.0 * s, 10.0 * c]));
        assert_eq!(meet_curve(&ellipse(), touch).len(), 1);
        assert_eq!(
            meet_curve(&ellipse(), line([19.999999, 0.0], [0.0, 1.0])).len(),
            2
        );
        assert!(meet_curve(&ellipse(), line([20.1, 0.0], [0.0, 1.0])).is_empty());
    }

    fn unit(v: P2) -> P2 {
        let l = v[0].hypot(v[1]);
        [v[0] / l, v[1] / l]
    }

    #[test]
    fn a_circle_meets_a_spline_on_the_spline() {
        let spline = Geom::Spline {
            points: vec![[0.0, 0.0], [20.0, 15.0], [45.0, 10.0]],
            closed: false,
            trim: None,
        };
        let found = meet_curve(
            &spline,
            Carrier::Circle {
                center: [0.0, 0.0],
                radius: 25.0,
            },
        );
        assert_eq!(found.len(), 1);
        assert!((found[0][0].hypot(found[0][1]) - 25.0).abs() < 1e-9);
    }
}
