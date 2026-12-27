//! Each mate as a short list of equations on the poses of its two bodies.
//!
//! A mate is first turned into [`Term`]s, whose directions and points are fixed in body
//! coordinates, and every term is evaluated on [`Dual`] numbers: the residual and its exact
//! derivatives come out together. Slots 0 to 5 are the rotation and translation of body A,
//! 6 to 11 those of body B and 12 to 17 those of a third body (a plane of symmetry).

use collet_kernel_api::geom::{P3, Transform, V3, cross, dot, norm, sub, unit};
/// A number with its derivatives by the unknowns of up to three bodies.
pub(crate) type Dual = collet_sketch::dual::Dual<18>;

use crate::coupled::{follow, gear, rack, screw};
use crate::motion::Outline;
use crate::{Alignment, Element, Kind, Mate, Problem, Shape, Swing};

/// The whole turns in an angle, as radians.
fn whole_turns(angle: f64) -> f64 {
    (angle / std::f64::consts::TAU).round() * std::f64::consts::TAU
}

/// A point or direction fixed to one of the two bodies.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fixed {
    /// 0 for body A, 1 for body B, 2 for a third.
    pub side: usize,
    /// In that body's coordinates.
    pub v: V3,
}

/// One residual. Lengths are in mm; directions are scaled to lengths by the caller's scale.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Term {
    /// Component `axis` of `p - q`.
    Offset { p: Fixed, q: Fixed, axis: usize },
    /// Component `axis` of `d - sign e` (two unit directions).
    Parallel {
        d: Fixed,
        e: Fixed,
        sign: f64,
        axis: usize,
    },
    /// `u . (p - q) - value`: a point against a plane, or one of the two directions across a
    /// line.
    Along {
        u: Fixed,
        p: Fixed,
        q: Fixed,
        value: f64,
    },
    /// `d . e`.
    Dot { d: Fixed, e: Fixed },
    /// `|p - q| - value`.
    Apart { p: Fixed, q: Fixed, value: f64 },
    /// The distance of `p` from the line through `q` along `d`, less `value`.
    Radial {
        p: Fixed,
        q: Fixed,
        d: Fixed,
        value: f64,
    },
    /// The angle between `d` and `e`, less `value`.
    Angle { d: Fixed, e: Fixed, value: f64 },
    /// The angle of the line `d` out of the plane with normal `n`, less `value`.
    Elevation {
        d: Fixed,
        n: Fixed,
        sign: f64,
        value: f64,
    },
    /// `u . (middle of p and q - middle of r and s)`.
    Middle {
        u: Fixed,
        p: Fixed,
        q: Fixed,
        r: Fixed,
        s: Fixed,
    },
    /// Component `axis` of `sign e - (d mirrored in the plane with normal n)`.
    MirrorDir {
        d: Fixed,
        e: Fixed,
        n: Fixed,
        sign: f64,
        axis: usize,
    },
    /// `u . (the mirror image of p in the plane through o with normal n - q)`.
    MirrorAlong {
        u: Fixed,
        p: Fixed,
        q: Fixed,
        o: Fixed,
        n: Fixed,
    },
    /// Zero while the measure is from `min` to `max`, else how far outside it is.
    Within { of: Measure, min: f64, max: f64 },
    /// The distance of two lines (`p` along `d`, `q` along `e`), less `value`.
    Gap {
        p: Fixed,
        d: Fixed,
        q: Fixed,
        e: Fixed,
        value: f64,
    },
    /// `b.turned + ratio * a.turned`.
    Gear { a: Spin, b: Spin, ratio: f64 },
    /// How far `p` has gone along the world direction `along` from `start`, less `per_radian`
    /// times the angle `pinion` has turned.
    Rack {
        p: Fixed,
        along: V3,
        start: f64,
        pinion: Spin,
        per_radian: f64,
    },
    /// How far `q` is from `p` along `axis`, less where it started and `per_radian` times
    /// the angle `b` has turned against `a`.
    Screw {
        p: Fixed,
        q: Fixed,
        axis: Fixed,
        start: f64,
        a: Spin,
        b: Spin,
        per_radian: f64,
    },
    /// Row 0 to 2 of "`p` is on the outline".
    OnPath {
        p: Fixed,
        frame: Frame,
        outline: Outline,
        row: usize,
    },
    /// The distance of `p` from the closed outline, less `value` (negative: inside it).
    OnCam {
        p: Fixed,
        frame: Frame,
        outline: Outline,
        value: f64,
    },
}

/// The angle a body has turned about one of its axes since the poses before the solve.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spin {
    /// A direction of the body across the axis.
    pub mark: Fixed,
    /// The axis, of the same body.
    pub axis: Fixed,
    /// Where `mark` pointed in the assembly before the solve.
    pub was: V3,
}

/// A body's origin and axes, to read an outline in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub side: usize,
}

/// What a [`Term::Within`] holds in its range.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Measure {
    /// `u . (p - q)`.
    Along { u: Fixed, p: Fixed, q: Fixed },
    /// `|p - q|`.
    Apart { p: Fixed, q: Fixed },
    /// The distance of `p` from the line through `q` along `d`.
    Radial { p: Fixed, q: Fixed, d: Fixed },
    /// The angle between `d` and `e`.
    Angle { d: Fixed, e: Fixed },
    /// The angle from `d` to `e` about `axis`.
    Turn { d: Fixed, e: Fixed, axis: Fixed },
}

