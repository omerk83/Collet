//! Finding room for the text of a dimension that was not put anywhere by hand: off the
//! view's lines, off other dimensions' text, and on the sheet.

use collet_kernel_api::geom::P2;

use crate::annotate::{Layout, dimension_items};
use crate::lines::Shape;
use crate::sheet::{Item, Label, Pen};

/// How far the first row of dimensions stands off a view, and one row from the next.
const FIRST: f64 = 9.0;
const ROW: f64 = 8.0;
/// Rows tried before giving up.
const ROWS: u32 = 6;
/// Clear space kept round text.
const AROUND: f64 = 0.8;

/// Cost of a millimetre of dimension, extension or leader line inside the view: of two
/// sides, the one that crosses less of the part wins.
const THROUGH: f64 = 0.5;
/// What one line of a dimension under a leader costs.
const CROSSING: f64 = 80.0;
/// What a millimetre of leader over the part costs: 20 mm of it are a crossing.
const OVER_PART: f64 = 4.0;
/// What a leader's symbol or text on the part's outline costs, and how near counts.
const ON_PART: f64 = 150.0;
const OFF_PART: f64 = 8.0;
/// What landing where another leader does costs, and how near counts.
const SHARED: f64 = 600.0;
const APART: f64 = 6.0;
/// What a millimetre from a symbol to what it points at costs.
const LONG: f64 = 1.5;
/// What a leader's text inside its view costs.
const IN_PART: f64 = 200.0;
/// Longer than any stroke of a symbol, shorter than a leader over a part.
const STROKE: f64 = 9.0;
/// What each of the part's lines under a leader costs.
const THROUGH_EDGE: f64 = 25.0;
/// How far a leader's text and shoulder keep off extension and dimension lines.
const SHOULDER: f64 = 5.0;

/// A box: lower left and upper right.
pub type Bounds = (P2, P2);

/// How what is being placed is drawn.
#[derive(Debug, Clone, Copy)]
enum Drawn {
    /// With a dimension line running this way, between extension lines.
    Straight(P2),
    /// With a leader.
    Leader,
    /// A note or symbol with a leader.
    Symbol,
    /// An arc, or a line out to a number.
    Other,
}

/// What is on the sheet already.
#[derive(Debug, Clone, Default)]
pub struct Taken {
    lines: Vec<(P2, P2)>,
    /// Those of `lines` that are dimension and leader lines.
    dimensions: Vec<(P2, P2)>,
    /// The rest of `lines`: the part's own.
    outline: Vec<(P2, P2)>,
    /// The middle of each arrowhead and datum triangle, where a leader lands.
    landed: Vec<P2>,
    texts: Vec<Bounds>,
    /// The border of the sheet; without one, text stays on the paper.
    frame: Option<Bounds>,
}

/// The box round a text.
fn around(label: &Label) -> Bounds {
    around_by(label, AROUND)
}

fn around_by(label: &Label, margin: f64) -> Bounds {
    let corners = label.corners(margin);
    let mut low = corners[0];
    let mut high = corners[0];
    for p in corners {
        low = [low[0].min(p[0]), low[1].min(p[1])];
        high = [high[0].max(p[0]), high[1].max(p[1])];
    }
    (low, high)
}

