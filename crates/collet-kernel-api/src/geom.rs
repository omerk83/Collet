//! Small neutral geometry types and the vector arithmetic the crate needs.

/// A point in space, millimetres.
pub type P3 = [f64; 3];
/// A direction or displacement in space.
pub type V3 = [f64; 3];
/// A point in a sketch plane, millimetres.
pub type P2 = [f64; 2];

/// `a + b`.
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a - b`.
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a * s`.
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// The dot product.
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The cross product.
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The length of `a`.
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// `a` scaled to length 1, or `None` if it is (nearly) zero.
pub fn unit(a: V3) -> Option<V3> {
    let n = norm(a);
    (n > 1e-12 && n.is_finite()).then(|| scale(a, 1.0 / n))
}

/// A plane with a coordinate system: sketches live in one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// The point that sketch coordinates `(0, 0)` map to.
    pub origin: P3,
    /// The sketch X direction, unit length.
    pub x: V3,
    /// The normal, unit length, perpendicular to `x`. Sketch Y is `normal × x`.
    pub normal: V3,
}

impl Plane {
    /// The XY plane of the part: X along X, normal along Z.
    pub const XY: Plane = Plane {
        origin: [0.0; 3],
        x: [1.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };

    /// A plane through `origin`. `x` and `normal` are normalised, and `x` is made perpendicular
    /// to the normal. `None` if either is zero or they are parallel.
    pub fn new(origin: P3, x: V3, normal: V3) -> Option<Plane> {
        let normal = unit(normal)?;
        let x = unit(sub(x, scale(normal, dot(x, normal))))?;
        Some(Plane { origin, x, normal })
    }

    /// The plane of a flat face with outward `normal` through `point`, as a sketch on it
    /// lies: `(0, 0)` is the part's origin projected onto the face (it stays put when the
    /// outline changes), X is horizontal (perpendicular to the part's Z) unless the face is.
    pub fn facing(point: P3, normal: V3) -> Option<Plane> {
        let normal = unit(normal)?;
        let origin = scale(normal, dot(point, normal));
        let x = unit(cross([0.0, 0.0, 1.0], normal)).unwrap_or([1.0, 0.0, 0.0]);
        Plane::new(origin, x, normal)
    }

    /// The sketch Y direction.
    pub fn y(&self) -> V3 {
        cross(self.normal, self.x)
    }

    /// The point in space of sketch point `p`, lifted `height` along the normal.
    pub fn point(&self, p: P2, height: f64) -> P3 {
        add(
            add(self.origin, add(scale(self.x, p[0]), scale(self.y(), p[1]))),
            scale(self.normal, height),
        )
    }
}

/// A line with a direction: an axis of revolution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    /// A point on the axis.
    pub origin: P3,
    /// The direction, unit length.
    pub dir: V3,
}

/// A rigid motion or a mirror: `p -> rotation * p + translation`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// The rotation matrix, by rows. It must be orthonormal; determinant +1 is a motion,
    /// -1 a mirror (see [`Transform::mirror`]).
    pub rotation: [[f64; 3]; 3],
    /// The translation.
    pub translation: V3,
}

impl Transform {
    /// The motion that changes nothing.
    pub const IDENTITY: Transform = Transform {
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [0.0; 3],
    };

    /// A translation.
    pub fn translation(by: V3) -> Transform {
        Transform {
            translation: by,
            ..Transform::IDENTITY
        }
    }

