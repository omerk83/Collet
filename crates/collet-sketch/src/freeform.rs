//! Ellipses and splines in profiles. They are not split where other curves cross them, so
//! they may meet other curves only end to end; [`crossing`] finds where one does otherwise.

use std::f64::consts::TAU;

use crate::arrangement::Curve;
use crate::curve::{bezier_point, ellipse_beziers, ellipse_point, spline_beziers, spline_piece};
use crate::entity::{Entity, Geom, P2};
use crate::profile::{Path, ProfileError};

/// Straight pieces to a Bézier span when a curve is sampled.
const PER_SPAN: usize = 128;
/// How close a sample line must come to an end of another curve to count as touching it
/// (mm). Above the sampling error, so a real touch is never missed.
const TOUCH: f64 = 1e-3;

/// An ellipse or a spline, with what the arrangement needs to know about it.
#[derive(Debug)]
pub(crate) struct Free {
    /// The ends of an open spline; a closed curve has none.
    pub ends: Option<(P2, P2)>,
    /// Points along it, the first and last included (the same point for a closed curve).
    pub samples: Vec<P2>,
    /// Twice the signed area it adds to a loop run forwards.
    pub area2: f64,
    path: Path,
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

/// Twice the signed area a cubic Bézier adds to a loop: the integral of `x dy - y dx`, which
/// has degree five, so three Gauss points give it exactly.
pub(crate) fn bezier_area2(b: &[P2; 4]) -> f64 {
    let offset = 0.5 * (3.0f64 / 5.0).sqrt();
    [(0.5 - offset, 5.0), (0.5, 8.0), (0.5 + offset, 5.0)]
        .iter()
        .map(|&(t, weight)| {
            let s = 1.0 - t;
            let d = |a: usize| {
                3.0 * (s * s * (b[1][a] - b[0][a])
                    + 2.0 * s * t * (b[2][a] - b[1][a])
                    + t * t * (b[3][a] - b[2][a]))
            };
            weight / 18.0 * cross(bezier_point(b, t), [d(0), d(1)])
        })
        .sum()
}

fn reversed(spans: &[[P2; 4]]) -> Vec<[P2; 4]> {
    spans
        .iter()
        .rev()
        .map(|b| [b[3], b[2], b[1], b[0]])
        .collect()
}

/// Direction (0..TAU) and signed curvature with which a span leaves its start.
fn start_of(b: &[P2; 4]) -> (f64, f64) {
    let first = (1..4)
        .map(|i| sub(b[i], b[0]))
        .find(|d| d[0].hypot(d[1]) > 1e-9)
        .unwrap_or([1.0, 0.0]);
    let d1 = [3.0 * (b[1][0] - b[0][0]), 3.0 * (b[1][1] - b[0][1])];
    let d2 = [
        6.0 * (b[2][0] - 2.0 * b[1][0] + b[0][0]),
        6.0 * (b[2][1] - 2.0 * b[1][1] + b[0][1]),
    ];
    let speed = d1[0].hypot(d1[1]);
    let bend = if speed > 1e-9 {
        cross(d1, d2) / speed.powi(3)
    } else {
        0.0
    };
    (first[1].atan2(first[0]).rem_euclid(TAU), bend)
}

impl Free {
    /// One Bézier span, as a letter's outline has them.
    pub fn bezier(span: [P2; 4]) -> Free {
        // A letter's sides are short and gently curved: fewer samples are enough.
        const PER_SIDE: usize = 16;
        let samples = (0..=PER_SIDE)
            .map(|i| bezier_point(&span, i as f64 / PER_SIDE as f64))
            .collect();
        Free {
            ends: (dist(span[0], span[3]) > 0.0).then_some((span[0], span[3])),
            samples,
            area2: bezier_area2(&span),
            path: Path::Spline { spans: vec![span] },
        }
    }