/// The straight pieces of an item.
fn pieces(item: &Item, out: &mut Vec<(P2, P2)>) {
    match item {
        Item::Line { from, to, .. } => out.push((*from, *to)),
        Item::Arc {
            center,
            radius,
            start,
            sweep,
            ..
        } => {
            const STEPS: u32 = 24;
            let at = |k: u32| {
                let a = start + sweep * f64::from(k) / f64::from(STEPS);
                [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
            };
            out.extend((0..STEPS).map(|k| (at(k), at(k + 1))));
        }
        Item::Polyline { points, .. } => out.extend(points.windows(2).map(|w| (w[0], w[1]))),
        // What is drawn over a picture reads as badly as over lines.
        Item::Picture {
            at, width, height, ..
        } => {
            let [x, y] = *at;
            let corners = [
                [x, y],
                [x + width, y],
                [x + width, y + height],
                [x, y + height],
            ];
            out.extend((0..4).map(|i| (corners[i], corners[(i + 1) % 4])));
        }
        Item::Fill { .. } | Item::Text(_) => {}
    }
}

/// True if the segment from `a` to `b` goes into the box.
fn enters(bounds: Bounds, a: P2, b: P2) -> bool {
    inside(bounds, a, b) > 1e-9
}

/// The length of the segment from `a` to `b` that is inside the box.
fn inside((low, high): Bounds, a: P2, b: P2) -> f64 {
    // The part of the segment inside each pair of sides.
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    for k in 0..2 {
        let d = b[k] - a[k];
        if d.abs() < 1e-12 {
            if a[k] <= low[k] || a[k] >= high[k] {
                return 0.0;
            }
            continue;
        }
        let (s, t) = ((low[k] - a[k]) / d, (high[k] - a[k]) / d);
        from = from.max(s.min(t));
        to = to.min(s.max(t));
    }
    (to - from).max(0.0) * (b[0] - a[0]).hypot(b[1] - a[1])
}

fn overlap(a: Bounds, b: Bounds) -> bool {
    (0..2).all(|k| a.0[k] < b.1[k] && b.0[k] < a.1[k])
}

impl Taken {
    /// Keeps text inside the border of the sheet.
    pub fn keep_within(&mut self, frame: Bounds) {
        self.frame = Some(frame);
    }

    /// Adds lines and texts that are on the sheet.
    pub fn add(&mut self, items: &[Item]) {
        for item in items {
            let had = self.lines.len();
            pieces(item, &mut self.lines);
            match item {
                Item::Line { from, to, pen } if *pen == Pen::Dimension => {
                    self.dimensions.push((*from, *to));
                }
                Item::Fill { points } => self.landed.push(centroid(points)),
                _ => self.outline.extend_from_slice(&self.lines[had..]),
            }
            if let Item::Text(label) = item {
                self.texts.push(around(label));
            }
        }
    }

    /// How bad `items` would be here: text on text is worst, then text on lines, then a
    /// line through other text; lines crossing lines count a little.
    fn cost(&self, items: &[Item], view: Bounds, sheet: P2, kind: Drawn) -> f64 {
        let mut cost = 0.0;
        let mut own = Vec::new();
        let mut heads = Vec::new();
        for item in items {
            pieces(item, &mut own);
            if let Item::Fill { points } = item {
                let mut head = (points[0], points[0]);
                for p in points {
                    head.0 = [head.0[0].min(p[0]), head.0[1].min(p[1])];
                    head.1 = [head.1[0].max(p[0]), head.1[1].max(p[1])];
                }
                heads.push(head);
            }
        }
        // The lines of a frame or a symbol reach further than its letters.
        let (low, high) = self.frame.unwrap_or(([0.0; 2], sheet));
        let off = |p: &P2| (0..2).any(|k| p[k] < low[k] + 2.0 || p[k] > high[k] - 2.0);
        if matches!(kind, Drawn::Symbol) && own.iter().any(|(a, b)| off(a) || off(b)) {
            cost += 10_000.0;
        }
        // A frame's or a symbol's own strokes are short; on the part they read as its edges.
        let short = |(a, b): &&(P2, P2)| (b[0] - a[0]).hypot(b[1] - a[1]) < STROKE;
        let edge = |(a, b): &(P2, P2)| {
            let mut outline = self.outline.iter();
            outline.any(|(c, d)| runs_over(*a, *b, *c, *d))
        };
        if matches!(kind, Drawn::Symbol) && own.iter().filter(short).any(edge) {
            cost += ON_PART;
        }
        for item in items {
            match item {
                Item::Text(label) => {
                    let text = around(label);
                    let outside = text.0[0] < low[0]
                        || text.0[1] < low[1]
                        || text.1[0] > high[0]
                        || text.1[1] > high[1];
                    if outside {
                        cost += 10_000.0;
                    }
                    cost +=
                        1000.0 * self.texts.iter().filter(|t| overlap(**t, text)).count() as f64;
                    let crossed = self.lines.iter().filter(|(a, b)| enters(text, *a, *b));
                    cost += 100.0 * crossed.count().min(5) as f64;
                    // Its own lines stop short of it, unless it is crowded in between them.
                    let tight = around_by(label, 0.3);
                    if own.iter().any(|(a, b)| enters(tight, *a, *b))
                        || heads.iter().any(|h| overlap(*h, tight))
                    {
                        cost += 250.0;
                    }
                    if matches!(kind, Drawn::Symbol) {
                        // A symbol sitting on the part's outline reads as part of it.
                        let close = around_by(label, OFF_PART);
                        if self.outline.iter().any(|(a, b)| enters(close, *a, *b)) {
                            cost += ON_PART;
                        }
                    }
                    if matches!(kind, Drawn::Leader | Drawn::Symbol) {
                        let room = around_by(label, SHOULDER);
                        let near = self.dimensions.iter();
                        let near = near.filter(|(a, b)| enters(room, *a, *b));
                        cost += 100.0 * near.count().min(3) as f64;
                    }
                    // Outside the view is the better place where there is room.
                    if overlap(view, text) {
                        cost += match kind {
                            Drawn::Symbol => IN_PART,
                            _ => 60.0,
                        };
                    }
                }
                Item::Line { from, to, pen } if *pen == Pen::Dimension => {
                    // A leader through a hole or over an edge is read as part of the shape.
                    if matches!(kind, Drawn::Symbol) {
                        let over = self.outline.iter();
                        let over = over.filter(|(a, b)| runs_over(*from, *to, *a, *b));
                        cost += THROUGH_EDGE * over.count() as f64;
                    }
                    let through_part = match kind {
                        Drawn::Symbol => OVER_PART,
                        _ => THROUGH,
                    };
                    cost += through_part * inside(view, *from, *to);
                    let through = self.texts.iter().filter(|t| enters(**t, *from, *to));
                    cost += 200.0 * through.count() as f64;
                    cost += self
                        .lines
                        .iter()
                        .filter(|(a, b)| crosses(*from, *to, *a, *b))
                        .count() as f64;
                    // A leader can go another way, so it is worth moving for every line of
                    // a dimension it would cross, through a corner too.
                    if matches!(kind, Drawn::Leader | Drawn::Symbol) {
                        let over = self.dimensions.iter();
                        let over = over.filter(|(a, b)| runs_over(*from, *to, *a, *b));
                        cost += CROSSING * over.count().min(6) as f64;
                    }
                    // Two dimensions drawn along one line cannot be told apart, though two
                    // may well take one extension line from the same feature.
                    let extension = matches!(kind, Drawn::Straight(u)
                        if ((to[0] - from[0]) * u[0] + (to[1] - from[1]) * u[1]).abs() < 1e-6);
                    let along = self.dimensions.iter().filter(|_| !extension);
                    cost +=
                        300.0 * along.filter(|(a, b)| shared(*from, *to, *a, *b)).count() as f64;
                }
                Item::Fill { points } if matches!(kind, Drawn::Symbol) => {
                    let at = centroid(points);
                    let near = self.landed.iter();
                    let near = near.filter(|p| (p[0] - at[0]).hypot(p[1] - at[1]) < APART);
                    cost += SHARED * near.count().min(2) as f64;
                }
                _ => {}
            }
        }
        cost
    }
}

fn centroid(points: &[P2]) -> P2 {
    let n = points.len().max(1) as f64;
    points
        .iter()
        .fold([0.0, 0.0], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n])
}

