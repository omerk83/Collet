//! The lines and text of notes, datum features, feature control frames, surface finish and
//! weld symbols and revision tables (ASME Y14.5, Y14.36 and AWS A2.4 style).

use std::f64::consts::TAU;

use collet_kernel_api::geom::P2;

use crate::annotate::{
    ARROW, CLEAR, HEIGHT, SHOULDER, add, arrow, dot, leader_to_text, line, normal, sub, unit,
};
use crate::lines::Shape;
use crate::sheet::{Item, Label, Pen};

/// The height of a feature control frame or datum box.
const BOX: f64 = HEIGHT * 2.0;

/// One row of a feature control frame.
#[derive(Debug, Clone, Copy)]
pub struct FrameRow<'a> {
    /// The characteristic, as the drawing names it.
    pub symbol: &'a str,
    /// The zone.
    pub tolerance: &'a str,
    /// A round zone.
    pub diameter: bool,
    /// `M`, `L` or empty.
    pub modifier: &'a str,
    /// Datum references, such as `A` or `B(M)`.
    pub datums: &'a [String],
}

/// A weld symbol.
#[derive(Debug, Clone, Copy)]
pub struct WeldSign<'a> {
    /// `fillet`, `v`, `bevel`, `square` or `plug`.
    pub kind: &'a str,
    /// `arrow`, `other` or `both`.
    pub side: &'a str,
    /// Left of the symbol.
    pub size: &'a str,
    /// Right of the symbol.
    pub length: &'a str,
    /// All round.
    pub all_around: bool,
    /// Made on site.
    pub field: bool,
    /// Text after the tail.
    pub tail: &'a [String],
}