    /// A rotation by `angle` radians about `axis` (right-handed).
    pub fn rotation(axis: &Axis, angle: f64) -> Option<Transform> {
        let [x, y, z] = unit(axis.dir)?;
        let (s, c) = angle.sin_cos();
        let t = 1.0 - c;
        let rotation = [
            [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
            [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
            [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
        ];
        // Rotate about a point: p -> R (p - o) + o.
        let moved = Transform {
            rotation,
            translation: [0.0; 3],
        }
        .direction(axis.origin);
        Some(Transform {
            rotation,
            translation: sub(axis.origin, moved),
        })
    }

    /// The mirror image in the plane through `origin` with normal `normal`:
    /// `p -> p - 2 ((p - origin) . n) n`. `None` if the normal has no length.
    pub fn mirror(origin: P3, normal: V3) -> Option<Transform> {
        let n = unit(normal)?;
        let mut rotation = [[0.0; 3]; 3];
        for (i, row) in rotation.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = if i == j { 1.0 } else { 0.0 } - 2.0 * n[i] * n[j];
            }
        }
        let d = 2.0 * dot(origin, n);
        Some(Transform {
            rotation,
            translation: [d * n[0], d * n[1], d * n[2]],
        })
    }

    /// The motion that undoes this one.
    pub fn inverse(&self) -> Transform {
        let r = self.rotation;
        let back = [0, 1, 2].map(|i| [r[0][i], r[1][i], r[2][i]]);
        let t = self.translation;
        let moved = back.map(|row| dot(row, t));
        Transform {
            rotation: back,
            translation: [-moved[0], -moved[1], -moved[2]],
        }
    }

    /// True if the rotation part is orthonormal with determinant -1 (a mirror), within `1e-9`.
    pub fn is_mirror(&self) -> bool {
        self.orthonormal() && (self.determinant() + 1.0).abs() < 1e-9
    }

    fn orthonormal(&self) -> bool {
        let r = self.rotation;
        (0..3).all(|i| {
            (0..3).all(|j| (dot(r[i], r[j]) - if i == j { 1.0 } else { 0.0 }).abs() < 1e-9)
        })
    }

    fn determinant(&self) -> f64 {
        let r = self.rotation;
        dot(r[0], cross(r[1], r[2]))
    }

    /// True if the rotation part is a proper rotation, within `1e-9`.
    pub fn is_rigid(&self) -> bool {
        self.orthonormal() && (self.determinant() - 1.0).abs() < 1e-9
    }

    /// Where the motion takes point `p`.
    pub fn point(&self, p: P3) -> P3 {
        add(self.direction(p), self.translation)
    }

    /// Where the motion takes direction `v` (no translation).
    pub fn direction(&self, v: V3) -> V3 {
        [
            dot(self.rotation[0], v),
            dot(self.rotation[1], v),
            dot(self.rotation[2], v),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_coordinates() {
        let plane = Plane::new([1.0, 2.0, 3.0], [2.0, 0.0, 5.0], [0.0, 0.0, 4.0]).expect("a plane");
        assert_eq!(plane.x, [1.0, 0.0, 0.0]);
        assert_eq!(plane.y(), [0.0, 1.0, 0.0]);
        assert_eq!(plane.point([10.0, 20.0], 5.0), [11.0, 22.0, 8.0]);
        assert!(Plane::new([0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]).is_none());
    }

    #[test]
    fn rotation_about_an_offset_axis() {
        let axis = Axis {
            origin: [1.0, 0.0, 0.0],
            dir: [0.0, 0.0, 2.0],
        };
        let quarter = Transform::rotation(&axis, std::f64::consts::FRAC_PI_2).expect("a rotation");
        assert!(quarter.is_rigid());
        let p = quarter.point([2.0, 0.0, 7.0]);
        assert!(norm(sub(p, [1.0, 1.0, 7.0])) < 1e-12, "{p:?}");
        let mut skew = Transform::IDENTITY;
        skew.rotation[0][1] = 0.5;
        assert!(!skew.is_rigid());
    }

    #[test]
    fn mirror_in_an_oblique_plane() {
        let m = Transform::mirror([10.0, 0.0, 0.0], [1.0, 1.0, 0.0]).expect("a mirror");
        assert!(m.is_mirror());
        assert!(!m.is_rigid());
        // A point on the plane stays; a point off it goes to the other side, as far.
        assert!(norm(sub(m.point([10.0, 0.0, 3.0]), [10.0, 0.0, 3.0])) < 1e-12);
        assert!(norm(sub(m.point([11.0, 1.0, 0.0]), [9.0, -1.0, 0.0])) < 1e-12);
        assert!(Transform::mirror([0.0; 3], [0.0; 3]).is_none());
    }
}

/// One piece of a 3D path: a straight line or a circular arc, from where the last piece ended
/// (the first from the path's start).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSegment {
    /// A straight line to `to`.
    Line {
        /// The end point.
        to: P3,
    },
    /// The circular arc through `via` ending at `to`.
    Arc {
        /// A point on the arc between its ends.
        via: P3,
        /// The end point.
        to: P3,
    },
}

/// A helix about an axis: how far it climbs and how often it goes round.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Helix {
    /// The climb along the axis in one turn (millimetres).
    pub pitch: f64,
    /// How many turns, whole or not.
    pub turns: f64,
    /// Left-handed about the axis (the usual is right-handed).
    pub left: bool,
}

/// How a sweep turns or grows the profile on its way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SweepOptions {
    /// How far the profile turns about the path, end to end (radians, right-handed about
    /// the direction of travel).
    pub twist: f64,
    /// A guide curve: the profile grows and shrinks in proportion to its distance from the
    /// path. Its direction does not matter.
    pub guide: Option<SweepPath>,
}

