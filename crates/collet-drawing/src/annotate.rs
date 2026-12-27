//! The lines, arrowheads and text of a dimension on a sheet (ASME Y14.5 style): text level
//! in a break of its line, extension lines clear of what they measure, leaders for round
//! things and hole notes.

use std::f64::consts::{PI, TAU};

use collet_kernel_api::geom::P2;

use crate::lines::Shape;
use crate::sheet::{Align, Item, Label, Pen};
use crate::text::Written;

/// Capital height of dimension text, millimetres on the sheet.
pub(crate) const HEIGHT: f64 = 3.5;
/// Arrowheads, three times as long as wide.
pub(crate) const ARROW: f64 = 3.5;
/// The gap between a feature and its extension line.
const GAP: f64 = 1.5;
/// How far an extension line runs past the dimension line.
const PAST: f64 = 2.0;
/// Clearance round text.
pub(crate) const CLEAR: f64 = 1.0;
/// The level end of a leader, next to its text.
pub(crate) const SHOULDER: f64 = 4.0;
/// From one line of a note to the next.
const PITCH: f64 = HEIGHT * 1.6;

/// A dimension to draw. Shapes and places are in sheet millimetres.
#[derive(Debug, Clone, Copy)]
pub struct Layout<'a> {
    /// What it measures, as the drawing names it.
    pub kind: &'a str,
    /// What it holds, on the sheet; empty if it cannot be read.
    pub shapes: &'a [Shape],
    /// What it says.
    pub written: &'a Written,
    /// Where its text is (the middle of the first line).
    pub at: P2,
    /// Its value on the sheet, for a diameter or radius seen from the side: the value in
    /// millimetres times the view's scale.
    pub length: f64,
}

/// What to draw for one dimension.
pub fn dimension_items(layout: &Layout<'_>) -> Vec<Item> {
    let mut out = Vec::new();
    let at = layout.at;
    match (layout.kind, layout.shapes) {
        ("angle", [a, b]) => angle(&mut out, layout, *a, *b),
        ("hole_callout" | "chamfer", [shape, ..]) => leader(&mut out, layout, *shape),
        ("diameter", [Shape::Circle { center, radius }]) => {
            across_circle(&mut out, layout, *center, *radius);
        }
        ("radius", [Shape::Circle { center, radius }]) => {
            radius_of(&mut out, layout, *center, *radius);
        }
        ("diameter" | "radius", [axis @ Shape::Line { .. }]) => side(&mut out, layout, *axis),
        ("diameter" | "radius", [Shape::Point(center)]) => {
            radius_of(&mut out, layout, *center, layout.length.abs() / 2.0);
        }
        ("length", [Shape::Line { from, to, .. }]) => {
            if let Some(u) = unit(sub(*to, *from)) {
                linear(&mut out, layout, [*from, *to], u);
            }
        }
        ("horizontal" | "vertical" | "distance", [a, b]) => {
            let u = match layout.kind {
                "horizontal" => Some([1.0, 0.0]),
                "vertical" => Some([0.0, 1.0]),
                _ => match (a, b) {
                    (Shape::Line { from, to, .. }, _) | (_, Shape::Line { from, to, .. }) => {
                        unit(sub(*to, *from)).map(normal)
                    }
                    _ => unit(sub(place(*b, at), place(*a, at))),
                },
            };
            if let Some(u) = u {
                linear(&mut out, layout, [place(*a, at), place(*b, at)], u);
            }
        }
        ("ordinate_x" | "ordinate_y", [zero, point]) => {
            ordinate(&mut out, layout, place(*zero, at), place(*point, at));
        }
        _ => {
            note(&mut out, layout.written, at, Align::Centre);
        }
    }
    out
}

