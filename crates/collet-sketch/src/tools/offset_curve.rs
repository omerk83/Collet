//! The offset of an ellipse or a spline.
//!
//! The true offset of either is neither an ellipse nor a spline, so it is drawn as a spline
//! through points on the true offset, with more points until the two are within
//! [`TARGET`] of each other. The note of the edit says how close they came.

use std::f64::consts::TAU;

use collet_core::EntityId;

use super::{Amount, Edited, ToolError, Work, fail};
use crate::constraint::{Ref, Rule};
use crate::curve::{bezier_point, spline_beziers};
use crate::entity::{Geom, MAX_SPLINE_POINTS, P2};
use crate::spline_eq::nearest;

/// How far the offset spline may stray from the true offset before more points are added,
/// millimetres.
const TARGET: f64 = 1e-3;
/// Places between two points of the offset where the error is measured.
const CHECKS: usize = 8;

/// A curve as a function of a parameter from 0 to `spans`: point, first and second
/// derivative.
pub(super) struct Curve {
    pub(super) spans: usize,
    pub(super) closed: bool,
    at: Box<dyn Fn(f64) -> (P2, P2, P2)>,
}

/// A whole ellipse. It is run counter-clockwise unless `turn` says to keep the direction of
/// its parameter, as a trimmed one needs.
pub(super) fn ellipse_from(center: P2, major: P2, minor: P2, turn: bool) -> Curve {
    let u = [major[0] - center[0], major[1] - center[1]];
    let mut v = [minor[0] - center[0], minor[1] - center[1]];
    // Run it counter-clockwise.
    if turn && u[0] * v[1] - u[1] * v[0] < 0.0 {
        v = [-v[0], -v[1]];
    }
    // Four spans, one a quarter turn, so that the ends of the axes are always points.
    Curve {
        spans: 4,
        closed: true,
        at: Box::new(move |s| {
            let k = TAU / 4.0;
            let (sin, cos) = (s * k).sin_cos();
            let mix = |a: f64, b: f64| [a * u[0] + b * v[0], a * u[1] + b * v[1]];
            let p = mix(cos, sin);
            let d = mix(-sin * k, cos * k);
            let dd = mix(-cos * k * k, -sin * k * k);
            ([center[0] + p[0], center[1] + p[1]], d, dd)
        }),
    }
}

fn spline(points: &[P2], closed: bool) -> Curve {
    let beziers = spline_beziers(points, closed);
    Curve {
        spans: beziers.len(),
        closed,
        at: Box::new(move |s| {
            let n = beziers.len();
            // Past the last span a closed spline starts again.
            let s = if closed && s > n as f64 {
                s - n as f64
            } else {
                s
            };
            let i = (s.floor().max(0.0) as usize).min(n.saturating_sub(1));
            let t = s - i as f64;
            let b = &beziers[i];
            let w = 1.0 - t;
            let d = |a: usize| {
                3.0 * (w * w * (b[1][a] - b[0][a])
                    + 2.0 * w * t * (b[2][a] - b[1][a])
                    + t * t * (b[3][a] - b[2][a]))
            };
            let dd = |a: usize| {
                6.0 * (w * (b[2][a] - 2.0 * b[1][a] + b[0][a])
                    + t * (b[3][a] - 2.0 * b[2][a] + b[1][a]))
            };
            (bezier_point(b, t), [d(0), d(1)], [dd(0), dd(1)])
        }),
    }
}

/// The ellipse or spline `geom` as a curve, if it is one.
pub(super) fn curve_of(geom: &Geom) -> Option<Curve> {
    let (whole, trim) = match geom {
        Geom::Ellipse {
            center,
            major,
            minor,
            trim,
        } => (ellipse_from(*center, *major, *minor, trim.is_none()), *trim),
        Geom::Spline {
            points,
            closed,
            trim,
        } => (spline(points, *closed), *trim),
        _ => return None,
    };
    if whole.spans == 0 {
        return None;
    }
    let Some([from, to]) = trim else {
        return Some(whole);
    };
    // The part from `from` to `to`, run through its own spans. An ellipse counts its spans
    // in quarter turns.
    let unit = if matches!(geom, Geom::Ellipse { .. }) {
        TAU / 4.0
    } else {
        1.0
    };
    let (from, length) = (from / unit, (to - from) / unit);
    let spans = (length.ceil() as usize).max(1);
    let k = length / spans as f64;
    Some(Curve {
        spans,
        closed: false,
        at: Box::new(move |s| {
            let (p, d, dd) = (whole.at)(from + s * k);
            (p, [d[0] * k, d[1] * k], [dd[0] * k * k, dd[1] * k * k])
        }),
    })
}

impl Curve {
    pub(super) fn point(&self, s: f64) -> P2 {
        (self.at)(s).0
    }

    /// The point `left` to the left of the curve at `s`, or `None` where the offset would
    /// fold back on itself (the curve bends more tightly than the distance).
    fn offset(&self, s: f64, left: f64) -> Option<P2> {
        let (p, d, dd) = (self.at)(s);
        let speed = d[0].hypot(d[1]);
        if speed < 1e-9 {
            return None;
        }
        let bend = (d[0] * dd[1] - d[1] * dd[0]) / speed.powi(3);
        if 1.0 - left * bend <= 1e-6 {
            return None;
        }
        Some([p[0] - left * d[1] / speed, p[1] + left * d[0] / speed])
    }

