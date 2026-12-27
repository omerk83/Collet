//! The assembly mate solver (ADR-0047): places rigid bodies so that their mates hold, counts
//! the freedom left and says which mates repeat or contradict each other.
//!
//! The solver knows nothing about documents, kernels or names. A [`Problem`] is bodies with a
//! start pose and mates between shapes given in each body's own coordinates; [`solve`] returns
//! poses and a diagnosis, [`drag`] moves a point of a body within the freedom left.
//!
//! The result depends only on the problem: the order of the mates matters (the later of two
//! repeating mates is the redundant one), nothing random does, and a problem that is already
//! met comes back with every pose unchanged.
//!
//! # Signs
//!
//! - [`Alignment`] says how the two directions of a mate point: a plane's direction is its
//!   outward normal, a line's, circle's or cylinder's is its axis. For two planes that touch,
//!   [`Alignment::Anti`] is the usual one (the bodies are on opposite sides).
//! - A [`Kind::Distance`] to a plane is signed: positive is the side the plane's normal points
//!   to (the first plane's when both are planes). Other distances use the size of the value.
//! - A [`Kind::Tangent`] is [`Alignment::Anti`] when the two are outside each other and
//!   [`Alignment::Aligned`] when one is inside.
//!
//! [`Problem::nearest`] picks the signs that move the bodies least.

// 3x3 rotations and Jacobian blocks read best by index.
#![allow(clippy::needless_range_loop)]

mod coupled;
mod equations;
mod motion;
mod nearest;
mod solver;

use collet_kernel_api::geom::{P3, Transform, V3};

pub use motion::{MAX_PIECES, Piece};
pub use solver::{drag, solve, solve_from};

/// A shape in a body's own coordinates. Directions need not be unit length.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A vertex or point.
    Point {
        /// Where.
        p: P3,
    },
    /// A straight edge or reference axis.
    Line {
        /// A point on it.
        p: P3,
        /// Its direction.
        dir: V3,
    },
    /// A planar face or reference plane.
    Plane {
        /// A point on it.
        p: P3,
        /// Its normal, out of the material.
        normal: V3,
    },
    /// A circular edge. In a coincident or distance mate with a plane it is the plane it lies
    /// in, otherwise its axis.
    Circle {
        /// Its centre.
        center: P3,
        /// Its axis.
        axis: V3,
        /// Its radius.
        radius: f64,
    },
    /// A cylindrical face.
    Cylinder {
        /// A point on the axis.
        p: P3,
        /// The axis direction.
        dir: V3,
        /// The radius.
        radius: f64,
    },
    /// A spherical face.
    Sphere {
        /// Its centre.
        center: P3,
        /// Its radius.
        radius: f64,
    },
}

/// One side of a mate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Element {
    /// The index of the body in [`Problem::bodies`].
    pub body: usize,
    /// The shape, in that body's coordinates.
    pub shape: Shape,
}

/// What a mate asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// The two lie on each other.
    Coincident,
    /// Their directions are parallel.
    Parallel,
    /// Their directions are at right angles.
    Perpendicular,
    /// They touch.
    Tangent,
    /// They share an axis, or a point lies on an axis.
    Concentric,
    /// They are this far apart (mm). Lines and planes stay parallel.
    Distance(f64),
    /// Their directions enclose this angle, 0 to pi radians. Between a line and a plane it is
    /// the angle from the plane, 0 to pi/2.
    Angle(f64),
    /// The second body keeps this pose in the first body's coordinates. The shapes are not used.
    Lock(Transform),
    /// A distance anywhere from `min` to `max` mm, signed as [`Kind::Distance`] is.
    DistanceRange {
        /// The smallest allowed.
        min: f64,
        /// The largest allowed.
        max: f64,
    },
    /// An angle anywhere from `min` to `max` radians, measured as [`Kind::Angle`] is between
    /// two planes or two axes.
    AngleRange {
        /// The smallest allowed, 0 or more.
        min: f64,
        /// The largest allowed, pi or less.
        max: f64,
    },
    /// Centres a tab in a groove. The mate's `a` and `a2` are the two walls of the groove, on
    /// one body; `b` (and `b2`) is the tab on the other: two faces, or one cylinder or axis.
    Width {
        /// The other wall of the groove.
        a2: Shape,
        /// The other face of the tab; `None` if `b` is a cylinder or axis.
        b2: Option<Shape>,
    },
    /// `b` is the mirror image of `a` in a plane: two points, two axes or two planes.
    Symmetric {
        /// The plane of symmetry, on any body.
        plane: Element,
    },
    /// A concentric pair (`a`, `b`) with two faces in contact, and optionally end stops.
    Hinge {
        /// A flat face of `a`'s body, at right angles to its axis.
        face_a: Shape,
        /// A flat face of `b`'s body, held in the same plane.
        face_b: Shape,
        /// How far it may swing.
        swing: Option<Swing>,
    },
    /// A pin (`a`) in a slot: `b` is the axis of one rounded end of the slot.
    Slot {
        /// The other end of the slot, on `b`'s body.
        end: Shape,
        /// Where the pin is, 0 at `b` and 1 at `end`; `None` anywhere between.
        at: Option<f64>,
    },
    /// The second axis turns `ratio` times for each turn of the first, the opposite way like
    /// two meshing gears, or the same way if [`Alignment::Anti`].
    Gear {
        /// Turns of `b` for one turn of `a`.
        ratio: f64,
    },
    /// The rack edge `b` rolls on the pinion of pitch diameter `diameter` about the axis `a`;
    /// the other way if [`Alignment::Anti`].
    RackPinion {
        /// Pitch diameter of the pinion, mm.
        diameter: f64,
    },
    /// `a` and `b` share an axis, and `b` advances `lead` mm along it for each turn against
    /// `a`: a right-hand thread, or left-hand if [`Alignment::Anti`].
    Screw {
        /// Travel for one turn, mm.
        lead: f64,
    },
    /// The point of `a` stays on the chain of edges, which starts with `pieces[0]`.
    Path {
        /// The edges in `b`'s body coordinates, in any order, `None` after the last.
        pieces: [Option<Piece>; MAX_PIECES],
    },
    /// The follower `a` (a point, ball or roller) rides on the closed outline of the edges.
    Cam {
        /// The edges in `b`'s body coordinates, in any order, `None` after the last.
        pieces: [Option<Piece>; MAX_PIECES],
    },
}

