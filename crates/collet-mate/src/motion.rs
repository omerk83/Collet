//! Outlines of lines and arcs, which a path follower stays on and a cam follower rides on.

use collet_kernel_api::geom::{P3, V3, add, cross, dot, norm, scale, sub, unit};

/// The most edges one path or cam outline may have.
pub const MAX_PIECES: usize = 16;

/// One edge of an outline, in its body's coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Piece {
    /// A straight edge.
    Line {
        /// One end.
        from: P3,
        /// The other.
        to: P3,
    },
    /// A circular edge, run counterclockwise about `axis` from `from` by `sweep` radians.
    Arc {
        /// Its centre.
        center: P3,
        /// Its axis, unit length.
        axis: V3,
        /// Where it starts.
        from: P3,
        /// How far it goes, up to a full turn.
        sweep: f64,
    },
}

/// `v` turned by `angle` about the unit vector `axis`.
pub(crate) fn turned(v: V3, axis: V3, angle: f64) -> V3 {
    let (s, c) = angle.sin_cos();
    add(
        add(scale(v, c), scale(cross(axis, v), s)),
        scale(axis, dot(axis, v) * (1.0 - c)),
    )
}

impl Piece {
    /// Its two ends, in the direction it runs.
    pub(crate) fn ends(&self) -> [P3; 2] {
        match *self {
            Piece::Line { from, to } => [from, to],
            Piece::Arc {
                center,
                axis,
                from,
                sweep,
            } => [from, add(center, turned(sub(from, center), axis, sweep))],
        }
    }

    /// The same edge run the other way.
    fn reversed(&self) -> Piece {
        let [start, end] = self.ends();
        match *self {
            Piece::Line { .. } => Piece::Line {
                from: end,
                to: start,
            },
            Piece::Arc {
                center,
                axis,
                sweep,
                ..
            } => Piece::Arc {
                center,
                axis: scale(axis, -1.0),
                from: end,
                sweep,
            },
        }
    }

    fn closed(&self) -> bool {
        matches!(self, Piece::Arc { sweep, .. } if *sweep > std::f64::consts::TAU - 1e-6)
    }
}

/// An outline: the pieces end to end.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Outline {
    pub pieces: [Option<Piece>; MAX_PIECES],
    /// The normal of the plane it lies in.
    pub normal: V3,
    /// True if it comes back to where it started.
    pub closed: bool,
}

/// Puts the pieces end to end, starting with the first. `tolerance` is how far apart two
/// ends may be and still meet.
pub(crate) fn outline(
    pieces: &[Option<Piece>; MAX_PIECES],
    tolerance: f64,
) -> Result<Outline, String> {
    let mut left: Vec<Piece> = pieces.iter().flatten().copied().collect();
    if left.is_empty() {
        return Err("no edges to follow".to_owned());
    }
    let meets = |a: P3, b: P3| norm(sub(a, b)) <= tolerance;
    let mut chain = vec![left.remove(0)];
    while !left.is_empty() {
        let head = chain[0].ends()[0];
        let tail = chain[chain.len() - 1].ends()[1];
        let found = left.iter().enumerate().find_map(|(i, p)| {
            let [start, end] = p.ends();
            if meets(start, tail) {
                Some((i, *p, false))
            } else if meets(end, tail) {
                Some((i, p.reversed(), false))
            } else if meets(end, head) {
                Some((i, *p, true))
            } else if meets(start, head) {
                Some((i, p.reversed(), true))
            } else {
                None
            }
        });
        let Some((i, piece, first)) = found else {
            return Err("the edges do not join end to end".to_owned());
        };
        left.remove(i);
        if first {
            chain.insert(0, piece);
        } else {
            chain.push(piece);
        }
    }
    let closed = (chain.len() == 1 && chain[0].closed())
        || (chain.len() > 1 && meets(chain[0].ends()[0], chain[chain.len() - 1].ends()[1]));
    // The plane: an arc's axis, or two edges that are not in line.
    let along: Vec<V3> = chain
        .iter()
        .map(|p| sub(p.ends()[1], p.ends()[0]))
        .collect();
    let normal = chain
        .iter()
        .find_map(|p| match p {
            Piece::Arc { axis, .. } => unit(*axis),
            Piece::Line { .. } => None,
        })
        .or_else(|| {
            along
                .windows(2)
                .find_map(|w| unit(cross(w[0], w[1])).filter(|_| norm(cross(w[0], w[1])) > 1e-9))
        });
    let normal = match normal {
        Some(n) => n,
        // One straight line: any plane through it will do.
        None => {
            let d = unit(along[0]).ok_or("an edge of no length")?;
            let helper = if d[0].abs() < 0.6 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            unit(cross(d, helper)).ok_or("an edge of no length")?
        }
    };
    let origin = chain[0].ends()[0];
    let flat = chain
        .iter()
        .flat_map(Piece::ends)
        .all(|p| dot(sub(p, origin), normal).abs() <= tolerance);
    if !flat {
        return Err("the edges must lie in one plane".to_owned());
    }
    let mut out = [None; MAX_PIECES];
    for (slot, piece) in out.iter_mut().zip(chain) {
        *slot = Some(piece);
    }
    Ok(Outline {
        pieces: out,
        normal,
        closed,
    })
}

