//! Trim and extend.

use std::f64::consts::TAU;

use collet_core::{EntityId, IdSource};

use super::cross::meet_curve;
use super::geom::{carrier, meet, param, per_mm, span, within};
use super::{Edited, Sketch, ToolError, Work, at_point, fail, needs_length, whole};
use crate::constraint::{Ref, Rule, Which};
use crate::entity::{Geom, P2};

/// Crossings nearer than this to an entity's own end (millimetres) do not cut it.
const END_GAP: f64 = 1e-3;

/// A place where another entity crosses the one being edited.
#[derive(Debug, Clone)]
struct Crossing {
    /// The parameter on the edited entity.
    u: f64,
    by: EntityId,
    at: P2,
}

/// Every crossing of `target` with the other curves of the sketch, within both extents
/// when `extended` is false, within the other's only when it is true.
fn crossings(work: &Work<'_>, target: &EntityId, geom: &Geom, extended: bool) -> Vec<Crossing> {
    let Some(mine) = carrier(geom) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for other in &work.sketch.entities {
        if &other.id == target {
            continue;
        }
        let found = match carrier(&other.geom) {
            Some(theirs) => meet(mine, theirs)
                .into_iter()
                .filter(|at| within(&other.geom, *at, END_GAP))
                .collect(),
            None => meet_curve(&other.geom, mine),
        };
        for at in found {
            if extended || within(geom, at, END_GAP) {
                out.push(Crossing {
                    u: param(geom, at),
                    by: other.id.clone(),
                    at,
                });
            }
        }
    }
    out
}

fn with_start(geom: Geom, at: P2) -> Geom {
    match geom {
        Geom::Line { to, .. } => Geom::Line { from: at, to },
        Geom::Arc { center, to, .. } => Geom::Arc {
            center,
            from: at,
            to,
        },
        other => other,
    }
}

fn with_end(geom: Geom, at: P2) -> Geom {
    match geom {
        Geom::Line { from, .. } => Geom::Line { from, to: at },
        Geom::Arc { center, from, .. } => Geom::Arc {
            center,
            from,
            to: at,
        },
        other => other,
    }
}

