//! Trim and extend of ellipses and splines.
//!
//! What is left is the same curve with a shorter `trim` range (see `Geom`), never a new
//! curve through new points, so it keeps its shape exactly.

use std::f64::consts::TAU;

use collet_core::EntityId;

use super::cross::meet_curve;
use super::geom::{carrier, dist, within};
use super::offset_curve::{Curve, curve_of};
use super::{Edited, ToolError, Work, at_point, fail};
use crate::constraint::{Ref, Rule, Which};
use crate::entity::{Geom, P2};

/// Crossings nearer than this to the curve's own end (millimetres) do not cut it.
const END_GAP: f64 = 1e-3;
/// Places looked at along each span.
const SAMPLES: usize = 64;

/// The curve under an entity: the whole of it, and which part is drawn. Parameters are those
/// of `Geom`'s `trim`.
struct Under {
    whole: Curve,
    /// Parameter to span of `whole`.
    unit: f64,
    /// The whole curve's length in parameter.
    length: f64,
    closed: bool,
    drawn: Option<[f64; 2]>,
}

fn with_trim(geom: &Geom, trim: Option<[f64; 2]>) -> Geom {
    let mut out = geom.clone();
    if let Geom::Ellipse { trim: t, .. } | Geom::Spline { trim: t, .. } = &mut out {
        *t = trim;
    }
    out
}

impl Under {
    fn of(geom: &Geom) -> Option<Under> {
        let (unit, length, closed, drawn) = match geom {
            Geom::Ellipse { trim, .. } => (TAU / 4.0, TAU, true, *trim),
            Geom::Spline {
                points,
                closed,
                trim,
            } => {
                let spans = points.len() - usize::from(!closed);
                (1.0, spans as f64, *closed, *trim)
            }
            _ => return None,
        };
        // An arc of an ellipse is measured in the direction of its parameter, so the whole
        // one must be too.
        let whole = match with_trim(geom, None) {
            Geom::Ellipse {
                center,
                major,
                minor,
                ..
            } => super::offset_curve::ellipse_from(center, major, minor, false),
            other => curve_of(&other)?,
        };
        Some(Under {
            whole,
            unit,
            length,
            closed,
            drawn,
        })
    }

    fn point(&self, w: f64) -> P2 {
        let w = if self.closed {
            w.rem_euclid(self.length)
        } else {
            w
        };
        self.whole.point(w / self.unit)
    }

    /// How fast the point moves with the parameter at `w`.
    fn speed(&self, w: f64) -> f64 {
        let h = 1e-6;
        let (a, b) = if self.closed {
            (w - h, w + h)
        } else {
            ((w - h).max(0.0), (w + h).min(self.length))
        };
        (dist(self.point(a), self.point(b)) / (b - a)).max(1e-9)
    }

    /// The parameter of the point of the whole curve nearest `p`.
    fn param(&self, p: P2) -> f64 {
        let n = SAMPLES * self.whole.spans;
        let step = self.length / n as f64;
        let far = |w: f64| dist(self.point(w), p);
        let mut best = 0.0;
        for i in 1..=n {
            if far(i as f64 * step) < far(best) {
                best = i as f64 * step;
            }
        }
        let (mut lo, mut hi) = (best - step, best + step);
        if !self.closed {
            (lo, hi) = (lo.max(0.0), hi.min(self.length));
        }
        for _ in 0..80 {
            let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if far(a) < far(b) {
                hi = b;
            } else {
                lo = a;
            }
        }
        let w = 0.5 * (lo + hi);
        if self.closed {
            w.rem_euclid(self.length)
        } else {
            w
        }
    }
}

/// A place where another entity crosses the curve.
#[derive(Clone)]
struct Cut {
    w: f64,
    by: EntityId,
    at: P2,
}

/// Where two ellipses or splines cross.
fn meet_two(mine: &Under, theirs: &Curve) -> Vec<P2> {
    let other: Vec<P2> = (0..=SAMPLES * theirs.spans)
        .map(|i| theirs.point(i as f64 / SAMPLES as f64))
        .collect();
    let n = SAMPLES * mine.whole.spans;
    let step = mine.length / n as f64;
    let cross = |a: P2, b: P2| a[0] * b[1] - a[1] * b[0];
    let sub = |a: P2, b: P2| [a[0] - b[0], a[1] - b[1]];
    let mut out = Vec::new();
    for i in 0..n {
        let (a, b) = (
            mine.point(i as f64 * step),
            mine.point((i + 1) as f64 * step),
        );
        for (j, seg) in other.windows(2).enumerate() {
            let (r, s) = (sub(b, a), sub(seg[1], seg[0]));
            let denom = cross(r, s);
            if denom == 0.0 {
                continue;
            }
            let t = cross(sub(seg[0], a), s) / denom;
            let u = cross(sub(seg[0], a), r) / denom;
            if !(0.0..1.0).contains(&t) || !(0.0..1.0).contains(&u) {
                continue;
            }
            // Newton on the two parameters, from where the sample lines cross.
            let mut w = (i as f64 + t) * step;
            let mut v = (j as f64 + u) / SAMPLES as f64;
            for _ in 0..20 {
                let h = 1e-7;
                let gap = sub(mine.point(w), theirs.point(v));
                let dw = sub(mine.point(w + h), mine.point(w - h));
                let dv = sub(theirs.point(v + h), theirs.point(v - h));
                let (dw, dv) = (
                    [dw[0] / (2.0 * h), dw[1] / (2.0 * h)],
                    [-dv[0] / (2.0 * h), -dv[1] / (2.0 * h)],
                );
                let det = cross(dw, dv);
                if det.abs() < 1e-12 {
                    break;
                }
                w -= cross(gap, dv) / det;
                v -= cross(dw, gap) / det;
            }
            out.push(mine.point(w));
        }
    }
    out
}

