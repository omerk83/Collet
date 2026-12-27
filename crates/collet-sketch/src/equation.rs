//! The equations behind the constraints.
//!
//! Each [`Equation`] gives one or two residuals that are zero when the constraint holds.
//! Lengths are in millimetres; direction equations are sines and cosines, so that all
//! residuals have comparable size.
//!
//! Where a constraint could be met on either side (a point at a distance from a line, a
//! tangent line, an angle, an offset along an axis), the side is taken from the sketch as it
//! stands when the solve starts and stays fixed. This is what keeps a sketch from jumping to
//! a mirrored solution when a dimension changes.

use std::f64::consts::{PI, TAU};

use crate::constraint::Along;
use crate::dual::{Dual, SLOTS};
use crate::entity::P2;
use crate::spline_eq::SplineEq;

/// One coordinate: an unknown of the sketch, or a fixed number (the origin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Num {
    Var(usize),
    Const(f64),
}

/// A point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pt {
    pub x: Num,
    pub y: Num,
}

/// A line through two points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ln {
    pub a: Pt,
    pub b: Pt,
}

/// A radius: an unknown of its own (a circle), or the distance from the centre to a point
/// (an arc's start).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Radius {
    Var(usize),
    To(Pt),
}

/// A circle or the circle an arc lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Circ {
    pub center: Pt,
    pub radius: Radius,
}

/// An ellipse: its centre and the ends of its two axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ellipse {
    pub center: Pt,
    pub major: Pt,
    pub minor: Pt,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Equation {
    Coincident(Pt, Pt),
    PointOnLine(Pt, Ln),
    PointOnCircle(Pt, Circ),
    PointOnEllipse(Pt, Ellipse),
    /// The line touches the ellipse; `side` is the side of the line the centre is on.
    TangentLineEllipse(Ln, Ellipse, f64),
    /// The line touches the ellipse at the point, which is on both.
    TangentLineEllipseAt(Ln, Ellipse, Pt),
    /// The circle about the first point touches the ellipse at the second, which is on both.
    TangentCircleEllipseAt(Pt, Ellipse, Pt),
    Spline(SplineEq),
    SameY(Pt, Pt),
    SameX(Pt, Pt),
    Parallel(Ln, Ln),
    Perpendicular(Ln, Ln),
    /// Both ends of the first line lie on the second line: two equations.
    Collinear(Ln, Ln),
    EqualLength(Ln, Ln),
    EqualRadius(Circ, Circ),
    /// The line touches the circle; `side` is the side of the line the centre is on.
    TangentLine(Ln, Circ, f64),
    /// Two circles touch: from outside, or one inside the other (`inside` is then the sign
    /// of `r1 - r2`).
    TangentCircles(Circ, Circ, Option<f64>),
    /// The line touches the circle about the first point at the second point, which is on
    /// both: the radius to it is at a right angle to the line.
    TangentLineAt(Ln, Pt, Pt),
    /// Two circles about the first two points touch at the third, which is on both: the
    /// three are in line.
    TangentCirclesAt(Pt, Pt, Pt),
    Concentric(Circ, Circ),
    Midpoint(Pt, Ln),
    Symmetric(Pt, Pt, Ln),
    Fix(Pt, P2),
    /// An arc's two ends are equally far from its centre.
    ArcRadii(Pt, Pt, Pt),
    Distance(Pt, Pt, f64),
    /// Point to line; `side` is the side of the line the point is on.
    DistanceToLine(Pt, Ln, f64, f64),
    /// The gap between two circles (or the circles of two arcs): from outside, the distance
    /// between the centres less both radii; one inside the other (`inside` is then the sign
    /// of `r1 - r2`), the difference of the radii less the distance between the centres. For
    /// concentric circles, the difference of the radii.
    Gap(Circ, Circ, Option<f64>, f64),
    /// From the first point to the second along one axis; `side` is the direction.
    Offset(Pt, Pt, Along, f64, f64),
    RadiusIs(Circ, f64),
    DiameterIs(Circ, f64),
    /// From the first line's direction to the second's; `side` is the turning direction.
    Angle(Ln, Ln, f64, f64),
}

