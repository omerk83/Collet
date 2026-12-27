//! A table and a balloon as lines and texts on a sheet.

use std::f64::consts::TAU;

use collet_kernel_api::geom::P2;

use crate::annotate::arrow;
use crate::sheet::{Align, Item, Label, Pen};

/// Capital height of table and balloon text.
const HEIGHT: f64 = 3.5;
/// Room left and right of a cell's text.
const MARGIN: f64 = 2.0;
/// The height of a row.
const ROW: f64 = HEIGHT * 2.0 + 1.0;
/// The smallest radius of a balloon.
const RADIUS: f64 = 4.5;

fn line(from: P2, to: P2, pen: Pen) -> Item {
    Item::Line { from, to, pen }
}

/// A ruled table with its top left corner at `corner`: a heading row, then `rows`. Columns are
/// as wide as their widest cell. Returns its items and its width and height.
pub fn grid_items(corner: P2, headings: &[&str], rows: &[Vec<String>]) -> (Vec<Item>, P2) {
    let widths: Vec<f64> = headings
        .iter()
        .enumerate()
        .map(|(i, heading)| {
            let texts = rows.iter().filter_map(|r| r.get(i).map(String::as_str));
            let widest = texts
                .chain([*heading])
                .map(|t| Label::new([0.0, 0.0], HEIGHT, t).advance())
                .fold(0.0, f64::max);
            widest + 2.0 * MARGIN
        })
        .collect();
    let width: f64 = widths.iter().sum();
    let height = ROW * (rows.len() + 1) as f64;
    let [x, top] = corner;
    let mut out = Vec::new();
    for n in 0..=rows.len() + 1 {
        let y = top - ROW * n as f64;
        let pen = if n == 0 || n == rows.len() + 1 {
            Pen::Border
        } else {
            Pen::Frame
        };
        out.push(line([x, y], [x + width, y], pen));
    }
    let mut left = x;
    for (i, w) in widths.iter().chain([&0.0]).enumerate() {
        let pen = if i == 0 || i == widths.len() {
            Pen::Border
        } else {
            Pen::Frame
        };
        out.push(line([left, top], [left, top - height], pen));
        left += w;
    }
    let headings: Vec<String> = headings.iter().map(|&h| h.to_owned()).collect();
    for (n, row) in std::iter::once(&headings).chain(rows).enumerate() {
        let base = top - ROW * (n + 1) as f64 + (ROW - HEIGHT) / 2.0;
        let mut left = x;
        for (cell, w) in row.iter().zip(&widths) {
            if !cell.is_empty() {
                let mut label = Label::new([left + w / 2.0, base], HEIGHT, cell.clone());
                label.align = Align::Centre;
                out.push(Item::Text(label));
            }
            left += w;
        }
    }
    (out, [width, height])
}

/// What a balloon's leader ends on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tip {
    /// An edge: an arrowhead.
    Edge(P2),
    /// A face: a dot.
    Face(P2),
}

/// The radius of the circle round `text`.
pub fn balloon_radius(text: &str) -> f64 {
    RADIUS.max(Label::new([0.0, 0.0], HEIGHT, text).advance() / 2.0 + 1.5)
}

/// A balloon: `text` in a circle at `centre`, with a leader to `tip` if it has one.
pub fn balloon_items(text: &str, centre: P2, tip: Option<Tip>) -> Vec<Item> {
    let radius = balloon_radius(text);
    let mut out = vec![Item::Arc {
        center: centre,
        radius,
        start: 0.0,
        sweep: TAU,
        pen: Pen::Dimension,
    }];
    let mut label = Label::new([centre[0], centre[1] - HEIGHT / 2.0], HEIGHT, text);
    label.align = Align::Centre;
    out.push(Item::Text(label));
    let Some(tip) = tip else {
        return out;
    };
    let at = match tip {
        Tip::Edge(p) | Tip::Face(p) => p,
    };
    let (dx, dy) = (at[0] - centre[0], at[1] - centre[1]);
    let length = dx.hypot(dy);
    if length <= radius {
        return out;
    }
    let toward = [dx / length, dy / length];
    let from = [
        centre[0] + toward[0] * radius,
        centre[1] + toward[1] * radius,
    ];
    out.push(line(from, at, Pen::Dimension));
    match tip {
        Tip::Edge(_) => arrow(&mut out, at, toward),
        Tip::Face(_) => out.push(Item::Fill {
            points: (0..12)
                .map(|i| {
                    let a = TAU * f64::from(i) / 12.0;
                    [at[0] + 0.7 * a.cos(), at[1] + 0.7 * a.sin()]
                })
                .collect(),
        }),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_ruled_round_its_widest_cells() {
        let rows = vec![vec!["1".to_owned(), "a much longer part number".to_owned()]];
        let (items, [width, height]) = grid_items([10.0, 100.0], &["ITEM", "PART"], &rows);
        assert_eq!(height, 2.0 * ROW);
        let part = Label::new([0.0, 0.0], HEIGHT, "a much longer part number").advance();
        let item = Label::new([0.0, 0.0], HEIGHT, "ITEM").advance();
        assert!((width - part - item - 4.0 * MARGIN).abs() < 1e-9);
        // Three across, three down, four texts.
        let count = |f: fn(&Item) -> bool| items.iter().filter(|i| f(i)).count();
        assert_eq!(count(|i| matches!(i, Item::Line { .. })), 6);
        assert_eq!(count(|i| matches!(i, Item::Text(_))), 4);
    }

    #[test]
    fn a_balloon_leader_stops_at_its_circle() {
        let items = balloon_items("3", [0.0, 0.0], Some(Tip::Edge([20.0, 0.0])));
        assert!(
            items
                .iter()
                .any(|i| *i == line([RADIUS, 0.0], [20.0, 0.0], Pen::Dimension))
        );
        assert_eq!(balloon_items("?", [0.0, 0.0], None).len(), 2);
        assert!(balloon_radius("12.3.4.5") > RADIUS);
    }
}
