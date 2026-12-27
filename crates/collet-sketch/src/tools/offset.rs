//! Offset.

use std::f64::consts::PI;

use collet_core::{EntityId, IdSource};

use super::geom::{Carrier, add, cross, dist, dot, left, meet, scale, sub, sweep, unit};
use super::{Amount, Edited, Sketch, TOLERANCE, ToolError, Work, fail};
use crate::constraint::{Ref, Rule, Which};
use crate::entity::{Geom, P2};
use crate::profile::{Path, Segment};

/// One entity of the chain, run in the chain's direction.
#[derive(Debug, Clone)]
struct Run {
    geom: Geom,
    forward: bool,
}

impl Run {
    fn start(&self) -> P2 {
        match (self.geom.clone(), self.forward) {
            (Geom::Line { from, .. } | Geom::Arc { from, .. }, true) => from,
            (Geom::Line { to, .. } | Geom::Arc { to, .. }, false) => to,
            _ => [0.0, 0.0],
        }
    }

    fn end(&self) -> P2 {
        match (self.geom.clone(), self.forward) {
            (Geom::Line { to, .. } | Geom::Arc { to, .. }, true) => to,
            (Geom::Line { from, .. } | Geom::Arc { from, .. }, false) => from,
            _ => [0.0, 0.0],
        }
    }

    /// The direction of travel at a point of the run.
    fn heading(&self, p: P2) -> P2 {
        match self.geom {
            Geom::Arc { center, .. } => {
                let t = left(unit(sub(p, center)));
                if self.forward { t } else { scale(t, -1.0) }
            }
            _ => unit(sub(self.end(), self.start())),
        }
    }

    /// Twice the signed area the run adds to a closed loop.
    fn area2(&self) -> f64 {
        let (s, e) = (self.start(), self.end());
        let chord = cross(s, e);
        match self.geom {
            Geom::Arc { center, from, to } => {
                let r = dist(center, from);
                let phi = sweep(center, from, to);
                let bulge = r * r * (phi - phi.sin());
                chord + if self.forward { bulge } else { -bulge }
            }
            _ => chord,
        }
    }
}

/// The chain the entities form, in order: starting with the first entity as drawn and
/// growing at both ends.
fn chain(
    work: &Work<'_>,
    entities: &[EntityId],
) -> Result<(Vec<(EntityId, Run)>, bool), ToolError> {
    let near = |a: P2, b: P2| dist(a, b) <= 1e3 * TOLERANCE;
    let mut left_over: Vec<(EntityId, Geom)> = Vec::new();
    for (i, id) in entities.iter().enumerate() {
        if entities[..i].contains(id) {
            return fail(format!("`{id}` is named twice"));
        }
        let geom = work.geom(id)?;
        if !matches!(geom, Geom::Line { .. } | Geom::Arc { .. }) {
            return fail(format!(
                "`{id}` is not a line or an arc; offset a circle, ellipse or spline on its own"
            ));
        }
        left_over.push((id.clone(), geom));
    }
    let (id, geom) = left_over.remove(0);
    let mut runs = vec![(
        id,
        Run {
            geom,
            forward: true,
        },
    )];
    loop {
        let tail = runs[runs.len() - 1].1.end();
        let head = runs[0].1.start();
        let closed = runs.len() > 1 && near(tail, head);
        let found = (!closed)
            .then(|| {
                left_over.iter().position(|(_, g)| {
                    let r = Run {
                        geom: g.clone(),
                        forward: true,
                    };
                    near(r.start(), tail)
                        || near(r.end(), tail)
                        || near(r.start(), head)
                        || near(r.end(), head)
                })
            })
            .flatten();
        let Some(i) = found else { break };
        let (id, geom) = left_over.remove(i);
        let r = Run {
            geom: geom.clone(),
            forward: true,
        };
        if near(r.start(), tail) {
            runs.push((id, r));
        } else if near(r.end(), tail) {
            runs.push((
                id,
                Run {
                    geom,
                    forward: false,
                },
            ));
        } else if near(r.end(), head) {
            runs.insert(0, (id, r));
        } else {
            runs.insert(
                0,
                (
                    id,
                    Run {
                        geom,
                        forward: false,
                    },
                ),
            );
        }
    }
    if let Some((id, _)) = left_over.first() {
        return fail(format!(
            "`{id}` is not joined end to end with the others; offset one connected chain"
        ));
    }
    let closed = runs.len() > 1 && near(runs[runs.len() - 1].1.end(), runs[0].1.start());
    Ok((runs, closed))
}