/// The unknowns an equation touches, each once, in a fixed order.
struct Slots {
    vars: [usize; SLOTS],
    len: usize,
}

impl Slots {
    fn of(equation: &Equation) -> Slots {
        let mut slots = Slots {
            vars: [0; SLOTS],
            len: 0,
        };
        equation.visit(&mut |n| {
            if let Num::Var(i) = n
                && !slots.vars[..slots.len].contains(&i)
            {
                slots.vars[slots.len] = i;
                slots.len += 1;
            }
        });
        slots
    }

    fn slot(&self, var: usize) -> usize {
        self.vars[..self.len]
            .iter()
            .position(|v| *v == var)
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy)]
struct V2 {
    x: Dual,
    y: Dual,
}

impl V2 {
    fn sub(self, o: V2) -> V2 {
        V2 {
            x: self.x - o.x,
            y: self.y - o.y,
        }
    }
    fn dot(self, o: V2) -> Dual {
        self.x * o.x + self.y * o.y
    }
    fn cross(self, o: V2) -> Dual {
        self.x * o.y - self.y * o.x
    }
    fn len(self) -> Dual {
        self.dot(self).sqrt()
    }
}

struct Reader<'a> {
    x: &'a [f64],
    slots: Slots,
}

impl Reader<'_> {
    fn num(&self, n: Num) -> Dual {
        match n {
            Num::Const(v) => Dual::constant(v),
            Num::Var(i) => Dual::unknown(self.x[i], self.slots.slot(i)),
        }
    }
    fn pt(&self, p: Pt) -> V2 {
        V2 {
            x: self.num(p.x),
            y: self.num(p.y),
        }
    }
    fn dir(&self, l: Ln) -> V2 {
        self.pt(l.b).sub(self.pt(l.a))
    }
    fn radius(&self, c: Circ) -> Dual {
        match c.radius {
            Radius::Var(i) => self.num(Num::Var(i)),
            Radius::To(p) => self.pt(p).sub(self.pt(c.center)).len(),
        }
    }
    /// The signed distance of `p` from line `l`: positive on the left of its direction.
    fn offset(&self, p: Pt, l: Ln) -> Dual {
        let u = self.dir(l);
        u.cross(self.pt(p).sub(self.pt(l.a))) / u.len()
    }
    /// The outward normal of the ellipse at `p` (a point on it), of no particular length.
    fn ellipse_normal(&self, e: Ellipse, p: Pt) -> V2 {
        let c = self.pt(e.center);
        let d = self.pt(p).sub(c);
        let (u, v) = (self.pt(e.major).sub(c), self.pt(e.minor).sub(c));
        let (uu, vv) = (u.dot(u), v.dot(v));
        let (a, b) = (d.dot(u) / (uu * uu), d.dot(v) / (vv * vv));
        V2 {
            x: u.x * a + v.x * b,
            y: u.y * a + v.y * b,
        }
    }

    fn angle(&self, a: Ln, b: Ln) -> Dual {
        let (u, w) = (self.dir(a), self.dir(b));
        Dual::atan2(u.cross(w), u.dot(w))
    }
}

/// One residual: its value and its derivative with respect to each unknown it touches.
pub(crate) struct Residual {
    pub value: f64,
    pub partials: Vec<(usize, f64)>,
}

fn sign(v: f64) -> f64 {
    if v < 0.0 { -1.0 } else { 1.0 }
}