impl Term {
    fn fixed_mut(&mut self) -> Vec<&mut Fixed> {
        match self {
            Term::Offset { p, q, .. } | Term::Apart { p, q, .. } => vec![p, q],
            Term::Parallel { d, e, .. } | Term::Dot { d, e } | Term::Angle { d, e, .. } => {
                vec![d, e]
            }
            Term::Elevation { d, n, .. } => vec![d, n],
            Term::Along { u, p, q, .. } => vec![u, p, q],
            Term::Radial { p, q, d, .. } => vec![p, q, d],
            Term::Middle { u, p, q, r, s } => vec![u, p, q, r, s],
            Term::MirrorDir { d, e, n, .. } => vec![d, e, n],
            Term::MirrorAlong { u, p, q, o, n } => vec![u, p, q, o, n],
            Term::Gap { p, d, q, e, .. } => vec![p, d, q, e],
            Term::Gear { a, b, .. } => vec![&mut a.mark, &mut a.axis, &mut b.mark, &mut b.axis],
            Term::Rack { p, pinion, .. } => vec![p, &mut pinion.mark, &mut pinion.axis],
            Term::Screw {
                p, q, axis, a, b, ..
            } => vec![
                p,
                q,
                axis,
                &mut a.mark,
                &mut a.axis,
                &mut b.mark,
                &mut b.axis,
            ],
            Term::OnPath { p, .. } | Term::OnCam { p, .. } => vec![p],
            Term::Within { of, .. } => match of {
                Measure::Along { u, p, q } => vec![u, p, q],
                Measure::Apart { p, q } => vec![p, q],
                Measure::Radial { p, q, d } => vec![p, q, d],
                Measure::Angle { d, e } => vec![d, e],
                Measure::Turn { d, e, axis } => vec![d, e, axis],
            },
        }
    }

    /// True for a range that is not a single value.
    pub(crate) fn is_range(&self) -> bool {
        matches!(self, Term::Within { min, max, .. } if min < max)
            || matches!(self, Term::OnPath { row: 2, .. })
    }
}

/// The pose of one body while solving: `world = center + rotation * (local - local_center)`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct State {
    pub rotation: [[f64; 3]; 3],
    pub center: P3,
    pub local_center: P3,
}

impl State {
    pub fn new(pose: &Transform, local_center: P3) -> State {
        State {
            rotation: pose.rotation,
            center: pose.point(local_center),
            local_center,
        }
    }

    pub fn pose(&self) -> Transform {
        let turned = Transform {
            rotation: self.rotation,
            translation: [0.0; 3],
        }
        .direction(self.local_center);
        Transform {
            rotation: self.rotation,
            translation: sub(self.center, turned),
        }
    }

    pub fn direction(&self, v: V3) -> V3 {
        [
            dot(self.rotation[0], v),
            dot(self.rotation[1], v),
            dot(self.rotation[2], v),
        ]
    }
}

pub(crate) type D3 = [Dual; 3];