/// Offsets a chain of lines and arcs joined end to end (or a single circle, ellipse or
/// spline, see `offset_curve.rs`) by `distance`.
///
/// Side: outward for a closed chain, to the left of the first entity (looking from its start
/// to its end) for an open one; `reverse` takes the other side. Corners that open up or
/// overlap are closed by extending or trimming the new entities to where they meet, as
/// SolidWorks does.
///
/// The copies are new entities, joined end to end. Each new line is `parallel` to its
/// original with a distance dimension carrying `distance.text`; each new arc is
/// `concentric` with its original and, where the original met its neighbour smoothly,
/// `tangent` to the new neighbour. An arc with no smooth neighbour, and a circle, keep
/// their radius only as drawn (the solver has no "offset" relation); the notes say which.
pub fn offset(
    sketch: &Sketch,
    entities: &[EntityId],
    distance: &Amount,
    reverse: bool,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    let d = distance.value;
    if !(d.is_finite() && d > 0.0) {
        return fail("the distance must be more than zero");
    }
    if entities.is_empty() {
        return fail("name the entities to offset");
    }
    if let [only] = entities
        && let Geom::Circle { center, radius } = work.geom(only)?
    {
        let r = if reverse { radius - d } else { radius + d };
        if r <= TOLERANCE {
            return fail(format!("the circle `{only}` is smaller than the distance"));
        }
        let construction = work.sketch.entity(only).is_some_and(|e| e.construction);
        let copy = work.add_entity(Geom::Circle { center, radius: r }, construction)?;
        work.relate(
            Rule::Concentric,
            vec![Ref::Entity(only.clone()), Ref::Entity(copy.clone())],
        )?;
        work.note(format!(
            "`{copy}` is concentric with `{only}`; its radius is not tied to the original's"
        ));
        return Ok(work.finish());
    }
    if let [only] = entities
        && matches!(work.geom(only)?, Geom::Ellipse { .. } | Geom::Spline { .. })
    {
        return super::offset_curve::offset(work, only, distance, reverse);
    }
    let (runs, closed) = chain(&work, entities)?;
    let area: f64 = runs.iter().map(|(_, r)| r.area2()).sum();
    // How far to the left of travel each run moves.
    let mut l = if closed && area > 0.0 { -d } else { d };
    if reverse {
        l = -l;
    }

    // Each run moved, as (start, end, centre and radius for an arc).
    struct Moved {
        start: P2,
        end: P2,
        round: Option<(P2, f64)>,
    }
    let mut moved: Vec<Moved> = Vec::with_capacity(runs.len());
    for (id, run) in &runs {
        let (s, e) = (run.start(), run.end());
        moved.push(match run.geom {
            Geom::Arc { center, from, .. } => {
                let r = dist(center, from);
                let r2 = if run.forward { r - l } else { r + l };
                if r2 <= TOLERANCE {
                    return fail(format!(
                        "the arc `{id}` would shrink to nothing; use a smaller distance"
                    ));
                }
                let at = |p: P2| add(center, scale(unit(sub(p, center)), r2));
                Moved {
                    start: at(s),
                    end: at(e),
                    round: Some((center, r2)),
                }
            }
            _ => {
                let n = scale(left(unit(sub(e, s))), l);
                Moved {
                    start: add(s, n),
                    end: add(e, n),
                    round: None,
                }
            }
        });
    }
    let carrier = |m: &Moved| match m.round {
        Some((center, radius)) => Carrier::Circle { center, radius },
        None => Carrier::Line {
            at: m.start,
            dir: unit(sub(m.end, m.start)),
        },
    };
    let joints: Vec<(usize, usize)> = (0..runs.len())
        .filter_map(|i| {
            let j = i + 1;
            if j < runs.len() {
                Some((i, j))
            } else if closed {
                Some((i, 0))
            } else {
                None
            }
        })
        .collect();
    for &(i, j) in &joints {
        let (e, s) = (moved[i].end, moved[j].start);
        if dist(e, s) <= 1e3 * TOLERANCE {
            continue;
        }
        let guess = scale(add(e, s), 0.5);
        let corner = meet(carrier(&moved[i]), carrier(&moved[j]))
            .into_iter()
            .min_by(|a, b| dist(*a, guess).total_cmp(&dist(*b, guess)));
        let Some(corner) = corner else {
            return fail(format!(
                "the offsets of `{}` and `{}` do not meet; use a smaller distance",
                runs[i].0, runs[j].0
            ));
        };
        moved[i].end = corner;
        moved[j].start = corner;
    }

    // New entities, drawn the way their originals are.
    let mut copies: Vec<EntityId> = Vec::with_capacity(runs.len());
    for ((id, run), m) in runs.iter().zip(&moved) {
        let (from, to) = if run.forward {
            (m.start, m.end)
        } else {
            (m.end, m.start)
        };
        let geom = match (run.geom.clone(), m.round) {
            (
                Geom::Arc {
                    center,
                    from: f0,
                    to: t0,
                },
                Some((_, _)),
            ) => {
                let before = sweep(center, f0, t0);
                let after = sweep(center, from, to);
                if (before - after).abs() > PI {
                    return fail(format!(
                        "the offset of the arc `{id}` turns inside out; use a smaller distance"
                    ));
                }
                Geom::Arc { center, from, to }
            }
            (Geom::Line { from: f0, to: t0 }, _) => {
                if dot(sub(to, from), sub(t0, f0)) <= 0.0 || dist(from, to) <= TOLERANCE {
                    return fail(format!(
                        "the offset of the line `{id}` vanishes; use a smaller distance"
                    ));
                }
                Geom::Line { from, to }
            }
            _ => unreachable!("chains hold lines and arcs"),
        };
        let construction = work.sketch.entity(id).is_some_and(|e| e.construction);
        copies.push(work.add_entity(geom, construction)?);
    }

    let end_of = |run: &Run| {
        if run.forward {
            Which::End
        } else {
            Which::Start
        }
    };
    let start_of = |run: &Run| {
        if run.forward {
            Which::Start
        } else {
            Which::End
        }
    };
    for &(i, j) in &joints {
        work.relate(
            Rule::Coincident,
            vec![
                Ref::Point(copies[i].clone(), end_of(&runs[i].1)),
                Ref::Point(copies[j].clone(), start_of(&runs[j].1)),
            ],
        )?;
    }
    let smooth = |i: usize, j: usize| {
        let p = runs[i].1.end();
        let (a, b) = (runs[i].1.heading(p), runs[j].1.heading(p));
        cross(a, b).abs() < 1e-6 && dot(a, b) > 0.0
    };
    for (k, (id, run)) in runs.iter().enumerate() {
        let original = Ref::Entity(id.clone());
        let copy = Ref::Entity(copies[k].clone());
        match run.geom {
            Geom::Line { .. } => {
                work.relate(Rule::Parallel, vec![original.clone(), copy])?;
                work.dimension(
                    Rule::Distance,
                    vec![Ref::Point(copies[k].clone(), Which::Start), original],
                    &distance.text,
                )?;
            }
            Geom::Arc { center, from, .. } => {
                let smooth_joints: Vec<(usize, usize)> = joints
                    .iter()
                    .copied()
                    .filter(|&(i, j)| (i == k || j == k) && i != j && smooth(i, j))
                    .collect();
                let other = |(i, j): (usize, usize)| if i == k { j } else { i };
                if let [first, second] = smooth_joints[..] {
                    // Tangent at both ends places the arc but for its size; the radius is a
                    // dimension that adds the distance to the original's. (Concentric as
                    // well would pin the ends twice over, where lines only touch.)
                    for pair in [first, second] {
                        work.relate(
                            Rule::Tangent,
                            vec![copy.clone(), Ref::Entity(copies[other(pair)].clone())],
                        )?;
                    }
                    let r = dist(center, from);
                    let Some((_, r2)) = moved[k].round else {
                        unreachable!("an arc moves as an arc")
                    };
                    let base = work
                        .sketch
                        .dimensions
                        .iter()
                        .find(|c| c.of == [original.clone()])
                        .and_then(|c| match c.rule {
                            Rule::Radius => c.value.clone().map(|v| format!("({v})")),
                            Rule::Diameter => c.value.clone().map(|v| format!("({v}) / 2")),
                            _ => None,
                        })
                        .unwrap_or_else(|| format!("{r} mm"));
                    let sign = if r2 > r { "+" } else { "-" };
                    work.dimension(
                        Rule::Radius,
                        vec![copy],
                        &format!("{base} {sign} ({})", distance.text),
                    )?;
                } else {
                    work.relate(Rule::Concentric, vec![original, copy.clone()])?;
                    match smooth_joints.first() {
                        Some(&pair) => work.relate(
                            Rule::Tangent,
                            vec![copy, Ref::Entity(copies[other(pair)].clone())],
                        )?,
                        None => work.note(format!(
                            "the radius of `{}` is not tied to `{id}`'s",
                            copies[k]
                        )),
                    }
                }
            }
            _ => unreachable!("chains hold lines and arcs"),
        }
    }
    Ok(work.finish())
}

