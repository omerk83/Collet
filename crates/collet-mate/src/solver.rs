//! Damped Newton (Levenberg-Marquardt) on the poses, one connected group of free bodies at a
//! time, and the diagnosis from the rank of the Jacobian.

use collet_kernel_api::geom::{Axis, P3, Transform, add, norm, sub};
use collet_sketch::linalg::{Matrix, RowSpace, rank_and_null_space, solve_spd};

use crate::equations::{State, Term, evaluate, terms};
use crate::{BodyState, Kind, MateStatus, Problem, Shape, Solution};

/// Residuals below this times the scale are left alone.
const DONE: f64 = 1e-10;
/// A mate holds if its residuals are below this times the scale.
const HOLDS: f64 = 1e-7;
/// Rows and columns smaller than this (relative) do not count towards the rank.
const DEPENDENT: f64 = 1e-7;
const ITERATIONS: usize = 100;

/// Turns (radians) and axes tried, in order, when the start leads nowhere. A start exactly
/// opposite to the wanted alignment, or two points in one place that should be apart, give
/// the solver no slope to follow.
const RETRIES: [(f64, [f64; 3]); 5] = [
    (0.02, [1.0, 2.0, 3.0]),
    (0.5, [3.0, -1.0, 2.0]),
    (1.6, [-2.0, 3.0, 1.0]),
    (2.6, [1.0, 1.0, -1.0]),
    (3.0, [-1.0, 2.0, 2.0]),
];

struct System<'a> {
    problem: &'a Problem,
    /// The terms of each mate; `None` for one the solver cannot express.
    terms: Vec<Option<Vec<Term>>>,
    scale: f64,
}

/// The free bodies of one group and their mates.
struct Group {
    bodies: Vec<usize>,
    mates: Vec<usize>,
}