pub(crate) fn d_sub(a: D3, b: D3) -> D3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn d_dot(a: D3, b: D3) -> Dual {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn d_cross(a: D3, b: D3) -> D3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn d_norm(a: D3) -> Dual {
    d_dot(a, a).sqrt()
}

/// How the two bodies' poses enter a term. `scale` turns a rotation in radians into the
/// unknown the solver steps (a length).
pub(crate) struct At<'a> {
    pub(crate) states: [&'a State; 3],
    scale: f64,
}

impl At<'_> {
    /// A direction of a body: rotating by `t` adds `t x d`.
    pub(crate) fn dir(&self, f: Fixed) -> D3 {
        let d = self.states[f.side].direction(f.v);
        let mut out = [0, 1, 2].map(|k| Dual::constant(d[k]));
        for j in 0..3 {
            let mut axis = [0.0; 3];
            axis[j] = 1.0 / self.scale;
            let change = cross(axis, d);
            for k in 0..3 {
                out[k].d[6 * f.side + j] = change[k];
            }
        }
        out
    }

    /// A point of a body.
    pub(crate) fn point(&self, f: Fixed) -> D3 {
        let state = self.states[f.side];
        let arm = Fixed {
            side: f.side,
            v: sub(f.v, state.local_center),
        };
        let mut out = self.dir(arm);
        for (k, value) in out.iter_mut().enumerate() {
            value.v += state.center[k];
            value.d[6 * f.side + 3 + k] = 1.0;
        }
        out
    }

    fn within(&self, of: Measure, min: f64, max: f64) -> Dual {
        let (value, unit) = match of {
            Measure::Along { u, p, q } => {
                (d_dot(self.dir(u), d_sub(self.point(p), self.point(q))), 1.0)
            }
            Measure::Apart { p, q } => (d_norm(d_sub(self.point(p), self.point(q))), 1.0),
            Measure::Radial { p, q, d } => {
                let rel = d_sub(self.point(p), self.point(q));
                (d_norm(d_cross(rel, self.dir(d))), 1.0)
            }
            Measure::Angle { d, e } => {
                let (d, e) = (self.dir(d), self.dir(e));
                (Dual::atan2(d_norm(d_cross(d, e)), d_dot(d, e)), self.scale)
            }
            Measure::Turn { d, e, axis } => {
                let (d, e) = (self.dir(d), self.dir(e));
                let angle = Dual::atan2(d_dot(d_cross(d, e), self.dir(axis)), d_dot(d, e));
                // The whole turn nearest the middle of the range.
                let middle = 0.5 * (min + max);
                let whole = ((middle - angle.v) / std::f64::consts::TAU).round();
                (angle - (-whole * std::f64::consts::TAU), self.scale)
            }
        };
        if value.v > max {
            (value - max) * unit
        } else if value.v < min {
            (value - min) * unit
        } else {
            Dual::constant(0.0)
        }
    }

    fn eval(&self, term: &Term) -> Dual {
        let s = self.scale;
        match *term {
            Term::Offset { p, q, axis } => self.point(p)[axis] - self.point(q)[axis],
            Term::Parallel { d, e, sign, axis } => {
                (self.dir(d)[axis] - self.dir(e)[axis] * sign) * s
            }
            Term::Along { u, p, q, value } => {
                d_dot(self.dir(u), d_sub(self.point(p), self.point(q))) - value
            }
            Term::Dot { d, e } => d_dot(self.dir(d), self.dir(e)) * s,
            Term::Apart { p, q, value } => d_norm(d_sub(self.point(p), self.point(q))) - value,
            Term::Radial { p, q, d, value } => {
                let rel = d_sub(self.point(p), self.point(q));
                d_norm(d_cross(rel, self.dir(d))) - value
            }
            Term::Angle { d, e, value } => {
                let (d, e) = (self.dir(d), self.dir(e));
                (Dual::atan2(d_norm(d_cross(d, e)), d_dot(d, e)) - value) * s
            }
            Term::Elevation { d, n, sign, value } => {
                let (d, n) = (self.dir(d), self.dir(n));
                (Dual::atan2(d_dot(d, n) * sign, d_norm(d_cross(d, n))) - value) * s
            }
            Term::Middle { u, p, q, r, s } => {
                let (p, q, r, s) = (self.point(p), self.point(q), self.point(r), self.point(s));
                let gap = [0, 1, 2].map(|k| (p[k] + q[k] - r[k] - s[k]) * 0.5);
                d_dot(self.dir(u), gap)
            }
            Term::MirrorDir {
                d,
                e,
                n,
                sign,
                axis,
            } => {
                let (d, n) = (self.dir(d), self.dir(n));
                let mirrored = d[axis] - n[axis] * d_dot(d, n) * 2.0;
                (self.dir(e)[axis] * sign - mirrored) * s
            }
            Term::MirrorAlong { u, p, q, o, n } => {
                let (p, o, n) = (self.point(p), self.point(o), self.dir(n));
                let height = d_dot(d_sub(p, o), n) * 2.0;
                let image = [0, 1, 2].map(|k| p[k] - n[k] * height);
                d_dot(self.dir(u), d_sub(image, self.point(q)))
            }
            Term::Within { of, min, max } => self.within(of, min, max),
            Term::Gap { p, d, q, e, value } => {
                let between = d_sub(self.point(q), self.point(p));
                let (d, e) = (self.dir(d), self.dir(e));
                let normal = d_cross(d, e);
                let length = d_norm(normal);
                if length.v > 1e-4 {
                    let gap = d_dot(between, normal) / length;
                    let gap = if gap.v < 0.0 { -gap } else { gap };
                    gap - value
                } else {
                    d_norm(d_cross(between, d)) - value
                }
            }
            Term::Gear { a, b, ratio } => {
                let sum = self.spun(a) * ratio + self.spun(b);
                (sum - whole_turns(sum.v)) * s
            }
            Term::Rack {
                p,
                along,
                start,
                pinion,
                per_radian,
            } => {
                let along = along.map(Dual::constant);
                d_dot(self.point(p), along) - start - self.spun(pinion) * per_radian
            }
            Term::Screw {
                p,
                q,
                axis,
                start,
                a,
                b,
                per_radian,
            } => {
                let turned = self.spun(b) - self.spun(a);
                let turned = turned - whole_turns(turned.v);
                d_dot(d_sub(self.point(q), self.point(p)), self.dir(axis))
                    - start
                    - turned * per_radian
            }
            Term::OnPath {
                p,
                frame,
                outline,
                row,
            } => self.on_path(p, frame, &outline, row),
            Term::OnCam {
                p,
                frame,
                outline,
                value,
            } => self.on_cam(p, frame, &outline, value),
        }
    }
}

/// The residual and derivatives of `term` for bodies in `states`.
pub(crate) fn evaluate(term: &Term, states: [&State; 3], scale: f64) -> Dual {
    At { states, scale }.eval(term)
}

/// What a shape is to a mate.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Class {
    Point,
    Axis,
    Plane,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    pub(crate) class: Class,
    pub(crate) p: Fixed,
    /// Unit direction (zero for points).
    pub(crate) d: Fixed,
    pub(crate) shape: Shape,
}

fn part(element: &Element, side: usize, as_plane: bool) -> Result<Part, String> {
    let (class, p, d) = match element.shape {
        Shape::Point { p } => (Class::Point, p, None),
        Shape::Sphere { center, .. } => (Class::Point, center, None),
        Shape::Line { p, dir } | Shape::Cylinder { p, dir, .. } => (Class::Axis, p, Some(dir)),
        Shape::Plane { p, normal } => (Class::Plane, p, Some(normal)),
        Shape::Circle { center, axis, .. } => {
            let class = if as_plane { Class::Plane } else { Class::Axis };
            (class, center, Some(axis))
        }
    };
    let d = match d {
        Some(d) => unit(d).ok_or("a direction of length zero cannot be mated")?,
        None => [0.0; 3],
    };
    if !p.iter().chain(&d).all(|x| x.is_finite()) {
        return Err("the shape is not finite".to_owned());
    }
    Ok(Part {
        class,
        p: Fixed { side, v: p },
        d: Fixed { side, v: d },
        shape: element.shape,
    })
}