/// What an annotation shows.
#[derive(Debug, Clone, Copy)]
pub enum Mark<'a> {
    /// Lines of text.
    Note(&'a [String]),
    /// A datum's letter in its box.
    Datum(&'a str),
    /// A feature control frame.
    Frame(&'a [FrameRow<'a>]),
    /// A surface finish symbol: how material is taken off and the roughness.
    Finish {
        /// `any`, `machined` or `none`.
        removal: &'a str,
        /// As written.
        roughness: &'a str,
    },
    /// A weld symbol.
    Weld(WeldSign<'a>),
    /// The revision table: its rows of rev, description, date and approval. `at` is its
    /// top right corner.
    Revisions(&'a [[String; 4]]),
}

/// The point of `shape` a leader from `at` goes to, and the direction out of the shape
/// towards `at`.
fn tip(shape: Shape, at: P2) -> (P2, P2) {
    let (point, out) = match shape {
        Shape::Point(p) => (p, sub(at, p)),
        Shape::Circle { center, radius } => {
            let way = unit(sub(at, center)).unwrap_or([1.0, 0.0]);
            (add(center, way, radius), way)
        }
        Shape::Line { from, to, .. } => {
            let along = unit(sub(to, from)).unwrap_or([1.0, 0.0]);
            let length = dot(sub(to, from), along);
            // Under the text if the line runs that far, else a little in from the end.
            let margin = (length / 4.0).min(BOX);
            let t = dot(sub(at, from), along).clamp(margin, length - margin);
            let foot = add(from, along, t);
            let n = normal(along);
            let side = if dot(sub(at, foot), n) < 0.0 {
                -1.0
            } else {
                1.0
            };
            (foot, [n[0] * side, n[1] * side])
        }
        Shape::Curve => (at, [0.0, 1.0]),
    };
    (point, unit(out).unwrap_or([0.0, 1.0]))
}

fn label(out: &mut Vec<Item>, at: P2, height: f64, text: &str) {
    if !text.is_empty() {
        out.push(Item::Text(Label::new(at, height, text)));
    }
}

fn wide(text: &str, height: f64) -> f64 {
    Label::new([0.0; 2], height, text).advance()
}

/// Text centred on `at`.
fn centred(out: &mut Vec<Item>, at: P2, height: f64, text: &str) {
    let corner = [at[0] - wide(text, height) / 2.0, at[1] - height / 2.0];
    label(out, corner, height, text);
}

fn path(out: &mut Vec<Item>, points: &[P2]) {
    for w in points.windows(2) {
        line(out, w[0], w[1]);
    }
}

fn rectangle(out: &mut Vec<Item>, low: P2, high: P2) {
    path(out, &[low, [high[0], low[1]], high, [low[0], high[1]], low]);
}

fn circle(out: &mut Vec<Item>, center: P2, radius: f64, start: f64, sweep: f64) {
    out.push(Item::Arc {
        center,
        radius,
        start,
        sweep,
        pen: Pen::Dimension,
    });
}

/// A letter in a circle: a material condition.
fn circled(out: &mut Vec<Item>, center: P2, letter: &str) {
    circle(out, center, HEIGHT * 0.65, 0.0, TAU);
    centred(out, center, HEIGHT * 0.8, letter);
}

/// The sign of a characteristic in a square of side `HEIGHT` about `c`.
fn characteristic(out: &mut Vec<Item>, name: &str, c: P2) {
    let h = HEIGHT;
    let at = |x: f64, y: f64| [c[0] + (x - 0.5) * h, c[1] + (y - 0.5) * h];
    match name {
        "straightness" => line(out, at(0.0, 0.5), at(1.0, 0.5)),
        "flatness" => path(
            out,
            &[
                at(0.0, 0.2),
                at(0.3, 0.8),
                at(1.2, 0.8),
                at(0.9, 0.2),
                at(0.0, 0.2),
            ],
        ),
        "circularity" => circle(out, c, 0.45 * h, 0.0, TAU),
        "cylindricity" => {
            circle(out, c, 0.3 * h, 0.0, TAU);
            line(out, at(-0.05, 0.0), at(0.45, 1.0));
            line(out, at(0.55, 0.0), at(1.05, 1.0));
        }
        "profile_line" => circle(out, at(0.5, 0.25), 0.5 * h, 0.0, TAU / 2.0),
        "profile_surface" => {
            circle(out, at(0.5, 0.25), 0.5 * h, 0.0, TAU / 2.0);
            line(out, at(0.0, 0.25), at(1.0, 0.25));
        }
        "angularity" => path(out, &[at(1.0, 0.1), at(0.0, 0.1), at(0.8, 0.85)]),
        "perpendicularity" => {
            line(out, at(0.0, 0.05), at(1.0, 0.05));
            line(out, at(0.5, 0.05), at(0.5, 0.95));
        }
        "parallelism" => {
            line(out, at(0.0, 0.0), at(0.55, 1.0));
            line(out, at(0.45, 0.0), at(1.0, 1.0));
        }
        "position" => {
            circle(out, c, 0.33 * h, 0.0, TAU);
            line(out, at(-0.05, 0.5), at(1.05, 0.5));
            line(out, at(0.5, -0.05), at(0.5, 1.05));
        }
        "circular_runout" => {
            line(out, at(0.1, 0.0), at(0.9, 1.0));
            if let Some(u) = unit(sub(at(0.9, 1.0), at(0.1, 0.0))) {
                arrow(out, at(0.9, 1.0), u);
            }
        }
        "total_runout" => {
            line(out, at(-0.2, 0.0), at(0.5, 0.0));
            for x in [-0.2, 0.5] {
                line(out, at(x, 0.0), at(x + 0.7, 1.0));
                if let Some(u) = unit(sub(at(x + 0.7, 1.0), at(x, 0.0))) {
                    arrow(out, at(x + 0.7, 1.0), u);
                }
            }
        }
        _ => centred(out, c, HEIGHT, "?"),
    }
}

/// The frame with its lower left corner at `corner`; returns its width.
fn frame(out: &mut Vec<Item>, rows: &[FrameRow<'_>], corner: P2) -> f64 {
    let mut widest: f64 = 0.0;
    let top = corner[1] + BOX * rows.len() as f64;
    for (i, row) in rows.iter().enumerate() {
        let low = top - BOX * (i + 1) as f64;
        let middle = low + BOX / 2.0;
        let mut x = corner[0];
        let cell = |out: &mut Vec<Item>, x: &mut f64, width: f64| {
            rectangle(out, [*x, low], [*x + width, low + BOX]);
            *x += width;
        };
        characteristic(out, row.symbol, [x + BOX / 2.0, middle]);
        cell(out, &mut x, BOX);
        // The zone: ⌀, the value and its material condition.
        let zone = if row.diameter {
            format!("⌀{}", row.tolerance)
        } else {
            row.tolerance.to_owned()
        };
        let text = wide(&zone, HEIGHT);
        let condition = if row.modifier.is_empty() {
            0.0
        } else {
            HEIGHT * 1.6
        };
        label(out, [x + CLEAR, middle - HEIGHT / 2.0], HEIGHT, &zone);
        if !row.modifier.is_empty() {
            circled(
                out,
                [x + CLEAR + text + condition / 2.0, middle],
                row.modifier,
            );
        }
        cell(out, &mut x, text + condition + 2.0 * CLEAR);
        for datum in row.datums {
            let (letter, condition) = match datum.split_once('(') {
                Some((letter, rest)) => (letter, rest.trim_end_matches(')')),
                None => (datum.as_str(), ""),
            };
            let extra = if condition.is_empty() {
                0.0
            } else {
                HEIGHT * 1.6
            };
            let width = (wide(letter, HEIGHT) + extra + 2.0 * CLEAR).max(BOX * 0.8);
            let left = x + (width - wide(letter, HEIGHT) - extra) / 2.0;
            label(out, [left, middle - HEIGHT / 2.0], HEIGHT, letter);
            if !condition.is_empty() {
                let at = left + wide(letter, HEIGHT) + extra / 2.0;
                circled(out, [at, middle], condition);
            }
            cell(out, &mut x, width);
        }
        widest = widest.max(x - corner[0]);
    }
    widest
}

/// A datum feature: the boxed letter, a line to the feature and a filled triangle on it.
fn datum(out: &mut Vec<Item>, letter: &str, at: P2, on: Option<Shape>) {
    let half = [
        (wide(letter, HEIGHT) / 2.0 + CLEAR).max(BOX / 2.0),
        BOX / 2.0,
    ];
    rectangle(out, sub(at, half), add(at, half, 1.0));
    centred(out, at, HEIGHT, letter);
    let Some(shape) = on else { return };
    let (point, away) = tip(shape, at);
    let across = normal(away);
    let height = ARROW * 0.9;
    let apex = add(point, away, height);
    out.push(Item::Fill {
        points: vec![
            add(point, across, height * 0.58),
            add(point, across, -height * 0.58),
            apex,
        ],
    });
    // Up to where the line meets the box.
    if let Some(toward) = unit(sub(at, apex)) {
        let reach = |k: usize| {
            if toward[k].abs() < 1e-9 {
                f64::MAX
            } else {
                half[k] / toward[k].abs()
            }
        };
        let length = (at[0] - apex[0]).hypot(at[1] - apex[1]) - reach(0).min(reach(1));
        if length > 0.0 {
            line(out, apex, add(apex, toward, length));
        }
    }
}

/// The check mark of a surface finish with its point at `at`.
fn finish(out: &mut Vec<Item>, removal: &str, roughness: &str, at: P2) {
    let h = HEIGHT * 1.4;
    let slope = 60.0_f64.to_radians().tan();
    let left = [at[0] - h / slope, at[1] + h];
    let right = [at[0] + 2.0 * h / slope, at[1] + 2.0 * h];
    path(out, &[left, at, right]);
    match removal {
        "machined" => line(out, left, [at[0] + h / slope, at[1] + h]),
        "none" => circle(out, [at[0], at[1] + h * 0.66], h * 0.3, 0.0, TAU),
        _ => {}
    }
    if !roughness.is_empty() {
        // Over a bar from the top of the long side.
        let width = wide(roughness, HEIGHT) + 2.0 * CLEAR;
        line(out, right, [right[0] + width, right[1]]);
        label(out, [right[0] + CLEAR, right[1] + CLEAR], HEIGHT, roughness);
    }
}

/// The weld's own sign hung from the reference line at `at`, `up` for the other side.
fn weld_sign(out: &mut Vec<Item>, kind: &str, at: P2, up: f64) {
    let h = HEIGHT;
    let p = |x: f64, y: f64| [at[0] + x * h, at[1] + y * h * up];
    match kind {
        // The slope stops short of the line, so that its square end does not cross it.
        "fillet" => path(out, &[p(0.0, 0.0), p(0.0, 1.0), p(0.96, 0.04)]),
        "v" => path(out, &[p(0.0, 1.0), p(0.5, 0.0), p(1.0, 1.0)]),
        "bevel" => path(out, &[p(0.0, 0.0), p(0.0, 1.0), p(0.0, 0.0), p(1.0, 1.0)]),
        "square" => {
            line(out, p(0.2, 0.0), p(0.2, 1.0));
            line(out, p(0.8, 0.0), p(0.8, 1.0));
        }
        _ => path(out, &[p(0.0, 0.0), p(0.0, 0.7), p(1.2, 0.7), p(1.2, 0.0)]),
    }
}

/// A weld symbol: the reference line from `at`, an arrow to the joint, and what hangs on it.
fn weld(out: &mut Vec<Item>, weld: &WeldSign<'_>, at: P2, on: Option<Shape>) {
    let size = wide(weld.size, HEIGHT);
    let length = wide(weld.length, HEIGHT);
    let reach = size + length + HEIGHT * 5.0;
    // The text is at `at`; the line runs away from the joint.
    let target = on.map(|s| tip(s, at).0);
    let way = if target.is_some_and(|t| t[0] > at[0]) {
        -1.0
    } else {
        1.0
    };
    let elbow = at;
    let end = [elbow[0] + way * reach, elbow[1]];
    line(out, elbow, end);
    if let Some(target) = target
        && let Some(toward) = unit(sub(target, elbow))
    {
        line(out, elbow, target);
        arrow(out, target, toward);
    }
    let start = elbow[0].min(end[0]) + HEIGHT * 1.5 + size;
    let sides: &[f64] = match weld.side {
        "other" => &[1.0],
        "both" => &[-1.0, 1.0],
        _ => &[-1.0],
    };
    for &up in sides {
        let base = if up > 0.0 {
            elbow[1] + CLEAR
        } else {
            elbow[1] - CLEAR - HEIGHT
        };
        label(out, [start - size - CLEAR, base], HEIGHT, weld.size);
        weld_sign(out, weld.kind, [start, elbow[1]], up);
        label(
            out,
            [start + HEIGHT * 1.2 + CLEAR, base],
            HEIGHT,
            weld.length,
        );
    }
    if weld.all_around {
        circle(out, elbow, HEIGHT * 0.5, 0.0, TAU);
    }
    if weld.field {
        let top = [elbow[0], elbow[1] + HEIGHT * 2.0];
        line(out, elbow, top);
        out.push(Item::Fill {
            points: vec![
                top,
                [top[0] + way * HEIGHT, top[1] - HEIGHT * 0.35],
                [top[0], top[1] - HEIGHT * 0.7],
            ],
        });
    }
    if !weld.tail.is_empty() {
        let out_of = [end[0] + way * HEIGHT, end[1]];
        line(out, end, [out_of[0], out_of[1] + HEIGHT]);
        line(out, end, [out_of[0], out_of[1] - HEIGHT]);
        for (i, text) in weld.tail.iter().enumerate() {
            let y = end[1] - HEIGHT / 2.0 - HEIGHT * 1.6 * i as f64;
            let x = if way > 0.0 {
                out_of[0] + CLEAR
            } else {
                out_of[0] - CLEAR - wide(text, HEIGHT)
            };
            label(out, [x, y], HEIGHT, text);
        }
    }
}

/// The revision table with its top right corner at `at`.
fn revisions(out: &mut Vec<Item>, rows: &[[String; 4]], at: P2) {
    const WIDTHS: [f64; 4] = [12.0, 70.0, 24.0, 24.0];
    const ROW: f64 = 6.0;
    let height = 2.5;
    let total: f64 = WIDTHS.iter().sum();
    let left = at[0] - total;
    let head = ["REV", "DESCRIPTION", "DATE", "APPROVED"].map(str::to_owned);
    let mut top = at[1];
    for row in std::iter::once(&head).chain(rows) {
        // What does not fit its column goes on further lines, and the row grows.
        let cells: Vec<Vec<String>> = row
            .iter()
            .zip(WIDTHS)
            .map(|(text, width)| wrapped(text, height, width - 2.0 * CLEAR))
            .collect();
        let lines = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let step = height * 1.6;
        let low = top - ROW - step * (lines - 1) as f64;
        let mut x = left;
        for (cell, width) in cells.iter().zip(WIDTHS) {
            rectangle(out, [x, low], [x + width, top]);
            for (n, text) in cell.iter().enumerate() {
                let base = top - (ROW + height) / 2.0 - step * n as f64;
                label(out, [x + CLEAR, base], height, text);
            }
            x += width;
        }
        top = low;
    }
}

/// `text` in lines no wider than `limit`: broken between words, and within a word only if
/// it is wider than a line by itself.
fn wrapped(text: &str, height: f64, limit: f64) -> Vec<String> {
    let fits = |t: &str| wide(t, height) <= limit;
    let mut lines: Vec<String> = Vec::new();
    let mut now = String::new();
    for word in text.split_whitespace() {
        let longer = if now.is_empty() {
            word.to_owned()
        } else {
            format!("{now} {word}")
        };
        if fits(&longer) {
            now = longer;
            continue;
        }
        if !now.is_empty() {
            lines.push(std::mem::take(&mut now));
        }
        for c in word.chars() {
            now.push(c);
            if !fits(&now) && now.chars().count() > 1 {
                now.pop();
                lines.push(std::mem::take(&mut now));
                now.push(c);
            }
        }
    }
    if !now.is_empty() {
        lines.push(now);
    }
    lines
}

/// What to draw for one annotation at `at`, its leader going to `on`.
pub fn mark_items(mark: &Mark<'_>, at: P2, on: Option<Shape>) -> Vec<Item> {
    let mut out = Vec::new();
    match mark {
        Mark::Note(lines) => {
            let written = crate::text::Written {
                lines: lines.to_vec(),
                stack: None,
                boxed: false,
            };
            match on {
                Some(shape) => leader_to_text(&mut out, &written, at, tip(shape, at).0),
                None => {
                    for (i, text) in lines.iter().enumerate() {
                        let y = at[1] - HEIGHT / 2.0 - HEIGHT * 1.6 * i as f64;
                        label(&mut out, [at[0], y], HEIGHT, text);
                    }
                }
            }
        }
        Mark::Datum(letter) => datum(&mut out, letter, at, on),
        Mark::Frame(rows) => {
            // Centred on `at`, the leader from the nearer end.
            let width = frame(&mut Vec::new(), rows, [0.0, 0.0]);
            let tall = BOX * rows.len() as f64;
            let corner = [at[0] - width / 2.0, at[1] - tall / 2.0];
            frame(&mut out, rows, corner);
            if let Some(shape) = on {
                let point = tip(shape, at).0;
                let side = if point[0] < at[0] { -1.0 } else { 1.0 };
                let end = [at[0] + side * width / 2.0, at[1]];
                let elbow = [end[0] + side * SHOULDER, end[1]];
                line(&mut out, end, elbow);
                if let Some(toward) = unit(sub(point, elbow)) {
                    line(&mut out, elbow, point);
                    arrow(&mut out, point, toward);
                }
            }
        }
        Mark::Finish { removal, roughness } => {
            finish(&mut out, removal, roughness, at);
            if let Some(shape) = on {
                let point = tip(shape, at).0;
                if let Some(toward) = unit(sub(point, at))
                    && (point[0] - at[0]).hypot(point[1] - at[1]) > 0.5
                {
                    line(&mut out, at, point);
                    arrow(&mut out, point, toward);
                }
            }
        }
        Mark::Weld(sign) => weld(&mut out, sign, at, on),
        Mark::Revisions(rows) => revisions(&mut out, rows, at),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Text(l) => Some(l.text.clone()),
                _ => None,
            })
            .collect()
    }

    fn edge() -> Shape {
        Shape::Line {
            from: [0.0, 0.0],
            to: [100.0, 0.0],
            broken: false,
        }
    }

    #[test]
    fn a_frame_has_a_cell_for_the_sign_the_zone_and_each_datum() {
        let datums = ["A".to_owned(), "B(M)".to_owned()];
        let rows = [FrameRow {
            symbol: "position",
            tolerance: "0.2",
            diameter: true,
            modifier: "M",
            datums: &datums,
        }];
        let items = mark_items(&Mark::Frame(&rows), [50.0, 40.0], Some(edge()));
        assert_eq!(texts(&items), ["⌀0.2", "M", "A", "B", "M"]);
        // Four cells of four lines each, then the leader.
        let lines = items.iter().filter(|i| matches!(i, Item::Line { .. }));
        assert!(lines.count() >= 16);
        let arrows: Vec<&Item> = items
            .iter()
            .filter(|i| matches!(i, Item::Fill { .. }))
            .collect();
        let Some(Item::Fill { points }) = arrows.first() else {
            panic!("no arrowhead");
        };
        assert!(points[0][1].abs() < 1e-9, "on the edge: {points:?}");
    }

    #[test]
    fn a_datum_stands_on_its_edge_under_its_box() {
        let items = mark_items(&Mark::Datum("A"), [30.0, -20.0], Some(edge()));
        assert_eq!(texts(&items), ["A"]);
        let Some(Item::Fill { points }) = items.iter().find(|i| matches!(i, Item::Fill { .. }))
        else {
            panic!("no triangle");
        };
        assert!(points[0][1].abs() < 1e-9 && points[1][1].abs() < 1e-9);
        assert!(points[2][1] < 0.0, "towards the box: {points:?}");
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::*;

    #[test]
    fn a_long_revision_description_takes_more_lines_not_more_width() {
        let long = "Changed the hole pattern to suit the new bracket and added a note about \
                    deburring all edges before plating";
        let lines = wrapped(long, 2.5, 66.0);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| wide(l, 2.5) <= 66.0), "{lines:?}");
        assert_eq!(lines.join(" "), long);
        let one_word = "x".repeat(100);
        assert_eq!(wrapped(&one_word, 2.5, 66.0).concat(), one_word);

        // The row grows, so the next one starts under it.
        let row = |text: &str| {
            [
                "A".to_owned(),
                text.to_owned(),
                String::new(),
                String::new(),
            ]
        };
        let low = |rows: &[[String; 4]]| {
            let mut out = Vec::new();
            revisions(&mut out, rows, [200.0, 200.0]);
            out.iter()
                .filter_map(|i| match i {
                    Item::Line { from, .. } => Some(from[1]),
                    _ => None,
                })
                .fold(f64::MAX, f64::min)
        };
        assert!(low(&[row(long)]) < low(&[row("short")]) - 3.0);
    }
}
