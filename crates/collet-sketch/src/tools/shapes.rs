//! Slots and polygons: shapes made whole, with their relations.

use std::f64::consts::TAU;

use collet_core::IdSource;

use super::geom::{add, angle_of, dist, left, polar, scale, sub, unit};
use super::{Amount, Edited, Sketch, ToolError, Work, fail};
use crate::constraint::{Ref, Rule, Which};
use crate::entity::{Geom, P2};

/// A straight slot whose arc centres are `from` and `to`, `width` across.
///
/// Adds, in this order: a construction centre line from `from` to `to`, the two straight
/// sides, and the two end arcs (at `to`, then at `from`). Relations: the sides and arcs are
/// joined end to end and tangent, the arc centres are on the centre line's ends, the arcs
/// are equal, and the first arc's diameter is a dimension carrying `width.text`. What is
/// left free is where the centre line is (four degrees of freedom).
pub fn slot(
    sketch: &Sketch,
    from: P2,
    to: P2,
    width: &Amount,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    if dist(from, to) < 1e-6 {
        return fail("the slot's two centres are at the same place");
    }
    if !(width.value.is_finite() && width.value > 0.0) {
        return fail("the width must be more than zero");
    }
    let r = width.value / 2.0;
    let n = scale(left(unit(sub(to, from))), r);
    let center_line = work.add_entity(Geom::Line { from, to }, true)?;
    let bottom = work.add_entity(
        Geom::Line {
            from: sub(from, n),
            to: sub(to, n),
        },
        false,
    )?;
    let top = work.add_entity(
        Geom::Line {
            from: add(to, n),
            to: add(from, n),
        },
        false,
    )?;
    let at_to = work.add_entity(
        Geom::Arc {
            center: to,
            from: sub(to, n),
            to: add(to, n),
        },
        false,
    )?;
    let at_from = work.add_entity(
        Geom::Arc {
            center: from,
            from: add(from, n),
            to: sub(from, n),
        },
        false,
    )?;
    let p = |e: &collet_core::EntityId, w: Which| Ref::Point(e.clone(), w);
    let whole = |e: &collet_core::EntityId| Ref::Entity(e.clone());
    for (a, b) in [
        (p(&bottom, Which::End), p(&at_to, Which::Start)),
        (p(&at_to, Which::End), p(&top, Which::Start)),
        (p(&top, Which::End), p(&at_from, Which::Start)),
        (p(&at_from, Which::End), p(&bottom, Which::Start)),
        (p(&at_from, Which::Center), p(&center_line, Which::Start)),
        (p(&at_to, Which::Center), p(&center_line, Which::End)),
    ] {
        work.relate(Rule::Coincident, vec![a, b])?;
    }
    for (line, arc) in [
        (&bottom, &at_to),
        (&top, &at_to),
        (&top, &at_from),
        (&bottom, &at_from),
    ] {
        work.relate(Rule::Tangent, vec![whole(line), whole(arc)])?;
    }
    work.relate(Rule::Equal, vec![whole(&at_to), whole(&at_from)])?;
    work.dimension(Rule::Diameter, vec![whole(&at_to)], &width.text)?;
    Ok(work.finish())
}

/// A straight slot drawn from its middle: `center` and one arc centre `to`.
///
/// As [`slot`], with a construction point added last at the middle of the centre line.
pub fn center_slot(
    sketch: &Sketch,
    center: P2,
    to: P2,
    width: &Amount,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let from = sub(scale(center, 2.0), to);
    let mut made = slot(sketch, from, to, width, ids)?;
    let line: collet_core::EntityId = made.added[0]
        .parse()
        .map_err(|_| ToolError("the centre line has no id".to_owned()))?;
    let mut work = Work::new(&made.sketch, ids);
    let point = work.add_entity(Geom::Point { at: center }, true)?;
    work.relate(Rule::Midpoint, vec![Ref::Entity(point), Ref::Entity(line)])?;
    let rest = work.finish();
    made.sketch = rest.sketch;
    made.added.extend(rest.added);
    Ok(made)
}