/// True if two segments cross away from their ends.
fn crosses(a: P2, b: P2, c: P2, d: P2) -> bool {
    let side = |p: P2, q: P2, r: P2| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    side(a, b, c) * side(a, b, d) < -1e-9 && side(c, d, a) * side(c, d, b) < -1e-9
}

/// True if the segment from `a` to `b` crosses the one from `c` to `d` away from its own
/// ends; touching an end of the other counts.
fn runs_over(a: P2, b: P2, c: P2, d: P2) -> bool {
    let side = |p: P2, q: P2, r: P2| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    side(a, b, c) * side(a, b, d) <= 1e-9
        && side(c, d, a) * side(c, d, b) < -1e-9
        && (side(a, b, c).abs() > 1e-9 || side(a, b, d).abs() > 1e-9)
}

/// True if the two segments run along one line and share some of it.
fn shared(a: P2, b: P2, c: P2, d: P2) -> bool {
    let Some(u) = unit([b[0] - a[0], b[1] - a[1]]) else {
        return false;
    };
    let off = |p: P2| (p[0] - a[0]) * u[1] - (p[1] - a[1]) * u[0];
    let at = |p: P2| (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1];
    let end = at(b);
    off(c).abs() < 0.5
        && off(d).abs() < 0.5
        && at(c).max(at(d)).min(end) - at(c).min(at(d)).max(0.0) > 0.5
}