/// Where `p` is against one piece of an outline with plane normal `normal`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Against {
    /// Distance in the plane, signed by the side of the direction of travel.
    pub signed: f64,
    /// `Some` if the nearest point of the piece is one of its ends: which end, and the
    /// direction of travel there.
    pub end: Option<(P3, V3)>,
}

/// The nearest point of `piece` to `p`, both projected on the outline's plane.
pub(crate) fn against(piece: &Piece, normal: V3, p: P3) -> Against {
    let flat = |v: V3| sub(v, scale(normal, dot(v, normal)));
    let [start, end] = piece.ends();
    match *piece {
        Piece::Line { .. } => {
            let d = sub(end, start);
            let t = unit(d).unwrap_or([1.0, 0.0, 0.0]);
            let along = dot(sub(p, start), t);
            let side = dot(sub(p, start), cross(normal, t));
            if along < 0.0 || along > norm(d) {
                let corner = if along < 0.0 { start } else { end };
                Against {
                    signed: norm(flat(sub(p, corner))).copysign(side),
                    end: Some((corner, t)),
                }
            } else {
                Against {
                    signed: side,
                    end: None,
                }
            }
        }
        Piece::Arc {
            center,
            axis,
            from,
            sweep,
        } => {
            // +1 if the arc runs counterclockwise about the outline's normal.
            let sense = dot(axis, normal).signum();
            let arm = flat(sub(p, center));
            let radius = norm(sub(from, center));
            let start_arm = sub(from, center);
            let mut angle = dot(cross(start_arm, arm), axis).atan2(dot(start_arm, arm));
            if angle < 0.0 {
                angle += std::f64::consts::TAU;
            }
            let side = sense * (radius - norm(arm));
            if angle > sweep + 1e-9 {
                // Past an end: the nearer one.
                let corner = if norm(flat(sub(p, start))) <= norm(flat(sub(p, end))) {
                    start
                } else {
                    end
                };
                let t = unit(cross(axis, sub(corner, center))).unwrap_or([1.0, 0.0, 0.0]);
                Against {
                    signed: norm(flat(sub(p, corner))).copysign(side),
                    end: Some((corner, t)),
                }
            } else {
                Against {
                    signed: side,
                    end: None,
                }
            }
        }
    }
}

/// The index of the piece nearest to `p`.
pub(crate) fn nearest_piece(outline: &Outline, p: P3) -> usize {
    let mut best = (0, f64::INFINITY);
    for (i, piece) in outline.pieces.iter().enumerate() {
        let Some(piece) = piece else { break };
        let distance = against(piece, outline.normal, p).signed.abs();
        // The earlier of two as near.
        if distance < best.1 - 1e-12 {
            best = (i, distance);
        }
    }
    best.0
}
