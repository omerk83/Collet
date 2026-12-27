//! Solving a 3D sketch: Levenberg-Marquardt from where the entities are, one connected group
//! at a time, as for a 2D sketch (see [`crate::solve`]), with the same diagnosis. Everything
//! runs in a fixed order with no randomness.

use collet_core::{ConstraintId, EntityId};

use super::constraint::{Constraint3, Rule3};
use super::entity::{Entity3, Geom3};
use super::equation::{Equation, Kind, P};
use crate::constraint::{Ref, Which};
use crate::linalg::{Matrix, RowSpace, rank_and_null_space, solve_spd};
use crate::solve::{SolveError, State};

const SOLVED: f64 = 1e-9;
const CONFLICT: f64 = 1e-6;
const DEPENDENT: f64 = 1e-8;
const MOVES: f64 = 1e-6;
const MAX_ITERATIONS: usize = 200;

/// A solved 3D sketch.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution3 {
    /// The entities at their solved positions, in the order given.
    pub entities: Vec<Entity3>,
    /// True if every relation and dimension is met.
    pub converged: bool,
    /// Degrees of freedom left.
    pub dof: usize,
    /// The state of each entity, in the same order.
    pub states: Vec<State>,
    /// Met, but bringing nothing new.
    pub redundant: Vec<ConstraintId>,
    /// Cannot be met together with those before them.
    pub conflicting: Vec<ConstraintId>,
    /// True if the only solution found turns a line round or an arc over.
    pub flipped: bool,
}

#[derive(Debug, Clone, Copy)]
enum Owner {
    Internal,
    Constraint(usize),
}

/// A line's two ends.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ln {
    a: P,
    b: P,
}

#[derive(Debug, Clone, Copy)]
struct Arc {
    center: P,
    from: P,
    normal: P,
}

fn at(base: usize, k: usize) -> P {
    Some(base + 3 * k)
}

struct Binder<'a> {
    entities: &'a [Entity3],
    constraints: &'a [Constraint3],
    base: &'a [usize],
}