/// Two unit directions across `d`, fixed to the same body.
pub(crate) fn across(d: Fixed) -> [Fixed; 2] {
    let helper = if d.v[0].abs() < 0.6 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(d.v, helper)).unwrap_or([0.0, 0.0, 1.0]);
    let v = cross(d.v, u);
    [Fixed { v: u, ..d }, Fixed { v, ..d }]
}

pub(crate) fn parallel(d: Fixed, e: Fixed, sign: f64) -> impl Iterator<Item = Term> {
    (0..3).map(move |axis| Term::Parallel { d, e, sign, axis })
}

/// `point` lies on the line of `line`.
pub(crate) fn on_line(point: Fixed, line: &Part) -> impl Iterator<Item = Term> {
    let (q, d) = (line.p, line.d);
    across(d).into_iter().map(move |u| Term::Along {
        u,
        p: point,
        q,
        value: 0.0,
    })
}

fn same_point(p: Fixed, q: Fixed) -> impl Iterator<Item = Term> {
    (0..3).map(move |axis| Term::Offset { p, q, axis })
}

const ZERO: f64 = 1e-9;

/// The terms of `mate`, or why its kind cannot join its shapes.
pub(crate) fn terms(problem: &Problem, mate: &Mate) -> Result<Vec<Term>, String> {
    if mate
        .elements()
        .iter()
        .any(|e| e.body >= problem.bodies.len())
    {
        return Err("the mate names a body that does not exist".to_owned());
    }
    if let Kind::Lock(offset) = mate.kind {
        return Ok(lock(&offset));
    }
    let values = match mate.kind {
        Kind::Distance(v) | Kind::Angle(v) => vec![v],
        Kind::DistanceRange { min, max } | Kind::AngleRange { min, max } => vec![min, max],
        Kind::Hinge { swing: Some(s), .. } => vec![s.min, s.max],
        Kind::Slot { at, .. } => at.into_iter().collect(),
        Kind::Gear { ratio: v } | Kind::RackPinion { diameter: v } | Kind::Screw { lead: v } => {
            if v <= 0.0 {
                return Err("the value must be more than zero".to_owned());
            }
            vec![v]
        }
        _ => Vec::new(),
    };
    if !values.iter().all(|v| v.is_finite()) {
        return Err("the value is not a number".to_owned());
    }
    if values.len() == 2 && values[0] > values[1] {
        return Err("the smallest value is larger than the largest".to_owned());
    }
    // A circle mates as a plane against a plane, and two circles of a coincident mate both as
    // axis and plane.
    let flat = |e: &Element| matches!(e.shape, Shape::Plane { .. });
    let positional = matches!(
        mate.kind,
        Kind::Coincident | Kind::Distance(_) | Kind::DistanceRange { .. }
    );
    let a = part(&mate.a, 0, positional && flat(&mate.b))?;
    let b = part(&mate.b, 1, positional && flat(&mate.a))?;
    let sign = mate.alignment.sign();
    let mut out = Vec::new();
    let unsupported = |hint: &str| Err(hint.to_owned());
    match mate.kind {
        Kind::Coincident => {
            if matches!(a.shape, Shape::Cylinder { .. })
                || matches!(b.shape, Shape::Cylinder { .. })
            {
                return unsupported("use concentric or tangent for a cylindrical face");
            }
            if let (Shape::Circle { .. }, Shape::Circle { .. }) = (a.shape, b.shape) {
                out.extend(parallel(a.d, b.d, sign));
                out.extend(same_point(a.p, b.p));
            } else {
                position(&mut out, a, b, 0.0, sign);
            }
        }
        Kind::Distance(value) => position(&mut out, a, b, value, sign),
        Kind::Parallel | Kind::Perpendicular => {
            let along = matches!(mate.kind, Kind::Parallel);
            match (a.class, b.class) {
                (Class::Point, _) | (_, Class::Point) => {
                    return unsupported("a point has no direction");
                }
                (Class::Axis, Class::Plane) | (Class::Plane, Class::Axis) => {
                    if along {
                        out.push(Term::Dot { d: a.d, e: b.d });
                    } else {
                        out.extend(parallel(a.d, b.d, sign));
                    }
                }
                _ => {
                    if along {
                        out.extend(parallel(a.d, b.d, sign));
                    } else {
                        out.push(Term::Dot { d: a.d, e: b.d });
                    }
                }
            }
        }
        Kind::Angle(value) => match (a.class, b.class) {
            (Class::Point, _) | (_, Class::Point) => {
                return unsupported("a point has no direction");
            }
            (Class::Axis, Class::Plane) | (Class::Plane, Class::Axis) => {
                let (line, plane) = match a.class {
                    Class::Axis => (a.d, b.d),
                    _ => (b.d, a.d),
                };
                if !(0.0..=std::f64::consts::FRAC_PI_2 + ZERO).contains(&value) {
                    return unsupported("the angle of a line to a plane is 0 to 90 degrees");
                }
                if value < ZERO {
                    out.push(Term::Dot { d: line, e: plane });
                } else if value > std::f64::consts::FRAC_PI_2 - ZERO {
                    out.extend(parallel(plane, line, sign));
                } else {
                    out.push(Term::Elevation {
                        d: line,
                        n: plane,
                        sign,
                        value,
                    });
                }
            }
            _ => {
                if !(0.0..=std::f64::consts::PI + ZERO).contains(&value) {
                    return unsupported("an angle is 0 to 180 degrees");
                }
                if value < ZERO {
                    out.extend(parallel(a.d, b.d, 1.0));
                } else if value > std::f64::consts::PI - ZERO {
                    out.extend(parallel(a.d, b.d, -1.0));
                } else {
                    out.push(Term::Angle {
                        d: a.d,
                        e: b.d,
                        value,
                    });
                }
            }
        },
        Kind::Concentric => match (a.class, b.class) {
            (Class::Axis, Class::Axis) => {
                out.extend(parallel(a.d, b.d, sign));
                out.extend(on_line(b.p, &a));
            }
            (Class::Axis, Class::Point) => out.extend(on_line(b.p, &a)),
            (Class::Point, Class::Axis) => out.extend(on_line(a.p, &b)),
            (Class::Point, Class::Point) => out.extend(same_point(a.p, b.p)),
            _ => return unsupported("a plane has no axis"),
        },
        Kind::Tangent => tangent(&mut out, problem, mate, a, b)?,
        Kind::DistanceRange { min, max } if min < max => {
            distance_range(&mut out, a, b, min, max, sign)?
        }
        Kind::DistanceRange { min, .. } => position(&mut out, a, b, min, sign),
        Kind::AngleRange { min, max } => {
            if matches!(a.class, Class::Point)
                || matches!(b.class, Class::Point)
                || matches!(a.class, Class::Plane) != matches!(b.class, Class::Plane)
            {
                return unsupported("a limit angle joins two faces or two axes");
            }
            if min < -ZERO || max > std::f64::consts::PI + ZERO {
                return unsupported("an angle is 0 to 180 degrees");
            }
            out.push(Term::Within {
                of: Measure::Angle { d: a.d, e: b.d },
                min,
                max,
            });
        }
        Kind::Width { a2, b2 } => width(&mut out, mate, a2, b2, a, b, sign)?,
        Kind::Symmetric { plane } => symmetric(&mut out, &plane, a, b, sign)?,
        Kind::Hinge {
            face_a,
            face_b,
            swing,
        } => hinge(&mut out, mate, face_a, face_b, swing, a, b, sign)?,
        Kind::Slot { end, at } => slot(&mut out, mate, end, at, a, b, sign)?,
        Kind::Gear { ratio } => gear(&mut out, problem, mate, ratio, a, b)?,
        Kind::RackPinion { diameter } => rack(&mut out, problem, mate, diameter, a, b)?,
        Kind::Screw { lead } => screw(&mut out, problem, mate, lead, a, b)?,
        Kind::Path { pieces } => follow(&mut out, problem, mate, &pieces, a, false)?,
        Kind::Cam { pieces } => follow(&mut out, problem, mate, &pieces, a, true)?,
        Kind::Lock(_) => {}
    }
    Ok(out)
}