    /// The free curve `entity` is, if it is an ellipse or a spline.
    pub fn of(entity: &Entity, tolerance: f64) -> Result<Option<Free>, ProfileError> {
        let degenerate = || ProfileError::Degenerate {
            entity: entity.id.clone(),
        };
        Ok(match &entity.geom {
            &Geom::Ellipse {
                center,
                major,
                minor,
                trim: None,
            } => {
                if dist(center, major) <= tolerance || dist(center, minor) <= tolerance {
                    return Err(degenerate());
                }
                // Run it counter-clockwise; an ellipse has no direction of its own.
                let minor = if cross(sub(major, center), sub(minor, center)) < 0.0 {
                    [2.0 * center[0] - minor[0], 2.0 * center[1] - minor[1]]
                } else {
                    minor
                };
                let n = 4 * PER_SPAN;
                let samples = (0..=n)
                    .map(|i| ellipse_point(center, major, minor, TAU * i as f64 / n as f64))
                    .collect();
                Some(Free {
                    ends: None,
                    samples,
                    area2: TAU * dist(center, major) * dist(center, minor),
                    path: Path::Ellipse {
                        center,
                        major,
                        minor,
                    },
                })
            }
            &Geom::Ellipse {
                center,
                major,
                minor,
                trim: Some([from, to]),
            } => {
                let spans = ellipse_beziers(center, major, minor, from, to);
                Some(Free::piece(spans, false, tolerance).ok_or_else(degenerate)?)
            }
            Geom::Spline {
                points,
                closed,
                trim,
            } => {
                let mut spans = spline_beziers(points, *closed);
                if let Some([from, to]) = *trim {
                    spans = spline_piece(&spans, from, to);
                }
                let closed = *closed && trim.is_none();
                Some(Free::piece(spans, closed, tolerance).ok_or_else(degenerate)?)
            }
            _ => None,
        })
    }

    /// The curve that runs through `spans`; `None` if it has no length.
    fn piece(spans: Vec<[P2; 4]>, closed: bool, tolerance: f64) -> Option<Free> {
        let length: f64 = spans.iter().map(|b| dist(b[0], b[3])).sum();
        if spans.is_empty() || length <= tolerance {
            return None;
        }
        let (from, to) = (spans[0][0], spans[spans.len() - 1][3]);
        let mut samples = vec![from];
        for b in &spans {
            samples.extend((1..=PER_SPAN).map(|i| bezier_point(b, i as f64 / PER_SPAN as f64)));
        }
        let open = !closed && dist(from, to) > tolerance;
        Some(Free {
            ends: open.then_some((from, to)),
            samples,
            area2: spans.iter().map(bezier_area2).sum(),
            path: Path::Spline { spans },
        })
    }

    /// The curve as a loop runs it.
    pub fn path(&self, forward: bool) -> Path {
        match &self.path {
            Path::Spline { spans } if !forward => Path::Spline {
                spans: reversed(spans),
            },
            other => other.clone(),
        }
    }

