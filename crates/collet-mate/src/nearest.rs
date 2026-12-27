//! The signs of a new mate, read from where the bodies are.

use collet_kernel_api::geom::{P3, Transform, V3, cross, dot, norm, sub};

use crate::{Alignment, Element, Kind, Mate, Problem, Shape, Swing};

/// The point and direction of a shape in assembly coordinates.
fn world(problem: &Problem, e: &Element) -> (P3, Option<V3>) {
    let pose = &problem.bodies[e.body].pose;
    let (p, d) = match e.shape {
        Shape::Point { p } => (p, None),
        Shape::Sphere { center, .. } => (center, None),
        Shape::Line { p, dir } | Shape::Cylinder { p, dir, .. } => (p, Some(dir)),
        Shape::Plane { p, normal } => (p, Some(normal)),
        Shape::Circle { center, axis, .. } => (center, Some(axis)),
    };
    (pose.point(p), d.map(|d| pose.direction(d)))
}

fn radius(shape: &Shape) -> f64 {
    match shape {
        Shape::Cylinder { radius, .. } | Shape::Sphere { radius, .. } => *radius,
        _ => 0.0,
    }
}

/// `a` to the inverse of `a`'s pose: `b` in `a`'s coordinates.
fn relative(a: &Transform, b: &Transform) -> Transform {
    let t = a.rotation;
    let back = |v: V3| [0, 1, 2].map(|i| t[0][i] * v[0] + t[1][i] * v[1] + t[2][i] * v[2]);
    let mut rotation = [[0.0; 3]; 3];
    for j in 0..3 {
        let column = back([b.rotation[0][j], b.rotation[1][j], b.rotation[2][j]]);
        for i in 0..3 {
            rotation[i][j] = column[i];
        }
    }
    Transform {
        rotation,
        translation: back(sub(b.translation, a.translation)),
    }
}

impl Problem {
    /// `mate` with the alignment, the side of a distance or tangency and the offset of a lock
    /// that move the bodies least from where they are. The size of a value stays.
    ///
    /// `None` if the mate names a body that does not exist.
    pub fn nearest(&self, mate: &Mate) -> Option<Mate> {
        self.bodies.get(mate.a.body)?;
        self.bodies.get(mate.b.body)?;
        let mut out = *mate;
        let ((pa, da), (pb, db)) = (world(self, &mate.a), world(self, &mate.b));
        // A symmetric mate compares the second direction with the mirror image of the first.
        let da_seen = match mate.kind {
            Kind::Symmetric { plane } => {
                let (_, n) = world(self, &plane);
                da.zip(n).map(|(d, n)| {
                    let twice = 2.0 * dot(d, n) / dot(n, n).max(f64::MIN_POSITIVE);
                    [0, 1, 2].map(|k| d[k] - n[k] * twice)
                })
            }
            _ => da,
        };
        if let (Some(da), Some(db)) = (da_seen, db) {
            out.alignment = if dot(da, db) < 0.0 {
                Alignment::Anti
            } else {
                Alignment::Aligned
            };
        }
        // How far the other element is along the plane's normal, if one side is a plane.
        let height = match (mate.a.shape, mate.b.shape) {
            (Shape::Plane { .. }, _) => da.map(|n| dot(n, sub(pb, pa))),
            (_, Shape::Plane { .. }) => db.map(|n| dot(n, sub(pa, pb))),
            _ => None,
        };
        if matches!(
            mate.kind,
            Kind::Gear { .. } | Kind::RackPinion { .. } | Kind::Screw { .. }
        ) {
            // Here the alignment is the sense of the motion, not of the directions.
            out.alignment = Alignment::Aligned;
        }
        match mate.kind {
            Kind::Distance(value) => {
                if let Some(height) = height {
                    out.kind = Kind::Distance(value.abs().copysign(height));
                }
            }
            Kind::DistanceRange { min, max } => {
                if height.is_some_and(|h| h < 0.0) && min >= 0.0 {
                    out.kind = Kind::DistanceRange {
                        min: -max,
                        max: -min,
                    };
                }
            }
            Kind::Hinge {
                face_a,
                face_b,
                swing: Some(swing),
            } => {
                let on = |e: &Element, shape| Element { shape, ..*e };
                let (_, from) = world(self, &on(&mate.a, swing.from));
                let (_, to) = world(self, &on(&mate.b, swing.to));
                if let (Some(from), Some(to), Some(axis)) = (from, to, da) {
                    let angle = dot(cross(from, to), axis).atan2(dot(from, to) * norm(axis));
                    let within = |lo: f64, hi: f64| angle >= lo - 1e-9 && angle <= hi + 1e-9;
                    if !within(swing.min, swing.max) && within(-swing.max, -swing.min) {
                        out.kind = Kind::Hinge {
                            face_a,
                            face_b,
                            swing: Some(Swing {
                                min: -swing.max,
                                max: -swing.min,
                                ..swing
                            }),
                        };
                    }
                }
            }
            Kind::Tangent => {
                let inside = match height {
                    Some(height) => height < 0.0,
                    None => {
                        // Either side may be the cylinder.
                        let between = match da.or(db) {
                            Some(d) => {
                                let rel = sub(pb, pa);
                                let along = dot(rel, d) / dot(d, d).max(f64::MIN_POSITIVE);
                                norm(sub(rel, d.map(|x| x * along)))
                            }
                            None => norm(sub(pb, pa)),
                        };
                        between < radius(&mate.a.shape).max(radius(&mate.b.shape))
                    }
                };
                out.alignment = if inside {
                    Alignment::Aligned
                } else {
                    Alignment::Anti
                };
            }
            Kind::Lock(_) => {
                out.kind = Kind::Lock(relative(
                    &self.bodies[mate.a.body].pose,
                    &self.bodies[mate.b.body].pose,
                ));
            }
            _ => {}
        }
        Some(out)
    }
}
