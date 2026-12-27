//! Sketch fillet.

use collet_core::{EntityId, IdSource};

use super::geom::{add, cross, dist, dot, scale, sub, unit};
use super::{Amount, Edited, Sketch, TOLERANCE, Work, fail, whole};
use crate::constraint::{Ref, Rule, Which};
use crate::entity::Geom;
use crate::tools::ToolError;

/// Rounds the corner where two lines meet end to end with a tangent arc of `radius`.
///
/// The lines keep their ids and are shortened to the arc. The arc is new, `coincident` with
/// both lines and `tangent` to them, with a radius dimension carrying `radius.text`.
///
/// Relations that held the corner point (a dimension to it, a `fix`, a `coincident` with a
/// third entity) are moved to a construction point left at the corner, on both lines, as
/// SolidWorks keeps a virtual sharp; a line's length dimension becomes the distance from its
/// other end to that point. `equal` and `midpoint` on the lines go, because the lines'
/// lengths change.
pub fn fillet(
    sketch: &Sketch,
    first: &EntityId,
    second: &EntityId,
    radius: &Amount,
    ids: &mut dyn IdSource,
) -> Result<Edited, ToolError> {
    let mut work = Work::new(sketch, ids);
    let (Geom::Line { from: a0, to: a1 }, Geom::Line { from: b0, to: b1 }) =
        (work.geom(first)?, work.geom(second)?)
    else {
        return fail("a sketch fillet joins two lines");
    };
    if first == second {
        return fail("name two different lines");
    }
    if !(radius.value.is_finite() && radius.value > 0.0) {
        return fail("the radius must be more than zero");
    }
    // The ends that meet.
    let meeting = [
        (Which::Start, a0, Which::Start, b0),
        (Which::Start, a0, Which::End, b1),
        (Which::End, a1, Which::Start, b0),
        (Which::End, a1, Which::End, b1),
    ]
    .into_iter()
    .find(|(_, p, _, q)| dist(*p, *q) <= 1e3 * TOLERANCE);
    let Some((wa, corner, wb, _)) = meeting else {
        return fail(format!(
            "`{first}` and `{second}` do not meet end to end; trim or extend them first"
        ));
    };
    let far = |w: Which, p0, p1| if w == Which::Start { p1 } else { p0 };
    let (fa, fb) = (far(wa, a0, a1), far(wb, b0, b1));
    let (ua, ub) = (unit(sub(fa, corner)), unit(sub(fb, corner)));
    let turn = cross(ua, ub);
    let half = dot(ua, ub).clamp(-1.0, 1.0).acos() / 2.0;
    if turn.abs() < 1e-9 {
        return fail("the lines are in line; there is no corner to round");
    }
    let r = radius.value;
    let back = r / half.tan();
    if back >= dist(fa, corner) - TOLERANCE || back >= dist(fb, corner) - TOLERANCE {
        return fail(format!(
            "a radius of {r} mm does not fit: the arc would need {back:.4} mm of each line"
        ));
    }
    let (ta, tb) = (add(corner, scale(ua, back)), add(corner, scale(ub, back)));
    let center = add(corner, scale(unit(add(ua, ub)), r / half.sin()));
    // Counter-clockwise from one tangent point to the other, the short way.
    let (arc, a_end, b_end) = if cross(sub(ta, center), sub(tb, center)) > 0.0 {
        (
            Geom::Arc {
                center,
                from: ta,
                to: tb,
            },
            Which::Start,
            Which::End,
        )
    } else {
        (
            Geom::Arc {
                center,
                from: tb,
                to: ta,
            },
            Which::End,
            Which::Start,
        )
    };

    let (ra, rb) = (
        Ref::Point(first.clone(), wa),
        Ref::Point(second.clone(), wb),
    );
    // The corner's own coincident goes; whatever else held the corner moves to a point.
    let (x, y) = (ra.clone(), rb.clone());
    work.drop_where("", |c| {
        c.rule == Rule::Coincident
            && (c.of == [x.clone(), y.clone()] || c.of == [y.clone(), x.clone()])
    });
    let (f, s) = (first.clone(), second.clone());
    work.drop_where("the lines changed length", |c| {
        (c.rule == Rule::Equal || c.rule == Rule::Midpoint) && (whole(c, &f) || whole(c, &s))
    });
    let held = work
        .sketch
        .constraints
        .iter()
        .chain(&work.sketch.dimensions)
        .any(|c| {
            c.of.iter().any(|r| r == &ra || r == &rb)
                || (c.rule == Rule::Distance && c.of.len() == 1 && (whole(c, &f) || whole(c, &s)))
        });
    if held {
        let sharp = work.add_entity(Geom::Point { at: corner }, true)?;
        let point = Ref::Entity(sharp.clone());
        work.relate(Rule::On, vec![point.clone(), Ref::Entity(f.clone())])?;
        work.relate(Rule::On, vec![point.clone(), Ref::Entity(s.clone())])?;
        let (x, y, p) = (ra.clone(), rb.clone(), point.clone());
        work.repoint(|r| (r == &x || r == &y).then(|| p.clone()));
        // A length dimension on a line becomes the distance from its far end to the point.
        let far_a = Ref::Point(f.clone(), opposite(wa));
        let far_b = Ref::Point(s.clone(), opposite(wb));
        let mut lengths = Vec::new();
        for c in work.sketch.dimensions.iter_mut() {
            if c.rule == Rule::Distance && c.of.len() == 1 {
                let far = if c.of[0] == Ref::Entity(f.clone()) {
                    Some(far_a.clone())
                } else if c.of[0] == Ref::Entity(s.clone()) {
                    Some(far_b.clone())
                } else {
                    None
                };
                if let Some(far) = far {
                    c.of = vec![far, point.clone()];
                    lengths.push(c.id.to_string());
                }
            }
        }
        for id in lengths {
            work.mark_changed(id);
        }
    }

    work.set_geom(
        first,
        if wa == Which::Start {
            Geom::Line { from: ta, to: a1 }
        } else {
            Geom::Line { from: a0, to: ta }
        },
    );
    work.set_geom(
        second,
        if wb == Which::Start {
            Geom::Line { from: tb, to: b1 }
        } else {
            Geom::Line { from: b0, to: tb }
        },
    );
    let arc_id = work.add_entity(arc, false)?;
    work.relate(
        Rule::Coincident,
        vec![ra, Ref::Point(arc_id.clone(), a_end)],
    )?;
    work.relate(
        Rule::Coincident,
        vec![rb, Ref::Point(arc_id.clone(), b_end)],
    )?;
    work.relate(
        Rule::Tangent,
        vec![Ref::Entity(first.clone()), Ref::Entity(arc_id.clone())],
    )?;
    work.relate(
        Rule::Tangent,
        vec![Ref::Entity(second.clone()), Ref::Entity(arc_id.clone())],
    )?;
    work.dimension(Rule::Radius, vec![Ref::Entity(arc_id)], &radius.text)?;
    Ok(work.finish())
}

fn opposite(w: Which) -> Which {
    match w {
        Which::Start => Which::End,
        _ => Which::Start,
    }
}