impl System<'_> {
    fn ends(&self, mate: usize) -> [usize; 3] {
        self.problem.mates[mate].bodies()
    }

    /// Residuals and Jacobian of `mates` over the unknowns of `free`, six to a body.
    fn linearise(&self, mates: &[usize], free: &[usize], states: &[State]) -> (Vec<f64>, Matrix) {
        let rows: usize = mates
            .iter()
            .map(|m| self.terms[*m].as_ref().map_or(0, Vec::len))
            .sum();
        let mut residuals = Vec::with_capacity(rows);
        let mut jacobian = Matrix::zeros(rows, 6 * free.len());
        for &m in mates {
            let ends = self.ends(m);
            for term in self.terms[m].iter().flatten() {
                let value = evaluate(term, ends.map(|b| &states[b]), self.scale);
                let row = residuals.len();
                for (side, body) in ends.iter().enumerate() {
                    if let Some(at) = free.iter().position(|b| b == body) {
                        for k in 0..6 {
                            *jacobian.at_mut(row, 6 * at + k) += value.d[6 * side + k];
                        }
                    }
                }
                residuals.push(value.v);
            }
        }
        (residuals, jacobian)
    }

    fn residuals(&self, mates: &[usize], states: &[State]) -> Vec<f64> {
        mates
            .iter()
            .flat_map(|&m| {
                let ends = self.ends(m);
                self.terms[m]
                    .iter()
                    .flatten()
                    .map(move |t| evaluate(t, ends.map(|b| &states[b]), self.scale).v)
            })
            .collect()
    }

    fn holds(&self, mates: &[usize], states: &[State]) -> bool {
        worst(&self.residuals(mates, states)) <= HOLDS * self.scale
    }

    fn step(&self, free: &[usize], states: &mut [State], step: &[f64]) {
        for (at, &body) in free.iter().enumerate() {
            let turn = [0, 1, 2].map(|k| step[6 * at + k] / self.scale);
            let shift = [0, 1, 2].map(|k| step[6 * at + 3 + k]);
            turn_state(&mut states[body], turn);
            states[body].center = add(states[body].center, shift);
        }
    }

    /// Moves the free bodies until `mates` hold. True if they do.
    fn newton(&self, mates: &[usize], free: &[usize], states: &mut [State]) -> bool {
        let n = 6 * free.len();
        let cost = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>();
        let mut damping = 1e-4;
        for _ in 0..ITERATIONS {
            let (r, j) = self.linearise(mates, free, states);
            if worst(&r) <= DONE * self.scale {
                return true;
            }
            let mut normal = Matrix::zeros(n, n);
            let mut gradient = vec![0.0; n];
            for row in 0..j.rows {
                let values = j.row(row);
                let used: Vec<usize> = (0..n).filter(|c| values[*c] != 0.0).collect();
                for &a in &used {
                    gradient[a] -= values[a] * r[row];
                    for &b in used.iter().take_while(|b| **b <= a) {
                        *normal.at_mut(a, b) += values[a] * values[b];
                    }
                }
            }
            let before = cost(&r);
            let mut improved = false;
            while damping < 1e9 && !improved {
                let mut damped = normal.clone();
                for i in 0..n {
                    *damped.at_mut(i, i) += damping;
                }
                if let Some(step) = solve_spd(&damped, &gradient) {
                    let mut trial = states.to_vec();
                    self.step(free, &mut trial, &step);
                    if cost(&self.residuals(mates, &trial)) < before {
                        states.copy_from_slice(&trial);
                        improved = true;
                    }
                }
                damping *= if improved { 0.2 } else { 8.0 };
            }
            if !improved {
                break;
            }
            damping = damping.max(1e-9);
        }
        self.holds(mates, states)
    }

    /// [`System::newton`], from turned starts too if the plain one fails. On failure the
    /// states are left as they were.
    fn attempt(&self, mates: &[usize], free: &[usize], states: &mut [State]) -> bool {
        let start = states.to_vec();
        for retry in std::iter::once(None).chain(RETRIES.iter().map(Some)) {
            states.copy_from_slice(&start);
            if let Some(&(angle, axis)) = retry {
                for (i, &body) in free.iter().enumerate() {
                    // A different direction for every body, so that no two turn together.
                    let axis = [axis[i % 3], axis[(i + 1) % 3], axis[(i + 2) % 3]];
                    let length = norm(axis);
                    turn_state(&mut states[body], axis.map(|x| x * angle / length));
                    let shift = axis.map(|x| x * 0.1 * angle * self.scale / length);
                    states[body].center = add(states[body].center, shift);
                }
            }
            if self.newton(mates, free, states) {
                return true;
            }
        }
        states.copy_from_slice(&start);
        false
    }

    /// The Jacobian without the rows that are zero but for rounding.
    fn significant(&self, mates: &[usize], free: &[usize], states: &[State]) -> Matrix {
        let (_, mut j) = self.linearise(mates, free, states);
        // A part at the end of its travel can still come back: ranges take no freedom.
        let ranges = mates
            .iter()
            .flat_map(|&m| self.terms[m].iter().flatten().map(Term::is_range));
        for (row, range) in ranges.enumerate() {
            if range {
                for c in 0..j.cols {
                    *j.at_mut(row, c) = 0.0;
                }
            }
        }
        let data: Vec<f64> = (0..j.rows)
            .filter(|r| norm_of(j.row(*r)) > DEPENDENT)
            .flat_map(|r| j.row(r).to_vec())
            .collect();
        Matrix {
            rows: data.len() / j.cols.max(1),
            cols: j.cols,
            data,
        }
    }
}

fn worst(residuals: &[f64]) -> f64 {
    residuals.iter().fold(0.0, |m, r| {
        if r.is_finite() {
            m.max(r.abs())
        } else {
            f64::INFINITY
        }
    })
}

