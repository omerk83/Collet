//! Plane geometry for the tools: the line or circle an entity lies on, where two of them
//! meet, and positions along an entity.

use std::f64::consts::TAU;

use crate::constraint::Which;
use crate::entity::{Geom, P2};

pub fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn add(a: P2, b: P2) -> P2 {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn scale(a: P2, k: f64) -> P2 {
    [a[0] * k, a[1] * k]
}

pub fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub fn unit(a: P2) -> P2 {
    scale(a, 1.0 / a[0].hypot(a[1]))
}

/// `a` turned a quarter counter-clockwise.
pub fn left(a: P2) -> P2 {
    [-a[1], a[0]]
}

pub fn angle_of(center: P2, p: P2) -> f64 {
    (p[1] - center[1]).atan2(p[0] - center[0])
}

pub fn polar(center: P2, radius: f64, angle: f64) -> P2 {
    [
        center[0] + radius * angle.cos(),
        center[1] + radius * angle.sin(),
    ]
}

/// The line or circle an entity lies on, without its ends.
#[derive(Debug, Clone, Copy)]
pub enum Carrier {
    Line { at: P2, dir: P2 },
    Circle { center: P2, radius: f64 },
}

pub fn carrier(geom: &Geom) -> Option<Carrier> {
    match *geom {
        // Ellipses and splines lie on neither; see `cross.rs`.
        Geom::Point { .. } | Geom::Ellipse { .. } | Geom::Spline { .. } | Geom::Text { .. } => None,
        Geom::Line { from, to } => Some(Carrier::Line {
            at: from,
            dir: unit(sub(to, from)),
        }),
        Geom::Arc { center, from, .. } => Some(Carrier::Circle {
            center,
            radius: dist(center, from),
        }),
        Geom::Circle { center, radius } => Some(Carrier::Circle { center, radius }),
    }
}

/// Where two carriers meet. Touching counts once.
pub fn meet(a: Carrier, b: Carrier) -> Vec<P2> {
    const TOUCH: f64 = 1e-9;
    match (a, b) {
        (Carrier::Line { at: p, dir: d }, Carrier::Line { at: q, dir: e }) => {
            let denom = cross(d, e);
            if denom.abs() < 1e-12 {
                return Vec::new();
            }
            let t = cross(sub(q, p), e) / denom;
            vec![add(p, scale(d, t))]
        }
        (Carrier::Line { at, dir }, Carrier::Circle { center, radius })
        | (Carrier::Circle { center, radius }, Carrier::Line { at, dir }) => {
            let w = sub(center, at);
            let foot = dot(w, dir);
            let h = cross(dir, w);
            if h.abs() > radius + TOUCH {
                return Vec::new();
            }
            let half = (radius * radius - h * h).max(0.0).sqrt();
            if half <= TOUCH {
                vec![add(at, scale(dir, foot))]
            } else {
                vec![
                    add(at, scale(dir, foot - half)),
                    add(at, scale(dir, foot + half)),
                ]
            }
        }
        (
            Carrier::Circle {
                center: c1,
                radius: r1,
            },
            Carrier::Circle {
                center: c2,
                radius: r2,
            },
        ) => {
            let d = dist(c1, c2);
            if d < 1e-12 || d > r1 + r2 + TOUCH || d < (r1 - r2).abs() - TOUCH {
                return Vec::new();
            }
            let along = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
            let half = (r1 * r1 - along * along).max(0.0).sqrt();
            let u = scale(sub(c2, c1), 1.0 / d);
            let base = add(c1, scale(u, along));
            if half <= TOUCH {
                vec![base]
            } else {
                vec![
                    add(base, scale(left(u), half)),
                    sub(base, scale(left(u), half)),
                ]
            }
        }
    }
}

/// The position of `p` along an entity: `t` from 0 at the start to 1 at the end of a line
/// (outside for points beyond the ends), the angle turned counter-clockwise from the start
/// of an arc (0 to TAU), the angle from the X axis on a circle (0 to TAU).
pub fn param(geom: &Geom, p: P2) -> f64 {
    match *geom {
        Geom::Point { .. } | Geom::Ellipse { .. } | Geom::Spline { .. } | Geom::Text { .. } => 0.0,
        Geom::Line { from, to } => {
            let d = sub(to, from);
            dot(sub(p, from), d) / dot(d, d)
        }
        Geom::Arc { center, from, .. } => {
            (angle_of(center, p) - angle_of(center, from)).rem_euclid(TAU)
        }
        Geom::Circle { center, .. } => angle_of(center, p).rem_euclid(TAU),
    }
}

/// How far an arc turns from its start to its end.
pub fn sweep(center: P2, from: P2, to: P2) -> f64 {
    let s = (angle_of(center, to) - angle_of(center, from)).rem_euclid(TAU);
    if s == 0.0 { TAU } else { s }
}

/// The parameter span of an entity: `(0, 1)` for a line, `(0, sweep)` for an arc, `(0, TAU)`
/// for a circle.
pub fn span(geom: &Geom) -> f64 {
    match *geom {
        Geom::Arc { center, from, to } => sweep(center, from, to),
        Geom::Circle { .. } => TAU,
        _ => 1.0,
    }
}

/// How much parameter one millimetre is along an entity.
pub fn per_mm(geom: &Geom) -> f64 {
    match *geom {
        Geom::Line { from, to } => 1.0 / dist(from, to),
        Geom::Arc { center, from, .. } => 1.0 / dist(center, from),
        Geom::Circle { radius, .. } => 1.0 / radius,
        Geom::Point { .. } | Geom::Ellipse { .. } | Geom::Spline { .. } | Geom::Text { .. } => 0.0,
    }
}

/// True if `p` lies within the drawn extent of `geom` (ends included, with tolerance).
pub fn within(geom: &Geom, p: P2, tolerance: f64) -> bool {
    let slack = tolerance * per_mm(geom);
    match *geom {
        Geom::Point { .. } | Geom::Ellipse { .. } | Geom::Spline { .. } | Geom::Text { .. } => {
            false
        }
        Geom::Line { .. } => (-slack..=1.0 + slack).contains(&param(geom, p)),
        Geom::Arc { .. } => {
            let u = param(geom, p);
            u <= span(geom) + slack || u >= TAU - slack
        }
        Geom::Circle { .. } => true,
    }
}

/// The ends of a line, arc or open spline.
pub fn ends(geom: &Geom) -> Vec<(Which, P2)> {
    if let Some([a, b]) = geom.trimmed_ends() {
        return vec![(Which::Start, a), (Which::End, b)];
    }
    match *geom {
        Geom::Spline {
            ref points,
            closed: false,
            ..
        } => match (points.first(), points.last()) {
            (Some(a), Some(b)) => vec![(Which::Start, *a), (Which::End, *b)],
            _ => Vec::new(),
        },
        Geom::Line { from, to } | Geom::Arc { from, to, .. } => {
            vec![(Which::Start, from), (Which::End, to)]
        }
        _ => Vec::new(),
    }
}
