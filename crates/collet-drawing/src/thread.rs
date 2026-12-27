//! The ASME Y14.6 simplified representation of a screw thread.
//!
//! Seen from the side, the root of an external thread (the crest of an internal one) is a
//! dashed line each side of the axis, and a thread that stops short has a line across its end.
//! Seen along the axis it is a dashed circle. In other directions nothing is added.

use std::f64::consts::TAU;

use collet_kernel_api::geom::{P3, V3, add, cross, dot, norm, scale, sub, unit};
use collet_kernel_api::{FaceId, FlatCurve, LineSource, Projection};

use crate::draw::{Options, Style};
use crate::lines::ViewLines;

/// A thread on a round face of one body, in the body's own coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Thread {
    /// Which of the view's bodies.
    pub part: usize,
    /// The threaded face.
    pub face: FaceId,
    /// Where the thread starts, on the axis.
    pub start: P3,
    /// Where it ends, on the axis.
    pub end: P3,
    /// The radius of the face: the major one of a shaft, the minor one of a hole.
    pub radius: f64,
    /// The radius the symbol is drawn at: the other one.
    pub symbol: f64,
    /// True in a hole.
    pub inside: bool,
    /// True if the face goes on past the thread's end.
    pub stops: bool,
}

/// Whether any line of the thread's face is seen: an outline of it, or one of its edges.
fn seen(projection: &Projection, part: &ViewLines<'_>, thread: &Thread) -> bool {
    let edges = part.topology.edges_of(thread.face);
    projection.curves.iter().any(|c| {
        c.part == thread.part
            && c.visible
            && match c.source {
                LineSource::Outline(f) => f == thread.face,
                LineSource::Edge(e) => edges.contains(&e),
            }
    })
}

/// The lines the symbols add to a view.
pub(crate) fn symbols(
    projection: &Projection,
    parts: &[ViewLines<'_>],
    threads: &[Thread],
    options: Options,
) -> Vec<(Style, FlatCurve)> {
    let mut out = Vec::new();
    for thread in threads {
        let Some(part) = parts.get(thread.part) else {
            continue;
        };
        let toward = part.own_view().toward;
        let Some(axis) = unit(sub(thread.end, thread.start)) else {
            continue;
        };
        let along = dot(axis, toward);
        let visible = seen(projection, part, thread);
        if !visible && !options.hidden {
            continue;
        }
        if along.abs() > 1.0 - 1e-9 {
            out.push((
                Style::Hidden,
                FlatCurve::Arc {
                    center: part.at(thread.start),
                    radius: thread.symbol,
                    start: 0.0,
                    sweep: TAU,
                },
            ));
        } else if along.abs() < 1e-9 {
            // The inside of a hole seen from the side is hidden.
            if thread.inside && !options.hidden {
                continue;
            }
            let across = cross(axis, toward);
            let across = scale(across, 1.0 / norm(across));
            let line = |from: V3, to: V3| FlatCurve::Line {
                from: part.at(from),
                to: part.at(to),
            };
            // Dashed even where nothing is in front: that is the symbol.
            for side in [-thread.symbol, thread.symbol] {
                let off = scale(across, side);
                out.push((
                    Style::Hidden,
                    line(add(thread.start, off), add(thread.end, off)),
                ));
            }
            if thread.stops {
                let wide = thread.radius.max(thread.symbol);
                let style = if thread.inside || !visible {
                    Style::Hidden
                } else {
                    Style::Visible
                };
                let off = scale(across, wide);
                out.push((
                    style,
                    line(add(thread.end, scale(off, -1.0)), add(thread.end, off)),
                ));
            }
        }
    }
    out
}