/// Every crossing of the whole curve under `target` with the other curves of the sketch.
fn cuts(work: &Work<'_>, target: &EntityId, under: &Under, geom: &Geom) -> Vec<Cut> {
    let whole = with_trim(geom, None);
    let mut out: Vec<Cut> = Vec::new();
    for other in &work.sketch.entities {
        if &other.id == target {
            continue;
        }
        let found: Vec<P2> = match carrier(&other.geom) {
            Some(theirs) => meet_curve(&whole, theirs)
                .into_iter()
                .filter(|at| within(&other.geom, *at, END_GAP))
                .collect(),
            None => match curve_of(&other.geom) {
                Some(theirs) => meet_two(under, &theirs),
                None => continue,
            },
        };
        for at in found {
            out.push(Cut {
                w: under.param(at),
                by: other.id.clone(),
                at,
            });
        }
    }
    out.sort_by(|a, b| a.w.total_cmp(&b.w));
    out
}

/// Trims the piece of an ellipse or spline that lies under `at`.
pub(super) fn trim<'a>(mut work: Work<'a>, entity: &EntityId, at: P2) -> Result<Edited, ToolError> {
    let geom = work.geom(entity)?;
    let Some(under) = Under::of(&geom) else {
        return fail(format!("`{entity}` has no length"));
    };
    let all = cuts(&work, entity, &under, &geom);
    let length = under.length;
    let mut clicked = under.param(at);
    let [mut from, mut to] = match under.drawn {
        Some(range) => range,
        None if under.closed => {
            // A closed curve: what lies between the crossings on either side of the click
            // goes, and the rest is one piece.
            let mut distinct = all.clone();
            distinct.dedup_by(|a, b| dist(a.at, b.at) <= END_GAP);
            if distinct.len() > 1
                && dist(distinct[0].at, distinct[distinct.len() - 1].at) <= END_GAP
            {
                distinct.pop();
            }
            if distinct.len() < 2 {
                work.remove_entity(entity);
                work.note(format!(
                    "`{entity}` is crossed at fewer than two places, so it was removed"
                ));
                return Ok(work.finish());
            }
            let last = distinct[distinct.len() - 1].clone();
            let before = distinct
                .iter()
                .rev()
                .find(|c| c.w < clicked)
                .unwrap_or(&last);
            let after = distinct
                .iter()
                .find(|c| c.w > clicked)
                .unwrap_or(&distinct[0]);
            let (before, after) = (before.clone(), after.clone());
            let start = after.w;
            let end = if before.w > start {
                before.w
            } else {
                before.w + length
            };
            work.set_geom(entity, with_trim(&geom, Some([start, end])));
            work.join(
                Ref::Point(entity.clone(), Which::Start),
                &after.by,
                after.at,
            )?;
            work.join(
                Ref::Point(entity.clone(), Which::End),
                &before.by,
                before.at,
            )?;
            return Ok(work.finish());
        }
        None => [0.0, length],
    };
    // Parameters of a drawn part of a closed curve run on past its length.
    let onward = |w: f64| {
        if under.closed && w < from {
            w + length
        } else {
            w
        }
    };
    clicked = onward(clicked);
    if clicked > to {
        // Beyond the end: the nearer end decides.
        clicked = if clicked - to < from + length - clicked {
            to
        } else {
            from
        };
    }
    let inside: Vec<Cut> = all
        .into_iter()
        .map(|mut c| {
            c.w = onward(c.w);
            c
        })
        .filter(|c| {
            let gap = END_GAP / under.speed(c.w);
            c.w > from + gap && c.w < to - gap
        })
        .collect();
    let lo = inside
        .iter()
        .filter(|c| c.w < clicked)
        .max_by(|a, b| a.w.total_cmp(&b.w))
        .cloned();
    let hi = inside
        .iter()
        .filter(|c| c.w > clicked)
        .min_by(|a, b| a.w.total_cmp(&b.w))
        .cloned();
    let id = entity.clone();
    let reason = "they were on the trimmed end";
    // A range written for a closed curve starts within its first turn.
    let range = |a: f64, b: f64| {
        let turn = if under.closed && a >= length {
            length
        } else {
            0.0
        };
        Some([a - turn, b - turn])
    };
    match (lo, hi) {
        (None, None) => {
            work.remove_entity(entity);
            work.note(format!(
                "nothing crosses `{entity}` there, so it was removed"
            ));
        }
        (None, Some(hi)) => {
            from = hi.w;
            work.set_geom(entity, with_trim(&geom, range(from, to)));
            work.drop_where(reason, |c| at_point(c, &id, Which::Start));
            work.join(Ref::Point(id.clone(), Which::Start), &hi.by, hi.at)?;
        }
        (Some(lo), None) => {
            to = lo.w;
            work.set_geom(entity, with_trim(&geom, range(from, to)));
            work.drop_where(reason, |c| at_point(c, &id, Which::End));
            work.join(Ref::Point(id.clone(), Which::End), &lo.by, lo.at)?;
        }
        (Some(lo), Some(hi)) => {
            let construction = work.sketch.entity(entity).is_some_and(|e| e.construction);
            let far = work.add_entity(with_trim(&geom, range(hi.w, to)), construction)?;
            work.set_geom(entity, with_trim(&geom, range(from, lo.w)));
            let far_end = far.clone();
            work.repoint(|r| match r {
                Ref::Point(e, Which::End) if e == &id => {
                    Some(Ref::Point(far_end.clone(), Which::End))
                }
                _ => None,
            });
            tie(&mut work, &geom, &id, &far)?;
            work.join(Ref::Point(id.clone(), Which::End), &lo.by, lo.at)?;
            work.join(Ref::Point(far, Which::Start), &hi.by, hi.at)?;
        }
    }
    Ok(work.finish())
}

