//! The constraint solver.
//!
//! [`solve`] moves the entities of a sketch so that its constraints and dimensions hold,
//! starting from where they are, and reports how well defined the result is.
//!
//! - **Solve**: Levenberg-Marquardt, one connected group of entities at a time, so that a
//!   failure stays local. It starts from the current positions and prefers the smallest
//!   move, so entities that are not fully constrained stay where they were.
//! - **Large changes**: if a direct solve fails, reverses the direction of a line or turns an
//!   arc inside out, the dimensions are walked from their present values to the new ones in
//!   steps and the sketch follows; each step is checked against the one before.
//! - **Diagnosis**: the rank of the Jacobian gives the degrees of freedom; its null space
//!   tells which entities can still move; adding the equations one at a time tells which
//!   constraint brings nothing new (redundant) or cannot be met (conflicting).
//!
//! Everything runs in a fixed order with no randomness and no threads: the same sketch gives
//! the same numbers every time.

use std::f64::consts::TAU;

use collet_core::{ConstraintId, EntityId};

use crate::constraint::{Constraint, Ref, Rule, Which};
use crate::entity::{Entity, Geom};
use crate::equation::{Circ, Ellipse, Equation, Ln, Num, Pt, Radius};
use crate::linalg::{Matrix, RowSpace, rank_and_null_space, solve_spd};
use crate::spline_eq::{Knot, Spline, SplineEq};

/// A residual below this (millimetres, or radians for directions) counts as met.
pub(crate) const SOLVED: f64 = 1e-9;
/// A redundant constraint's residual may be this large; above it the constraint conflicts.
const CONFLICT: f64 = 1e-6;
/// Relative tolerance for deciding that an equation or an unknown is dependent.
const DEPENDENT: f64 = 1e-8;
/// An unknown whose share of a free direction is above this can move.
const MOVES: f64 = 1e-6;
const MAX_ITERATIONS: usize = 200;

/// How well an entity is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// It cannot move: fully defined.
    Defined,
    /// It can still move: under-defined.
    Free,
    /// A constraint on it cannot be met.
    Conflict,
}

/// A solved sketch.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    /// The entities at their solved positions, in the order they were given.
    pub entities: Vec<Entity>,
    /// True if every constraint is met.
    pub converged: bool,
    /// The degrees of freedom left: 0 for a fully defined sketch.
    pub dof: usize,
    /// The state of each entity, in the same order as `entities`.
    pub states: Vec<State>,
    /// Constraints that are met but bring nothing new.
    pub redundant: Vec<ConstraintId>,
    /// Constraints that cannot be met together with those before them.
    pub conflicting: Vec<ConstraintId>,
    /// True if the only solution found reverses the direction of a line or turns an arc
    /// inside out. The sketch is valid but may not be the shape that was meant.
    pub flipped: bool,
}