fn distance_range(
    out: &mut Vec<Term>,
    a: Part,
    b: Part,
    min: f64,
    max: f64,
    sign: f64,
) -> Result<(), String> {
    let mut within = |of, min, max| out.push(Term::Within { of, min, max });
    // Between points and lines only the size counts.
    let (low, high) = if max <= 0.0 { (-max, -min) } else { (min, max) };
    match (a.class, b.class) {
        (Class::Point, Class::Point) => within(Measure::Apart { p: a.p, q: b.p }, low, high),
        (Class::Point, Class::Axis) => within(
            Measure::Radial {
                p: a.p,
                q: b.p,
                d: b.d,
            },
            low,
            high,
        ),
        (Class::Axis, Class::Point) => within(
            Measure::Radial {
                p: b.p,
                q: a.p,
                d: a.d,
            },
            low,
            high,
        ),
        (Class::Axis, Class::Axis) => {
            within(
                Measure::Radial {
                    p: b.p,
                    q: a.p,
                    d: a.d,
                },
                low,
                high,
            );
            out.extend(parallel(a.d, b.d, sign));
        }
        (Class::Point, Class::Plane) => within(
            Measure::Along {
                u: b.d,
                p: a.p,
                q: b.p,
            },
            min,
            max,
        ),
        (Class::Plane, Class::Point | Class::Plane) => {
            within(
                Measure::Along {
                    u: a.d,
                    p: b.p,
                    q: a.p,
                },
                min,
                max,
            );
            if matches!(b.class, Class::Plane) {
                out.extend(parallel(a.d, b.d, sign));
            }
        }
        (Class::Axis, Class::Plane) | (Class::Plane, Class::Axis) => {
            let (line, plane) = match a.class {
                Class::Axis => (a, b),
                _ => (b, a),
            };
            within(
                Measure::Along {
                    u: plane.d,
                    p: line.p,
                    q: plane.p,
                },
                min,
                max,
            );
            out.push(Term::Dot {
                d: line.d,
                e: plane.d,
            });
        }
    }
    Ok(())
}

