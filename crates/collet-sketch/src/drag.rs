//! Dragging: a point or an entity follows the pointer while every constraint and dimension
//! keeps holding.
//!
//! The pull of the pointer is a soft goal that lives only for the call; nothing is stored.
//! One call is one frame: it takes the sketch as the last frame left it and returns the next.
//!
//! Method (the weighted minimum-norm projection that interactive solvers use): the held
//! unknowns are put where the pointer wants them, everything else stays where it was, and
//! Newton steps bring the constraints back to zero while moving each unknown as little as
//! possible, the held ones counting a million times more than the rest. The held point
//! therefore gives way only where the constraints make it, and the rest of the sketch moves
//! only as much as it has to. The projection is repeated from its own result with the goal
//! put back, until the held point stops moving, which removes the small give that the weights
//! leave.
//!
//! Only the connected groups that contain the held entity are solved; the others are not
//! touched. If a frame would turn a line round or an arc inside out (a jump to another
//! solution, such as the mirror image of a dimensioned shape), the pointer's move is cut into
//! 4 and then 16 steps. A turn that remains is allowed only where the line or arc passed
//! through nothing on the way (an end dragged across the other, the user's doing; it is
//! reported); otherwise the frame is refused and the sketch stays as it was. Everything runs
//! in a fixed order with no randomness: the same pointer path gives the same sketch.

use collet_core::EntityId;

use crate::constraint::{Constraint, Ref};
use crate::entity::{Entity, Geom, P2};
use crate::linalg::{Matrix, solve_spd};
use crate::solve::{
    Group, SOLVED, SolveError, System, build, groups, levenberg_marquardt, linearise, place,
    point_offset, turned, turns_round, worst,
};

/// How much more a held unknown costs to move than any other (the square of the weight).
const HELD: f64 = 1e-6;
const NEWTON_STEPS: usize = 40;
const PASSES: usize = 6;

/// The result of one frame of a drag.
#[derive(Debug, Clone, PartialEq)]
pub struct Dragged {
    /// The entities at their new positions, in the order they were given.
    pub entities: Vec<Entity>,
    /// True if every constraint holds. False only for a sketch whose constraints already
    /// could not all hold (it is then not dragged); the drag itself never breaks one: a frame
    /// the constraints cannot follow is refused and the entities stay where they were.
    pub converged: bool,
    /// True if the frame turned a line round or an arc inside out by dragging an end across
    /// the other.
    pub flipped: bool,
}

/// Why a drag cannot start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DragError {
    /// A constraint that makes no sense, as in [`crate::solve`].
    #[error(transparent)]
    Solve(#[from] SolveError),
    /// What is held cannot be dragged.
    #[error("`{held}`: {message}")]
    Held {
        /// What was held.
        held: String,
        /// Why it cannot be dragged.
        message: String,
    },
}

/// The unknowns the pointer pulls on, and where it pulls each of them.
fn goal(
    entities: &[Entity],
    base: &[usize],
    x: &[f64],
    held: &Ref,
    from: P2,
    to: P2,
) -> Result<Vec<(usize, f64)>, String> {
    let find = |id: &EntityId| {
        entities
            .iter()
            .position(|e| &e.id == id)
            .ok_or_else(|| format!("there is no entity `{id}`"))
    };
    let d = [to[0] - from[0], to[1] - from[1]];
    let shift = |first: usize, points: usize| {
        (0..points)
            .flat_map(|k| {
                let v = first + 2 * k;
                [(v, x[v] + d[0]), (v + 1, x[v + 1] + d[1])]
            })
            .collect::<Vec<_>>()
    };
    match held {
        Ref::Origin => Err("the origin does not move".to_owned()),
        Ref::Point(id, which) => {
            let i = find(id)?;
            let b = base[i];
            let offset = point_offset(&entities[i].geom, *which)
                .ok_or_else(|| "not a point of that entity".to_owned())?;
            Ok(shift(b + offset, 1))
        }
        Ref::Entity(id) => {
            let i = find(id)?;
            let b = base[i];
            Ok(match entities[i].geom {
                Geom::Point { .. } | Geom::Text { .. } => shift(b, 1),
                // Lines and arcs move without turning or changing size, as far as the
                // constraints let them.
                Geom::Line { .. } => shift(b, 2),
                Geom::Arc { .. } | Geom::Ellipse { .. } => shift(b, 3),
                Geom::Spline { ref points, .. } => shift(b, points.len()),
                // A circle is held by its rim: the radius follows the pointer.
                Geom::Circle { .. } => {
                    let c = [x[b], x[b + 1]];
                    let r = |p: P2| (p[0] - c[0]).hypot(p[1] - c[1]);
                    vec![(b + 2, (x[b + 2] + r(to) - r(from)).max(1e-6))]
                }
            })
        }
    }
}