/// An arc slot about `center`: the arc centres of its ends are on the circle through `from`,
/// the first at `from` and the second towards `to`, counter-clockwise (or clockwise).
///
/// Adds, in this order: the outer and inner arcs and the two end arcs (at the second end,
/// then at the first). The sides are concentric, the ends join and touch them (which makes
/// the ends equal), and the second end's diameter is a dimension carrying `width.text`.
/// What is left free is the centre, the radius and the two ends.
pub fn arc_slot(
    sketch: &Sketch,
    center: P2,
    from: P2,
    to: P2,
    clockwise: bool,
    width: &Amount,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    let radius = dist(center, from);
    if radius < 1e-6 || dist(center, to) < 1e-6 {
        return fail("an end of the slot is at its centre");
    }
    if !(width.value.is_finite() && width.value > 0.0) {
        return fail("the width must be more than zero");
    }
    let r = width.value / 2.0;
    if r >= radius - 1e-6 {
        return fail("the width must be less than the diameter of the centre arc");
    }
    // Always built counter-clockwise; clockwise is the same slot from its other end.
    let (mut start, mut end) = (angle_of(center, from), angle_of(center, to));
    if clockwise {
        (start, end) = (end, start);
    }
    let sweep = (end - start).rem_euclid(TAU);
    if sweep < 1e-6 || sweep * radius + width.value > TAU * radius - 1e-6 {
        return fail("the ends of the slot meet: move the second end");
    }
    let end = start + sweep;
    let arc = |about: P2, size: f64, a: f64, b: f64| Geom::Arc {
        center: about,
        from: polar(about, size, a),
        to: polar(about, size, b),
    };
    let first = polar(center, radius, start);
    let second = polar(center, radius, end);
    let half = TAU / 2.0;
    let outer = work.add_entity(arc(center, radius + r, start, end), false)?;
    let inner = work.add_entity(arc(center, radius - r, start, end), false)?;
    let at_second = work.add_entity(arc(second, r, end, end + half), false)?;
    let at_first = work.add_entity(arc(first, r, start + half, start + TAU), false)?;
    let p = |e: &collet_core::EntityId, w: Which| Ref::Point(e.clone(), w);
    let whole = |e: &collet_core::EntityId| Ref::Entity(e.clone());
    for (a, b) in [
        (p(&outer, Which::End), p(&at_second, Which::Start)),
        (p(&at_second, Which::End), p(&inner, Which::End)),
        (p(&inner, Which::Start), p(&at_first, Which::Start)),
        (p(&at_first, Which::End), p(&outer, Which::Start)),
    ] {
        work.relate(Rule::Coincident, vec![a, b])?;
    }
    work.relate(Rule::Concentric, vec![whole(&outer), whole(&inner)])?;
    for (side, end) in [
        (&outer, &at_second),
        (&inner, &at_second),
        (&outer, &at_first),
        (&inner, &at_first),
    ] {
        work.relate(Rule::Tangent, vec![whole(side), whole(end)])?;
    }
    // The ends are equal already: the two sides are concentric and each end touches both.
    work.dimension(Rule::Diameter, vec![whole(&at_second)], &width.text)?;
    Ok(work.finish())
}

/// A regular polygon of `sides` sides about `center`, with a corner at `corner`. With
/// `inside`, a second construction circle touching the sides is added too (SolidWorks'
/// "inscribed circle"), for dimensioning across the flats.
///
/// Adds a construction circle through the corners first, then the sides in counter-clockwise
/// order starting at `corner`. Relations: the sides are joined end to end, every corner is
/// `on` the circle, and every side is `equal` to the first. What is left free is the
/// centre, the size and the turn (four degrees of freedom).
pub fn polygon(
    sketch: &Sketch,
    center: P2,
    corner: P2,
    sides: usize,
    inside: bool,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    if !(3..=64).contains(&sides) {
        return fail("a polygon has 3 to 64 sides");
    }
    let radius = dist(center, corner);
    if radius < 1e-6 {
        return fail("the corner is at the centre");
    }
    let start = angle_of(center, corner);
    let at = |k: usize| {
        if k.is_multiple_of(sides) {
            corner
        } else {
            polar(center, radius, start + TAU * k as f64 / sides as f64)
        }
    };
    let circle = work.add_entity(Geom::Circle { center, radius }, true)?;
    let mut lines = Vec::with_capacity(sides);
    for k in 0..sides {
        lines.push(work.add_entity(
            Geom::Line {
                from: at(k),
                to: at(k + 1),
            },
            false,
        )?);
    }
    for k in 0..sides {
        let next = &lines[(k + 1) % sides];
        work.relate(
            Rule::Coincident,
            vec![
                Ref::Point(lines[k].clone(), Which::End),
                Ref::Point(next.clone(), Which::Start),
            ],
        )?;
    }
    for line in &lines {
        work.relate(
            Rule::On,
            vec![
                Ref::Point(line.clone(), Which::Start),
                Ref::Entity(circle.clone()),
            ],
        )?;
    }
    for line in &lines[1..] {
        work.relate(
            Rule::Equal,
            vec![Ref::Entity(lines[0].clone()), Ref::Entity(line.clone())],
        )?;
    }
    if inside {
        // Tangent to one side is enough: the corners and equal sides make it regular.
        let radius = radius * (TAU / 2.0 / sides as f64).cos();
        let touching = work.add_entity(Geom::Circle { center, radius }, true)?;
        work.relate(
            Rule::Concentric,
            vec![Ref::Entity(circle), Ref::Entity(touching.clone())],
        )?;
        work.relate(
            Rule::Tangent,
            vec![Ref::Entity(lines[0].clone()), Ref::Entity(touching)],
        )?;
    }
    Ok(work.finish())
}