/// The part for a further shape of the body on `side`.
fn further(body: usize, side: usize, shape: Shape) -> Result<Part, String> {
    part(&Element { body, shape }, side, false)
}

/// True if two directions fixed to one body are parallel.
fn lined_up(d: Fixed, e: Fixed) -> bool {
    norm(cross(d.v, e.v)) < 1e-6
}

fn width(
    out: &mut Vec<Term>,
    mate: &Mate,
    a2: Shape,
    b2: Option<Shape>,
    a: Part,
    b: Part,
    sign: f64,
) -> Result<(), String> {
    let a2 = further(mate.a.body, 0, a2)?;
    if !matches!((a.class, a2.class), (Class::Plane, Class::Plane)) || !lined_up(a.d, a2.d) {
        return Err("a width mate needs two parallel flat walls for the groove".to_owned());
    }
    match b2 {
        Some(b2) => {
            let b2 = further(mate.b.body, 1, b2)?;
            if !matches!((b.class, b2.class), (Class::Plane, Class::Plane)) || !lined_up(b.d, b2.d)
            {
                return Err("the tab needs two parallel flat faces, or one cylinder".to_owned());
            }
            out.extend(parallel(a.d, b.d, sign));
            out.push(Term::Middle {
                u: a.d,
                p: b.p,
                q: b2.p,
                r: a.p,
                s: a2.p,
            });
        }
        None => {
            if !matches!(b.class, Class::Axis) {
                return Err("the tab needs two parallel flat faces, or one cylinder".to_owned());
            }
            out.push(Term::Dot { d: a.d, e: b.d });
            out.push(Term::Middle {
                u: a.d,
                p: b.p,
                q: b.p,
                r: a.p,
                s: a2.p,
            });
        }
    }
    Ok(())
}