fn norm_of(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// Turns a body by the rotation vector `turn` about its centre.
fn turn_state(state: &mut State, turn: [f64; 3]) {
    let angle = norm(turn);
    if angle == 0.0 {
        return;
    }
    let axis = Axis {
        origin: [0.0; 3],
        dir: turn,
    };
    let Some(by) = Transform::rotation(&axis, angle) else {
        return;
    };
    let mut r = state.rotation;
    for j in 0..3 {
        let column = by.direction([r[0][j], r[1][j], r[2][j]]);
        for i in 0..3 {
            r[i][j] = column[i];
        }
    }
    // Keep it a rotation through many steps (Gram-Schmidt on the rows).
    let unit = |v: [f64; 3]| {
        let n = norm(v);
        v.map(|x| x / n)
    };
    let x = unit(r[0]);
    let along = collet_kernel_api::geom::dot(x, r[1]);
    let y = unit(sub(r[1], x.map(|v| v * along)));
    state.rotation = [x, y, collet_kernel_api::geom::cross(x, y)];
}

/// Where the mates touch body `body`, in its coordinates.
fn touched(problem: &Problem, body: usize) -> Vec<P3> {
    let mut out = Vec::new();
    for mate in &problem.mates {
        for (side, element) in mate.elements().iter().enumerate() {
            if element.body != body {
                continue;
            }
            out.push(match (mate.kind, element.shape) {
                (Kind::Lock(offset), _) if side == 0 => offset.translation,
                (Kind::Lock(_), _) => [0.0; 3],
                (
                    _,
                    Shape::Point { p }
                    | Shape::Line { p, .. }
                    | Shape::Plane { p, .. }
                    | Shape::Cylinder { p, .. },
                ) => p,
                (_, Shape::Circle { center, .. } | Shape::Sphere { center, .. }) => center,
            });
        }
    }
    out
}

fn mean(points: &[P3]) -> P3 {
    let mut sum = [0.0; 3];
    for p in points {
        sum = add(sum, *p);
    }
    sum.map(|x| x / points.len().max(1) as f64)
}

/// `problem` with the bodies where `poses` puts them.
fn posed(problem: &Problem, poses: &[Transform]) -> Problem {
    let mut out = problem.clone();
    for (body, pose) in out.bodies.iter_mut().zip(poses) {
        body.pose = *pose;
    }
    out
}

/// The system of `problem`, whose gear and screw motions count from the poses of `from`.
fn prepare<'a>(problem: &'a Problem, from: &Problem) -> (System<'a>, Vec<State>, Vec<MateStatus>) {
    let mut statuses = Vec::with_capacity(problem.mates.len());
    let terms: Vec<Option<Vec<Term>>> = problem
        .mates
        .iter()
        .map(|mate| match terms(from, mate) {
            Ok(t) => {
                statuses.push(MateStatus::Satisfied);
                Some(t)
            }
            Err(why) => {
                statuses.push(MateStatus::Unsupported(why));
                None
            }
        })
        .collect();
    let mut states = Vec::with_capacity(problem.bodies.len());
    let mut size: f64 = 1.0;
    for (i, body) in problem.bodies.iter().enumerate() {
        let points = touched(problem, i);
        let center = mean(&points);
        for p in &points {
            size = size.max(norm(sub(*p, center)));
        }
        states.push(State::new(&body.pose, center));
    }
    let middle = mean(&states.iter().map(|s| s.center).collect::<Vec<_>>());
    for state in &states {
        size = size.max(norm(sub(state.center, middle)));
    }
    for mate in &problem.mates {
        match mate.kind {
            Kind::Distance(v) => size = size.max(v.abs()),
            Kind::DistanceRange { min, max } => size = size.max(min.abs()).max(max.abs()),
            _ => {}
        }
    }
    let system = System {
        problem,
        terms,
        scale: if size.is_finite() { size } else { 1.0 },
    };
    (system, states, statuses)
}