/// Newton steps of least weighted movement from `x` until the group's constraints hold.
/// `cost` is the price of moving each unknown (indexed like `x`).
fn project(system: &System, group: &Group, cost: &[f64], x: &mut [f64]) -> bool {
    let n = group.vars.len();
    let w: Vec<f64> = group.vars.iter().map(|v| cost[*v]).collect();
    let (mut residuals, mut jacobian, _) = linearise(system, group, x);
    for _ in 0..NEWTON_STEPS {
        let now = worst(&residuals);
        if now <= SOLVED * 1e-3 {
            return true;
        }
        let m = residuals.len();
        // The non-zero entries of each row, and the rows that touch each unknown.
        let rows: Vec<Vec<(usize, f64)>> = (0..m)
            .map(|r| {
                jacobian
                    .row(r)
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| **v != 0.0)
                    .map(|(c, v)| (c, *v))
                    .collect()
            })
            .collect();
        let mut touching: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row {
                touching[*c].push((r, *v));
            }
        }
        // (J W J^T) y = -r, then the step is W J^T y: the smallest weighted move that
        // meets the linearised constraints.
        let mut normal = Matrix::zeros(m, m);
        for (c, list) in touching.iter().enumerate() {
            for (a, (i, vi)) in list.iter().enumerate() {
                for (j, vj) in &list[..=a] {
                    let (hi, lo) = if i >= j { (*i, *j) } else { (*j, *i) };
                    *normal.at_mut(hi, lo) += vi * vj * w[c];
                }
            }
        }
        // A whisker of damping keeps redundant constraints (dependent rows) solvable.
        let scale = (0..m).map(|i| normal.at(i, i)).fold(0.0, f64::max);
        for i in 0..m {
            *normal.at_mut(i, i) += 1e-12 * scale.max(1e-300);
        }
        let rhs: Vec<f64> = residuals.iter().map(|r| -r).collect();
        let Some(y) = solve_spd(&normal, &rhs) else {
            return false;
        };
        let mut step = vec![0.0; n];
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row {
                step[*c] += w[*c] * v * y[r];
            }
        }
        // Take the step, halved until the constraints are better met.
        let mut scale = 1.0;
        let mut taken = false;
        for _ in 0..12 {
            let mut trial = x.to_vec();
            for (i, var) in group.vars.iter().enumerate() {
                trial[*var] += scale * step[i];
            }
            let (r, j, _) = linearise(system, group, &trial);
            if worst(&r) < now && trial.iter().all(|v| v.is_finite()) {
                x.copy_from_slice(&trial);
                (residuals, jacobian) = (r, j);
                taken = true;
                break;
            }
            scale /= 2.0;
        }
        if !taken {
            return false;
        }
    }
    worst(&residuals) <= SOLVED
}

/// One move of the held unknowns to `targets`, from `x`. `None` if the constraints cannot
/// be brought back.
fn pull(
    system: &System,
    active: &[&Group],
    targets: &[(usize, f64)],
    x: &[f64],
) -> Option<Vec<f64>> {
    let mut cost = vec![1.0; x.len()];
    for (v, _) in targets {
        cost[*v] = HELD;
    }
    let mut at = x.to_vec();
    for _ in 0..PASSES {
        let before: Vec<f64> = targets.iter().map(|(v, _)| at[*v]).collect();
        let mut start = at.clone();
        for (v, t) in targets {
            start[*v] = *t;
        }
        for group in active {
            if !project(system, group, &cost, &mut start) {
                return None;
            }
        }
        at = start;
        let moved = targets
            .iter()
            .zip(&before)
            .map(|((v, _), b)| (at[*v] - b).abs())
            .fold(0.0, f64::max);
        if moved <= SOLVED {
            break;
        }
    }
    Some(at)
}