/// Trims the piece of `entity` that lies under `at`, between the nearest places where other
/// entities cross it.
///
/// - No crossing: the entity is removed.
/// - The piece reaches one end: the entity keeps its id and the rest of its length.
/// - The piece is in the middle: the entity keeps its id on the piece nearer its start; the
///   piece nearer its end gets a new id, takes over the relations on the old end, and is
///   held in line with the first (`on` both ends for a line, `concentric` and `equal` for an
///   arc).
/// - A circle crossed at two or more places becomes an arc with the circle's id; crossed
///   fewer times, it is removed.
pub fn trim(
    sketch: &Sketch,
    entity: &EntityId,
    at: P2,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    let geom = work.geom(entity)?;
    if matches!(geom, Geom::Ellipse { .. } | Geom::Spline { .. }) {
        work.unlink(entity);
        return super::trim_curve::trim(work, entity, at);
    }
    if matches!(geom, Geom::Text { .. }) {
        return fail(format!("`{entity}` is text, which cannot be trimmed"));
    }
    if matches!(geom, Geom::Point { .. }) {
        return fail(format!("`{entity}` is a point; there is nothing to trim"));
    }
    let gap = END_GAP * per_mm(&geom);
    let full = span(&geom);
    let mut cuts: Vec<Crossing> = crossings(&work, entity, &geom, false);
    if let Geom::Circle { .. } = geom {
        cuts.sort_by(|a, b| a.u.total_cmp(&b.u));
        cuts.dedup_by(|a, b| (a.u - b.u).abs() < gap);
        if cuts.len() > 1 && (cuts[0].u + TAU - cuts[cuts.len() - 1].u) < gap {
            cuts.pop();
        }
        if cuts.len() < 2 {
            work.remove_entity(entity);
            work.note(format!(
                "`{entity}` is crossed at fewer than two places, so it was removed"
            ));
            return Ok(work.finish());
        }
        let u = param(&geom, at);
        let before = cuts
            .iter()
            .rev()
            .find(|c| c.u < u)
            .unwrap_or(&cuts[cuts.len() - 1]);
        let after = cuts.iter().find(|c| c.u > u).unwrap_or(&cuts[0]);
        let (before, after) = (before.clone(), after.clone());
        let Geom::Circle { center, .. } = geom else {
            unreachable!()
        };
        work.set_geom(
            entity,
            Geom::Arc {
                center,
                from: after.at,
                to: before.at,
            },
        );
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

    cuts.retain(|c| c.u > gap && c.u < full - gap);
    let mut u = param(&geom, at);
    if let Geom::Arc { .. } = geom
        && u > full
    {
        // Beyond the end: the nearer end decides.
        u = if u - full < TAU - u { full } else { 0.0 };
    }
    let lo = cuts
        .iter()
        .filter(|c| c.u < u)
        .max_by(|a, b| a.u.total_cmp(&b.u))
        .cloned();
    let hi = cuts
        .iter()
        .filter(|c| c.u > u)
        .min_by(|a, b| a.u.total_cmp(&b.u))
        .cloned();
    let is_line = matches!(geom, Geom::Line { .. });
    let id = entity.clone();
    let length_note = "their entity changed length";
    match (lo, hi) {
        (None, None) => {
            work.remove_entity(entity);
            work.note(format!(
                "nothing crosses `{entity}` there, so it was removed"
            ));
        }
        (None, Some(hi)) => {
            work.set_geom(entity, with_start(geom, hi.at));
            work.drop_where("they were on the trimmed end", |c| {
                at_point(c, &id, Which::Start)
            });
            if is_line {
                work.drop_where(length_note, |c| needs_length(c, &id));
            }
            work.join(Ref::Point(id.clone(), Which::Start), &hi.by, hi.at)?;
        }
        (Some(lo), None) => {
            work.set_geom(entity, with_end(geom, lo.at));
            work.drop_where("they were on the trimmed end", |c| {
                at_point(c, &id, Which::End)
            });
            if is_line {
                work.drop_where(length_note, |c| needs_length(c, &id));
            }
            work.join(Ref::Point(id.clone(), Which::End), &lo.by, lo.at)?;
        }
        (Some(lo), Some(hi)) => {
            let construction = work.sketch.entity(entity).is_some_and(|e| e.construction);
            let far = work.add_entity(with_start(geom.clone(), hi.at), construction)?;
            work.set_geom(entity, with_end(geom, lo.at));
            // Entities joined to the old end now meet the far piece.
            let joined: Vec<EntityId> = work
                .sketch
                .constraints
                .iter()
                .filter(|c| c.rule == Rule::Coincident && at_point(c, &id, Which::End))
                .flat_map(|c| c.of.iter().filter_map(Ref::entity).cloned())
                .filter(|e| e != &id)
                .collect();
            let far_end = far.clone();
            work.repoint(|r| match r {
                Ref::Point(e, Which::End) if e == &id => {
                    Some(Ref::Point(far_end.clone(), Which::End))
                }
                _ => None,
            });
            // A tangency written with that joint follows it to the far piece.
            let tangent_ids: Vec<_> = work
                .sketch
                .constraints
                .iter()
                .filter(|c| {
                    c.rule == Rule::Tangent
                        && whole(c, &id)
                        && c.of
                            .iter()
                            .any(|r| r.entity().is_some_and(|e| joined.contains(e)))
                })
                .map(|c| c.id.clone())
                .collect();
            if !tangent_ids.is_empty() {
                let (from, to) = (id.clone(), far.clone());
                for c in work.sketch.constraints.iter_mut() {
                    if tangent_ids.contains(&c.id) {
                        for r in c.of.iter_mut() {
                            if r == &Ref::Entity(from.clone()) {
                                *r = Ref::Entity(to.clone());
                            }
                        }
                    }
                }
                for c in &tangent_ids {
                    work.mark_changed(c.to_string());
                }
            }
            if is_line {
                work.drop_where(length_note, |c| needs_length(c, &id));
                work.relate(
                    Rule::On,
                    vec![
                        Ref::Point(far.clone(), Which::Start),
                        Ref::Entity(id.clone()),
                    ],
                )?;
                work.relate(
                    Rule::On,
                    vec![Ref::Point(far.clone(), Which::End), Ref::Entity(id.clone())],
                )?;
            } else {
                work.relate(
                    Rule::Concentric,
                    vec![Ref::Entity(far.clone()), Ref::Entity(id.clone())],
                )?;
                work.relate(
                    Rule::Equal,
                    vec![Ref::Entity(far.clone()), Ref::Entity(id.clone())],
                )?;
            }
            work.join(Ref::Point(id.clone(), Which::End), &lo.by, lo.at)?;
            work.join(Ref::Point(far, Which::Start), &hi.by, hi.at)?;
        }
    }
    Ok(work.finish())
}

/// Of the crossings at the same place as `chosen`, one at the end of its entity, so that
/// the join is a `coincident` with that end rather than `on` the entity.
fn prefer_ends(work: &Work<'_>, all: &[Crossing], chosen: Crossing) -> Crossing {
    all.iter()
        .filter(|c| super::geom::dist(c.at, chosen.at) <= END_GAP)
        .find(|c| {
            work.sketch.entity(&c.by).is_some_and(|e| {
                super::geom::ends(&e.geom)
                    .iter()
                    .any(|(_, p)| super::geom::dist(*p, c.at) <= END_GAP)
            })
        })
        .cloned()
        .unwrap_or(chosen)
}

/// Extends one end of a line or arc to the nearest entity it meets beyond that end. The
/// entity keeps its id; relations on the moved end go, as do those that depend on a line's
/// length; the new end is joined to the entity it reaches.
pub fn extend(
    sketch: &Sketch,
    entity: &EntityId,
    end: Which,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    if !matches!(end, Which::Start | Which::End) {
        return fail("extend the `start` or the `end`");
    }
    let geom = work.geom(entity)?;
    if matches!(geom, Geom::Ellipse { .. } | Geom::Spline { .. }) {
        return super::trim_curve::extend(work, entity, end);
    }
    if matches!(geom, Geom::Text { .. }) {
        return fail(format!("`{entity}` is text, which cannot be extended"));
    }
    let full = span(&geom);
    let gap = END_GAP * per_mm(&geom);
    let all = crossings(&work, entity, &geom, true);
    let target = match geom {
        Geom::Line { .. } => {
            let beyond = all.clone().into_iter().filter(|c| match end {
                Which::End => c.u > 1.0 + gap,
                _ => c.u < -gap,
            });
            match end {
                Which::End => beyond.min_by(|a, b| a.u.total_cmp(&b.u)),
                _ => beyond.max_by(|a, b| a.u.total_cmp(&b.u)),
            }
        }
        Geom::Arc { .. } => {
            let beyond = all
                .clone()
                .into_iter()
                .filter(|c| c.u > full + gap && c.u < TAU - gap);
            match end {
                Which::End => beyond.min_by(|a, b| a.u.total_cmp(&b.u)),
                _ => beyond.max_by(|a, b| a.u.total_cmp(&b.u)),
            }
        }
        _ => return fail(format!("`{entity}` has no ends to extend")),
    };
    let target = target.map(|t| prefer_ends(&work, &all, t));
    let Some(target) = target else {
        return fail(format!(
            "nothing lies beyond the {} of `{entity}` to extend it to",
            if end == Which::End { "end" } else { "start" }
        ));
    };
    let moved = match end {
        Which::End => with_end(geom.clone(), target.at),
        _ => with_start(geom.clone(), target.at),
    };
    work.set_geom(entity, moved);
    let id = entity.clone();
    work.drop_where("they were on the extended end", |c| at_point(c, &id, end));
    if matches!(geom, Geom::Line { .. }) {
        work.drop_where("their entity changed length", |c| needs_length(c, &id));
    }
    work.join(Ref::Point(id, end), &target.by, target.at)?;
    Ok(work.finish())
}