pub(crate) fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn add(a: P2, b: P2, k: f64) -> P2 {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

pub(crate) fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn unit(v: P2) -> Option<P2> {
    let length = v[0].hypot(v[1]);
    (length > 1e-9).then(|| [v[0] / length, v[1] / length])
}

pub(crate) fn normal(u: P2) -> P2 {
    [-u[1], u[0]]
}

/// The point of a shape an extension line starts from, for a dimension placed at `at`: a
/// point, a centre, or the nearer end of a line.
fn place(shape: Shape, at: P2) -> P2 {
    match shape {
        Shape::Point(p) | Shape::Circle { center: p, .. } => p,
        Shape::Line { from, to, .. } => {
            let far = |p: P2| (p[0] - at[0]).hypot(p[1] - at[1]);
            if far(from) <= far(to) { from } else { to }
        }
        Shape::Curve => at,
    }
}

pub(crate) fn line(out: &mut Vec<Item>, from: P2, to: P2) {
    if (from[0] - to[0]).hypot(from[1] - to[1]) > 1e-9 {
        out.push(Item::Line {
            from,
            to,
            pen: Pen::Dimension,
        });
    }
}

/// An arrowhead with its point at `tip`, pointing along `toward`.
pub(crate) fn arrow(out: &mut Vec<Item>, tip: P2, toward: P2) {
    let back = add(tip, toward, -ARROW);
    let wide = normal(toward);
    out.push(Item::Fill {
        points: vec![
            tip,
            add(back, wide, ARROW / 6.0),
            add(back, wide, -ARROW / 6.0),
        ],
    });
}

/// The text, its first line centred on `at` or starting or ending there. Returns half the
/// width and height of what it covers.
pub(crate) fn note(out: &mut Vec<Item>, written: &Written, at: P2, align: Align) -> P2 {
    let mut widest: f64 = 0.0;
    let baseline = at[1] - HEIGHT / 2.0;
    let stack_width = written.stack.as_ref().map_or(0.0, |(upper, lower)| {
        let small = |t: &str| Label::new([0.0; 2], HEIGHT * 0.7, t).advance();
        small(upper).max(small(lower)) + CLEAR
    });
    for (i, text) in written.lines.iter().enumerate() {
        let main = Label::new([0.0; 2], HEIGHT, text.as_str()).advance();
        let full = main + if i == 0 { stack_width } else { 0.0 };
        widest = widest.max(full);
        let left = match align {
            Align::Left => at[0],
            Align::Centre => at[0] - full / 2.0,
            Align::Right => at[0] - full,
        };
        let y = baseline - PITCH * i as f64;
        if !text.is_empty() {
            out.push(Item::Text(Label::new([left, y], HEIGHT, text.as_str())));
        }
        if i == 0 {
            if let Some((upper, lower)) = &written.stack {
                let x = left + main + if text.is_empty() { 0.0 } else { CLEAR };
                let small = HEIGHT * 0.7;
                out.push(Item::Text(Label::new(
                    [x, y + HEIGHT * 0.55],
                    small,
                    upper.as_str(),
                )));
                out.push(Item::Text(Label::new(
                    [x, y - HEIGHT * 0.3],
                    small,
                    lower.as_str(),
                )));
            }
            if written.boxed {
                let frame = Label::new([left, y], HEIGHT, text.as_str()).corners(CLEAR);
                for k in 0..4 {
                    line(out, frame[k], frame[(k + 1) % 4]);
                }
            }
        }
    }
    [widest / 2.0 + CLEAR, HEIGHT / 2.0 + CLEAR]
}

/// A dimension line along `u` through the text, between the extension lines of two points.
fn linear(out: &mut Vec<Item>, layout: &Layout<'_>, points: [P2; 2], u: P2) {
    let n = normal(u);
    let level = dot(layout.at, n);
    let mut feet = [[0.0; 2]; 2];
    for (i, p) in points.into_iter().enumerate() {
        let up = level - dot(p, n);
        feet[i] = add(p, n, up);
        if up.abs() > GAP {
            let sign = up.signum();
            line(out, add(p, n, sign * GAP), add(feet[i], n, sign * PAST));
        }
    }
    let half = note(out, layout.written, layout.at, Align::Centre);
    // How much of the dimension line the text covers on each side of its middle.
    let covered = (u[0].abs() * half[0] + u[1].abs() * half[1]).min(half[0]);
    let along = |p: P2| dot(sub(p, feet[0]), u);
    let (start, end) = (0.0_f64, along(feet[1]));
    let (low, high) = (start.min(end), start.max(end));
    let text = along(layout.at);
    let text_there = text > low - covered && text < high + covered;
    let taken = if text_there { 2.0 * covered } else { 1.0 };
    let inside = high - low > 2.0 * ARROW + taken;
    let point = |t: f64| add(feet[0], u, t);
    let (mut from, mut to) = (low, high);
    if inside {
        arrow(out, point(low), [-u[0], -u[1]]);
        arrow(out, point(high), u);
    } else {
        arrow(out, point(low), u);
        arrow(out, point(high), [-u[0], -u[1]]);
        from -= 2.0 * ARROW;
        to += 2.0 * ARROW;
    }
    // Out to the text if it is past an end.
    from = from.min(text + covered);
    to = to.max(text - covered);
    // Broken round the text.
    let (gap_low, gap_high) = (text - covered, text + covered);
    if gap_low > from {
        line(out, point(from), point(gap_low.min(to)));
    }
    if gap_high < to {
        line(out, point(gap_high.max(from)), point(to));
    }
}

/// A leader from text at `layout.at` to `tip`, with a level shoulder.
fn leader_to(out: &mut Vec<Item>, layout: &Layout<'_>, tip: P2) {
    leader_to_text(out, layout.written, layout.at, tip);
}

/// A leader from text at `at` to `tip`.
pub(crate) fn leader_to_text(out: &mut Vec<Item>, written: &Written, at: P2, tip: P2) {
    let right = at[0] >= tip[0];
    let side = if right { 1.0 } else { -1.0 };
    let align = if right { Align::Left } else { Align::Right };
    note(out, written, at, align);
    let elbow = [at[0] - side * (SHOULDER + CLEAR), at[1]];
    line(out, [at[0] - side * CLEAR, at[1]], elbow);
    if let Some(toward) = unit(sub(tip, elbow)) {
        line(out, elbow, tip);
        arrow(out, tip, toward);
    }
}

/// A note with a leader to a hole's circle or a chamfer's line.
fn leader(out: &mut Vec<Item>, layout: &Layout<'_>, shape: Shape) {
    let tip = match shape {
        Shape::Circle { center, radius } => {
            let way = unit(sub(layout.at, center)).unwrap_or([1.0, 0.0]);
            add(center, way, radius)
        }
        Shape::Line { from, to, .. } => [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
        other => place(other, layout.at),
    };
    leader_to(out, layout, tip);
}

/// A diameter line across a circle, carried out to the text.
fn across_circle(out: &mut Vec<Item>, layout: &Layout<'_>, center: P2, radius: f64) {
    let way = unit(sub(layout.at, center)).unwrap_or([1.0, 0.0]);
    let (near, far) = (add(center, way, radius), add(center, way, -radius));
    if (layout.at[0] - center[0]).hypot(layout.at[1] - center[1]) > radius {
        leader_to(out, layout, near);
        line(out, near, far);
        arrow(out, far, [-way[0], -way[1]]);
    } else {
        note(out, layout.written, layout.at, Align::Centre);
        line(out, far, near);
        arrow(out, near, way);
        arrow(out, far, [-way[0], -way[1]]);
    }
}

/// A radius: from the centre towards the text, the arrow on the arc.
fn radius_of(out: &mut Vec<Item>, layout: &Layout<'_>, center: P2, radius: f64) {
    let way = unit(sub(layout.at, center)).unwrap_or([1.0, 0.0]);
    let tip = add(center, way, radius);
    if (layout.at[0] - center[0]).hypot(layout.at[1] - center[1]) > radius {
        leader_to(out, layout, tip);
        line(out, center, tip);
    } else {
        note(out, layout.written, layout.at, Align::Centre);
        line(out, center, tip);
        arrow(out, tip, way);
    }
}

/// The diameter (or radius) of a cylinder seen from the side: across its axis.
fn side(out: &mut Vec<Item>, layout: &Layout<'_>, axis: Shape) {
    let Shape::Line { from, to, .. } = axis else {
        return;
    };
    let Some(along) = unit(sub(to, from)) else {
        return;
    };
    let across = normal(along);
    // The point of the axis level with the end of the face nearest the text.
    let end = place(axis, layout.at);
    let points = if layout.kind == "diameter" {
        [
            add(end, across, -layout.length / 2.0),
            add(end, across, layout.length / 2.0),
        ]
    } else {
        let sign = dot(sub(layout.at, end), across).signum();
        [end, add(end, across, sign * layout.length)]
    };
    linear(out, layout, points, across);
}

/// An ordinate: a line from the feature out to its number, no arrows.
fn ordinate(out: &mut Vec<Item>, layout: &Layout<'_>, zero: P2, point: P2) {
    // For x the lines go up or down, for y they go sideways.
    let axis = usize::from(layout.kind == "ordinate_x");
    let way = if layout.at[axis] >= point[axis] {
        1.0
    } else {
        -1.0
    };
    let turned = layout.kind == "ordinate_x";
    let said = |out: &mut Vec<Item>, from: P2, text: &str| {
        let mut end = from;
        end[axis] = layout.at[axis];
        let mut start = from;
        start[axis] += way * GAP;
        line(out, start, end);
        let mut anchor = end;
        anchor[axis] += way * CLEAR;
        // Text reads along the line.
        anchor[1 - axis] += if turned { HEIGHT / 2.0 } else { -HEIGHT / 2.0 };
        out.push(Item::Text(Label {
            angle: if turned { PI / 2.0 } else { 0.0 },
            align: if way > 0.0 { Align::Left } else { Align::Right },
            ..Label::new(anchor, HEIGHT, text)
        }));
    };
    said(out, zero, "0");
    let text = layout.written.lines.first().map_or("", String::as_str);
    said(out, point, text);
}

/// Where two lines cross.
fn crossing(a: (P2, P2), b: (P2, P2)) -> Option<P2> {
    let det = a.1[0] * b.1[1] - a.1[1] * b.1[0];
    (det.abs() > 1e-9).then(|| {
        let d = sub(b.0, a.0);
        add(a.0, a.1, (d[0] * b.1[1] - d[1] * b.1[0]) / det)
    })
}

/// The corner of two straight lines that `at` is in: the apex, the directions of the two
/// sides of the corner, and its angle in degrees. `None` for parallel lines.
pub fn corner(a: Shape, b: Shape, at: P2) -> Option<(P2, P2, P2, f64)> {
    let ray = |s: Shape| match s {
        Shape::Line { from, to, .. } => Some((from, unit(sub(to, from))?)),
        _ => None,
    };
    let (a, b) = (ray(a)?, ray(b)?);
    let apex = crossing(a, b)?;
    let d = sub(at, apex);
    // `d` as so much of one direction and so much of the other.
    let det = a.1[0] * b.1[1] - a.1[1] * b.1[0];
    let s = (d[0] * b.1[1] - d[1] * b.1[0]) / det;
    let t = (a.1[0] * d[1] - a.1[1] * d[0]) / det;
    let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
    let u = [a.1[0] * sign(s), a.1[1] * sign(s)];
    let v = [b.1[0] * sign(t), b.1[1] * sign(t)];
    let degrees = dot(u, v).clamp(-1.0, 1.0).acos().to_degrees();
    Some((apex, u, v, degrees))
}

/// An arc about the corner of two lines, through the text.
fn angle(out: &mut Vec<Item>, layout: &Layout<'_>, a: Shape, b: Shape) {
    let at = layout.at;
    let half = note(out, layout.written, at, Align::Centre);
    let Some((apex, u, v, degrees)) = corner(a, b, at) else {
        return;
    };
    let radius = (at[0] - apex[0]).hypot(at[1] - apex[1]);
    if radius < 2.0 * ARROW {
        return;
    }
    let angle_of = |d: P2| d[1].atan2(d[0]);
    // Counter-clockwise from one side to the other.
    let (first, second) = if u[0] * v[1] - u[1] * v[0] > 0.0 {
        (u, v)
    } else {
        (v, u)
    };
    let start = angle_of(first);
    let sweep = degrees.to_radians();
    let mut text = (angle_of(sub(at, apex)) - start).rem_euclid(TAU);
    // Just short of the start rather than nearly a turn past it.
    if text > std::f64::consts::PI + sweep / 2.0 {
        text -= TAU;
    }
    let covered = half[0].max(half[1]) / radius;
    let mut arc = |from: f64, to: f64| {
        if to - from > 1e-6 {
            out.push(Item::Arc {
                center: apex,
                radius,
                start: start + from,
                sweep: to - from,
                pen: Pen::Dimension,
            });
        }
    };
    arc(0.0, (text - covered).min(sweep));
    arc((text + covered).max(0.0), sweep);
    let tip = |d: P2| add(apex, d, radius);
    arrow(out, tip(first), [first[1], -first[0]]);
    arrow(out, tip(second), [-second[1], second[0]]);
    // Extension lines out to the arc where the lines stop short of it.
    for (shape, d) in [(a, u), (b, v)] {
        let (side, other) = if dot(d, first) > 1.0 - 1e-9 {
            (shape, first)
        } else {
            (shape, second)
        };
        if let Shape::Line { from, to, .. } = side {
            let far = dot(sub(from, apex), other).max(dot(sub(to, apex), other));
            if far + GAP < radius {
                line(
                    out,
                    add(apex, other, far.max(0.0) + GAP),
                    add(apex, other, radius + PAST),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> Written {
        Written {
            lines: vec![text.to_owned()],
            stack: None,
            boxed: false,
        }
    }

    fn lines(items: &[Item]) -> Vec<(P2, P2)> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Line { from, to, .. } => Some((*from, *to)),
                _ => None,
            })
            .collect()
    }

    fn tips(items: &[Item]) -> Vec<P2> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Fill { points } => Some(points[0]),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_level_dimension_has_extension_lines_arrows_at_them_and_a_gap_for_its_text() {
        let said = written("80");
        let items = dimension_items(&Layout {
            kind: "horizontal",
            shapes: &[Shape::Point([0.0, 0.0]), Shape::Point([80.0, 10.0])],
            written: &said,
            at: [40.0, 30.0],
            length: 0.0,
        });
        assert_eq!(tips(&items), [[0.0, 30.0], [80.0, 30.0]]);
        let lines = lines(&items);
        assert_eq!(lines[0], ([0.0, 1.5], [0.0, 32.0]));
        assert_eq!(lines[1], ([80.0, 11.5], [80.0, 32.0]));
        // Two halves of the dimension line, clear of the text.
        assert_eq!(lines.len(), 4);
        assert!(lines[2].1[0] < 40.0 && lines[3].0[0] > 40.0, "{lines:?}");
    }

    #[test]
    fn the_angle_is_that_of_the_corner_the_text_is_in() {
        let level = Shape::Line {
            from: [0.0, 0.0],
            to: [10.0, 0.0],
            broken: false,
        };
        let slope = Shape::Line {
            from: [0.0, 0.0],
            to: [10.0, 10.0],
            broken: false,
        };
        for (at, expected) in [
            ([20.0, 5.0], 45.0),
            ([-20.0, 5.0], 135.0),
            ([-20.0, -5.0], 45.0),
            ([20.0, -5.0], 135.0),
        ] {
            let (apex, .., degrees) = corner(level, slope, at).expect("a corner");
            assert_eq!(apex, [0.0, 0.0]);
            assert!((degrees - expected).abs() < 1e-9, "{at:?}: {degrees}");
        }
    }

    #[test]
    fn a_diameter_leader_touches_the_circle_on_the_side_of_its_text() {
        let said = written("⌀10");
        let items = dimension_items(&Layout {
            kind: "diameter",
            shapes: &[Shape::Circle {
                center: [0.0, 0.0],
                radius: 5.0,
            }],
            written: &said,
            at: [30.0, 40.0],
            length: 0.0,
        });
        let tips = tips(&items);
        assert!((tips[0][0] - 3.0).abs() < 1e-9 && (tips[0][1] - 4.0).abs() < 1e-9);
        assert!((tips[1][0] + 3.0).abs() < 1e-9 && (tips[1][1] + 4.0).abs() < 1e-9);
    }
}