impl Binder<'_> {
    fn find(&self, id: &EntityId) -> Result<(usize, Geom3), String> {
        self.entities
            .iter()
            .position(|e| &e.id == id)
            .map(|i| (self.base[i], self.entities[i].geom))
            .ok_or_else(|| format!("there is no entity `{id}`"))
    }

    fn point(&self, r: &Ref) -> Result<P, String> {
        let wrong = || format!("`{r}` is not a point");
        match r {
            Ref::Origin => Ok(None),
            Ref::Entity(id) => match self.find(id)? {
                (b, Geom3::Point { .. }) => Ok(Some(b)),
                _ => Err(wrong()),
            },
            Ref::Point(id, which) => match (self.find(id)?, which) {
                ((b, Geom3::Line { .. }), Which::Start) => Ok(at(b, 0)),
                ((b, Geom3::Line { .. }), Which::End) => Ok(at(b, 1)),
                ((b, Geom3::Arc { .. }), Which::Center) => Ok(at(b, 0)),
                ((b, Geom3::Arc { .. }), Which::Start) => Ok(at(b, 1)),
                ((b, Geom3::Arc { .. }), Which::End) => Ok(at(b, 2)),
                _ => Err(wrong()),
            },
        }
    }

    fn line(&self, r: &Ref) -> Option<Ln> {
        match r {
            Ref::Entity(id) => match self.find(id).ok()? {
                (b, Geom3::Line { .. }) => Some(Ln {
                    a: at(b, 0),
                    b: at(b, 1),
                }),
                _ => None,
            },
            _ => None,
        }
    }

    fn arc(&self, r: &Ref) -> Option<Arc> {
        match r {
            Ref::Entity(id) => match self.find(id).ok()? {
                (b, Geom3::Arc { .. }) => Some(Arc {
                    center: at(b, 0),
                    from: at(b, 1),
                    normal: at(b, 3),
                }),
                _ => None,
            },
            _ => None,
        }
    }

    fn need_line(&self, r: &Ref) -> Result<Ln, String> {
        self.line(r).ok_or_else(|| format!("`{r}` is not a line"))
    }

    /// A line entity, or the two points given.
    fn pair(&self, of: &[Ref]) -> Result<Ln, String> {
        match of {
            [one] => self.need_line(one),
            [a, b] => Ok(Ln {
                a: self.point(a)?,
                b: self.point(b)?,
            }),
            _ => Err("expected a line or two points".to_owned()),
        }
    }

    /// The point where two curves are joined by a `coincident` of their ends, taken on `a`.
    fn joint(&self, a: &Ref, b: &Ref) -> Result<P, String> {
        let (a, b) = (a.entity(), b.entity());
        self.constraints
            .iter()
            .filter(|c| c.rule == Rule3::Coincident)
            .find_map(|c| match &c.of[..] {
                [p, q] if p.entity() == a && q.entity() == b => Some(p),
                [p, q] if q.entity() == a && p.entity() == b => Some(q),
                _ => None,
            })
            .ok_or_else(|| {
                "a tangency needs the two ends joined by a `coincident` first".to_owned()
            })
            .and_then(|r| self.point(r))
    }

    fn bind(&self, c: &Constraint3, value: f64, x: &[f64]) -> Result<Vec<Equation>, String> {
        let eq = |kind: Kind, points: Vec<P>| Equation { kind, points };
        let lines = |a: Ln, b: Ln, kind: Kind| eq(kind, vec![a.a, a.b, b.a, b.b]);
        let get = |p: P, i: usize| p.map_or(0.0, |b| x[b + i]);
        let of = &c.of[..];
        let one = |e: Equation| Ok(vec![e]);
        match (c.rule, of) {
            (Rule3::Coincident, [a, b]) => one(eq(
                Kind::Same([true; 3]),
                vec![self.point(a)?, self.point(b)?],
            )),
            (Rule3::On, [p, curve]) => {
                let p = self.point(p)?;
                if let Some(l) = self.line(curve) {
                    one(eq(Kind::OnLine, vec![p, l.a, l.b]))
                } else if let Some(arc) = self.arc(curve) {
                    Ok(vec![
                        eq(Kind::EqualLength, vec![arc.center, p, arc.center, arc.from]),
                        eq(Kind::Square, vec![arc.normal, arc.center, p]),
                    ])
                } else {
                    Err(format!("`{curve}` is not a line or arc"))
                }
            }
            (Rule3::Along(axis), _) => {
                let l = self.pair(of)?;
                let mask = std::array::from_fn(|i| i != axis.index());
                one(eq(Kind::Same(mask), vec![l.a, l.b]))
            }
            (Rule3::ParallelPlane(axis), _) => {
                let l = self.pair(of)?;
                let mask = std::array::from_fn(|i| i == axis.index());
                one(eq(Kind::Same(mask), vec![l.a, l.b]))
            }
            (Rule3::OnPlane(axis), [r]) => {
                let mask = std::array::from_fn(|i| i == axis.index());
                let on = |p: P| eq(Kind::Same(mask), vec![p, None]);
                match self.line(r) {
                    Some(l) => Ok(vec![on(l.a), on(l.b)]),
                    None => one(on(self.point(r)?)),
                }
            }
            (Rule3::Parallel, [a, b]) => one(lines(
                self.need_line(a)?,
                self.need_line(b)?,
                Kind::Parallel,
            )),
            (Rule3::Perpendicular, [a, b]) => one(lines(
                self.need_line(a)?,
                self.need_line(b)?,
                Kind::Perpendicular,
            )),
            (Rule3::Collinear, [a, b]) => {
                let (a, b) = (self.need_line(a)?, self.need_line(b)?);
                Ok(vec![
                    eq(Kind::OnLine, vec![b.a, a.a, a.b]),
                    eq(Kind::OnLine, vec![b.b, a.a, a.b]),
                ])
            }
            (Rule3::Equal, [a, b]) => match (self.line(a), self.line(b)) {
                (Some(a), Some(b)) => one(lines(a, b, Kind::EqualLength)),
                _ => match (self.arc(a), self.arc(b)) {
                    (Some(a), Some(b)) => one(eq(
                        Kind::EqualLength,
                        vec![a.center, a.from, b.center, b.from],
                    )),
                    _ => Err("`equal` takes two lines or two arcs".to_owned()),
                },
            },
            (Rule3::Tangent, [a, b]) => match (self.line(a), self.arc(a), self.arc(b)) {
                (Some(l), _, Some(arc)) => one(eq(
                    Kind::TangentLine,
                    vec![arc.normal, arc.center, self.joint(b, a)?, l.a, l.b],
                )),
                (_, Some(first), Some(second)) => one(eq(
                    Kind::TangentArcs,
                    vec![
                        first.normal,
                        first.center,
                        self.joint(a, b)?,
                        second.normal,
                        second.center,
                    ],
                )),
                _ => match (self.arc(a), self.line(b)) {
                    (Some(arc), Some(l)) => one(eq(
                        Kind::TangentLine,
                        vec![arc.normal, arc.center, self.joint(a, b)?, l.a, l.b],
                    )),
                    _ => Err("`tangent` takes a line and an arc, or two arcs".to_owned()),
                },
            },
            (Rule3::Midpoint, [p, l]) => {
                let l = self.need_line(l)?;
                one(eq(Kind::Midpoint, vec![self.point(p)?, l.a, l.b]))
            }
            (Rule3::Fix, [p]) => one(eq(
                Kind::At(c.at.ok_or("`fix` needs `at`")?),
                vec![self.point(p)?],
            )),
            (Rule3::Distance, [r]) => {
                let l = self.need_line(r)?;
                positive(value)?;
                one(eq(Kind::Distance(value), vec![l.a, l.b]))
            }
            (Rule3::Distance, [a, b]) => {
                if let Some(axis) = c.along {
                    let (a, b) = (self.point(a)?, self.point(b)?);
                    let i = axis.index();
                    let side = if get(b, i) < get(a, i) { -1.0 } else { 1.0 };
                    one(eq(
                        Kind::Offset {
                            axis: i,
                            side,
                            value,
                        },
                        vec![a, b],
                    ))
                } else if let Some(l) = self.line(b) {
                    positive(value)?;
                    one(eq(
                        Kind::LineDistance(value),
                        vec![self.point(a)?, l.a, l.b],
                    ))
                } else {
                    positive(value)?;
                    one(eq(
                        Kind::Distance(value),
                        vec![self.point(a)?, self.point(b)?],
                    ))
                }
            }
            (Rule3::Radius | Rule3::Diameter, [r]) => {
                let arc = self.arc(r).ok_or_else(|| format!("`{r}` is not an arc"))?;
                positive(value)?;
                let radius = if c.rule == Rule3::Diameter {
                    value / 2.0
                } else {
                    value
                };
                one(eq(Kind::Distance(radius), vec![arc.center, arc.from]))
            }
            (Rule3::Angle, [a, b]) => {
                if !(0.0..=std::f64::consts::PI).contains(&value) {
                    return Err("an angle in a 3D sketch is from 0 to 180 degrees".to_owned());
                }
                one(lines(
                    self.need_line(a)?,
                    self.need_line(b)?,
                    Kind::Angle(value),
                ))
            }
            _ => Err(format!("`{}` does not fit what it refers to", c.rule.key())),
        }
    }
}