/// Drags `held` from `from` to `to` (sketch coordinates; `from` is where the pointer took
/// hold, on the held point or entity as `entities` has it) and returns the next frame.
///
/// - A point (`e_a1.end`, a point entity) goes as near the pointer as the constraints let
///   it.
/// - A line or an arc (`e_a1`) is moved without turning, as far as the constraints let it.
/// - A circle (`e_a1`) is held by its rim: its radius follows the pointer.
///
/// Every constraint and dimension holds exactly in the result; the rest of the sketch moves
/// as little as it can. For the next frame pass the returned entities and the new pointer.
pub fn drag(
    entities: &[Entity],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&Constraint) -> Result<f64, String>,
    held: &Ref,
    from: P2,
    to: P2,
) -> Result<Dragged, DragError> {
    let prepared = crate::linked::prepare(entities, constraints, value)?;
    let (entities, constraints) = (&prepared.entities[..], &prepared.others[..]);
    let system = build(entities, constraints, value)?;
    let all = groups(&system);
    let targets = goal(entities, &system.base, &system.x, held, from, to).map_err(|message| {
        DragError::Held {
            held: held.to_string(),
            message,
        }
    })?;
    let active: Vec<&Group> = all
        .iter()
        .filter(|g| targets.iter().any(|(v, _)| g.vars.contains(v)))
        .collect();

    // Make sure the frame starts from a sketch that meets its constraints.
    let mut x = system.x.clone();
    let mut converged = true;
    for group in &active {
        converged &= levenberg_marquardt(&system, group, &mut x);
    }
    let finish = |x: &[f64], converged: bool, flipped: bool| {
        let mut moved: Vec<Entity> = entities
            .iter()
            .zip(&system.base)
            .map(|(e, b)| Entity {
                id: e.id.clone(),
                geom: place(&e.geom, &x[*b..]),
                construction: e.construction,
                reference: e.reference.clone(),
                follows: e.follows.clone(),
            })
            .collect();
        // Offset curves go along with what they follow; one whose offset cannot be made
        // any more keeps its last shape.
        let _ = crate::linked::refresh(&mut moved);
        Dragged {
            entities: moved,
            converged,
            flipped,
        }
    };
    if !converged {
        // A sketch that cannot be solved is not dragged.
        return Ok(finish(&x, false, false));
    }

    if let Some(next) = pull(&system, &active, &targets, &x)
        && !turns_round(entities, &system.base, &x, &next)
    {
        return Ok(finish(&next, true, false));
    }
    // In smaller steps, each compared with the one before. A line may turn round, or an arc
    // inside out, only by passing through nothing (an end dragged across the other); a turn
    // that jumps (a dimensioned line flipping to its mirror image) refuses the frame.
    let reach = targets
        .iter()
        .map(|(v, target)| (target - x[*v]).abs())
        .fold(0.0, f64::max);
    for steps in [4, 16] {
        // How far the held unknowns move in one step; turning is allowed only at the finer
        // cut, so that a long step cannot pass for one through nothing.
        let step_size = reach / steps as f64;
        let finest = steps == 16;
        let mut at = x.clone();
        let mut flipped = false;
        let mut failed = false;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            let partial: Vec<(usize, f64)> = targets
                .iter()
                .map(|(v, target)| (*v, x[*v] + (target - x[*v]) * t))
                .collect();
            let Some(next) = pull(&system, &active, &partial, &at) else {
                failed = true;
                break;
            };
            for (entity, b) in entities.iter().zip(&system.base) {
                if turned(&entity.geom, &at[*b..], &next[*b..]) {
                    if finest
                        && passes_through_nothing(&entity.geom, &at[*b..], &next[*b..], step_size)
                    {
                        flipped = true;
                    } else {
                        failed = true;
                    }
                }
            }
            if failed {
                break;
            }
            at = next;
        }
        if !failed {
            return Ok(finish(&at, true, flipped));
        }
    }
    // The constraints cannot follow the pointer: the frame is refused.
    Ok(finish(&x, true, false))
}

/// True if a line that turned round, or an arc that turned inside out, passed through
/// nothing on the way: the distance between its ends before and after the step add up to no
/// more than about the step (`step`), as when one end crosses the other. A jump to a mirror
/// image keeps its length and fails this.
fn passes_through_nothing(geom: &Geom, before: &[f64], after: &[f64], step: f64) -> bool {
    let ends = |v: &[f64], a: usize, b: usize| (v[b] - v[a]).hypot(v[b + 1] - v[a + 1]);
    let (a, b) = match geom {
        Geom::Line { .. } => (0, 2),
        Geom::Arc { .. } => (2, 4),
        _ => return true,
    };
    ends(before, a, b) + ends(after, a, b) <= 1.5 * step
}