impl Equation {
    fn visit(&self, f: &mut dyn FnMut(Num)) {
        let mut pt = |p: &Pt| {
            f(p.x);
            f(p.y);
        };
        let mut pts: Vec<Pt> = Vec::with_capacity(6);
        let mut radii: Vec<usize> = Vec::new();
        let mut circ = |c: &Circ, pts: &mut Vec<Pt>| {
            pts.push(c.center);
            match c.radius {
                Radius::Var(i) => radii.push(i),
                Radius::To(p) => pts.push(p),
            }
        };
        match self {
            Equation::Coincident(p, q)
            | Equation::SameY(p, q)
            | Equation::SameX(p, q)
            | Equation::Distance(p, q, _)
            | Equation::Offset(p, q, ..) => pts.extend([*p, *q]),
            Equation::PointOnLine(p, l)
            | Equation::Midpoint(p, l)
            | Equation::DistanceToLine(p, l, ..) => pts.extend([*p, l.a, l.b]),
            Equation::PointOnCircle(p, c) => {
                pts.push(*p);
                circ(c, &mut pts);
            }
            Equation::PointOnEllipse(p, e) => pts.extend([*p, e.center, e.major, e.minor]),
            Equation::TangentLineEllipse(l, e, _) => {
                pts.extend([l.a, l.b, e.center, e.major, e.minor]);
            }
            Equation::TangentLineEllipseAt(l, e, p) => {
                pts.extend([l.a, l.b, e.center, e.major, e.minor, *p]);
            }
            Equation::TangentCircleEllipseAt(c, e, p) => {
                pts.extend([*c, e.center, e.major, e.minor, *p]);
            }
            // Takes its own derivatives, over more unknowns than the slots hold.
            Equation::Spline(_) => {}
            Equation::Parallel(a, b)
            | Equation::Perpendicular(a, b)
            | Equation::Collinear(a, b)
            | Equation::EqualLength(a, b)
            | Equation::Angle(a, b, ..) => pts.extend([a.a, a.b, b.a, b.b]),
            Equation::EqualRadius(a, b)
            | Equation::TangentCircles(a, b, _)
            | Equation::Gap(a, b, ..)
            | Equation::Concentric(a, b) => {
                circ(a, &mut pts);
                circ(b, &mut pts);
            }
            Equation::TangentLine(l, c, _) => {
                pts.extend([l.a, l.b]);
                circ(c, &mut pts);
            }
            Equation::Symmetric(p, q, l) => pts.extend([*p, *q, l.a, l.b]),
            Equation::TangentLineAt(l, c, p) => pts.extend([l.a, l.b, *c, *p]),
            Equation::TangentCirclesAt(a, b, p) => pts.extend([*a, *b, *p]),
            Equation::Fix(p, _) => pts.push(*p),
            Equation::ArcRadii(c, a, b) => pts.extend([*c, *a, *b]),
            Equation::RadiusIs(c, _) | Equation::DiameterIs(c, _) => circ(c, &mut pts),
        }
        pts.iter().for_each(&mut pt);
        radii.into_iter().for_each(|i| f(Num::Var(i)));
    }

    /// The unknowns the equation touches.
    pub fn vars(&self) -> Vec<usize> {
        if let Equation::Spline(spline) = self {
            return spline.vars();
        }
        let slots = Slots::of(self);
        slots.vars[..slots.len].to_vec()
    }

    /// Fixes the side on which the equation is to be met, from the sketch as it is in `x`.
    pub fn choose_side(&mut self, x: &[f64]) {
        let r = Reader {
            x,
            slots: Slots::of(self),
        };
        match self {
            Equation::TangentLine(l, c, side) => *side = sign(r.offset(c.center, *l).v),
            Equation::TangentLineEllipse(l, e, side) => *side = sign(r.offset(e.center, *l).v),
            Equation::DistanceToLine(p, l, side, _) => *side = sign(r.offset(*p, *l).v),
            Equation::Offset(p, q, along, side, _) => {
                let d = r.pt(*q).sub(r.pt(*p));
                *side = sign(match along {
                    Along::Horizontal => d.x.v,
                    Along::Vertical => d.y.v,
                });
            }
            Equation::Angle(a, b, side, _) => *side = sign(r.angle(*a, *b).v),
            Equation::Gap(a, b, inside, _) => {
                let d = r.pt(a.center).sub(r.pt(b.center)).len().v;
                let (ra, rb) = (r.radius(*a).v, r.radius(*b).v);
                // One inside the other when the centres are nearer than the radii differ.
                *inside = (d < (ra - rb).abs()).then(|| sign(ra - rb));
            }
            Equation::TangentCircles(a, b, inside) => {
                let d = r.pt(a.center).sub(r.pt(b.center)).len().v;
                let (ra, rb) = (r.radius(*a).v, r.radius(*b).v);
                // Whichever is nearer to holding now: touching from outside, or inside.
                *inside =
                    ((d - (ra - rb).abs()).abs() < (d - (ra + rb)).abs()).then(|| sign(ra - rb));
            }
            _ => {}
        }
    }