/// Holds two pieces of one curve to the same shape.
fn tie(
    work: &mut Work<'_>,
    geom: &Geom,
    first: &EntityId,
    far: &EntityId,
) -> Result<(), ToolError> {
    let pair = |w: Which| vec![Ref::Point(far.clone(), w), Ref::Point(first.clone(), w)];
    match geom {
        Geom::Spline { points, .. } => {
            for n in 1..=points.len() {
                work.relate(Rule::Coincident, pair(Which::Fit(n as u16)))?;
            }
        }
        _ => {
            work.relate(Rule::Coincident, pair(Which::Center))?;
            work.relate(Rule::Coincident, pair(Which::Major))?;
            // With the axes at a right angle, the other end need only be on the ellipse.
            work.relate(
                Rule::On,
                vec![
                    Ref::Point(far.clone(), Which::Minor),
                    Ref::Entity(first.clone()),
                ],
            )?;
        }
    }
    Ok(())
}

/// Lengthens a trimmed ellipse or spline at `end` to the next entity that crosses it.
pub(super) fn extend<'a>(
    mut work: Work<'a>,
    entity: &EntityId,
    end: Which,
) -> Result<Edited, ToolError> {
    let geom = work.geom(entity)?;
    let under = Under::of(&geom);
    let Some((under, [from, to])) = under.and_then(|u| u.drawn.map(|d| (u, d))) else {
        return fail(format!(
            "`{entity}` is not trimmed, so there is no end to extend"
        ));
    };
    let length = under.length;
    // How far a parameter lies beyond the end being extended.
    let beyond = |w: f64| {
        let d = if end == Which::End { w - to } else { from - w };
        if under.closed {
            d.rem_euclid(length)
        } else {
            d
        }
    };
    let free = length - (to - from);
    let next = cuts(&work, entity, &under, &geom)
        .into_iter()
        .filter(|c| {
            let d = beyond(c.w);
            let gap = END_GAP / under.speed(c.w);
            d > gap && (!under.closed || d < free - gap)
        })
        .min_by(|a, b| beyond(a.w).total_cmp(&beyond(b.w)));
    let Some(next) = next else {
        return fail(format!(
            "nothing lies beyond the {} of `{entity}` to extend it to",
            if end == Which::End { "end" } else { "start" }
        ));
    };
    let by = beyond(next.w);
    let (mut a, mut b) = if end == Which::End {
        (from, to + by)
    } else {
        (from - by, to)
    };
    if under.closed {
        let turn = (a / length).floor() * length;
        (a, b) = (a - turn, b - turn);
    }
    work.set_geom(entity, with_trim(&geom, Some([a, b])));
    let id = entity.clone();
    work.drop_where("they were on the extended end", |c| at_point(c, &id, end));
    work.join(Ref::Point(id, end), &next.by, next.at)?;
    Ok(work.finish())
}