    /// The direction and bend with which it leaves its start, run forwards or backwards.
    pub fn leaves(&self, forward: bool) -> (f64, f64) {
        match &self.path {
            Path::Spline { spans } => {
                if forward {
                    start_of(&spans[0])
                } else {
                    start_of(&reversed(spans)[0])
                }
            }
            // A closed curve alone at its node: any two different directions do.
            _ => (if forward { 0.0 } else { std::f64::consts::PI }, 0.0),
        }
    }
}

fn samples(curve: &Curve<'_>) -> Vec<P2> {
    match *curve {
        Curve::Line { from, to } => vec![from, to],
        Curve::Round {
            center,
            radius,
            start,
            sweep,
            ..
        } => (0..=PER_SPAN)
            .map(|i| {
                let a = start + sweep * i as f64 / PER_SPAN as f64;
                [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
            })
            .collect(),
        Curve::Free(free) => free.samples.clone(),
    }
}

fn closed(curve: &Curve<'_>) -> bool {
    match curve {
        Curve::Line { .. } => false,
        Curve::Round { ends, .. } => ends.is_none(),
        Curve::Free(free) => free.ends.is_none(),
    }
}

fn distance_to_segment(p: P2, a: P2, b: P2) -> f64 {
    let d = sub(b, a);
    let length = d[0] * d[0] + d[1] * d[1];
    let t = if length > 0.0 {
        ((sub(p, a)[0] * d[0] + sub(p, a)[1] * d[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist(p, [a[0] + t * d[0], a[1] + t * d[1]])
}

/// Where segments `ab` and `cd` cross properly, or an end of one lies inside the other.
fn cut(a: P2, b: P2, c: P2, d: P2) -> Option<P2> {
    let (r, s) = (sub(b, a), sub(d, c));
    let denom = cross(r, s);
    if denom == 0.0 {
        return None;
    }
    let t = cross(sub(c, a), s) / denom;
    let u = cross(sub(c, a), r) / denom;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u))
        .then(|| [a[0] + t * r[0], a[1] + t * r[1]])
}

/// The low and high corners of a run of points.
fn bounds(points: &[P2]) -> (P2, P2) {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for p in points {
        for k in 0..2 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    (low, high)
}

/// The first free curve that crosses or touches another curve, or itself, away from ends
/// they share: its index and the other's.
pub(crate) fn crossing(curves: &[Curve<'_>], tolerance: f64) -> Option<(usize, usize)> {
    if !curves.iter().any(|c| matches!(c, Curve::Free(_))) {
        return None;
    }
    let lines: Vec<Vec<P2>> = curves.iter().map(samples).collect();
    let ends = |i: usize| -> Vec<P2> {
        if closed(&curves[i]) {
            Vec::new()
        } else {
            vec![lines[i][0], lines[i][lines[i].len() - 1]]
        }
    };
    // Low and high corners of each curve, so that curves far apart are not compared.
    let boxes: Vec<(P2, P2)> = lines.iter().map(|l| bounds(l)).collect();
    for i in 0..curves.len() {
        if !matches!(curves[i], Curve::Free(_)) {
            continue;
        }
        for j in 0..curves.len() {
            let (p, q) = (boxes[i], boxes[j]);
            if (0..2).any(|k| p.0[k] > q.1[k] + TOUCH || q.0[k] > p.1[k] + TOUCH) {
                continue;
            }
            let (a, b) = (&lines[i], &lines[j]);
            let (na, nb) = (a.len() - 1, b.len() - 1);
            // Ends the two have in common, with how near to them crossings are expected:
            // curves leaving a joint along the same tangent cross their sample lines there.
            let shared: Vec<(P2, f64)> = if i == j {
                Vec::new()
            } else {
                ends(i)
                    .into_iter()
                    .filter(|p| ends(j).iter().any(|q| dist(*p, *q) <= tolerance))
                    .map(|p| {
                        let step =
                            |l: &[P2]| dist(l[0], l[1]).max(dist(l[l.len() - 2], l[l.len() - 1]));
                        let near = [a, b]
                            .iter()
                            .filter(|l| l.len() > 2)
                            .map(|l| 2.0 * step(l))
                            .fold(TOUCH, f64::max);
                        (p, near)
                    })
                    .collect()
            };
            let joint = |x: P2| shared.iter().any(|(p, near)| dist(x, *p) <= *near);
            for s in 0..na {
                for t in 0..nb {
                    if i == j {
                        // Neighbouring pieces of one curve share a point.
                        let next = t <= s + 1 && s <= t + 1;
                        let wraps = closed(&curves[i]) && s.min(t) == 0 && s.max(t) == na - 1;
                        if t <= s || next || wraps {
                            continue;
                        }
                    }
                    let apart = (0..2).any(|k| {
                        a[s][k].max(a[s + 1][k]) < b[t][k].min(b[t + 1][k])
                            || b[t][k].max(b[t + 1][k]) < a[s][k].min(a[s + 1][k])
                    });
                    if !apart && cut(a[s], a[s + 1], b[t], b[t + 1]).is_some_and(|x| !joint(x)) {
                        return Some((i, j));
                    }
                }
            }
            // An end of the other curve resting on this one.
            if i != j {
                for p in ends(j) {
                    let at_own_end = ends(i).iter().any(|q| dist(p, *q) <= TOUCH);
                    if !at_own_end
                        && (0..na).any(|s| distance_to_segment(p, a[s], a[s + 1]) <= TOUCH)
                    {
                        return Some((i, j));
                    }
                }
            }
        }
    }
    None
}