/// The chain moved `distance` millimetres to the left of its direction of travel.
///
/// This is the geometry of [`offset`] without adding entities to a sketch. Positive
/// `distance` is to the left, which is inward for a counter-clockwise loop. `closed` joins
/// the last segment to the first. Each result keeps the source entity's id. A single circle
/// shrinks by `distance` (positive is inward). A zero distance returns the chain unchanged.
pub fn offset_paths(
    segments: &[Segment],
    distance: f64,
    closed: bool,
) -> Result<Vec<Segment>, String> {
    if segments.is_empty() {
        return Err("there is nothing to offset".to_owned());
    }
    if distance.abs() <= TOLERANCE {
        return Ok(segments.to_vec());
    }
    if let [only] = segments
        && let Path::Circle { center, radius } = only.path
    {
        if !closed {
            return Err(format!("the circle `{}` is already closed", only.entity));
        }
        let radius = radius - distance;
        if radius <= TOLERANCE {
            return Err(format!(
                "the circle `{}` would shrink to nothing; use a smaller thickness",
                only.entity
            ));
        }
        return Ok(vec![Segment {
            entity: only.entity.clone(),
            path: Path::Circle { center, radius },
        }]);
    }
    if segments
        .iter()
        .any(|segment| matches!(segment.path, Path::Circle { .. }))
    {
        return Err("a circle cannot be part of a chain".to_owned());
    }
    if let Some(segment) = segments
        .iter()
        .find(|segment| matches!(segment.path, Path::Ellipse { .. } | Path::Spline { .. }))
    {
        return Err(free_refusal(&segment.entity));
    }

    let mut moved = Vec::with_capacity(segments.len());
    for segment in segments {
        moved.push(shift_segment(segment, distance)?);
    }
    let carrier_of = |m: &OffsetPiece| match m.round {
        Some((center, radius)) => Carrier::Circle { center, radius },
        None => Carrier::Line {
            at: m.start,
            dir: unit(sub(m.end, m.start)),
        },
    };
    let joints: Vec<(usize, usize)> = (0..segments.len())
        .filter_map(|i| {
            let j = i + 1;
            if j < segments.len() {
                Some((i, j))
            } else if closed {
                Some((i, 0))
            } else {
                None
            }
        })
        .collect();
    for &(i, j) in &joints {
        let (end, start) = (moved[i].end, moved[j].start);
        if dist(end, start) <= 1e3 * TOLERANCE {
            continue;
        }
        let guess = scale(add(end, start), 0.5);
        let corner = meet(carrier_of(&moved[i]), carrier_of(&moved[j]))
            .into_iter()
            .min_by(|a, b| dist(*a, guess).total_cmp(&dist(*b, guess)));
        let Some(corner) = corner else {
            return Err(format!(
                "the offsets of `{}` and `{}` do not meet; use a smaller thickness",
                segments[i].entity, segments[j].entity
            ));
        };
        moved[i].end = corner;
        moved[j].start = corner;
    }

    let mut out = Vec::with_capacity(segments.len());
    for (segment, moved) in segments.iter().zip(&moved) {
        let path = match segment.path {
            Path::Line { from, to } => {
                if dot(sub(moved.end, moved.start), sub(to, from)) <= 0.0
                    || dist(moved.start, moved.end) <= TOLERANCE
                {
                    return Err(format!(
                        "the offset of `{}` vanishes; use a smaller thickness",
                        segment.entity
                    ));
                }
                Path::Line {
                    from: moved.start,
                    to: moved.end,
                }
            }
            Path::Arc { center, ccw, .. } => Path::Arc {
                center,
                from: moved.start,
                to: moved.end,
                ccw,
            },
            Path::Circle { .. } | Path::Ellipse { .. } | Path::Spline { .. } => {
                unreachable!("closed and free curves are handled above")
            }
        };
        out.push(Segment {
            entity: segment.entity.clone(),
            path,
        });
    }
    Ok(out)
}