fn corners((low, high): Bounds) -> [P2; 4] {
    [low, [high[0], low[1]], high, [low[0], high[1]]]
}

/// The point of a shape that the text goes by.
fn middle(shape: Shape) -> Option<P2> {
    match shape {
        Shape::Point(p) | Shape::Circle { center: p, .. } => Some(p),
        Shape::Line { from, to, .. } => Some([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0]),
        Shape::Curve => None,
    }
}

fn unit(v: P2) -> Option<P2> {
    let length = v[0].hypot(v[1]);
    (length > 1e-9).then(|| [v[0] / length, v[1] / length])
}

/// The way a straight dimension runs, for the kinds that have one.
fn run(kind: &str, shapes: &[Shape]) -> Option<P2> {
    let line = |s: &Shape| match s {
        Shape::Line { from, to, .. } => unit([to[0] - from[0], to[1] - from[1]]),
        _ => None,
    };
    let square = |u: P2| [-u[1], u[0]];
    match (kind, shapes) {
        ("horizontal", _) => Some([1.0, 0.0]),
        ("vertical", _) => Some([0.0, 1.0]),
        ("length", [s]) => line(s),
        ("diameter" | "radius", [s @ Shape::Line { .. }]) => line(s).map(square),
        ("distance", [a, b]) => line(a).or_else(|| line(b)).map(square).or_else(|| {
            let (p, q) = (middle(*a)?, middle(*b)?);
            unit([q[0] - p[0], q[1] - p[1]])
        }),
        _ => None,
    }
}

/// Places to try for the text, the likelier ones first.
fn candidates(layout: &Layout<'_>, view: Bounds) -> Vec<P2> {
    let mut out = Vec::new();
    let centre = [(view.0[0] + view.1[0]) / 2.0, (view.0[1] + view.1[1]) / 2.0];
    let points: Vec<P2> = layout.shapes.iter().filter_map(|s| middle(*s)).collect();
    if let Some(u) = run(layout.kind, layout.shapes) {
        // Rows on both sides of the view, level with the middle of what is measured.
        let n = [-u[1], u[0]];
        let dot = |p: P2, v: P2| p[0] * v[0] + p[1] * v[1];
        let levels = corners(view).map(|c| dot(c, n));
        let top = levels.into_iter().fold(f64::MIN, f64::max);
        let bottom = levels.into_iter().fold(f64::MAX, f64::min);
        let along = points.iter().map(|p| dot(*p, u)).sum::<f64>() / points.len().max(1) as f64;
        for row in 0..ROWS {
            let off = FIRST + ROW * f64::from(row);
            for level in [top + off, bottom - off] {
                for shift in [0.0, 12.0, -12.0, 18.0, -18.0, 26.0, -26.0] {
                    let t = along + shift;
                    out.push([u[0] * t + n[0] * level, u[1] * t + n[1] * level]);
                }
            }
        }
    } else if matches!(layout.kind, "ordinate_x" | "ordinate_y") {
        let axis = usize::from(layout.kind == "ordinate_x");
        let mut at = points.last().copied().unwrap_or(centre);
        for row in 0..ROWS {
            let off = FIRST + ROW * f64::from(row);
            for level in [view.0[axis] - off, view.1[axis] + off] {
                at[axis] = level;
                out.push(at);
            }
        }
    } else {
        // Round a point: a circle's centre, a chamfer's line, or the corner of an angle.
        let from = match (layout.kind, layout.shapes) {
            (
                "angle",
                [
                    Shape::Line { from, to, .. },
                    Shape::Line { from: c, to: d, .. },
                ],
            ) => {
                // Inside the corner the two lines make, where the angle is the acute one.
                let mid = |a: &P2, b: &P2| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                let (p, q) = (mid(from, to), mid(c, d));
                let inside = mid(&p, &q);
                for k in [1.0, 0.7, 1.4, 2.0] {
                    out.push([
                        inside[0] * k + p[0] * (1.0 - k),
                        inside[1] * k + p[1] * (1.0 - k),
                    ]);
                }
                inside
            }
            _ => points.first().copied().unwrap_or(centre),
        };
        let radius = match layout.shapes.first() {
            Some(Shape::Circle { radius, .. }) => *radius,
            _ => 0.0,
        };
        round(from, radius, view, &mut out);
    }
    if out.is_empty() {
        out.push(centre);
    }
    out
}