    /// Twice the area inside a closed curve, negative if it runs clockwise.
    fn area2(&self) -> f64 {
        let n = 64 * self.spans;
        let p = |i: usize| (self.at)(self.spans as f64 * i as f64 / n as f64).0;
        (0..n)
            .map(|i| {
                let (a, b) = (p(i), p(i + 1));
                a[0] * b[1] - a[1] * b[0]
            })
            .sum()
    }
}

/// The offset spline's points, and how far it strays from the true offset.
fn fit(curve: &Curve, left: f64) -> Result<(Vec<P2>, f64), ToolError> {
    let too_tight = || {
        ToolError(
            "the curve bends more tightly than the distance, so the offset would fold back; \
             use a smaller distance"
                .to_owned(),
        )
    };
    let most = if curve.closed {
        MAX_SPLINE_POINTS / curve.spans
    } else {
        (MAX_SPLINE_POINTS - 1) / curve.spans
    };
    if most == 0 {
        return fail("the spline has too many points to offset");
    }
    let mut per_span = 1;
    loop {
        let count = curve.spans * per_span;
        let step = 1.0 / per_span as f64;
        let points = (0..count + usize::from(!curve.closed))
            .map(|i| curve.offset(i as f64 * step, left).ok_or_else(too_tight))
            .collect::<Result<Vec<P2>, _>>()?;
        let fitted = spline_beziers(&points, curve.closed);
        let mut worst: f64 = 0.0;
        for (i, span) in fitted.iter().enumerate() {
            for k in 0..=CHECKS {
                let s = (i as f64 + k as f64 / CHECKS as f64) * step;
                let truth = curve.offset(s, left).ok_or_else(too_tight)?;
                let (_, t) = nearest(std::slice::from_ref(span), truth);
                let q = bezier_point(span, t);
                worst = worst.max((q[0] - truth[0]).hypot(q[1] - truth[1]));
            }
        }
        if worst <= TARGET || per_span == most {
            return Ok((points, worst));
        }
        per_span = (per_span + 1 + per_span / 8).min(most);
    }
}

/// The points of the curve `distance` to the left of the ellipse or spline `source` (to the
/// right if negative), whether it is closed, and how far the spline through them strays
/// from the true offset.
pub(crate) fn offset_points(
    source: &Geom,
    distance: f64,
) -> Result<(Vec<P2>, bool, f64), ToolError> {
    let Some(curve) = curve_of(source) else {
        return fail("the curve to offset has no length");
    };
    let (points, error) = fit(&curve, distance)?;
    Ok((points, curve.closed, error))
}

/// Adds the offset of the ellipse or spline `id` by `distance`: outward for a closed one,
/// to the left of its direction for an open one; `reverse` takes the other side. The copy
/// stays with `id`, at the distance its dimension gives.
pub(super) fn offset(
    mut work: Work<'_>,
    id: &EntityId,
    distance: &Amount,
    reverse: bool,
) -> Result<Edited, ToolError> {
    let source = work.geom(id)?;
    let Some(curve) = curve_of(&source) else {
        return fail(format!(
            "`{id}` is not an ellipse or a spline with any length"
        ));
    };
    // Outward is to the right of a counter-clockwise curve.
    let mut left = if curve.closed && curve.area2() > 0.0 {
        -distance.value
    } else {
        distance.value
    };
    if reverse {
        left = -left;
    }
    let (points, closed, error) = offset_points(&source, left)?;
    let construction = work.sketch.entity(id).is_some_and(|e| e.construction);
    let copy = work.add_entity(
        Geom::Spline {
            points,
            closed,
            trim: None,
        },
        construction,
    )?;
    work.follow(&copy, id, left);
    work.dimension(
        Rule::Distance,
        vec![Ref::Entity(copy.clone())],
        &distance.text,
    )?;
    work.note(format!(
        "`{copy}` is a spline within {} mm of the true offset of `{id}`, and follows `{id}` \
         when that changes",
        rounded_up(error)
    ));
    Ok(work.finish())
}

/// `error` as a short figure that is not below it.
fn rounded_up(error: f64) -> String {
    let error = error.max(1e-6);
    let mut bound = 1e-6;
    while bound < error {
        bound *= 10.0;
    }
    let tenth = bound / 10.0;
    let value = (error / tenth).ceil().max(1.0) * tenth;
    let digits = (-tenth.log10()).round().max(0.0) as usize;
    format!("{value:.digits$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_drawn_as_an_ellipse_offsets_to_a_circle() {
        let curve = ellipse_from([1.0, 2.0], [11.0, 2.0], [1.0, 12.0], true);
        let (points, error) = fit(&curve, -2.0).expect("fits");
        assert!(error <= TARGET, "{error}");
        for b in spline_beziers(&points, true) {
            for k in 0..=10 {
                let p = bezier_point(&b, k as f64 / 10.0);
                let r = (p[0] - 1.0).hypot(p[1] - 2.0);
                assert!((r - 12.0).abs() <= TARGET, "{r}");
            }
        }
    }

    #[test]
    fn a_tight_bend_refuses_a_large_inward_offset() {
        let curve = ellipse_from([0.0, 0.0], [20.0, 0.0], [0.0, 4.0], true);
        // The tightest bend has radius 4*4/20 = 0.8, at the ends of the long axis.
        assert!(fit(&curve, 0.79).is_ok());
        assert!(fit(&curve, 0.81).is_err());
    }

    #[test]
    fn a_figure_is_rounded_up() {
        assert_eq!(rounded_up(0.00042), "0.0005");
        assert_eq!(rounded_up(0.0), "0.0000010");
        assert_eq!(rounded_up(0.012), "0.02");
    }
}
