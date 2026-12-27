//! The mates that tie movements together (gear, rack, screw) and those that follow an
//! outline (path, cam).

use collet_kernel_api::geom::{P3, V3, cross, dot, norm, sub, unit};

use crate::equations::{
    At, Class, D3, Dual, Fixed, Frame, Part, Spin, Term, across, d_cross, d_dot, d_norm, d_sub,
    on_line, parallel,
};
use crate::motion::{Outline, against, nearest_piece, outline};
use crate::{Element, MAX_PIECES, Mate, Piece, Problem, Shape};

impl At<'_> {
    pub(crate) fn spun(&self, spin: Spin) -> Dual {
        let now = self.dir(spin.mark);
        let was = spin.was.map(Dual::constant);
        Dual::atan2(
            d_dot(d_cross(was, now), self.dir(spin.axis)),
            d_dot(was, now),
        )
    }

    /// The follower in the coordinates of the outline's body, as a number for choosing the
    /// nearest piece.
    fn seen_from(&self, p: Fixed, frame: Frame) -> P3 {
        let world = self.point(p).map(|x| x.v);
        let state = self.states[frame.side];
        let rel = sub(world, state.center);
        let r = state.rotation;
        let back = [0, 1, 2].map(|i| r[0][i] * rel[0] + r[1][i] * rel[1] + r[2][i] * rel[2]);
        collet_kernel_api::geom::add(back, state.local_center)
    }

    pub(crate) fn on_path(&self, p: Fixed, frame: Frame, outline: &Outline, row: usize) -> Dual {
        let seen = self.seen_from(p, frame);
        let Some(piece) = outline.pieces[nearest_piece(outline, seen)] else {
            return Dual::constant(0.0);
        };
        let at = |v| Fixed {
            side: frame.side,
            v,
        };
        let normal = self.dir(at(outline.normal));
        let here = self.point(p);
        let [start, _] = piece.ends();
        match row {
            // Out of the outline's plane.
            0 => d_dot(d_sub(here, self.point(at(start))), normal),
            // Off the line or the circle.
            1 => match piece {
                Piece::Line { from, to } => {
                    let t = self.dir(at(unit(sub(to, from)).unwrap_or([1.0, 0.0, 0.0])));
                    d_dot(d_sub(here, self.point(at(from))), d_cross(normal, t))
                }
                Piece::Arc { center, from, .. } => {
                    let arm = d_sub(here, self.point(at(center)));
                    let height = d_dot(arm, normal);
                    let flat = [0, 1, 2].map(|k| arm[k] - normal[k] * height);
                    d_norm(flat) - norm(sub(from, center))
                }
            },
            // Past the end of the nearest edge: of an open path, or a corner just overshot.
            _ => match against(&piece, outline.normal, seen).end {
                Some((corner, t)) => {
                    let beyond = dot(sub(seen, corner), t);
                    let [s, e] = piece.ends();
                    let outward = if norm(sub(corner, s)) < norm(sub(corner, e)) {
                        beyond < 0.0
                    } else {
                        beyond > 0.0
                    };
                    if outward {
                        d_dot(d_sub(here, self.point(at(corner))), self.dir(at(t)))
                    } else {
                        Dual::constant(0.0)
                    }
                }
                None => Dual::constant(0.0),
            },
        }
    }

    pub(crate) fn on_cam(&self, p: Fixed, frame: Frame, outline: &Outline, value: f64) -> Dual {
        let seen = self.seen_from(p, frame);
        let Some(piece) = outline.pieces[nearest_piece(outline, seen)] else {
            return Dual::constant(0.0);
        };
        let found = against(&piece, outline.normal, seen);
        let at = |v| Fixed {
            side: frame.side,
            v,
        };
        let normal = self.dir(at(outline.normal));
        let here = self.point(p);
        let flat = |arm: D3| {
            let height = d_dot(arm, normal);
            [0, 1, 2].map(|k| arm[k] - normal[k] * height)
        };
        let signed = match (found.end, piece) {
            (Some((corner, _)), _) => {
                let away = d_norm(flat(d_sub(here, self.point(at(corner)))));
                if found.signed < 0.0 { -away } else { away }
            }
            (None, Piece::Line { from, to }) => {
                let t = self.dir(at(unit(sub(to, from)).unwrap_or([1.0, 0.0, 0.0])));
                d_dot(d_sub(here, self.point(at(from))), d_cross(normal, t))
            }
            (
                None,
                Piece::Arc {
                    center, axis, from, ..
                },
            ) => {
                let out =
                    d_norm(flat(d_sub(here, self.point(at(center))))) - norm(sub(from, center));
                if dot(axis, outline.normal) > 0.0 {
                    -out
                } else {
                    out
                }
            }
        };
        signed - value
    }
}

/// Where a direction of the body of `element` points in the assembly, before the solve.
fn before(problem: &Problem, element: &Element, v: V3) -> V3 {
    problem.bodies[element.body].pose.direction(v)
}

/// The turning of the body of `element` about the axis of `part`.
fn spin(problem: &Problem, element: &Element, part: &Part) -> Result<Spin, String> {
    if !matches!(part.class, Class::Axis) {
        return Err("it needs a round face, round edge or axis".to_owned());
    }
    let [mark, _] = across(part.d);
    Ok(Spin {
        mark,
        axis: part.d,
        was: before(problem, element, mark.v),
    })
}