/// Why a sketch cannot be solved at all: a constraint that does not make sense. (A sketch
/// whose constraints contradict each other is not an error here; it comes back with
/// `converged == false` and the culprits named.)
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{constraint}`: {message}")]
pub struct SolveError {
    /// The constraint.
    pub constraint: ConstraintId,
    /// What is wrong with it.
    pub message: String,
}

/// Where an equation came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// A condition of the system itself, which never takes the blame for a redundancy or a
    /// conflict: an arc's ends being equally far from its centre, a reference entity staying
    /// where the model puts it, an entity lying on its reference.
    Internal,
    /// The constraint at this index.
    Constraint(usize),
}

pub(crate) struct System {
    pub x: Vec<f64>,
    /// First unknown of each entity.
    pub base: Vec<usize>,
    pub equations: Vec<(Owner, Equation)>,
}

/// Where point `which` of `geom` starts among the entity's unknowns, if it has that point.
pub(crate) fn point_offset(geom: &Geom, which: Which) -> Option<usize> {
    match (geom, which) {
        (Geom::Line { .. }, Which::Start) => Some(0),
        (Geom::Line { .. }, Which::End) => Some(2),
        (Geom::Arc { .. } | Geom::Circle { .. } | Geom::Ellipse { .. }, Which::Center) => Some(0),
        (Geom::Arc { .. }, Which::Start) => Some(2),
        (Geom::Arc { .. }, Which::End) => Some(4),
        (Geom::Ellipse { .. }, Which::Major) => Some(2),
        (Geom::Ellipse { .. }, Which::Minor) => Some(4),
        // A trimmed curve's unknowns go on with where it starts and ends, as parameters and
        // then as points; see `unknowns`.
        (Geom::Ellipse { trim: Some(_), .. }, Which::Start) => Some(8),
        (Geom::Ellipse { trim: Some(_), .. }, Which::End) => Some(10),
        (
            Geom::Spline {
                points,
                trim: Some(_),
                ..
            },
            Which::Start,
        ) => Some(2 * points.len() + 2),
        (
            Geom::Spline {
                points,
                trim: Some(_),
                ..
            },
            Which::End,
        ) => Some(2 * points.len() + 4),
        (Geom::Spline { points, .. }, Which::Fit(n)) => {
            let n = usize::from(n);
            (1..=points.len()).contains(&n).then(|| 2 * (n - 1))
        }
        (Geom::Spline { closed: false, .. }, Which::Start) => Some(0),
        (
            Geom::Spline {
                points,
                closed: false,
                ..
            },
            Which::End,
        ) => Some(2 * (points.len() - 1)),
        _ => None,
    }
}

pub(crate) fn unknowns(geom: &Geom) -> Vec<f64> {
    let tips = |trim: [f64; 2]| {
        let ends = geom.trimmed_ends().unwrap_or_default();
        trim.into_iter().chain(ends.into_iter().flatten())
    };
    match *geom {
        Geom::Point { at } => vec![at[0], at[1]],
        Geom::Line { from, to } => vec![from[0], from[1], to[0], to[1]],
        Geom::Arc { center, from, to } => {
            vec![center[0], center[1], from[0], from[1], to[0], to[1]]
        }
        Geom::Circle { center, radius } => vec![center[0], center[1], radius],
        Geom::Ellipse {
            center,
            major,
            minor,
            trim,
        } => {
            let mut out = vec![center[0], center[1], major[0], major[1], minor[0], minor[1]];
            out.extend(trim.into_iter().flat_map(tips));
            out
        }
        Geom::Spline {
            ref points, trim, ..
        } => {
            let mut out: Vec<f64> = points.iter().flatten().copied().collect();
            out.extend(trim.into_iter().flat_map(tips));
            out
        }
        Geom::Text { at, .. } => vec![at[0], at[1]],
    }
}

pub(crate) fn pt(base: usize) -> Pt {
    Pt {
        x: Num::Var(base),
        y: Num::Var(base + 1),
    }
}

struct Binder<'a> {
    entities: &'a [Entity],
    constraints: &'a [Constraint],
    base: &'a [usize],
}

impl Binder<'_> {
    fn find(&self, id: &EntityId) -> Result<usize, String> {
        self.entities
            .iter()
            .position(|e| &e.id == id)
            .ok_or_else(|| format!("there is no entity `{id}`"))
    }

    fn point(&self, r: &Ref) -> Result<Pt, String> {
        let not_a_point = || format!("`{r}` is not a point");
        match r {
            Ref::Origin => Ok(Pt {
                x: Num::Const(0.0),
                y: Num::Const(0.0),
            }),
            Ref::Entity(id) => {
                let i = self.find(id)?;
                match self.entities[i].geom {
                    Geom::Point { .. } | Geom::Text { .. } => Ok(pt(self.base[i])),
                    Geom::Line { .. } | Geom::Arc { .. } => Err(format!(
                        "`{r}` is not a point; use `{id}.start` or `{id}.end`"
                    )),
                    Geom::Circle { .. } | Geom::Ellipse { .. } => {
                        Err(format!("`{r}` is not a point; use `{id}.center`"))
                    }
                    Geom::Spline { .. } => Err(format!("`{r}` is not a point; use `{id}.p1`")),
                }
            }
            Ref::Point(id, which) => {
                let i = self.find(id)?;
                point_offset(&self.entities[i].geom, *which)
                    .map(|offset| pt(self.base[i] + offset))
                    .ok_or_else(not_a_point)
            }
        }
    }

    fn ellipse(&self, r: &Ref) -> Option<Ellipse> {
        let Ref::Entity(id) = r else { return None };
        let i = self.find(id).ok()?;
        matches!(self.entities[i].geom, Geom::Ellipse { .. }).then(|| Ellipse {
            center: pt(self.base[i]),
            major: pt(self.base[i] + 2),
            minor: pt(self.base[i] + 4),
        })
    }

    fn line(&self, r: &Ref) -> Option<Ln> {
        let Ref::Entity(id) = r else { return None };
        let i = self.find(id).ok()?;
        matches!(self.entities[i].geom, Geom::Line { .. }).then(|| Ln {
            a: pt(self.base[i]),
            b: pt(self.base[i] + 2),
        })
    }

    fn circle(&self, r: &Ref) -> Option<Circ> {
        let Ref::Entity(id) = r else { return None };
        let i = self.find(id).ok()?;
        let base = self.base[i];
        match self.entities[i].geom {
            Geom::Circle { .. } => Some(Circ {
                center: pt(base),
                radius: Radius::Var(base + 2),
            }),
            Geom::Arc { .. } => Some(Circ {
                center: pt(base),
                radius: Radius::To(pt(base + 2)),
            }),
            _ => None,
        }
    }

    /// The point where two curves are joined end to end by a `coincident` constraint.
    ///
    /// A tangency at such a joint is written with the joint itself (the radius there is at
    /// a right angle to the line). The general form, the distance from the centre to the
    /// line equals the radius, is met to second order only when the touching point is also
    /// pinned to the circle, and the solver would crawl and misjudge the rank.
    fn joint(&self, a: &Ref, b: &Ref) -> Option<Pt> {
        let (a, b) = (a.entity()?, b.entity()?);
        let end = |r: &Ref, id: &EntityId| matches!(r, Ref::Point(of, Which::Start | Which::End) if of == id);
        self.constraints
            .iter()
            .filter(|c| c.rule == Rule::Coincident)
            .find_map(|c| match c.of.as_slice() {
                [p, q] if (end(p, a) && end(q, b)) || (end(p, b) && end(q, a)) => {
                    self.point(p).ok()
                }
                _ => None,
            })
    }

    fn spline(&self, r: &Ref) -> Option<(Spline, &EntityId)> {
        let Ref::Entity(id) = r else { return None };
        let i = self.find(id).ok()?;
        match self.entities[i].geom {
            Geom::Spline {
                ref points, closed, ..
            } => Some((
                Spline {
                    base: self.base[i],
                    n: points.len(),
                    closed,
                },
                &self.entities[i].id,
            )),
            _ => None,
        }
    }

    /// Where a spline is joined to `other` by a `coincident` between one of its points and an
    /// end (or point) of `other`: the number of the spline's point, and the other reference.
    fn spline_joint(&self, spline: &Ref, other: &Ref) -> Option<(Knot, &Ref)> {
        let (a, b) = (spline.entity()?, other.entity()?);
        let knot = |r: &Ref| -> Option<Knot> {
            let Ref::Point(of, which) = r else {
                return None;
            };
            if of != a {
                return None;
            }
            let i = self.find(a).ok()?;
            let geom = &self.entities[i].geom;
            let offset = point_offset(geom, *which)?;
            Some(match geom {
                Geom::Spline {
                    points,
                    trim: Some(_),
                    ..
                } if matches!(which, Which::Start | Which::End) => {
                    let end = usize::from(*which == Which::End);
                    Knot::Trimmed(self.base[i] + 2 * points.len() + end)
                }
                _ => Knot::Point(offset / 2),
            })
        };
        let end = |r: &Ref| matches!(r, Ref::Point(of, Which::Start | Which::End | Which::Fit(_)) if of == b);
        self.constraints
            .iter()
            .filter(|c| c.rule == Rule::Coincident)
            .find_map(|c| match c.of.as_slice() {
                [p, q] if end(q) => knot(p)
                    .map(|k| (k, q))
                    .or_else(|| end(p).then(|| knot(q).map(|k| (k, p))).flatten()),
                [p, q] if end(p) => knot(q).map(|k| (k, p)),
                _ => None,
            })
    }

    /// The end of `curve` that lies on the ellipse `on`, or coincides with one of its axis
    /// ends.
    fn ellipse_joint(&self, curve: &Ref, on: &Ref) -> Option<Pt> {
        let (a, b) = (curve.entity()?, on.entity()?);
        let end = |r: &Ref| matches!(r, Ref::Point(of, Which::Start | Which::End) if of == a);
        // The points of the ellipse that are on the curve: its axis ends and, for an arc, its
        // own ends.
        let quadrant = |r: &Ref| matches!(r, Ref::Point(of, Which::Major | Which::Minor | Which::Start | Which::End) if of == b);
        self.constraints.iter().find_map(|c| {
            let [p, q] = c.of.as_slice() else {
                return None;
            };
            let found = match c.rule {
                Rule::On => end(p) && q == on,
                Rule::Coincident => end(p) && quadrant(q) || end(q) && quadrant(p),
                _ => false,
            };
            found
                .then(|| self.point(if end(p) { p } else { q }).ok())
                .flatten()
        })
    }

    /// The equation of a tangency that involves an ellipse or a spline.
    fn tangent_curve(&self, a: &Ref, b: &Ref) -> Result<Option<Equation>, String> {
        let is_curve = |r: &Ref| self.spline(r).is_some() || self.ellipse(r).is_some();
        if !is_curve(a) && !is_curve(b) {
            return Ok(None);
        }
        // The spline or ellipse first.
        let (curve, other) = if self.spline(a).is_some() || (!is_curve(b) && is_curve(a)) {
            (a, b)
        } else if is_curve(b) {
            (b, a)
        } else {
            (a, b)
        };
        if let Some((spline, _)) = self.spline(curve) {
            let Some((knot, joint)) = self.spline_joint(curve, other) else {
                return Err(format!(
                    "a spline is tangent to `{other}` where they join: make one of its points \
                     `coincident` with a point of `{other}` first"
                ));
            };
            if let Some(line) = self.line(other) {
                return Ok(Some(Equation::Spline(SplineEq::Along(
                    spline, knot, line.a, line.b,
                ))));
            }
            if let Some(circ) = self.circle(other) {
                return Ok(Some(Equation::Spline(SplineEq::Across(
                    spline,
                    knot,
                    circ.center,
                    self.point(joint)?,
                ))));
            }
            if let Some((second, _)) = self.spline(other) {
                let (k, _) = self
                    .spline_joint(other, curve)
                    .ok_or("join the two splines at a point of each")?;
                return Ok(Some(Equation::Spline(SplineEq::Parallel(
                    spline, knot, second, k,
                ))));
            }
            return Err(format!(
                "`tangent` with a spline needs a line, an arc or another spline, not `{other}`"
            ));
        }
        let ellipse = self.ellipse(curve).ok_or("not an ellipse")?;
        if let Some(line) = self.line(other) {
            return Ok(Some(match self.ellipse_joint(other, curve) {
                Some(at) => Equation::TangentLineEllipseAt(line, ellipse, at),
                None => Equation::TangentLineEllipse(line, ellipse, 1.0),
            }));
        }
        if let Some(circ) = self.circle(other)
            && let Some(at) = self.ellipse_joint(other, curve)
        {
            return Ok(Some(Equation::TangentCircleEllipseAt(
                circ.center,
                ellipse,
                at,
            )));
        }
        Err(format!(
            "`tangent` with an ellipse needs a line, or an arc with an end on it, not `{other}`"
        ))
    }

    fn need_line(&self, r: &Ref) -> Result<Ln, String> {
        self.exists(r)?;
        self.line(r).ok_or_else(|| format!("`{r}` is not a line"))
    }

    fn need_circle(&self, r: &Ref) -> Result<Circ, String> {
        self.exists(r)?;
        self.circle(r)
            .ok_or_else(|| format!("`{r}` is not an arc or a circle"))
    }

    fn exists(&self, r: &Ref) -> Result<(), String> {
        match r.entity() {
            Some(id) => self.find(id).map(|_| ()),
            None => Ok(()),
        }
    }

    /// The equations of an `on_edge` relation: the entity is the same shape as the reference
    /// entity, ends and centres at the same places.
    fn on_edge(&self, c: &Constraint) -> Result<Vec<Equation>, String> {
        let [entity, reference] = &c.of[..] else {
            return Err("`on_edge` takes an entity and its reference".to_owned());
        };
        let (Ref::Entity(a), Ref::Entity(b)) = (entity, reference) else {
            return Err("`on_edge` takes whole entities".to_owned());
        };
        let (i, j) = (self.find(a)?, self.find(b)?);
        if !self.entities[j].is_reference() {
            return Err(format!("`{b}` is not a reference to a model edge"));
        }
        let at = |r: &Ref| self.point(r);
        let which = |id: &EntityId, w: Which| Ref::Point(id.clone(), w);
        let pair = |w: Which| -> Result<Equation, String> {
            Ok(Equation::Coincident(at(&which(a, w))?, at(&which(b, w))?))
        };
        Ok(match (&self.entities[i].geom, &self.entities[j].geom) {
            (Geom::Point { .. }, Geom::Point { .. }) => vec![Equation::Coincident(
                at(&Ref::Entity(a.clone()))?,
                at(&Ref::Entity(b.clone()))?,
            )],
            (Geom::Line { .. }, Geom::Line { .. }) => {
                vec![pair(Which::Start)?, pair(Which::End)?]
            }
            (Geom::Arc { .. }, Geom::Arc { .. }) => {
                vec![pair(Which::Center)?, pair(Which::Start)?, pair(Which::End)?]
            }
            (Geom::Circle { .. }, Geom::Circle { .. }) => {
                let circle = |id: &EntityId| {
                    self.circle(&Ref::Entity(id.clone()))
                        .ok_or_else(|| "not a circle".to_owned())
                };
                vec![
                    pair(Which::Center)?,
                    Equation::EqualRadius(circle(a)?, circle(b)?),
                ]
            }
            (Geom::Ellipse { .. }, Geom::Ellipse { .. }) => vec![
                pair(Which::Center)?,
                pair(Which::Major)?,
                pair(Which::Minor)?,
            ],
            (Geom::Spline { points: p, .. }, Geom::Spline { points: q, .. })
                if p.len() == q.len() =>
            {
                (1..=p.len())
                    .map(|n| pair(Which::Fit(n as u16)))
                    .collect::<Result<_, _>>()?
            }
            _ => {
                return Err(format!(
                    "`{a}` is not the same kind of shape as the model edge `{b}` follows"
                ));
            }
        })
    }

    /// The equation of one constraint. `value` is the dimension's value, if it is one.
    fn bind(&self, c: &Constraint, value: Option<f64>) -> Result<Equation, String> {
        let of = |i: usize| -> Result<&Ref, String> {
            c.of.get(i)
                .ok_or_else(|| format!("`{}` needs more references", c.rule.key()))
        };
        let positive = |what: &str| -> Result<f64, String> {
            match value {
                Some(v) if v.is_finite() && v > 0.0 => Ok(v),
                Some(v) => Err(format!("the {what} is {v}; it must be more than zero")),
                None => Err("a dimension needs a value".to_owned()),
            }
        };
        Ok(match c.rule {
            Rule::Coincident => Equation::Coincident(self.point(of(0)?)?, self.point(of(1)?)?),
            Rule::On => {
                let p = self.point(of(0)?)?;
                let curve = of(1)?;
                self.exists(curve)?;
                if let Some((spline, _)) = self.spline(curve) {
                    return Ok(Equation::Spline(SplineEq::On(spline, p)));
                }
                match (self.line(curve), self.circle(curve), self.ellipse(curve)) {
                    (Some(l), ..) => Equation::PointOnLine(p, l),
                    (_, Some(circ), _) => Equation::PointOnCircle(p, circ),
                    (.., Some(ellipse)) => Equation::PointOnEllipse(p, ellipse),
                    _ => {
                        return Err(format!("`{curve}` is not a line or a curve"));
                    }
                }
            }
            Rule::Horizontal | Rule::Vertical => {
                let (p, q) = if c.of.len() == 1 {
                    let l = self.need_line(of(0)?)?;
                    (l.a, l.b)
                } else {
                    (self.point(of(0)?)?, self.point(of(1)?)?)
                };
                if c.rule == Rule::Horizontal {
                    Equation::SameY(p, q)
                } else {
                    Equation::SameX(p, q)
                }
            }
            Rule::Parallel => Equation::Parallel(self.need_line(of(0)?)?, self.need_line(of(1)?)?),
            Rule::Collinear => {
                Equation::Collinear(self.need_line(of(0)?)?, self.need_line(of(1)?)?)
            }
            Rule::OnEdge => return Err("`on_edge` is bound as a group".to_owned()),
            Rule::Perpendicular => {
                Equation::Perpendicular(self.need_line(of(0)?)?, self.need_line(of(1)?)?)
            }
            Rule::Equal => {
                let (a, b) = (of(0)?, of(1)?);
                self.exists(a)?;
                self.exists(b)?;
                match (self.line(a), self.line(b), self.circle(a), self.circle(b)) {
                    (Some(a), Some(b), ..) => Equation::EqualLength(a, b),
                    (.., Some(a), Some(b)) => Equation::EqualRadius(a, b),
                    _ => {
                        return Err("`equal` needs two lines, or two arcs or circles".to_owned());
                    }
                }
            }
            Rule::Tangent => {
                let (a, b) = (of(0)?, of(1)?);
                self.exists(a)?;
                self.exists(b)?;
                if let Some(equation) = self.tangent_curve(a, b)? {
                    return Ok(equation);
                }
                let joint = self.joint(a, b);
                match (self.line(a), self.line(b), self.circle(a), self.circle(b)) {
                    (Some(l), _, _, Some(circ)) | (_, Some(l), Some(circ), _) => match joint {
                        Some(at) => Equation::TangentLineAt(l, circ.center, at),
                        None => Equation::TangentLine(l, circ, 1.0),
                    },
                    (_, _, Some(a), Some(b)) => match joint {
                        Some(at) => Equation::TangentCirclesAt(a.center, b.center, at),
                        None => Equation::TangentCircles(a, b, None),
                    },
                    _ => {
                        return Err(
                            "`tangent` needs a line and an arc or circle, or two arcs or circles"
                                .to_owned(),
                        );
                    }
                }
            }
            Rule::Concentric => {
                Equation::Concentric(self.need_circle(of(0)?)?, self.need_circle(of(1)?)?)
            }
            Rule::Midpoint => Equation::Midpoint(self.point(of(0)?)?, self.need_line(of(1)?)?),
            Rule::Symmetric => Equation::Symmetric(
                self.point(of(0)?)?,
                self.point(of(1)?)?,
                self.need_line(of(2)?)?,
            ),
            Rule::Fix => Equation::Fix(
                self.point(of(0)?)?,
                c.at.ok_or_else(|| "`fix` needs `at`".to_owned())?,
            ),
            Rule::Distance => {
                let d = positive("distance")?;
                if c.of.len() == 1 {
                    let l = self.need_line(of(0)?)?;
                    Equation::Distance(l.a, l.b, d)
                } else {
                    let (a, b) = (of(0)?, of(1)?);
                    self.exists(a)?;
                    self.exists(b)?;
                    if c.along.is_none()
                        && let (Some(ca), Some(cb)) = (self.circle(a), self.circle(b))
                    {
                        // Two circles or arcs: the gap between their circumferences.
                        return Ok(Equation::Gap(ca, cb, None, d));
                    }
                    match (self.line(a), self.line(b), c.along) {
                        (None, None, None) => Equation::Distance(self.point(a)?, self.point(b)?, d),
                        (None, None, Some(along)) => {
                            Equation::Offset(self.point(a)?, self.point(b)?, along, 1.0, d)
                        }
                        (Some(l), None, None) => {
                            Equation::DistanceToLine(self.point(b)?, l, 1.0, d)
                        }
                        (None, Some(l), None) => {
                            Equation::DistanceToLine(self.point(a)?, l, 1.0, d)
                        }
                        (Some(_), Some(_), _) => {
                            return Err("a distance between two lines is not supported; \
                                        dimension a point of one to the other"
                                .to_owned());
                        }
                        (_, _, Some(_)) => {
                            return Err(
                                "`direction` is for a distance between two points".to_owned()
                            );
                        }
                    }
                }
            }
            Rule::Radius => Equation::RadiusIs(self.need_circle(of(0)?)?, positive("radius")?),
            Rule::Diameter => {
                Equation::DiameterIs(self.need_circle(of(0)?)?, positive("diameter")?)
            }
            Rule::Angle => match value {
                Some(v) if v.is_finite() => {
                    Equation::Angle(self.need_line(of(0)?)?, self.need_line(of(1)?)?, 1.0, v)
                }
                _ => return Err("an angle needs a value".to_owned()),
            },
        })
    }
}

/// The equations and unknowns of one connected group.
pub(crate) struct Group {
    pub equations: Vec<usize>,
    pub vars: Vec<usize>,
}

pub(crate) fn groups(system: &System) -> Vec<Group> {
    // Union-find over the unknowns; equations tie their unknowns together.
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
            // The smaller index becomes the root, so the grouping does not depend on the
            // order in which equations were visited.
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut out: Vec<(usize, Group)> = Vec::new();
    for (i, touched) in vars.iter().enumerate() {
        let Some(first) = touched.first() else {
            continue;
        };
        let r = root(&mut parent, *first);
        match out.iter_mut().find(|(key, _)| *key == r) {
            Some((_, group)) => group.equations.push(i),
            None => out.push((
                r,
                Group {
                    equations: vec![i],
                    vars: Vec::new(),
                },
            )),
        }
    }
    for (key, group) in &mut out {
        group.vars = (0..n).filter(|v| root(&mut parent, *v) == *key).collect();
    }
    out.into_iter().map(|(_, group)| group).collect()
}

/// Residuals and Jacobian of one group at `x`.
pub(crate) fn linearise(
    system: &System,
    group: &Group,
    x: &[f64],
) -> (Vec<f64>, Matrix, Vec<usize>) {
    let mut local = vec![usize::MAX; x.len()];
    for (i, v) in group.vars.iter().enumerate() {
        local[*v] = i;
    }
    let mut residuals = Vec::new();
    let mut rows: Vec<Vec<(usize, f64)>> = Vec::new();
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

pub(crate) fn worst(residuals: &[f64]) -> f64 {
    residuals.iter().fold(0.0, |m, r| m.max(r.abs()))
}

/// Levenberg-Marquardt on one group. Returns true if every residual is met.
///
/// Damping is normally scaled by each unknown's own pull (Marquardt). A tangency to an
/// ellipse or a spline is first damped evenly (Levenberg), which moves the sketch as little
/// as it can: scaled, an unknown that hardly matters may run far off. Whichever is used
/// first, the other is tried if it fails.
pub(crate) fn levenberg_marquardt(system: &System, group: &Group, x: &mut [f64]) -> bool {
    let even = group.equations.iter().any(|i| {
        matches!(
            system.equations[*i].1,
            Equation::TangentLineEllipse(..)
                | Equation::TangentLineEllipseAt(..)
                | Equation::TangentCircleEllipseAt(..)
                | Equation::Spline(_)
        )
    });
    let start = x.to_vec();
    if damped_newton(system, group, x, even) {
        return true;
    }
    // Only an ellipse or a spline gets the second try: other sketches behave as they did.
    if !even {
        return false;
    }
    let first = x.to_vec();
    x.copy_from_slice(&start);
    if damped_newton(system, group, x, !even) {
        return true;
    }
    x.copy_from_slice(&first);
    false
}

/// Solves a group that turns lines (an angle, parallel or perpendicular) with every line in
/// it first held at the length it has, as SolidWorks turns lines rather than stretch them.
/// Where that cannot be done, because a dimension or a join needs a length to change, the
/// group is solved as it stands.
fn solve_keeping_lengths(system: &mut System, group: &Group, x: &mut [f64]) -> bool {
    let turns = group.equations.iter().any(|i| {
        matches!(
            system.equations[*i].1,
            Equation::Angle(..) | Equation::Parallel(..) | Equation::Perpendicular(..)
        )
    });
    if !turns {
        return levenberg_marquardt(system, group, x);
    }
    let mut lines: Vec<Ln> = Vec::new();
    for i in &group.equations {
        if let Equation::Angle(a, b, ..)
        | Equation::Parallel(a, b)
        | Equation::Perpendicular(a, b) = system.equations[*i].1
        {
            for line in [a, b] {
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
    }
    let count = system.equations.len();
    let mut held = Group {
        equations: group.equations.clone(),
        vars: group.vars.clone(),
    };
    for line in lines {
        let value = |n: Num| match n {
            Num::Const(v) => v,
            Num::Var(i) => x[i],
        };
        let length = (value(line.b.x) - value(line.a.x)).hypot(value(line.b.y) - value(line.a.y));
        held.equations.push(system.equations.len());
        let keep = Equation::Distance(line.a, line.b, length);
        system.equations.push((Owner::Internal, keep));
    }
    let mut trial = x.to_vec();
    let done = levenberg_marquardt(system, &held, &mut trial);
    system.equations.truncate(count);
    if done {
        x.copy_from_slice(&trial);
        return true;
    }
    levenberg_marquardt(system, group, x)
}

fn damped_newton(system: &System, group: &Group, x: &mut [f64], even: bool) -> bool {
    let n = group.vars.len();
    let mut lambda = 1e-4;
    let (mut residuals, mut jacobian, _) = linearise(system, group, x);
    let cost = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
    for _ in 0..MAX_ITERATIONS {
        if worst(&residuals) <= SOLVED * 1e-3 {
            break;
        }
        // Normal equations: (JtJ + damping) step = -Jt r.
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
                // The floor keeps unknowns that no equation pulls on where they are.
                *damped.at_mut(i, i) += lambda * if even { 1.0 } else { normal.at(i, i).max(1e-6) };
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

/// True if, from `before` to `after`, a line of the sketch turns to point the other way or an
/// arc turns inside out.
///
/// An arc has turned inside out when the direction from its centre to its middle has turned
/// by more than a right angle (its ends swapped places, as a slot's end bulging inwards), or
/// when its sweep has jumped by more than half a turn (an end passed over the other one, so a
/// small arc became nearly a full circle). Both also flag a large but honest change made in
/// one step; the solver then retries in smaller steps, and compares each step with the one
/// before it.
pub(crate) fn turns_round(
    entities: &[Entity],
    base: &[usize],
    before: &[f64],
    after: &[f64],
) -> bool {
    entities
        .iter()
        .zip(base)
        .any(|(entity, b)| turned(&entity.geom, &before[*b..], &after[*b..]))
}

/// True if one line turned round or one arc turned inside out (see [`turns_round`]); `before`
/// and `after` start at its first unknown.
pub(crate) fn turned(geom: &Geom, before: &[f64], after: &[f64]) -> bool {
    match geom {
        Geom::Line { .. } => {
            let dir = |x: &[f64]| [x[2] - x[0], x[3] - x[1]];
            let (u, w) = (dir(before), dir(after));
            u[0] * w[0] + u[1] * w[1] < 0.0
        }
        Geom::Arc { .. } => {
            let (m0, s0) = arc_middle(&before[..6]);
            let (m1, s1) = arc_middle(&after[..6]);
            m0[0] * m1[0] + m0[1] * m1[1] < 0.0 || (s1 - s0).abs() > std::f64::consts::PI
        }
        _ => false,
    }
}

/// The direction from an arc's centre to its middle, and its sweep (0 to a full turn), from
/// its six unknowns.
fn arc_middle(v: &[f64]) -> ([f64; 2], f64) {
    let start = (v[3] - v[1]).atan2(v[2] - v[0]);
    let end = (v[5] - v[1]).atan2(v[4] - v[0]);
    let sweep = (end - start).rem_euclid(std::f64::consts::TAU);
    let middle = start + sweep / 2.0;
    ([middle.cos(), middle.sin()], sweep)
}

/// The unknowns and equations of a sketch, the sides of two-sided equations taken from where
/// the entities are.
pub(crate) fn build(
    entities: &[Entity],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&Constraint) -> Result<f64, String>,
) -> Result<System, SolveError> {
    // Unknowns.
    let mut x = Vec::new();
    let mut base = Vec::with_capacity(entities.len());
    for entity in entities {
        base.push(x.len());
        x.extend(unknowns(&entity.geom));
    }
    // Equations: each arc's own condition, then the constraints in order.
    let mut equations = Vec::new();
    for (entity, b) in entities.iter().zip(&base) {
        equations.extend(
            trim_ties(&entity.geom, *b)
                .into_iter()
                .map(|eq| (Owner::Internal, eq)),
        );
        let own = match entity.geom {
            Geom::Arc { .. } => Equation::ArcRadii(pt(*b), pt(b + 2), pt(b + 4)),
            // The axes are at a right angle.
            Geom::Ellipse { .. } => Equation::Perpendicular(
                Ln {
                    a: pt(*b),
                    b: pt(b + 2),
                },
                Ln {
                    a: pt(*b),
                    b: pt(b + 4),
                },
            ),
            _ => continue,
        };
        equations.push((Owner::Internal, own));
    }
    // A reference entity is where the model puts it: nothing in the sketch moves it.
    for (entity, b) in entities.iter().zip(&base) {
        // So is an offset curve: it takes its shape from its source (see `linked`).
        if entity.is_reference() || crate::linked::source(entities, entity).is_some() {
            for equation in frozen(&entity.geom, *b) {
                equations.push((Owner::Internal, equation));
            }
        }
    }
    let binder = Binder {
        entities,
        constraints,
        base: &base,
    };
    for (i, constraint) in constraints.iter().enumerate() {
        // A driven dimension shows what the sketch measures; it asks nothing of it.
        if constraint.driven {
            continue;
        }
        let fail = |message: String| SolveError {
            constraint: constraint.id.clone(),
            message,
        };
        let target = match constraint.rule.is_dimension() {
            true => Some(value(constraint).map_err(|m| {
                fail(format!(
                    "`{}`: {m}",
                    constraint.value.as_deref().unwrap_or_default()
                ))
            })?),
            false => None,
        };
        if constraint.rule == Rule::OnEdge {
            for mut equation in binder.on_edge(constraint).map_err(fail)? {
                equation.choose_side(&x);
                equations.push((Owner::Internal, equation));
            }
            continue;
        }
        let mut equation = binder.bind(constraint, target).map_err(fail)?;
        equation.choose_side(&x);
        equations.push((Owner::Constraint(i), equation));
    }
    Ok(System { x, base, equations })
}

/// The equations that hold a reference entity where it is.
fn frozen(geom: &Geom, base: usize) -> Vec<Equation> {
    match *geom {
        Geom::Point { at } | Geom::Text { at, .. } => vec![Equation::Fix(pt(base), at)],
        Geom::Line { from, to } => vec![
            Equation::Fix(pt(base), from),
            Equation::Fix(pt(base + 2), to),
        ],
        Geom::Arc { center, from, to } => vec![
            Equation::Fix(pt(base), center),
            Equation::Fix(pt(base + 2), from),
            Equation::Fix(pt(base + 4), to),
        ],
        Geom::Circle { center, radius } => vec![
            Equation::Fix(pt(base), center),
            Equation::RadiusIs(
                Circ {
                    center: pt(base),
                    radius: Radius::Var(base + 2),
                },
                radius,
            ),
        ],
        Geom::Ellipse {
            center,
            major,
            minor,
            ..
        } => vec![
            Equation::Fix(pt(base), center),
            Equation::Fix(pt(base + 2), major),
            Equation::Fix(pt(base + 4), minor),
        ],
        Geom::Spline { ref points, .. } => points
            .iter()
            .enumerate()
            .map(|(n, p)| Equation::Fix(pt(base + 2 * n), *p))
            .collect(),
    }
}

/// The equations that keep the end points of a trimmed curve on it, at its parameters.
fn trim_ties(geom: &Geom, base: usize) -> Vec<Equation> {
    match geom {
        Geom::Ellipse { trim: Some(_), .. } => {
            let ellipse = Ellipse {
                center: pt(base),
                major: pt(base + 2),
                minor: pt(base + 4),
            };
            (0..4)
                .map(|i| {
                    let (end, axis) = (i / 2, i % 2);
                    let p = pt(base + 8 + 2 * end);
                    Equation::Spline(SplineEq::EllipseTip(ellipse, base + 6 + end, p, axis))
                })
                .collect()
        }
        Geom::Spline {
            points,
            closed,
            trim: Some(_),
        } => {
            let spline = Spline {
                base,
                n: points.len(),
                closed: *closed,
            };
            let params = base + 2 * points.len();
            (0..4)
                .map(|i| {
                    let (end, axis) = (i / 2, i % 2);
                    let p = pt(params + 2 + 2 * end);
                    Equation::Spline(SplineEq::Tip(spline, params + end, p, axis))
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// A solved trim range brought back to what the file allows (see `Geom`): a part of the
/// curve with its start before its end.
fn held(from: f64, to: f64, period: Option<f64>, length: f64) -> [f64; 2] {
    match period {
        Some(period) => {
            let start = from.rem_euclid(period);
            let start = if start < period { start } else { 0.0 };
            let turn = (to - from).rem_euclid(period);
            [start, start + turn.max(1e-9 * period)]
        }
        None => {
            let start = from.clamp(0.0, length);
            let end = to.clamp(0.0, length);
            if start < end {
                [start, end]
            } else {
                [start.min(length - 1e-9), start.min(length - 1e-9) + 1e-9]
            }
        }
    }
}

/// The shape of `geom` with its unknowns taken from `v`.
pub(crate) fn place(geom: &Geom, v: &[f64]) -> Geom {
    match geom {
        Geom::Point { .. } => Geom::Point { at: [v[0], v[1]] },
        Geom::Text { spec, .. } => Geom::Text {
            at: [v[0], v[1]],
            spec: spec.clone(),
        },
        Geom::Line { .. } => Geom::Line {
            from: [v[0], v[1]],
            to: [v[2], v[3]],
        },
        Geom::Arc { .. } => Geom::Arc {
            center: [v[0], v[1]],
            from: [v[2], v[3]],
            to: [v[4], v[5]],
        },
        Geom::Circle { .. } => Geom::Circle {
            center: [v[0], v[1]],
            radius: v[2],
        },
        Geom::Ellipse { trim, .. } => Geom::Ellipse {
            center: [v[0], v[1]],
            major: [v[2], v[3]],
            minor: [v[4], v[5]],
            trim: trim.map(|_| held(v[6], v[7], Some(TAU), 0.0)),
        },
        Geom::Spline {
            points,
            closed,
            trim,
        } => {
            let n = points.len();
            let (period, length) = if *closed {
                (Some(n as f64), 0.0)
            } else {
                (None, (n - 1) as f64)
            };
            Geom::Spline {
                points: (0..n).map(|i| [v[2 * i], v[2 * i + 1]]).collect(),
                closed: *closed,
                trim: trim.map(|_| held(v[2 * n], v[2 * n + 1], period, length)),
            }
        }
    }
}

/// Solves `entities` under `constraints`.
///
/// `value` gives the value of each driving dimension: millimetres for distances, radii and
/// diameters, radians for angles. Constraints are taken in the order given; when two of them
/// cannot both hold, the later one is named. Pass geometric constraints before dimensions.
pub fn solve(
    entities: &[Entity],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&Constraint) -> Result<f64, String>,
) -> Result<Solution, SolveError> {
    if entities.iter().any(|e| e.follows.is_some()) {
        crate::linked::solve(entities, constraints, value)
    } else {
        solve_once(entities, constraints, value)
    }
}

/// [`solve`] with offset curves held where they are.
pub(crate) fn solve_once(
    entities: &[Entity],
    constraints: &[Constraint],
    value: &mut dyn FnMut(&Constraint) -> Result<f64, String>,
) -> Result<Solution, SolveError> {
    let mut system = build(entities, constraints, value)?;
    let x = system.x.clone();
    let groups = groups(&system);

    // Solve: directly, and if that fails or turns a line round, in steps.
    let targets: Vec<Option<(f64, f64)>> = system
        .equations
        .iter()
        .map(|(_, e)| {
            let mut e = *e;
            Some((e.measure(&x)?, *e.target_mut()?))
        })
        .collect();
    // Each attempt reports whether some step turned a line or an arc round compared with the
    // step before it.
    let attempt = |system: &mut System, steps: usize| -> (Vec<f64>, Vec<bool>, bool) {
        let mut at = x.clone();
        let mut ok = vec![false; groups.len()];
        let mut turned = false;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            for ((_, equation), target) in system.equations.iter_mut().zip(&targets) {
                if let (Some(slot), Some((from, to))) = (equation.target_mut(), target) {
                    *slot = from + (to - from) * t;
                }
            }
            let previous = at.clone();
            for (g, group) in groups.iter().enumerate() {
                ok[g] = solve_keeping_lengths(system, group, &mut at);
            }
            turned |= turns_round(entities, &system.base, &previous, &at);
        }
        (at, ok, turned)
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
    // The stepping left intermediate targets behind only if it ran to the end, where they
    // are the real ones; make sure of it for the diagnosis below.
    for ((_, equation), target) in system.equations.iter_mut().zip(&targets) {
        if let (Some(slot), Some((_, to))) = (equation.target_mut(), target) {
            *slot = *to;
        }
    }

    // Diagnose.
    let mut can_move = vec![true; solved.len()];
    let mut rank_total = 0;
    let mut redundant = Vec::new();
    let mut conflicting = Vec::new();
    for group in &groups {
        let (residuals, jacobian, owners) = linearise(&system, group, &solved);
        let (rank, null_space) = rank_and_null_space(&jacobian, DEPENDENT);
        rank_total += rank;
        for (i, var) in group.vars.iter().enumerate() {
            can_move[*var] = null_space.iter().any(|v| v[i].abs() > MOVES);
        }
        // Add the equations one at a time: one that adds nothing is redundant if it is
        // met anyway, conflicting if it is not.
        let mut space = RowSpace::default();
        let mut row = 0;
        for index in &group.equations {
            let mut adds = true;
            let mut off: f64 = 0.0;
            while row < owners.len() && owners[row] == *index {
                adds &= space.add(jacobian.row(row), DEPENDENT);
                off = off.max(residuals[row].abs());
                row += 1;
            }
            if let (false, Owner::Constraint(c)) = (adds, system.equations[*index].0) {
                let id = constraints[c].id.clone();
                if off > CONFLICT {
                    conflicting.push(id);
                } else {
                    redundant.push(id);
                }
            }
        }
    }

    let in_conflict = |entity: &Entity| {
        constraints
            .iter()
            .filter(|c| conflicting.contains(&c.id))
            .any(|c| c.of.iter().any(|r| r.entity() == Some(&entity.id)))
    };
    let mut out = Vec::with_capacity(entities.len());
    let mut states = Vec::with_capacity(entities.len());
    for (entity, b) in entities.iter().zip(&system.base) {
        let geom = place(&entity.geom, &solved[*b..]);
        let count = unknowns(&entity.geom).len();
        states.push(if in_conflict(entity) {
            State::Conflict
        } else if can_move[*b..b + count].contains(&true) {
            State::Free
        } else {
            State::Defined
        });
        out.push(Entity {
            id: entity.id.clone(),
            geom,
            construction: entity.construction,
            reference: entity.reference.clone(),
            follows: entity.follows.clone(),
        });
    }
    Ok(Solution {
        entities: out,
        converged: !ok.contains(&false),
        dof: solved.len() - rank_total,
        states,
        redundant,
        conflicting,
        flipped,
    })
}