    /// The target of a driving dimension.
    pub fn target_mut(&mut self) -> Option<&mut f64> {
        match self {
            Equation::Distance(_, _, d)
            | Equation::DistanceToLine(_, _, _, d)
            | Equation::Gap(_, _, _, d)
            | Equation::Offset(_, _, _, _, d)
            | Equation::RadiusIs(_, d)
            | Equation::DiameterIs(_, d)
            | Equation::Angle(_, _, _, d) => Some(d),
            _ => None,
        }
    }

    /// What the dimensioned quantity measures in `x`: the target the equation would be
    /// satisfied with right now.
    pub fn measure(&self, x: &[f64]) -> Option<f64> {
        let mut copy = *self;
        let target = *copy.target_mut()?;
        let residual = self.residuals(x).first()?.value;
        Some(target + residual)
    }

    /// The residuals in `x`, with their derivatives.
    pub fn residuals(&self, x: &[f64]) -> Vec<Residual> {
        if let Equation::Spline(spline) = self {
            return vec![spline.residual(x)];
        }
        let r = Reader {
            x,
            slots: Slots::of(self),
        };
        let values: Vec<Dual> = match *self {
            Equation::Coincident(p, q) => {
                let d = r.pt(p).sub(r.pt(q));
                vec![d.x, d.y]
            }
            Equation::PointOnLine(p, l) => vec![r.offset(p, l)],
            Equation::PointOnCircle(p, c) => {
                vec![r.pt(p).sub(r.pt(c.center)).len() - r.radius(c)]
            }
            Equation::PointOnEllipse(p, e) => {
                let c = r.pt(e.center);
                let d = r.pt(p).sub(c);
                let (u, v) = (r.pt(e.major).sub(c), r.pt(e.minor).sub(c));
                // The point in the ellipse's own frame, each axis as a fraction of its
                // length; scaled back by the shorter axis so the residual is a length.
                let (x, y) = (d.dot(u) / u.dot(u), d.dot(v) / v.dot(v));
                let short = if u.len().v < v.len().v {
                    u.len()
                } else {
                    v.len()
                };
                vec![((x * x + y * y).sqrt() - 1.0) * short]
            }
            Equation::TangentLineEllipse(l, e, side) => {
                let c = r.pt(e.center);
                let d = r.dir(l);
                let len = d.len();
                let n = V2 {
                    x: -(d.y / len),
                    y: d.x / len,
                };
                // How far the ellipse reaches along the line's normal.
                let (u, v) = (r.pt(e.major).sub(c), r.pt(e.minor).sub(c));
                let (a, b) = (n.dot(u), n.dot(v));
                vec![r.offset(e.center, l) * side - (a * a + b * b).sqrt()]
            }
            Equation::TangentLineEllipseAt(l, e, p) => {
                let (d, g) = (r.dir(l), r.ellipse_normal(e, p));
                vec![d.dot(g) / (d.len() * g.len())]
            }
            Equation::TangentCircleEllipseAt(center, e, p) => {
                let (d, g) = (r.pt(p).sub(r.pt(center)), r.ellipse_normal(e, p));
                vec![d.cross(g) / (d.len() * g.len())]
            }
            Equation::Spline(_) => Vec::new(),
            Equation::SameY(p, q) => vec![r.pt(p).y - r.pt(q).y],
            Equation::SameX(p, q) => vec![r.pt(p).x - r.pt(q).x],
            Equation::Parallel(a, b) => {
                let (u, w) = (r.dir(a), r.dir(b));
                vec![u.cross(w) / (u.len() * w.len())]
            }
            Equation::Collinear(a, b) => vec![r.offset(a.a, b), r.offset(a.b, b)],
            Equation::Perpendicular(a, b) => {
                let (u, w) = (r.dir(a), r.dir(b));
                vec![u.dot(w) / (u.len() * w.len())]
            }
            Equation::EqualLength(a, b) => vec![r.dir(a).len() - r.dir(b).len()],
            Equation::EqualRadius(a, b) => vec![r.radius(a) - r.radius(b)],
            Equation::TangentLine(l, c, side) => {
                vec![r.offset(c.center, l) * side - r.radius(c)]
            }
            Equation::TangentCircles(a, b, inside) => {
                let d = r.pt(a.center).sub(r.pt(b.center)).len();
                vec![match inside {
                    None => d - (r.radius(a) + r.radius(b)),
                    Some(side) => d - (r.radius(a) - r.radius(b)) * side,
                }]
            }
            Equation::Gap(a, b, inside, gap) => {
                let d = r.pt(a.center).sub(r.pt(b.center)).len();
                vec![match inside {
                    None => d - (r.radius(a) + r.radius(b)) - gap,
                    Some(side) => (r.radius(a) - r.radius(b)) * side - d - gap,
                }]
            }
            Equation::TangentLineAt(l, c, p) => {
                let (u, radius) = (r.dir(l), r.pt(p).sub(r.pt(c)));
                vec![u.dot(radius) / (u.len() * radius.len())]
            }
            Equation::TangentCirclesAt(a, b, p) => {
                let p = r.pt(p);
                let (u, w) = (p.sub(r.pt(a)), p.sub(r.pt(b)));
                vec![u.cross(w) / (u.len() * w.len())]
            }
            Equation::Concentric(a, b) => {
                let d = r.pt(a.center).sub(r.pt(b.center));
                vec![d.x, d.y]
            }
            Equation::Midpoint(p, l) => {
                let (p, a, b) = (r.pt(p), r.pt(l.a), r.pt(l.b));
                vec![p.x - (a.x + b.x) * 0.5, p.y - (a.y + b.y) * 0.5]
            }
            Equation::Symmetric(p, q, l) => {
                let (p, q, a) = (r.pt(p), r.pt(q), r.pt(l.a));
                let u = r.dir(l);
                let middle = V2 {
                    x: (p.x + q.x) * 0.5,
                    y: (p.y + q.y) * 0.5,
                };
                // The middle of the two points is on the line, and the line through them is
                // perpendicular to it.
                vec![u.cross(middle.sub(a)) / u.len(), u.dot(q.sub(p)) / u.len()]
            }
            Equation::Fix(p, at) => {
                let p = r.pt(p);
                vec![p.x - at[0], p.y - at[1]]
            }
            Equation::ArcRadii(c, a, b) => {
                let c = r.pt(c);
                vec![r.pt(a).sub(c).len() - r.pt(b).sub(c).len()]
            }
            Equation::Distance(p, q, d) => vec![r.pt(p).sub(r.pt(q)).len() - d],
            Equation::DistanceToLine(p, l, side, d) => vec![r.offset(p, l) * side - d],
            Equation::Offset(p, q, along, side, d) => {
                let delta = r.pt(q).sub(r.pt(p));
                vec![
                    match along {
                        Along::Horizontal => delta.x,
                        Along::Vertical => delta.y,
                    } * side
                        - d,
                ]
            }
            Equation::RadiusIs(c, d) => vec![r.radius(c) - d],
            Equation::DiameterIs(c, d) => vec![r.radius(c) * 2.0 - d],
            Equation::Angle(a, b, side, target) => {
                let mut diff = r.angle(a, b) * side - target;
                // The same angle, taken the short way round.
                if diff.v > PI {
                    diff = diff - TAU;
                } else if diff.v < -PI {
                    diff = diff - (-TAU);
                }
                vec![diff]
            }
        };
        values
            .into_iter()
            .map(|dual| Residual {
                value: dual.v,
                partials: (0..r.slots.len)
                    .map(|slot| (r.slots.vars[slot], dual.d[slot]))
                    .collect(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(i: usize) -> Pt {
        Pt {
            x: Num::Var(i),
            y: Num::Var(i + 1),
        }
    }

    /// Every derivative agrees with a central finite difference.
    #[test]
    fn derivatives_match_finite_differences() {
        let x = [
            1.3, -0.7, 9.1, 4.2, -3.4, 6.6, 12.9, -8.3, 2.25, 3.75, 7.7, 0.4,
        ];
        let l1 = Ln { a: p(0), b: p(2) };
        let l2 = Ln { a: p(4), b: p(6) };
        let circle = Circ {
            center: p(8),
            radius: Radius::Var(10),
        };
        let arc = Circ {
            center: p(4),
            radius: Radius::To(p(6)),
        };
        let origin = Pt {
            x: Num::Const(0.0),
            y: Num::Const(0.0),
        };
        let ellipse = Ellipse {
            center: p(0),
            major: p(4),
            minor: p(6),
        };
        let mut equations = vec![
            Equation::Coincident(p(0), p(2)),
            Equation::Coincident(p(0), origin),
            Equation::PointOnLine(p(8), l1),
            Equation::PointOnLine(p(0), l1),
            Equation::PointOnCircle(p(0), circle),
            Equation::PointOnCircle(p(0), arc),
            Equation::SameY(p(0), p(2)),
            Equation::SameX(p(0), p(2)),
            Equation::Parallel(l1, l2),
            Equation::Perpendicular(l1, l2),
            Equation::Collinear(l1, l2),
            Equation::EqualLength(l1, l2),
            Equation::EqualRadius(circle, arc),
            Equation::TangentLine(l1, circle, 1.0),
            Equation::TangentLine(l1, arc, 1.0),
            Equation::TangentCircles(circle, arc, None),
            Equation::TangentCircles(circle, arc, Some(-1.0)),
            Equation::TangentLineAt(l1, p(8), p(4)),
            Equation::TangentCirclesAt(p(0), p(8), p(4)),
            Equation::Concentric(circle, arc),
            Equation::Midpoint(p(8), l1),
            Equation::Symmetric(p(4), p(6), l1),
            Equation::Fix(p(0), [1.0, 2.0]),
            Equation::ArcRadii(p(0), p(2), p(4)),
            Equation::Distance(p(0), p(2), 3.0),
            Equation::Distance(p(0), origin, 3.0),
            Equation::DistanceToLine(p(8), l1, 1.0, 3.0),
            Equation::Offset(p(0), p(2), Along::Horizontal, 1.0, 3.0),
            Equation::Offset(p(0), p(2), Along::Vertical, 1.0, 3.0),
            Equation::RadiusIs(circle, 3.0),
            Equation::RadiusIs(arc, 3.0),
            Equation::DiameterIs(arc, 3.0),
            Equation::Angle(l1, l2, 1.0, 0.5),
            Equation::TangentLineEllipse(l1, ellipse, 1.0),
            Equation::TangentLineEllipseAt(l1, ellipse, p(8)),
            Equation::TangentCircleEllipseAt(p(2), ellipse, p(8)),
            Equation::PointOnEllipse(p(8), ellipse),
        ];
        let h = 1e-6;
        for equation in &mut equations {
            equation.choose_side(&x);
            let exact = equation.residuals(&x);
            let vars = equation.vars();
            for var in 0..x.len() {
                let (mut up, mut down) = (x, x);
                up[var] += h;
                down[var] -= h;
                let (up, down) = (equation.residuals(&up), equation.residuals(&down));
                for (k, residual) in exact.iter().enumerate() {
                    let numeric = (up[k].value - down[k].value) / (2.0 * h);
                    let stated: f64 = residual
                        .partials
                        .iter()
                        .filter(|(v, _)| *v == var)
                        .map(|(_, d)| *d)
                        .sum();
                    assert!(
                        (numeric - stated).abs() < 1e-6,
                        "{equation:?} residual {k}, unknown {var}: {stated} against {numeric}"
                    );
                    assert!(
                        vars.contains(&var) || numeric == 0.0,
                        "{equation:?} does not list unknown {var}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_dimension_measures_what_it_drives() {
        let x = [0.0, 0.0, 3.0, 4.0];
        let equation = Equation::Distance(p(0), p(2), 99.0);
        assert_eq!(equation.measure(&x), Some(5.0));
        assert_eq!(Equation::SameX(p(0), p(2)).measure(&x), None);
    }
}