/// Splits the free bodies into groups that mates connect.
fn groups(system: &System) -> Vec<Group> {
    let bodies = &system.problem.bodies;
    let mut parent: Vec<usize> = (0..bodies.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let usable: Vec<usize> = (0..system.problem.mates.len())
        .filter(|m| system.terms[*m].is_some())
        .collect();
    for &m in &usable {
        let free: Vec<usize> = system
            .ends(m)
            .into_iter()
            .filter(|b| !bodies[*b].fixed)
            .collect();
        for &other in free.iter().skip(1) {
            let (a, b) = (root(&mut parent, free[0]), root(&mut parent, other));
            parent[a] = b;
        }
    }
    let mut groups: Vec<(usize, Group)> = Vec::new();
    for i in 0..bodies.len() {
        if bodies[i].fixed {
            continue;
        }
        let key = root(&mut parent, i);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, g)) => g.bodies.push(i),
            None => groups.push((
                key,
                Group {
                    bodies: vec![i],
                    mates: Vec::new(),
                },
            )),
        }
    }
    for &m in &usable {
        if let Some(body) = system.ends(m).into_iter().find(|b| !bodies[*b].fixed) {
            let key = root(&mut parent, body);
            if let Some((_, g)) = groups.iter_mut().find(|(k, _)| *k == key) {
                g.mates.push(m);
            }
        }
    }
    groups.into_iter().map(|(_, g)| g).collect()
}

/// Solves one group; returns the mates that hold.
fn solve_group(
    system: &System,
    group: &Group,
    states: &mut [State],
    statuses: &mut [MateStatus],
) -> Vec<usize> {
    let free = &group.bodies;
    if system.attempt(&group.mates, free, states) {
        return group.mates.clone();
    }
    // Something cannot hold: add the mates one at a time, in order.
    let mut accepted: Vec<usize> = Vec::new();
    for &m in &group.mates {
        accepted.push(m);
        if system.attempt(&accepted, free, states) {
            continue;
        }
        accepted.pop();
        let with = accepted
            .iter()
            .copied()
            .filter(|&out| {
                let others: Vec<usize> = accepted
                    .iter()
                    .copied()
                    .filter(|&k| k != out)
                    .chain([m])
                    .collect();
                // Without the retries of `attempt`: this runs once for every earlier mate.
                system.newton(&others, free, &mut states.to_vec())
            })
            .collect();
        statuses[m] = MateStatus::Conflicting { with };
    }
    accepted
}

/// Marks the mates that add no rank to the ones before them.
fn redundancy(
    system: &System,
    free: &[usize],
    accepted: &[usize],
    states: &[State],
    statuses: &mut [MateStatus],
) {
    let mut space = RowSpace::default();
    for &m in accepted {
        let (_, j) = system.linearise(&[m], free, states);
        let mut new = false;
        for r in 0..j.rows {
            if norm_of(j.row(r)) > DEPENDENT {
                new |= space.add(j.row(r), DEPENDENT);
            }
        }
        // A range that is not at its end takes nothing now and still says something.
        if !new && !system.terms[m].iter().flatten().any(Term::is_range) {
            statuses[m] = MateStatus::Redundant;
        }
    }
}

fn changed(a: &Transform, b: &Transform, scale: f64) -> bool {
    let turned =
        (0..3).any(|i| (0..3).any(|j| (a.rotation[i][j] - b.rotation[i][j]).abs() > 1e-12));
    turned || norm(sub(a.translation, b.translation)) > DONE * scale
}

/// Places the bodies so that the mates hold.
pub fn solve(problem: &Problem) -> Solution {
    finish(problem, problem)
}

/// As [`solve`], for a problem whose bodies have been moved from where `before` has them:
/// gears, racks and screws follow that movement.
pub fn solve_from(problem: &Problem, before: &[Transform]) -> Solution {
    finish(problem, &posed(problem, before))
}