/// Places round `from`, past the edge of the view and close by; `radius` is how far the
/// feature itself reaches.
fn round(from: P2, radius: f64, view: Bounds, out: &mut Vec<P2>) {
    for step in 0..ROWS {
        for degrees in [
            45.0_f64, 135.0, -45.0, -135.0, 25.0, 155.0, -25.0, -155.0, 65.0, 115.0, -65.0, -115.0,
        ] {
            let (s, c) = degrees.to_radians().sin_cos();
            // Just past the edge of the view that way.
            let edge = |k: usize, d: f64| {
                if d > 1e-9 {
                    (view.1[k] - from[k]) / d
                } else if d < -1e-9 {
                    (view.0[k] - from[k]) / d
                } else {
                    f64::MAX
                }
            };
            let out_at = edge(0, c).min(edge(1, s)).max(radius);
            let outside = out_at + FIRST + ROW * f64::from(step);
            out.push([from[0] + c * outside, from[1] + s * outside]);
            // And close by, inside the view if there is room there.
            let close = radius + FIRST + ROW * f64::from(step);
            out.push([from[0] + c * close, from[1] + s * close]);
        }
    }
}

/// Where to put an annotation that points at `from`, such as a note with a leader:
/// `items_at` draws it with its text at a place, and the place that covers the least wins.
pub fn clear_place(
    from: P2,
    view: Bounds,
    taken: &Taken,
    sheet: P2,
    items_at: impl Fn(P2) -> Vec<Item>,
) -> P2 {
    let mut places = Vec::new();
    round(from, 0.0, view, &mut places);
    let mut best: Option<(f64, P2)> = None;
    for at in places {
        let near = (from[0] - at[0]).hypot(from[1] - at[1]);
        let cost = taken.cost(&items_at(at), view, sheet, Drawn::Symbol) + near * LONG;
        if best.is_none_or(|(c, _)| cost < c) {
            best = Some((cost, at));
        }
    }
    best.map_or(view.1, |b| b.1)
}