/// The limits of a hinge: the angle from the normal of one face to the normal of another,
/// about the hinge's axis (the direction of `a`), in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swing {
    /// The face on `a`'s body the angle is counted from.
    pub from: Shape,
    /// The face on `b`'s body it is counted to.
    pub to: Shape,
    /// The smallest allowed.
    pub min: f64,
    /// The largest allowed.
    pub max: f64,
}

impl Mate {
    /// Every shape the mate uses, with the body it is on.
    pub fn elements(&self) -> Vec<Element> {
        let on = |body, shape| Element { body, shape };
        let mut out = vec![self.a, self.b];
        match self.kind {
            Kind::Width { a2, b2 } => {
                out.push(on(self.a.body, a2));
                out.extend(b2.map(|s| on(self.b.body, s)));
            }
            Kind::Symmetric { plane } => out.push(plane),
            Kind::Hinge {
                face_a,
                face_b,
                swing,
            } => {
                out.extend([on(self.a.body, face_a), on(self.b.body, face_b)]);
                if let Some(s) = swing {
                    out.extend([on(self.a.body, s.from), on(self.b.body, s.to)]);
                }
            }
            Kind::Slot { end, .. } => out.push(on(self.b.body, end)),
            _ => {}
        }
        out
    }

    /// The bodies the mate touches: `a`'s, `b`'s and, for symmetry, the plane's (else `a`'s
    /// again).
    pub(crate) fn bodies(&self) -> [usize; 3] {
        let third = match self.kind {
            Kind::Symmetric { plane } => plane.body,
            _ => self.a.body,
        };
        [self.a.body, self.b.body, third]
    }
}

impl Kind {
    /// True if the mate ties how two things move, measured from the poses before the solve.
    pub(crate) fn couples(self) -> bool {
        matches!(
            self,
            Kind::Gear { .. } | Kind::RackPinion { .. } | Kind::Screw { .. }
        )
    }
}

/// Which way the two directions of a mate point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    /// The same way.
    Aligned,
    /// Opposite ways.
    Anti,
}

impl Alignment {
    pub(crate) fn sign(self) -> f64 {
        match self {
            Alignment::Aligned => 1.0,
            Alignment::Anti => -1.0,
        }
    }
}

/// One mate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mate {
    /// What it asks for.
    pub kind: Kind,
    /// The first side.
    pub a: Element,
    /// The second side.
    pub b: Element,
    /// How the directions point, where the kind has a choice.
    pub alignment: Alignment,
}

/// A rigid body: a component, or a rigid sub-assembly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Body coordinates to assembly coordinates, at the start. Must be a rigid motion.
    pub pose: Transform,
    /// A fixed body never moves.
    pub fixed: bool,
}

/// What to solve.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Problem {
    /// The bodies.
    pub bodies: Vec<Body>,
    /// The mates, in the order the assembly lists them.
    pub mates: Vec<Mate>,
}

/// What became of one mate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MateStatus {
    /// It holds.
    Satisfied,
    /// It holds, and adds nothing to the mates before it.
    Redundant,
    /// It cannot hold. It was left out, so that the others stay satisfied.
    Conflicting {
        /// Earlier mates without any one of which this one could hold. Empty if it cannot
        /// hold whatever they are.
        with: Vec<usize>,
    },
    /// The kind cannot join these shapes. It was left out.
    Unsupported(String),
}

/// How free a body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyState {
    /// Fixed by the user.
    Fixed,
    /// The mates leave it no freedom.
    Full,
    /// It can still move.
    Under,
    /// A conflicting mate touches it.
    Over,
}

/// The result of a solve.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    /// The pose of every body. Unmoved bodies have their start pose, bit for bit.
    pub poses: Vec<Transform>,
    /// Whether each body moved.
    pub moved: Vec<bool>,
    /// The degrees of freedom left, over all free bodies.
    pub dof: usize,
    /// How free each body is.
    pub bodies: Vec<BodyState>,
    /// What became of each mate.
    pub mates: Vec<MateStatus>,
}

impl Solution {
    /// True if every mate holds.
    pub fn solved(&self) -> bool {
        self.mates
            .iter()
            .all(|m| matches!(m, MateStatus::Satisfied | MateStatus::Redundant))
    }
}