fn finish(problem: &Problem, from: &Problem) -> Solution {
    let (system, mut states, mut mates) = prepare(problem, from);
    let mut bodies: Vec<BodyState> = problem
        .bodies
        .iter()
        .map(|b| {
            if b.fixed {
                BodyState::Fixed
            } else {
                BodyState::Under
            }
        })
        .collect();
    let mut dof = 0;
    for group in groups(&system) {
        let free = &group.bodies;
        let accepted = solve_group(&system, &group, &mut states, &mut mates);
        redundancy(&system, free, &accepted, &states, &mut mates);
        let jacobian = system.significant(&accepted, free, &states);
        let (_, null) = rank_and_null_space(&jacobian, DEPENDENT);
        dof += null.len();
        for (at, &body) in free.iter().enumerate() {
            let still = null
                .iter()
                .all(|v| v[6 * at..6 * at + 6].iter().all(|x| x.abs() < 1e-6));
            if still {
                bodies[body] = BodyState::Full;
            }
        }
    }
    // Mates between fixed bodies move nothing: they hold or they do not.
    for (m, status) in mates.iter_mut().enumerate() {
        let ends = system.ends_checked(m);
        if let Some(ends) = ends
            && ends.iter().all(|b| problem.bodies[*b].fixed)
            && system.terms[m].is_some()
        {
            *status = if system.holds(&[m], &states) {
                MateStatus::Redundant
            } else {
                MateStatus::Conflicting { with: Vec::new() }
            };
        }
    }
    for (m, status) in mates.iter().enumerate() {
        if let MateStatus::Conflicting { .. } = status {
            for b in system.ends(m) {
                if !problem.bodies[b].fixed {
                    bodies[b] = BodyState::Over;
                }
            }
        }
    }
    let mut poses = Vec::with_capacity(states.len());
    let mut moved = Vec::with_capacity(states.len());
    for (body, state) in problem.bodies.iter().zip(&states) {
        let pose = state.pose();
        let has_moved = !body.fixed && changed(&pose, &body.pose, system.scale);
        poses.push(if has_moved { pose } else { body.pose });
        moved.push(has_moved);
    }
    Solution {
        poses,
        moved,
        dof,
        bodies,
        mates,
    }
}

impl System<'_> {
    /// The bodies of a mate, if both exist.
    fn ends_checked(&self, mate: usize) -> Option<[usize; 3]> {
        let ends = self.ends(mate);
        ends.iter()
            .all(|b| *b < self.problem.bodies.len())
            .then_some(ends)
    }
}