pub(crate) fn gear(
    out: &mut Vec<Term>,
    problem: &Problem,
    mate: &Mate,
    ratio: f64,
    a: Part,
    b: Part,
) -> Result<(), String> {
    let first = spin(problem, &mate.a, &a)?;
    let mut second = spin(problem, &mate.b, &b)?;
    // Count both about axes that point the same way, so the kernel's choice does not matter.
    let same = dot(
        before(problem, &mate.a, a.d.v),
        before(problem, &mate.b, b.d.v),
    );
    if same < -1e-9 {
        second.axis.v = second.axis.v.map(|x| -x);
    }
    out.push(Term::Gear {
        a: first,
        b: second,
        ratio: ratio * mate.alignment.sign(),
    });
    Ok(())
}

pub(crate) fn rack(
    out: &mut Vec<Term>,
    problem: &Problem,
    mate: &Mate,
    diameter: f64,
    pinion: Part,
    rack: Part,
) -> Result<(), String> {
    let turning = spin(problem, &mate.a, &pinion)?;
    if !matches!(rack.class, Class::Axis) {
        return Err("the rack is given by a straight edge or axis".to_owned());
    }
    let pose = |e: &Element| problem.bodies[e.body].pose;
    let along = before(problem, &mate.b, rack.d.v);
    let axis = before(problem, &mate.a, pinion.d.v);
    let from = sub(
        pose(&mate.b).point(rack.p.v),
        pose(&mate.a).point(pinion.p.v),
    );
    // From the axis to the rack, square to both.
    let off = sub(from, axis.map(|x| x * dot(from, axis)));
    let off = sub(off, along.map(|x| x * dot(off, along)));
    let Some(off) = unit(off) else {
        return Err("the rack must be beside the pinion and across its axis".to_owned());
    };
    let rolling = dot(cross(axis, off), along);
    if rolling.abs() < 1e-6 {
        return Err("the rack must run across the pinion's axis".to_owned());
    }
    out.push(Term::Rack {
        p: rack.p,
        along,
        start: dot(pose(&mate.b).point(rack.p.v), along),
        pinion: turning,
        per_radian: rolling.signum() * mate.alignment.sign() * diameter / 2.0,
    });
    Ok(())
}

pub(crate) fn screw(
    out: &mut Vec<Term>,
    problem: &Problem,
    mate: &Mate,
    lead: f64,
    a: Part,
    b: Part,
) -> Result<(), String> {
    let first = spin(problem, &mate.a, &a)?;
    let mut second = spin(problem, &mate.b, &b)?;
    let (u, v) = (
        before(problem, &mate.a, a.d.v),
        before(problem, &mate.b, b.d.v),
    );
    // Concentric, in the sense the axes have now.
    let same = if dot(u, v) < 0.0 { -1.0 } else { 1.0 };
    second.axis.v = second.axis.v.map(|x| x * same);
    out.extend(parallel(a.d, b.d, same));
    out.extend(on_line(b.p, &a));
    let point = |e: &Element, p| problem.bodies[e.body].pose.point(p);
    out.push(Term::Screw {
        p: a.p,
        q: b.p,
        axis: a.d,
        start: dot(sub(point(&mate.b, b.p.v), point(&mate.a, a.p.v)), u),
        a: first,
        b: second,
        per_radian: mate.alignment.sign() * lead / std::f64::consts::TAU,
    });
    Ok(())
}

pub(crate) fn follow(
    out: &mut Vec<Term>,
    problem: &Problem,
    mate: &Mate,
    pieces: &[Option<Piece>; MAX_PIECES],
    follower: Part,
    cam: bool,
) -> Result<(), String> {
    let radius = match mate.a.shape {
        Shape::Point { .. } => 0.0,
        Shape::Sphere { radius, .. } => radius,
        Shape::Circle { .. } if !cam => 0.0,
        Shape::Cylinder { radius, .. } | Shape::Circle { radius, .. } if cam => radius,
        _ if cam => return Err("a cam follower is a point, ball or roller".to_owned()),
        _ => return Err("a point of the component follows a path".to_owned()),
    };
    let size = pieces.iter().flatten().fold(1.0_f64, |m, p| {
        let [a, b] = p.ends();
        m.max(norm(a)).max(norm(b))
    });
    let outline = outline(pieces, 1e-6 * size)?;
    let p = follower.p;
    let frame = Frame { side: 1 };
    if !cam {
        out.extend((0..3).map(|row| Term::OnPath {
            p,
            frame,
            outline,
            row,
        }));
        return Ok(());
    }
    if !outline.closed {
        return Err("a cam's outline must be closed: pick all its edges".to_owned());
    }
    // The follower keeps the side it is on.
    let world = problem.bodies[mate.a.body].pose.point(p.v);
    let other = problem.bodies[mate.b.body].pose;
    let rel = sub(world, other.translation);
    let r = other.rotation;
    let seen = [0, 1, 2].map(|i| r[0][i] * rel[0] + r[1][i] * rel[1] + r[2][i] * rel[2]);
    let side = outline.pieces[nearest_piece(&outline, seen)]
        .map_or(1.0, |piece| against(&piece, outline.normal, seen).signed);
    out.push(Term::OnCam {
        p,
        frame,
        outline,
        value: if side < 0.0 { -radius } else { radius },
    });
    Ok(())
}