/// Where to put the text of `layout`, whose own `at` is not looked at: the candidate that
/// covers the least, the nearer one of equals. `view` is the box round the view's lines and
/// `sheet` the paper's size.
pub fn place(layout: &Layout<'_>, view: Bounds, taken: &Taken, sheet: P2) -> P2 {
    let points: Vec<P2> = layout
        .shapes
        .iter()
        .filter_map(|s| self::middle(*s))
        .collect();
    let count = points.len().max(1) as f64;
    let middle = points.iter().fold([0.0, 0.0], |a, p| {
        [a[0] + p[0] / count, a[1] + p[1] / count]
    });
    let drawn = match run(layout.kind, layout.shapes) {
        Some(u) => Drawn::Straight(u),
        None if matches!(layout.kind, "angle" | "ordinate_x" | "ordinate_y") => Drawn::Other,
        None => Drawn::Leader,
    };
    let mut best: Option<(f64, P2)> = None;
    for at in candidates(layout, view) {
        let items = dimension_items(&Layout { at, ..*layout });
        // Measured from the middle of what it holds, so that a text between two things stays
        // half way.
        let near = (middle[0] - at[0]).hypot(middle[1] - at[1]);
        let cost = taken.cost(&items, view, sheet, drawn) + near * 0.05;
        if best.is_none_or(|(c, _)| cost < c) {
            best = Some((cost, at));
        }
    }
    best.map_or(view.1, |b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Written;

    #[test]
    fn a_segment_enters_a_box_only_by_going_inside_it() {
        let b = ([0.0, 0.0], [10.0, 5.0]);
        assert!(enters(b, [-1.0, 2.0], [11.0, 2.0]));
        assert!(enters(b, [1.0, 1.0], [2.0, 2.0]));
        assert!(!enters(b, [-1.0, 5.0], [11.0, 5.0]), "along a side");
        assert!(!enters(b, [-1.0, 6.0], [11.0, 7.0]));
        assert!(!enters(b, [11.0, -1.0], [12.0, 6.0]));
    }

    #[test]
    fn text_stays_inside_the_border_of_the_sheet() {
        // A view hard against the left border: there is no room for the thickness there.
        let view = ([12.0, 100.0], [112.0, 110.0]);
        let shapes = [Shape::Line {
            from: [12.0, 100.0],
            to: [12.0, 110.0],
            broken: false,
        }];
        let written = Written {
            lines: vec!["10".to_owned()],
            stack: None,
            boxed: false,
        };
        let layout = Layout {
            kind: "length",
            shapes: &shapes,
            written: &written,
            at: [0.0, 0.0],
            length: 10.0,
        };
        let mut taken = Taken::default();
        taken.keep_within(([6.35, 6.35], [425.0, 273.0]));
        let at = place(&layout, view, &taken, [431.8, 279.4]);
        assert!(at[0] > 112.0, "{at:?} is outside the border");
    }

    #[test]
    fn extension_lines_cross_as_little_of_the_part_as_they_can() {
        // Between two holes near the right side of a plate.
        let view = ([0.0, 0.0], [120.0, 70.0]);
        let shapes = [Shape::Point([106.0, 12.0]), Shape::Point([106.0, 58.0])];
        let written = Written {
            lines: vec!["46".to_owned()],
            stack: None,
            boxed: false,
        };
        let layout = Layout {
            kind: "vertical",
            shapes: &shapes,
            written: &written,
            at: [0.0, 0.0],
            length: 46.0,
        };
        let at = place(&layout, view, &Taken::default(), [400.0, 300.0]);
        assert!(at[0] > 120.0, "{at:?} is not on the near side");

        // An extension line already there, from the lower hole, is no reason to leave it.
        let mut taken = Taken::default();
        taken.add(&[Item::Line {
            from: [107.0, 12.0],
            to: [134.0, 12.0],
            pen: Pen::Dimension,
        }]);
        let at = place(&layout, view, &taken, [400.0, 300.0]);
        assert!(at[0] > 120.0, "{at:?} left the side of the shared line");
    }

    #[test]
    fn a_diameter_in_a_crowded_view_is_put_where_its_text_is_clear() {
        // A 120 by 70 plate with a boss circle, its centre lines and a corner hole.
        let view = ([0.0, 0.0], [120.0, 70.0]);
        let edge = |from, to| Item::Line {
            from,
            to,
            pen: Pen::Visible,
        };
        let circle = |center, radius| Item::Arc {
            center,
            radius,
            start: 0.0,
            sweep: std::f64::consts::TAU,
            pen: Pen::Visible,
        };
        let mut taken = Taken::default();
        taken.add(&[
            edge([0.0, 0.0], [120.0, 0.0]),
            edge([120.0, 0.0], [120.0, 70.0]),
            edge([120.0, 70.0], [0.0, 70.0]),
            edge([0.0, 70.0], [0.0, 0.0]),
            circle([60.0, 35.0], 22.0),
            circle([60.0, 35.0], 11.0),
            circle([106.0, 58.0], 5.5),
            edge([60.0, 10.0], [60.0, 60.0]),
            edge([35.0, 35.0], [85.0, 35.0]),
        ]);
        let written = Written {
            lines: vec!["⌀22".to_owned()],
            stack: None,
            boxed: false,
        };
        let shapes = [Shape::Circle {
            center: [60.0, 35.0],
            radius: 11.0,
        }];
        let mut layout = Layout {
            kind: "diameter",
            shapes: &shapes,
            written: &written,
            at: [0.0, 0.0],
            length: 0.0,
        };
        // Two of them: the second keeps off the first as well.
        let mut texts = Vec::new();
        for _ in 0..2 {
            layout.at = place(&layout, view, &taken, [400.0, 300.0]);
            let items = dimension_items(&layout);
            for item in &items {
                if let Item::Text(label) = item {
                    let text = around(label);
                    assert!(!taken.lines.iter().any(|(a, b)| enters(text, *a, *b)));
                    assert!(!texts.iter().any(|t| overlap(*t, text)));
                    texts.push(text);
                }
            }
            taken.add(&items);
        }
        assert_eq!(texts.len(), 2);
    }

    #[test]
    fn two_diameters_of_concentric_circles_take_different_lines_outside_the_view() {
        let view = ([0.0, 0.0], [120.0, 70.0]);
        let mut taken = Taken::default();
        for (from, to) in [
            ([0.0, 0.0], [120.0, 0.0]),
            ([120.0, 0.0], [120.0, 70.0]),
            ([120.0, 70.0], [0.0, 70.0]),
            ([0.0, 70.0], [0.0, 0.0]),
        ] {
            taken.add(&[Item::Line {
                from,
                to,
                pen: Pen::Visible,
            }]);
        }
        let mut lines = Vec::new();
        for radius in [11.0, 22.0] {
            let written = Written {
                lines: vec![format!("⌀{}", radius * 2.0)],
                stack: None,
                boxed: false,
            };
            let shapes = [Shape::Circle {
                center: [60.0, 35.0],
                radius,
            }];
            let mut layout = Layout {
                kind: "diameter",
                shapes: &shapes,
                written: &written,
                at: [0.0, 0.0],
                length: 0.0,
            };
            layout.at = place(&layout, view, &taken, [400.0, 300.0]);
            assert!(
                layout.at[0] < 0.0
                    || layout.at[0] > 120.0
                    || layout.at[1] < 0.0
                    || layout.at[1] > 70.0,
                "{:?} is inside the view",
                layout.at
            );
            let items = dimension_items(&layout);
            for item in &items {
                if let Item::Line { from, to, .. } = item {
                    assert!(!lines.iter().any(|(a, b)| shared(*from, *to, *a, *b)));
                }
            }
            for item in &items {
                if let Item::Line { from, to, .. } = item {
                    lines.push((*from, *to));
                }
            }
            taken.add(&items);
        }
    }

    #[test]
    fn a_symbol_goes_the_way_that_crosses_no_dimension_line() {
        let line = |from, to| Item::Line {
            from,
            to,
            pen: Pen::Dimension,
        };
        let view = ([100.0, 100.0], [140.0, 130.0]);
        let from = [120.0, 115.0];
        let mut taken = Taken::default();
        // Dimension lines above, below and left of the view; the right is open.
        taken.add(&[
            line([60.0, 140.0], [180.0, 140.0]),
            line([60.0, 90.0], [180.0, 90.0]),
            line([90.0, 60.0], [90.0, 170.0]),
        ]);
        let at = clear_place(from, view, &taken, [420.0, 297.0], |at| {
            vec![line(from, at)]
        });
        assert!(
            at[1] < 140.0 && at[1] > 90.0 && at[0] > 90.0,
            "the leader crosses a line: {at:?}"
        );
    }

    #[test]
    fn a_symbol_does_not_land_where_another_leader_does() {
        let head = |at: P2| Item::Fill {
            points: vec![at, at, at],
        };
        let mut taken = Taken::default();
        taken.add(&[head([140.0, 130.0])]);
        let view = ([100.0, 100.0], [140.0, 130.0]);
        // The leader's head is at the corner of the view or well clear of it.
        let at = clear_place([120.0, 115.0], view, &taken, [420.0, 297.0], |at| {
            let near = if at[0] > 120.0 && at[1] > 115.0 {
                [140.0, 130.0]
            } else {
                [100.0, 100.0]
            };
            vec![head(near)]
        });
        assert!(at[0] <= 120.0 || at[1] <= 115.0, "shared: {at:?}");
    }
}
