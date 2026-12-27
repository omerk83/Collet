//! One frame of dragging in a 3D sketch: the grabbed points go towards the pointer while
//! every relation and dimension holds. Dimensions keep the sizes the sketch has now, so no
//! expression is evaluated.

use collet_core::ConstraintId;

use super::constraint::{Constraint3, Rule3};
use super::entity::{Entity3, Geom3, P3};
use super::solve::solve_with;
use crate::constraint::{Ref, Which};

/// Where the point `r` of `entities` is.
pub fn point_of(entities: &[Entity3], r: &Ref) -> Option<P3> {
    match r {
        Ref::Origin => Some([0.0; 3]),
        Ref::Entity(id) => match entities.iter().find(|e| &e.id == id)?.geom {
            Geom3::Point { at } => Some(at),
            _ => None,
        },
        Ref::Point(id, which) => match (entities.iter().find(|e| &e.id == id)?.geom, which) {
            (Geom3::Line { from, .. } | Geom3::Arc { from, .. }, Which::Start) => Some(from),
            (Geom3::Line { to, .. } | Geom3::Arc { to, .. }, Which::End) => Some(to),
            (Geom3::Arc { center, .. }, Which::Center) => Some(center),
            _ => None,
        },
    }
}

fn set_point(entities: &mut [Entity3], r: &Ref, p: P3) {
    let Some(entity) = r
        .entity()
        .and_then(|id| entities.iter_mut().find(|e| &e.id == id))
    else {
        return;
    };
    let which = match r {
        Ref::Point(_, which) => Some(*which),
        _ => None,
    };
    match (&mut entity.geom, which) {
        (Geom3::Point { at }, None) => *at = p,
        (Geom3::Line { from, .. } | Geom3::Arc { from, .. }, Some(Which::Start)) => *from = p,
        (Geom3::Line { to, .. } | Geom3::Arc { to, .. }, Some(Which::End)) => *to = p,
        (Geom3::Arc { center, .. }, Some(Which::Center)) => *center = p,
        _ => {}
    }
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn norm(a: P3) -> f64 {
    a.iter().map(|v| v * v).sum::<f64>().sqrt()
}

fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// What dimension `c` measures on `entities`: millimetres, or radians for an angle.
pub fn measure(entities: &[Entity3], c: &Constraint3) -> Option<f64> {
    let line = |r: &Ref| {
        let id = r.entity()?;
        match entities.iter().find(|e| &e.id == id)?.geom {
            Geom3::Line { from, to } if matches!(r, Ref::Entity(_)) => Some((from, to)),
            _ => None,
        }
    };
    let radius = |r: &Ref| match entities.iter().find(|e| Some(&e.id) == r.entity())?.geom {
        Geom3::Arc { center, from, .. } => Some(norm(sub(from, center))),
        _ => None,
    };
    match (c.rule, &c.of[..]) {
        (Rule3::Distance, [r]) => line(r).map(|(a, b)| norm(sub(b, a))),
        (Rule3::Distance, [a, b]) => {
            if let Some(axis) = c.along {
                let (a, b) = (point_of(entities, a)?, point_of(entities, b)?);
                Some((b[axis.index()] - a[axis.index()]).abs())
            } else if let Some((from, to)) = line(b) {
                let d = sub(to, from);
                Some(norm(cross(sub(point_of(entities, a)?, from), d)) / norm(d))
            } else {
                let (a, b) = (point_of(entities, a)?, point_of(entities, b)?);
                Some(norm(sub(b, a)))
            }
        }
        (Rule3::Radius, [r]) => radius(r),
        (Rule3::Diameter, [r]) => radius(r).map(|v| 2.0 * v),
        (Rule3::Angle, [a, b]) => {
            let ((a0, a1), (b0, b1)) = (line(a)?, line(b)?);
            let (u, w) = (sub(a1, a0), sub(b1, b0));
            let dot = u.iter().zip(w).map(|(x, y)| x * y).sum::<f64>();
            Some(norm(cross(u, w)).atan2(dot))
        }
        _ => None,
    }
}

/// `entities` with each point of `grabbed` taken as near to where it is asked to be as the
/// relations and dimensions allow. Unchanged if that cannot be solved.
pub fn drag(
    entities: &[Entity3],
    constraints: &[Constraint3],
    grabbed: &[(Ref, P3)],
) -> Vec<Entity3> {
    let mut moved = entities.to_vec();
    for (r, to) in grabbed {
        set_point(&mut moved, r, *to);
    }
    let mut hold = |c: &Constraint3| {
        measure(entities, c).ok_or_else(|| "the dimension measures nothing".to_owned())
    };
    // First with the grabbed points pinned where the pointer has them. A pointer is never
    // exactly on what a relation allows, so where the two do not agree the solve ends
    // between them; the relations are then solved alone, from there.
    let mut pinned = constraints.to_vec();
    for (r, to) in grabbed {
        pinned.push(Constraint3 {
            id: ConstraintId::mint(),
            rule: Rule3::Fix,
            of: vec![r.clone()],
            at: Some(*to),
            along: None,
            value: None,
            driven: false,
        });
    }
    let start = match solve_with(&moved, &pinned, &mut hold, false) {
        Ok(solution) if solution.converged => return solution.entities,
        Ok(solution) => solution.entities,
        Err(_) => moved,
    };
    match solve_with(&start, constraints, &mut hold, false) {
        Ok(solution) if solution.converged => solution.entities,
        _ => entities.to_vec(),
    }
}