fn symmetric(
    out: &mut Vec<Term>,
    plane: &Element,
    a: Part,
    b: Part,
    sign: f64,
) -> Result<(), String> {
    let plane = part(plane, 2, true)?;
    if !matches!(plane.class, Class::Plane) {
        return Err("symmetry is about a flat face or a plane".to_owned());
    }
    let mirror_on = |u| Term::MirrorAlong {
        u,
        p: a.p,
        q: b.p,
        o: plane.p,
        n: plane.d,
    };
    let mirror_dir = |axis| Term::MirrorDir {
        d: a.d,
        e: b.d,
        n: plane.d,
        sign,
        axis,
    };
    match (a.class, b.class) {
        (Class::Point, Class::Point) => {
            out.extend(
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|v| {
                    // Any three directions will do; these turn with the plane's body.
                    mirror_on(Fixed { side: 2, v })
                }),
            );
        }
        (Class::Axis, Class::Axis) => {
            out.extend((0..3).map(mirror_dir));
            out.extend(across(b.d).map(mirror_on));
        }
        (Class::Plane, Class::Plane) => {
            out.extend((0..3).map(mirror_dir));
            out.push(mirror_on(b.d));
        }
        _ => return Err("symmetry joins two points, two axes or two faces".to_owned()),
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn hinge(
    out: &mut Vec<Term>,
    mate: &Mate,
    face_a: Shape,
    face_b: Shape,
    swing: Option<Swing>,
    a: Part,
    b: Part,
    sign: f64,
) -> Result<(), String> {
    let face_a = further(mate.a.body, 0, face_a)?;
    let face_b = further(mate.b.body, 1, face_b)?;
    if !matches!((a.class, b.class), (Class::Axis, Class::Axis)) {
        return Err("a hinge needs two round faces or axes".to_owned());
    }
    if !matches!(face_a.class, Class::Plane)
        || !matches!(face_b.class, Class::Plane)
        || !lined_up(face_a.d, a.d)
        || !lined_up(face_b.d, b.d)
    {
        return Err("a hinge needs two flat faces square to its axis".to_owned());
    }
    out.extend(parallel(a.d, b.d, sign));
    out.extend(on_line(b.p, &a));
    out.push(Term::Along {
        u: face_a.d,
        p: face_b.p,
        q: face_a.p,
        value: 0.0,
    });
    if let Some(swing) = swing {
        let from = further(mate.a.body, 0, swing.from)?;
        let to = further(mate.b.body, 1, swing.to)?;
        let square = |d: Fixed, axis: Fixed| dot(d.v, axis.v).abs() < 1e-6;
        if !matches!(from.class, Class::Plane)
            || !matches!(to.class, Class::Plane)
            || !square(from.d, a.d)
            || !square(to.d, b.d)
        {
            return Err("limit faces of a hinge must lie along its axis".to_owned());
        }
        out.push(Term::Within {
            of: Measure::Turn {
                d: from.d,
                e: to.d,
                axis: a.d,
            },
            min: swing.min,
            max: swing.max,
        });
    }
    Ok(())
}

fn slot(
    out: &mut Vec<Term>,
    mate: &Mate,
    end: Shape,
    at: Option<f64>,
    pin: Part,
    near: Part,
    sign: f64,
) -> Result<(), String> {
    let far = further(mate.b.body, 1, end)?;
    if !matches!(
        (pin.class, near.class, far.class),
        (Class::Axis, Class::Axis, Class::Axis)
    ) || !lined_up(near.d, far.d)
    {
        return Err("a slot mate needs a pin and the two rounded ends of a slot".to_owned());
    }
    // From one end to the other, across the slot's own axes.
    let span = sub(far.p.v, near.p.v);
    let along = dot(span, near.d.v);
    let span = sub(span, near.d.v.map(|x| x * along));
    let length = norm(span);
    let Some(run) = unit(span) else {
        return Err("the two ends of the slot are in one place".to_owned());
    };
    let fixed = |v| Fixed { side: 1, v };
    out.extend(parallel(near.d, pin.d, sign));
    out.push(Term::Along {
        u: fixed(cross(near.d.v, run)),
        p: pin.p,
        q: near.p,
        value: 0.0,
    });
    out.push(match at {
        Some(at) => Term::Along {
            u: fixed(run),
            p: pin.p,
            q: near.p,
            value: at.clamp(0.0, 1.0) * length,
        },
        None => Term::Within {
            of: Measure::Along {
                u: fixed(run),
                p: pin.p,
                q: near.p,
            },
            min: 0.0,
            max: length,
        },
    });
    Ok(())
}

/// Coincident (`value` 0) and distance.
fn position(out: &mut Vec<Term>, a: Part, b: Part, value: f64, sign: f64) {
    let size = value.abs();
    match (a.class, b.class) {
        (Class::Point, Class::Point) if size < ZERO => out.extend(same_point(a.p, b.p)),
        (Class::Point, Class::Point) => out.push(Term::Apart {
            p: a.p,
            q: b.p,
            value: size,
        }),
        (Class::Point, Class::Axis) => point_line(out, a.p, &b, size),
        (Class::Axis, Class::Point) => point_line(out, b.p, &a, size),
        (Class::Point, Class::Plane) => out.push(Term::Along {
            u: b.d,
            p: a.p,
            q: b.p,
            value,
        }),
        (Class::Plane, Class::Point) => out.push(Term::Along {
            u: a.d,
            p: b.p,
            q: a.p,
            value,
        }),
        (Class::Axis, Class::Axis) => {
            out.extend(parallel(a.d, b.d, sign));
            point_line(out, b.p, &a, size);
        }
        (Class::Axis, Class::Plane) | (Class::Plane, Class::Axis) => {
            let (line, plane) = match a.class {
                Class::Axis => (a, b),
                _ => (b, a),
            };
            out.push(Term::Dot {
                d: line.d,
                e: plane.d,
            });
            out.push(Term::Along {
                u: plane.d,
                p: line.p,
                q: plane.p,
                value,
            });
        }
        (Class::Plane, Class::Plane) => {
            out.extend(parallel(a.d, b.d, sign));
            out.push(Term::Along {
                u: a.d,
                p: b.p,
                q: a.p,
                value,
            });
        }
    }
}

fn point_line(out: &mut Vec<Term>, point: Fixed, line: &Part, value: f64) {
    if value < ZERO {
        out.extend(on_line(point, line));
    } else {
        out.push(Term::Radial {
            p: point,
            q: line.p,
            d: line.d,
            value,
        });
    }
}

fn tangent(
    out: &mut Vec<Term>,
    problem: &Problem,
    mate: &Mate,
    a: Part,
    b: Part,
) -> Result<(), String> {
    let inside = matches!(mate.alignment, Alignment::Aligned);
    let side = if inside { -1.0 } else { 1.0 };
    let gap = |r: f64, s: f64| if inside { (r - s).abs() } else { r + s };
    match (a.shape, b.shape) {
        (Shape::Plane { .. }, Shape::Cylinder { radius, .. }) => {
            out.push(Term::Dot { d: a.d, e: b.d });
            out.push(Term::Along {
                u: a.d,
                p: b.p,
                q: a.p,
                value: side * radius,
            });
        }
        (Shape::Plane { .. }, Shape::Sphere { radius, .. }) => out.push(Term::Along {
            u: a.d,
            p: b.p,
            q: a.p,
            value: side * radius,
        }),
        (Shape::Cylinder { radius: r, .. }, Shape::Cylinder { radius: s, .. }) => {
            if !inside {
                // Outside, the axes may cross: they touch at a point then.
                out.push(Term::Gap {
                    p: a.p,
                    d: a.d,
                    q: b.p,
                    e: b.d,
                    value: r + s,
                });
                return Ok(());
            }
            // Which way an axis points does not matter: keep the one it has.
            let world = |e: &Element, d: Fixed| problem.bodies[e.body].pose.direction(d.v);
            let sense = dot(world(&mate.a, a.d), world(&mate.b, b.d));
            out.extend(parallel(a.d, b.d, if sense < 0.0 { -1.0 } else { 1.0 }));
            point_line(out, b.p, &a, gap(r, s));
        }
        (Shape::Cylinder { radius: r, .. }, Shape::Sphere { radius: s, .. }) => {
            point_line(out, b.p, &a, gap(r, s));
        }
        (Shape::Sphere { radius: r, .. }, Shape::Sphere { radius: s, .. }) => {
            out.push(Term::Apart {
                p: a.p,
                q: b.p,
                value: gap(r, s),
            });
        }
        (Shape::Cylinder { .. } | Shape::Sphere { .. }, Shape::Plane { .. })
        | (Shape::Sphere { .. }, Shape::Cylinder { .. }) => {
            let swapped = Mate {
                a: mate.b,
                b: mate.a,
                ..*mate
            };
            let flip = |p: Part, side: usize| Part {
                p: Fixed { side, ..p.p },
                d: Fixed { side, ..p.d },
                ..p
            };
            let start = out.len();
            tangent(out, problem, &swapped, flip(b, 0), flip(a, 1))?;
            for term in &mut out[start..] {
                for fixed in term.fixed_mut() {
                    fixed.side = 1 - fixed.side;
                }
            }
        }
        _ => {
            return Err("tangent joins a cylinder or sphere to a plane, or two of them".to_owned());
        }
    }
    Ok(())
}

/// Body B's origin and two of its axes stay where `offset` puts them in body A.
fn lock(offset: &Transform) -> Vec<Term> {
    let a = |v| Fixed { side: 0, v };
    let b = |v| Fixed { side: 1, v };
    let mut out: Vec<Term> = same_point(a(offset.translation), b([0.0; 3])).collect();
    for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        out.extend(parallel(a(offset.direction(axis)), b(axis), 1.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use collet_kernel_api::geom::{Axis, add};

    use super::*;

    /// `state` after the unknown `slot` (0 to 2 turn, 3 to 5 shift) grows by `by`.
    fn stepped(state: &State, slot: usize, by: f64, scale: f64) -> State {
        let mut out = *state;
        let mut unit = [0.0; 3];
        unit[slot % 3] = 1.0;
        if slot < 3 {
            let axis = Axis {
                origin: [0.0; 3],
                dir: unit,
            };
            let turn = Transform::rotation(&axis, by / scale).expect("a rotation");
            let r = state.rotation;
            for j in 0..3 {
                let column = turn.direction([r[0][j], r[1][j], r[2][j]]);
                for i in 0..3 {
                    out.rotation[i][j] = column[i];
                }
            }
        } else {
            out.center = add(out.center, unit.map(|x| x * by));
        }
        out
    }

    #[test]
    fn derivatives_match_finite_differences() {
        let pose = |at, dir, angle| {
            let mut t = Transform::rotation(
                &Axis {
                    origin: [0.0; 3],
                    dir,
                },
                angle,
            )
            .expect("a rotation");
            t.translation = at;
            t
        };
        let states = [
            State::new(
                &pose([1.0, 2.0, 3.0], [1.0, 1.0, 0.0], 0.4),
                [2.0, 0.0, 1.0],
            ),
            State::new(
                &pose([9.0, -4.0, 5.0], [0.0, 1.0, 1.0], 1.1),
                [0.0, 3.0, 0.0],
            ),
            State::new(
                &pose([-3.0, 2.0, 8.0], [1.0, 0.0, 2.0], 2.2),
                [1.0, 1.0, 1.0],
            ),
        ];
        let f = |side, v| Fixed { side, v };
        let (p, q) = (f(0, [3.0, 1.0, 2.0]), f(1, [1.0, 5.0, -2.0]));
        let (d, e) = (f(0, [0.0, 0.6, 0.8]), f(1, [0.6, 0.0, 0.8]));
        let terms = [
            Term::Offset { p, q, axis: 1 },
            Term::Parallel {
                d,
                e,
                sign: -1.0,
                axis: 2,
            },
            Term::Along {
                u: d,
                p: q,
                q: p,
                value: 1.0,
            },
            Term::Dot { d, e },
            Term::Apart { p, q, value: 1.0 },
            Term::Radial {
                p: q,
                q: p,
                d,
                value: 1.0,
            },
            Term::Angle { d, e, value: 0.3 },
            Term::Elevation {
                d,
                n: e,
                sign: -1.0,
                value: 0.3,
            },
            Term::Middle {
                u: d,
                p,
                q,
                r: q,
                s: q,
            },
            Term::MirrorDir {
                d,
                e,
                n: f(2, [0.0, 0.0, 1.0]),
                sign: 1.0,
                axis: 0,
            },
            Term::MirrorAlong {
                u: e,
                p,
                q,
                o: f(2, [1.0, 2.0, 3.0]),
                n: f(2, [0.6, 0.8, 0.0]),
            },
            Term::Within {
                of: Measure::Along { u: d, p: q, q: p },
                min: -100.0,
                max: -90.0,
            },
            Term::Within {
                of: Measure::Apart { p, q },
                min: 100.0,
                max: 200.0,
            },
            Term::Within {
                of: Measure::Radial { p: q, q: p, d },
                min: 100.0,
                max: 200.0,
            },
            Term::Within {
                of: Measure::Angle { d, e },
                min: 0.0,
                max: 0.01,
            },
            Term::Within {
                of: Measure::Turn {
                    d,
                    e,
                    axis: f(0, [1.0, 0.0, 0.0]),
                },
                min: 3.0,
                max: 3.01,
            },
        ];
        let (scale, h) = (7.0, 1e-6);
        for term in terms {
            let exact = evaluate(&term, [&states[0], &states[1], &states[2]], scale);
            for side in 0..3 {
                for slot in 0..6 {
                    let at = |by| {
                        let mut moved = states;
                        moved[side] = stepped(&states[side], slot, by, scale);
                        evaluate(&term, [&moved[0], &moved[1], &moved[2]], scale).v
                    };
                    let measured = (at(h) - at(-h)) / (2.0 * h);
                    let got = exact.d[6 * side + slot];
                    assert!(
                        (got - measured).abs() < 1e-6,
                        "{term:?} body {side} slot {slot}: {got} not {measured}"
                    );
                }
            }
        }
    }
}