/// Drags the point `local` of body `body` (in its coordinates) toward `target`, as far as the
/// mates allow. The mates are solved first; a fixed or conflicting body does not follow.
pub fn drag(problem: &Problem, body: usize, local: P3, target: P3) -> Solution {
    let mut solution = solve(problem);
    let follows = matches!(solution.bodies.get(body), Some(BodyState::Under));
    if !follows {
        return solution;
    }
    // Solve from the solved poses, with the conflicting mates left out.
    let mut solved = problem.clone();
    for (b, pose) in solved.bodies.iter_mut().zip(&solution.poses) {
        b.pose = *pose;
    }
    let (mut system, mut states, _) = prepare(&solved, &solved);
    let mut reached = solved.clone();
    for (terms, status) in system.terms.iter_mut().zip(&solution.mates) {
        if matches!(status, MateStatus::Conflicting { .. }) {
            *terms = None;
        }
    }
    if touched(problem, body).is_empty() {
        // Nothing holds it: it follows the hand without turning.
        states[body] = State::new(&solved.bodies[body].pose, local);
    }
    // The hand's lever counts towards the size: a hinge drawn at its own origin is small.
    let lever = norm(sub(local, states[body].local_center));
    system.scale = system.scale.max(lever);
    let Some(group) = groups(&system)
        .into_iter()
        .find(|g| g.bodies.contains(&body))
    else {
        return solution;
    };
    let free = &group.bodies;
    let at = free.iter().position(|b| *b == body).unwrap_or(0);
    let n = 6 * free.len();
    let reach = |s: &[State]| norm(sub(target, s[body].pose().point(local)));
    for _ in 0..100 {
        let now = states[body].pose().point(local);
        let mut wanted = sub(target, now);
        let far = norm(wanted);
        if far <= 1e-9 * system.scale {
            break;
        }
        // In steps, so that the linear prediction stays near the truth.
        let limit = (0.2 * system.scale).max(0.25 * far);
        if far > limit {
            wanted = wanted.map(|x| x * limit / far);
        }
        let jacobian = system.significant(&group.mates, free, &states);
        let (_, null) = rank_and_null_space(&jacobian, DEPENDENT);
        // How the dragged point moves along each free direction.
        let arm = sub(now, states[body].center);
        let moves: Vec<[f64; 3]> = null
            .iter()
            .map(|v| {
                let turn = [0, 1, 2].map(|k| v[6 * at + k] / system.scale);
                let shift = [0, 1, 2].map(|k| v[6 * at + 3 + k]);
                add(shift, collet_kernel_api::geom::cross(turn, arm))
            })
            .collect();
        let k = null.len();
        let mut normal = Matrix::zeros(k, k);
        let mut right = vec![0.0; k];
        for i in 0..k {
            right[i] = collet_kernel_api::geom::dot(moves[i], wanted);
            for j in 0..=i {
                *normal.at_mut(i, j) = collet_kernel_api::geom::dot(moves[i], moves[j]);
            }
            *normal.at_mut(i, i) += 1e-6;
        }
        let Some(weights) = solve_spd(&normal, &right) else {
            break;
        };
        let mut step = vec![0.0; n];
        for (v, w) in null.iter().zip(&weights) {
            for (s, x) in step.iter_mut().zip(v) {
                *s += w * x;
            }
        }
        // Halve a step that overshoots or cannot be corrected back onto the mates.
        let nearer = (0..8).find_map(|halvings| {
            let part = 0.5_f64.powi(halvings);
            let mut trial = states.clone();
            let step: Vec<f64> = step.iter().map(|x| x * part).collect();
            system.step(free, &mut trial, &step);
            (system.newton(&group.mates, free, &mut trial) && reach(&trial) < far - 1e-12 * far)
                .then_some(trial)
        });
        // At a corner of a path or cam outline, the free directions are those of the edge
        // it is on: push straight toward the target and let the solve find the next edge.
        let nearer = nearer.or_else(|| {
            let cornered = group.mates.iter().any(|&m| {
                matches!(
                    system.problem.mates[m].kind,
                    Kind::Path { .. } | Kind::Cam { .. }
                )
            });
            (0..8).filter(|_| cornered).find_map(|halvings| {
                let part = 0.5_f64.powi(halvings);
                let mut trial = states.clone();
                trial[body].center = add(trial[body].center, wanted.map(|x| x * part));
                (system.newton(&group.mates, free, &mut trial) && reach(&trial) < far - 1e-9 * far)
                    .then_some(trial)
            })
        });
        let Some(nearer) = nearer else {
            break;
        };
        states = nearer;
        // Coupled motions count on from here, so that they can go round and round.
        if solved.mates.iter().any(|m| m.kind.couples()) {
            for (body, state) in reached.bodies.iter_mut().zip(&states) {
                body.pose = state.pose();
            }
            for (terms_of, mate) in system.terms.iter_mut().zip(&solved.mates) {
                if mate.kind.couples() && terms_of.is_some() {
                    *terms_of = terms(&reached, mate).ok();
                }
            }
        }
    }
    for &b in free {
        let pose = states[b].pose();
        if changed(&pose, &problem.bodies[b].pose, system.scale) {
            solution.poses[b] = pose;
            solution.moved[b] = true;
        }
    }
    solution
}