/// A connected 3D path of lines and arcs, in world coordinates. A sweep's path starts in the
/// profile's plane.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepPath {
    /// Where it starts.
    pub from: P3,
    /// Its pieces, in order.
    pub segments: Vec<PathSegment>,
}

impl SweepPath {
    /// A path drawn in a plane: `curves` in sketch coordinates of `plane`, in order, each
    /// starting where the last ended. `None` for a path with a full circle (it has no
    /// start), an arc through no points, or no curves.
    pub fn planar(curves: &[crate::profile::Curve2], plane: &Plane) -> Option<SweepPath> {
        use crate::profile::Curve2;
        let world = |p: P2| -> P3 {
            let y = [
                plane.normal[1] * plane.x[2] - plane.normal[2] * plane.x[1],
                plane.normal[2] * plane.x[0] - plane.normal[0] * plane.x[2],
                plane.normal[0] * plane.x[1] - plane.normal[1] * plane.x[0],
            ];
            [
                plane.origin[0] + plane.x[0] * p[0] + y[0] * p[1],
                plane.origin[1] + plane.x[1] * p[0] + y[1] * p[1],
                plane.origin[2] + plane.x[2] * p[0] + y[2] * p[1],
            ]
        };
        let mut segments = Vec::with_capacity(curves.len());
        for curve in curves {
            match *curve {
                Curve2::Line { to, .. } => segments.push(PathSegment::Line { to: world(to) }),
                Curve2::Arc {
                    from,
                    to,
                    center,
                    ccw,
                } => {
                    let r = ((from[0] - center[0]).powi(2) + (from[1] - center[1]).powi(2)).sqrt();
                    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
                    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                    let mut sweep = a1 - a0;
                    if ccw && sweep <= 0.0 {
                        sweep += std::f64::consts::TAU;
                    }
                    if !ccw && sweep >= 0.0 {
                        sweep -= std::f64::consts::TAU;
                    }
                    let mid = a0 + sweep / 2.0;
                    let via = [center[0] + r * mid.cos(), center[1] + r * mid.sin()];
                    segments.push(PathSegment::Arc {
                        via: world(via),
                        to: world(to),
                    });
                }
                Curve2::Circle { .. } | Curve2::Ellipse { .. } | Curve2::Spline { .. } => {
                    return None;
                }
            }
        }
        let from = match curves.first()? {
            Curve2::Line { from, .. } | Curve2::Arc { from, .. } => world(*from),
            Curve2::Circle { .. } | Curve2::Ellipse { .. } | Curve2::Spline { .. } => return None,
        };
        Some(SweepPath { from, segments })
    }
}