/// One segment after it has been moved, before corners are extended to meet.
struct OffsetPiece {
    start: P2,
    end: P2,
    /// Centre and radius when the segment is an arc.
    round: Option<(P2, f64)>,
}

/// Moves one segment to the left of its direction of travel, without trimming corners.
fn shift_segment(segment: &Segment, distance: f64) -> Result<OffsetPiece, String> {
    match segment.path {
        Path::Line { from, to } => {
            if dist(from, to) <= TOLERANCE {
                return Err(format!("`{}` has no length", segment.entity));
            }
            let normal = scale(left(unit(sub(to, from))), distance);
            Ok(OffsetPiece {
                start: add(from, normal),
                end: add(to, normal),
                round: None,
            })
        }
        Path::Arc {
            center,
            from,
            to,
            ccw,
        } => {
            let radius = dist(center, from);
            // Left of a counter-clockwise arc is toward the centre.
            let radius = if ccw {
                radius - distance
            } else {
                radius + distance
            };
            if radius <= TOLERANCE {
                return Err(format!(
                    "the arc `{}` would shrink to nothing; use a smaller thickness",
                    segment.entity
                ));
            }
            let at = |point: P2| add(center, scale(unit(sub(point, center)), radius));
            Ok(OffsetPiece {
                start: at(from),
                end: at(to),
                round: Some((center, radius)),
            })
        }
        Path::Circle { .. } => Err(format!(
            "the circle `{}` cannot be part of a chain",
            segment.entity
        )),
        Path::Ellipse { .. } | Path::Spline { .. } => Err(free_refusal(&segment.entity)),
    }
}

fn free_refusal(entity: &EntityId) -> String {
    format!("`{entity}` is an ellipse or a spline, which cannot be offset yet")
}
