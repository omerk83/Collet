//! Offset curves that stay with their source (ADR-0041).
//!
//! The offset of an ellipse or spline is stored as a spline that says what it `follows` and
//! how far off. Its points are not unknowns of the sketch: they are worked out again from
//! the source at every solve, and its distance comes from the dimension on it.

use collet_core::ConstraintId;

use crate::constraint::{Constraint, Ref, Rule, Which};
use crate::entity::{Entity, Geom};
use crate::solve::{Solution, SolveError, State, solve_once};
use crate::tools::offset_points;

/// The source and the copy are solved in turn until the copy stops moving; this often at
/// most.
const ROUNDS: usize = 4;

/// The index of the curve `entity` follows, if it follows one that is there.
pub(crate) fn source(entities: &[Entity], entity: &Entity) -> Option<usize> {
    let follows = entity.follows.as_ref()?;
    entities.iter().position(|e| {
        e.id == follows.of && matches!(e.geom, Geom::Ellipse { .. } | Geom::Spline { .. })
    })
}

/// Works out the points of every offset curve from its source. Says whether any moved, or
/// which entity's offset cannot be made and why.
pub(crate) fn refresh(entities: &mut [Entity]) -> Result<bool, (usize, String)> {
    let mut moved = false;
    for i in 0..entities.len() {
        let Some(j) = source(entities, &entities[i]) else {
            continue;
        };
        let distance = entities[i].follows.as_ref().map_or(0.0, |f| f.distance);
        let (points, closed, _) =
            offset_points(&entities[j].geom, distance).map_err(|e| (i, e.to_string()))?;
        let geom = Geom::Spline {
            points,
            closed,
            trim: None,
        };
        let same = match (&entities[i].geom, &geom) {
            (
                Geom::Spline {
                    points: a,
                    trim: None,
                    ..
                },
                Geom::Spline { points: b, .. },
            ) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-9)
            }
            _ => false,
        };
        if !same {
            entities[i].geom = geom;
            moved = true;
        }
    }
    Ok(moved)
}

/// A sketch with offset curves, ready to solve.
pub(crate) struct Prepared {
    /// The entities, each offset curve with the distance its dimension gives.
    pub entities: Vec<Entity>,
    /// The constraints and dimensions that are equations.
    pub others: Vec<Constraint>,
    /// Which entity each distance dimension of an offset curve sets.
    distances: Vec<(usize, ConstraintId)>,
    /// Distance dimensions that set nothing.
    unused: Vec<ConstraintId>,
}

/// Takes the distances of offset curves out of the constraints: each sets how far its curve
/// is offset and is no equation.
pub(crate) fn prepare(
    entities: &[Entity],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&Constraint) -> Result<f64, String>,
) -> Result<Prepared, SolveError> {
    let mut entities = entities.to_vec();
    let mut others = Vec::with_capacity(constraints.len());
    let mut distances: Vec<(usize, ConstraintId)> = Vec::new();
    let mut unused = Vec::new();
    for c in constraints {
        let fail = |message: String| SolveError {
            constraint: c.id.clone(),
            message,
        };
        let on = match (&c.rule, &c.of[..]) {
            (Rule::Distance, [Ref::Entity(id)]) => entities
                .iter()
                .position(|e| &e.id == id && e.follows.is_some()),
            _ => None,
        };
        if let Some(i) = on {
            if source(&entities, &entities[i]).is_none()
                || distances.iter().any(|(done, _)| *done == i)
            {
                unused.push(c.id.clone());
                continue;
            }
            let distance = value(c).map_err(fail)?;
            if !(distance.is_finite() && distance > 0.0) {
                return Err(fail(format!(
                    "the distance is {distance}; it must be more than zero"
                )));
            }
            if let Some(follows) = &mut entities[i].follows {
                follows.distance = distance.copysign(follows.distance);
            }
            distances.push((i, c.id.clone()));
            continue;
        }
        for r in &c.of {
            if let Ref::Point(id, Which::Fit(_)) = r
                && entities
                    .iter()
                    .any(|e| &e.id == id && source(&entities, e).is_some())
            {
                return Err(fail(format!(
                    "`{id}` is an offset and takes its shape from its source; join to its \
                     start or end instead"
                )));
            }
        }
        others.push(c.clone());
    }
    Ok(Prepared {
        entities,
        others,
        distances,
        unused,
    })
}

/// [`crate::solve`] for a sketch that has offset curves.
pub(crate) fn solve(
    entities: &[Entity],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&Constraint) -> Result<f64, String>,
) -> Result<Solution, SolveError> {
    let Prepared {
        mut entities,
        others,
        distances,
        unused,
    } = prepare(entities, constraints, value)?;
    let offset_failed = |(i, message): (usize, String)| SolveError {
        constraint: distances
            .iter()
            .find(|(of, _)| *of == i)
            .map(|(_, id)| id.clone())
            .or_else(|| constraints.first().map(|c| c.id.clone()))
            .unwrap_or_else(no_constraint),
        message,
    };
    // Without a dimension there is nothing to blame: the copy keeps the points it has.
    let refreshed = |entities: &mut [Entity]| match refresh(entities) {
        Ok(moved) => Ok(moved),
        Err(e) if distances.iter().any(|(i, _)| *i == e.0) => Err(offset_failed(e)),
        Err(_) => Ok(false),
    };
    refreshed(&mut entities)?;
    let mut solution = solve_once(&entities, &others, value)?;
    for _ in 1..ROUNDS {
        let mut next = solution.entities.clone();
        if !refreshed(&mut next)? {
            break;
        }
        solution = solve_once(&next, &others, value)?;
    }
    refreshed(&mut solution.entities)?;
    // An offset is as settled as its source and, without a dimension, one freedom more.
    for i in 0..entities.len() {
        let Some(j) = source(&entities, &entities[i]) else {
            continue;
        };
        if distances.iter().any(|(of, _)| *of == i) {
            solution.states[i] = solution.states[j];
        } else {
            solution.states[i] = State::Free;
            solution.dof += 1;
        }
    }
    solution.redundant.extend(unused);
    Ok(solution)
}

/// A stand-in for an error that no constraint can be blamed for.
fn no_constraint() -> ConstraintId {
    ConstraintId::parse("c_offset").expect("a valid id")
}