fn positive(value: f64) -> Result<(), String> {
    if value > 0.0 {
        Ok(())
    } else {
        Err("the value must be greater than zero".to_owned())
    }
}

struct System {
    x: Vec<f64>,
    base: Vec<usize>,
    equations: Vec<(Owner, Equation)>,
}

fn unknowns(geom: &Geom3) -> Vec<f64> {
    match *geom {
        Geom3::Point { at } => at.to_vec(),
        Geom3::Line { from, to } => [from, to].concat(),
        Geom3::Arc {
            center,
            from,
            to,
            normal,
        } => {
            let l = normal.iter().map(|v| v * v).sum::<f64>().sqrt();
            [center, from, to, normal.map(|v| v / l)].concat()
        }
    }
}

fn place(geom: &Geom3, v: &[f64]) -> Geom3 {
    let at = |k: usize| [v[3 * k], v[3 * k + 1], v[3 * k + 2]];
    match geom {
        Geom3::Point { .. } => Geom3::Point { at: at(0) },
        Geom3::Line { .. } => Geom3::Line {
            from: at(0),
            to: at(1),
        },
        Geom3::Arc { .. } => Geom3::Arc {
            center: at(0),
            from: at(1),
            to: at(2),
            normal: at(3),
        },
    }
}

/// An angle between two parallel lines gives the solver no direction to turn in: the second
/// line's end is moved a little, always the same way.
fn nudge(x: &mut [f64], equation: &Equation) {
    let Kind::Angle(target) = equation.kind else {
        return;
    };
    let get = |p: P| -> [f64; 3] { std::array::from_fn(|i| p.map_or(0.0, |b| x[b + i])) };
    let dir = |a: P, b: P| -> [f64; 3] { std::array::from_fn(|i| get(b)[i] - get(a)[i]) };
    let (u, w) = (
        dir(equation.points[0], equation.points[1]),
        dir(equation.points[2], equation.points[3]),
    );
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let size = |a: [f64; 3]| a.iter().map(|v| v * v).sum::<f64>().sqrt();
    let flat = size(cross(u, w)) <= 1e-9 * size(u) * size(w);
    let done = target.abs() < 1e-9 || (target - std::f64::consts::PI).abs() < 1e-9;
    if !flat || done {
        return;
    }
    // Square to the line, towards +Z, or +X for a vertical line.
    let up = if u[0].hypot(u[1]) > 1e-9 * size(u) {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let side = cross(cross(w, up), w);
    let l = size(side);
    if let (Some(end), true) = (equation.points[3], l > 0.0) {
        for i in 0..3 {
            x[end + i] += side[i] / l * size(w) * 1e-3;
        }
    }
}

fn build(
    entities: &[Entity3],
    constraints: &[Constraint3],
    value: &mut dyn FnMut(&Constraint3) -> Result<f64, String>,
) -> Result<System, SolveError> {
    let mut x = Vec::new();
    let mut base = Vec::with_capacity(entities.len());
    for entity in entities {
        base.push(x.len());
        x.extend(unknowns(&entity.geom));
    }
    let mut equations = Vec::new();
    for (entity, b) in entities.iter().zip(&base) {
        if let Geom3::Arc { .. } = entity.geom {
            let (c, from, to, n) = (at(*b, 0), at(*b, 1), at(*b, 2), at(*b, 3));
            for (kind, points) in [
                (Kind::Unit, vec![n]),
                (Kind::Square, vec![n, c, from]),
                (Kind::Square, vec![n, c, to]),
                (Kind::EqualLength, vec![c, from, c, to]),
            ] {
                equations.push((Owner::Internal, Equation { kind, points }));
            }
        }
    }
    let binder = Binder {
        entities,
        constraints,
        base: &base,
    };
    for (i, c) in constraints.iter().enumerate() {
        if c.driven {
            continue;
        }
        let fail = |message: String| SolveError {
            constraint: c.id.clone(),
            message,
        };
        let target = if c.rule.is_dimension() {
            value(c)
                .map_err(|m| fail(format!("`{}`: {m}", c.value.as_deref().unwrap_or_default())))?
        } else {
            0.0
        };
        for equation in binder.bind(c, target, &x).map_err(fail)? {
            equations.push((Owner::Constraint(i), equation));
        }
    }
    Ok(System { x, base, equations })
}

struct Group {
    equations: Vec<usize>,
    vars: Vec<usize>,
}

/// The connected groups of the equations, in order of their first unknown.
fn groups(system: &System) -> Vec<Group> {
    let n = system.x.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let vars: Vec<Vec<usize>> = system.equations.iter().map(|(_, e)| e.vars()).collect();
    for touched in &vars {
        for pair in touched.windows(2) {
            let (a, b) = (root(&mut parent, pair[0]), root(&mut parent, pair[1]));
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut out: std::collections::BTreeMap<usize, Group> = Default::default();
    for (i, touched) in vars.iter().enumerate() {
        if let Some(first) = touched.first() {
            let r = root(&mut parent, *first);
            out.entry(r)
                .or_insert_with(|| Group {
                    equations: Vec::new(),
                    vars: Vec::new(),
                })
                .equations
                .push(i);
        }
    }
    for v in 0..n {
        if let Some(group) = out.get_mut(&root(&mut parent, v)) {
            group.vars.push(v);
        }
    }
    out.into_values().collect()
}

/// Residuals, Jacobian and the equation of each row, for one group at `x`.
fn linearise(system: &System, group: &Group, x: &[f64]) -> (Vec<f64>, Matrix, Vec<usize>) {
    let mut local = vec![usize::MAX; x.len()];
    for (i, v) in group.vars.iter().enumerate() {
        local[*v] = i;
    }
    let mut residuals = Vec::new();
    let mut rows = Vec::new();
    let mut owners = Vec::new();
    for index in &group.equations {
        for residual in system.equations[*index].1.residuals(x) {
            residuals.push(residual.value);
            rows.push(residual.partials);
            owners.push(*index);
        }
    }
    let mut jacobian = Matrix::zeros(rows.len(), group.vars.len());
    for (r, row) in rows.iter().enumerate() {
        for (var, partial) in row {
            *jacobian.at_mut(r, local[*var]) += *partial;
        }
    }
    (residuals, jacobian, owners)
}

fn worst(residuals: &[f64]) -> f64 {
    residuals.iter().fold(0.0, |m, r| m.max(r.abs()))
}

fn levenberg_marquardt(system: &System, group: &Group, x: &mut [f64]) -> bool {
    let n = group.vars.len();
    let mut lambda = 1e-4;
    let (mut residuals, mut jacobian, _) = linearise(system, group, x);
    let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
    for _ in 0..MAX_ITERATIONS {
        if worst(&residuals) <= SOLVED * 1e-3 {
            break;
        }
        let mut normal = Matrix::zeros(n, n);
        let mut gradient = vec![0.0; n];
        for (r, residual) in residuals.iter().enumerate() {
            let row = jacobian.row(r);
            for i in 0..n {
                if row[i] == 0.0 {
                    continue;
                }
                gradient[i] -= row[i] * residual;
                for j in 0..=i {
                    *normal.at_mut(i, j) += row[i] * row[j];
                }
            }
        }
        let before = cost(&residuals);
        let mut moved = false;
        for _ in 0..40 {
            let mut damped = normal.clone();
            for i in 0..n {
                *damped.at_mut(i, i) += lambda * normal.at(i, i).max(1e-6);
            }
            let Some(step) = solve_spd(&damped, &gradient) else {
                lambda *= 10.0;
                continue;
            };
            let mut trial = x.to_vec();
            for (i, var) in group.vars.iter().enumerate() {
                trial[*var] += step[i];
            }
            let (trial_residuals, trial_jacobian, _) = linearise(system, group, &trial);
            if cost(&trial_residuals) < before && trial.iter().all(|v| v.is_finite()) {
                x.copy_from_slice(&trial);
                residuals = trial_residuals;
                jacobian = trial_jacobian;
                lambda = (lambda / 5.0).max(1e-12);
                moved = true;
                break;
            }
            lambda *= 5.0;
            if lambda > 1e12 {
                break;
            }
        }
        if !moved {
            break;
        }
    }
    worst(&residuals) <= SOLVED
}

/// Solves a group that turns lines with each of them first held at the length it has, so
/// that lines turn rather than shrink; where that cannot be done, as it stands.
fn solve_keeping_lengths(system: &mut System, group: &Group, x: &mut [f64]) -> bool {
    let mut lines: Vec<[P; 2]> = Vec::new();
    for i in &group.equations {
        let e = &system.equations[*i].1;
        let turned: &[[usize; 2]] = match e.kind {
            Kind::Parallel | Kind::Perpendicular | Kind::Angle(_) => &[[0, 1], [2, 3]],
            Kind::Same(mask) if mask != [true; 3] && e.points[1].is_some() => &[[0, 1]],
            _ => &[],
        };
        for [a, b] in turned {
            let line = [e.points[*a], e.points[*b]];
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    let count = system.equations.len();
    let mut held = Group {
        equations: group.equations.clone(),
        vars: group.vars.clone(),
    };
    for [a, b] in &lines {
        let get = |p: &P, i: usize| p.map_or(0.0, |b| x[b + i]);
        let length = (0..3)
            .map(|i| (get(b, i) - get(a, i)).powi(2))
            .sum::<f64>()
            .sqrt();
        held.equations.push(system.equations.len());
        system.equations.push((
            Owner::Internal,
            Equation {
                kind: Kind::Distance(length),
                points: vec![*a, *b],
            },
        ));
    }
    let mut trial = x.to_vec();
    let done = !lines.is_empty() && levenberg_marquardt(system, &held, &mut trial);
    system.equations.truncate(count);
    if done {
        x.copy_from_slice(&trial);
        return true;
    }
    levenberg_marquardt(system, group, x)
}

/// True if a line turned to point the other way, or an arc turned over.
fn turns_round(entities: &[Entity3], base: &[usize], before: &[f64], after: &[f64]) -> bool {
    entities.iter().zip(base).any(|(entity, b)| {
        let along = |x: &[f64]| -> [f64; 3] {
            match entity.geom {
                Geom3::Line { .. } => std::array::from_fn(|i| x[b + 3 + i] - x[b + i]),
                Geom3::Arc { .. } => std::array::from_fn(|i| x[b + 9 + i]),
                Geom3::Point { .. } => [0.0; 3],
            }
        };
        let (u, w) = (along(before), along(after));
        u.iter().zip(w).map(|(a, b)| a * b).sum::<f64>() < 0.0
    })
}

/// Solves `entities` under `constraints`.
///
/// `value` gives each driving dimension: millimetres, or radians for angles. Of two
/// constraints that cannot both hold, the later one is named.
///
/// # Errors
///
/// A constraint that does not make sense for what it refers to.
pub fn solve(
    entities: &[Entity3],
    constraints: &[Constraint3],
    value: &mut dyn FnMut(&Constraint3) -> Result<f64, String>,
) -> Result<Solution3, SolveError> {
    let mut solution = solve_with(entities, constraints, value, true)?;
    if !collapses(entities, &solution.entities) {
        return Ok(solution);
    }
    // Relations that are all met by shrinking a line to nothing are in conflict (#711). The
    // first one that does it is named, and the entities stay as they were.
    let culprit = (1..=constraints.len()).find(|&n| {
        solve_with(entities, &constraints[..n], value, true)
            .is_ok_and(|s| collapses(entities, &s.entities))
    });
    if let Some(culprit) = culprit.map(|n| &constraints[n - 1]) {
        for (entity, state) in entities.iter().zip(&mut solution.states) {
            if culprit.of.iter().any(|r| r.entity() == Some(&entity.id)) {
                *state = State::Conflict;
            }
        }
        solution.redundant.retain(|id| id != &culprit.id);
        solution.conflicting = vec![culprit.id.clone()];
        solution.converged = false;
        solution.entities = entities.to_vec();
    }
    Ok(solution)
}

/// True if a line that had a length has none left.
fn collapses(before: &[Entity3], after: &[Entity3]) -> bool {
    let length = |geom: &Geom3| match *geom {
        Geom3::Line { from, to } => Some(
            (0..3)
                .map(|i| (to[i] - from[i]).powi(2))
                .sum::<f64>()
                .sqrt(),
        ),
        _ => None,
    };
    before.iter().zip(after).any(|(a, b)| {
        length(&a.geom).is_some_and(|l| l > 1e-6) && length(&b.geom).is_some_and(|l| l <= 1e-6)
    })
}

/// [`solve`], with lines held at their lengths while they turn only if `hold_lengths`: a
/// drag changes lengths on purpose.
pub(super) fn solve_with(
    entities: &[Entity3],
    constraints: &[Constraint3],
    value: &mut dyn FnMut(&Constraint3) -> Result<f64, String>,
    hold_lengths: bool,
) -> Result<Solution3, SolveError> {
    let mut system = build(entities, constraints, value)?;
    let x = system.x.clone();
    let groups = groups(&system);
    // Where each dimension stands now, to walk from.
    let targets: Vec<Option<(f64, f64)>> = system
        .equations
        .iter()
        .map(|(_, e)| {
            let mut kind = e.kind;
            let goal = *kind.target_mut()?;
            // The residual with a target of zero is the present measure (signed offsets
            // carry their side).
            *kind.target_mut()? = 0.0;
            let now = Equation {
                kind,
                points: e.points.clone(),
            }
            .residuals(&x)
            .first()?
            .value;
            let sign = match kind {
                Kind::Offset { side, .. } => side,
                _ => 1.0,
            };
            Some((now * sign, goal))
        })
        .collect();
    let attempt = |system: &mut System, steps: usize| -> (Vec<f64>, Vec<bool>, bool) {
        let mut now = x.clone();
        let mut ok = vec![false; groups.len()];
        let mut turned = false;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            for ((_, e), target) in system.equations.iter_mut().zip(&targets) {
                if let (Some(slot), Some((from, to))) = (e.kind.target_mut(), target) {
                    *slot = from + (to - from) * t;
                }
            }
            let previous = now.clone();
            for (_, e) in &system.equations {
                nudge(&mut now, e);
            }
            for (g, group) in groups.iter().enumerate() {
                ok[g] = if hold_lengths {
                    solve_keeping_lengths(system, group, &mut now)
                } else {
                    levenberg_marquardt(system, group, &mut now)
                };
            }
            turned |= turns_round(entities, &system.base, &previous, &now);
        }
        (now, ok, turned)
    };
    let (mut solved, mut ok, mut flipped) = attempt(&mut system, 1);
    if flipped || ok.contains(&false) {
        for steps in [4, 16, 64] {
            let (stepped, stepped_ok, turned) = attempt(&mut system, steps);
            let better =
                stepped_ok.iter().filter(|b| **b).count() > ok.iter().filter(|b| **b).count();
            if !stepped_ok.contains(&false) && !turned {
                (solved, ok, flipped) = (stepped, stepped_ok, false);
                break;
            }
            if better {
                (solved, ok, flipped) = (stepped, stepped_ok, turned);
            }
        }
    }
    for ((_, e), target) in system.equations.iter_mut().zip(&targets) {
        if let (Some(slot), Some((_, to))) = (e.kind.target_mut(), target) {
            *slot = *to;
        }
    }

    let mut can_move = vec![true; solved.len()];
    let mut rank_total = 0;
    let mut redundant: Vec<ConstraintId> = Vec::new();
    let mut conflicting: Vec<ConstraintId> = Vec::new();
    for group in &groups {
        let (residuals, jacobian, owners) = linearise(&system, group, &solved);
        let (rank, null_space) = rank_and_null_space(&jacobian, DEPENDENT);
        rank_total += rank;
        for (i, var) in group.vars.iter().enumerate() {
            can_move[*var] = null_space.iter().any(|v| v[i].abs() > MOVES);
        }
        // A relation in space often has more rows than it takes away (two parallel lines:
        // three rows, two freedoms), so it is redundant only if none of its rows adds
        // anything, and in conflict if a row that adds nothing is not met.
        let mut space = RowSpace::default();
        let mut tally: std::collections::BTreeMap<usize, (bool, f64)> = Default::default();
        for (row, index) in owners.iter().enumerate() {
            let adds = space.add(jacobian.row(row), DEPENDENT);
            if let Owner::Constraint(c) = system.equations[*index].0 {
                let entry = tally.entry(c).or_insert((false, 0.0));
                entry.0 |= adds;
                if !adds {
                    entry.1 = entry.1.max(residuals[row].abs());
                }
            }
        }
        for (c, (adds, off)) in tally {
            let id = constraints[c].id.clone();
            if off > CONFLICT {
                conflicting.push(id);
            } else if !adds {
                redundant.push(id);
            }
        }
    }

    let mut out = Vec::with_capacity(entities.len());
    let mut states = Vec::with_capacity(entities.len());
    for (entity, b) in entities.iter().zip(&system.base) {
        let count = unknowns(&entity.geom).len();
        let in_conflict = constraints
            .iter()
            .filter(|c| conflicting.contains(&c.id))
            .any(|c| c.of.iter().any(|r| r.entity() == Some(&entity.id)));
        states.push(if in_conflict {
            State::Conflict
        } else if can_move[*b..b + count].contains(&true) {
            State::Free
        } else {
            State::Defined
        });
        out.push(Entity3 {
            id: entity.id.clone(),
            geom: place(&entity.geom, &solved[*b..]),
            construction: entity.construction,
        });
    }
    Ok(Solution3 {
        entities: out,
        converged: !ok.contains(&false),
        dof: solved.len() - rank_total,
        states,
        redundant,
        conflicting,
        flipped,
    })
}
