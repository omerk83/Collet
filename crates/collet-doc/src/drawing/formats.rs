//! The built-in paper sizes and sheet formats: a border and a title block with the usual
//! fields, after ASME Y14.1 and ISO 5457 / 7200.

use crate::drawing::{SheetFormat, SheetLine, SheetText};
use crate::model::Object;

/// A paper size, landscape.
#[derive(Debug, Clone, Copy)]
pub struct Paper {
    /// Such as `asme-b`.
    pub name: &'static str,
    /// The letter or number a title block prints, such as `B` or `A3`.
    pub label: &'static str,
    /// The long side in millimetres.
    pub long: f64,
    /// The short side.
    pub short: f64,
}

/// The paper sizes: ASME Y14.1 A to E, then ISO A4 to A0.
pub const PAPERS: [Paper; 10] = [
    paper("asme-a", "A", 279.4, 215.9),
    paper("asme-b", "B", 431.8, 279.4),
    paper("asme-c", "C", 558.8, 431.8),
    paper("asme-d", "D", 863.6, 558.8),
    paper("asme-e", "E", 1117.6, 863.6),
    paper("iso-a4", "A4", 297.0, 210.0),
    paper("iso-a3", "A3", 420.0, 297.0),
    paper("iso-a2", "A2", 594.0, 420.0),
    paper("iso-a1", "A1", 841.0, 594.0),
    paper("iso-a0", "A0", 1189.0, 841.0),
];

const fn paper(name: &'static str, label: &'static str, long: f64, short: f64) -> Paper {
    Paper {
        name,
        label,
        long,
        short,
    }
}

/// The paper called `name`.
pub fn paper_named(name: &str) -> Option<Paper> {
    PAPERS.into_iter().find(|p| p.name == name)
}

/// The title block's height.
const BLOCK_HEIGHT: f64 = 56.0;
/// Its width where the sheet has room.
const BLOCK_WIDTH: f64 = 170.0;

fn line(from: [f64; 2], to: [f64; 2], thick: bool) -> SheetLine {
    SheetLine {
        from,
        to,
        thick,
        extra: Object::new(),
    }
}

fn text(field: &str, at: [f64; 2], height: f64, width: f64, content: &str) -> SheetText {
    SheetText {
        field: field.to_owned(),
        at,
        height,
        centred: false,
        width,
        text: content.to_owned(),
        extra: Object::new(),
    }
}

/// The cells of the title block, row by row from the bottom: each row has a height in
/// millimetres and cells of (share of the width in percent, label, field, text).
type Cell = (u32, &'static str, &'static str, &'static str);
const ROWS: [(f64, &[Cell]); 5] = [
    (
        9.0,
        &[
            (20, "SIZE", "size", "$SIZE"),
            (25, "SCALE", "scale", "$SCALE"),
            (25, "WEIGHT", "weight", "$MASS"),
            (30, "SHEET", "sheet", "$SHEET OF $SHEETS"),
        ],
    ),
    (
        11.0,
        &[
            (70, "DWG NO", "number", "$PRPSHEET:\"PartNumber\""),
            (30, "REV", "revision", "$PRPSHEET:\"Revision\""),
        ],
    ),
    (
        14.0,
        &[(100, "TITLE", "title", "$PRPSHEET:\"Description\"")],
    ),
    (
        11.0,
        &[
            (50, "MATERIAL", "material", "$MATERIAL"),
            (50, "FINISH", "finish", "$PRPSHEET:\"Finish\""),
        ],
    ),
    (
        11.0,
        &[
            (30, "DRAWN", "drawn_by", "$PRP:\"DrawnBy\""),
            (20, "DATE", "drawn_date", "$PRP:\"DrawnDate\""),
            (30, "APPROVED", "approved_by", "$PRP:\"ApprovedBy\""),
            (20, "DATE", "approved_date", "$PRP:\"ApprovedDate\""),
        ],
    ),
];

/// The width and height of the block of general notes.
const NOTES: [f64; 2] = [70.0, 56.0];

/// The general notes of ASME Y14.5 practice (units, general tolerances) and the projection
/// angle: left of the title block, or above it where the sheet is too narrow. Each line is a
/// field, so that a person can change it.
fn notes(
    iso: bool,
    border: [f64; 2],
    title: [f64; 2],
    block: f64,
    lines: &mut Vec<SheetLine>,
    texts: &mut Vec<SheetText>,
) {
    let beside = title[0] - border[0] >= NOTES[0];
    let ([x, y], wide) = if beside {
        ([title[0] - NOTES[0], border[1]], NOTES[0])
    } else {
        ([title[0], title[1]], block)
    };
    let top = y + NOTES[1];
    lines.push(line([x, y], [x, top], true));
    lines.push(line([x, top], [x + wide, top], true));
    let standard = if iso {
        "INTERPRET DRAWING PER ISO 8015"
    } else {
        "INTERPRET DRAWING PER ASME Y14.5"
    };
    let rows = [
        ("", "UNLESS OTHERWISE SPECIFIED:"),
        ("units", "DIMENSIONS ARE IN $UNITS"),
        ("", "TOLERANCES:"),
        ("tolerance_1", "$TOL1"),
        ("tolerance_2", "$TOL2"),
        ("tolerance_3", "$TOL3"),
        ("tolerance_angle", "ANGLES $TOLANGLE"),
        ("standard", standard),
    ];
    for (i, (field, content)) in rows.into_iter().enumerate() {
        let indent = if field.starts_with("tolerance") {
            8.0
        } else {
            2.0
        };
        let at = [x + indent, top - 5.0 - 4.8 * i as f64];
        texts.push(text(field, at, 2.0, wide - indent - 2.0, content));
    }
    lines.push(line([x, y + 13.0], [x + wide, y + 13.0], false));
    texts.push(text(
        "projection",
        [x + 2.0, y + 5.0],
        2.0,
        wide - 26.0,
        "$PROJECTION PROJECTION",
    ));
}

/// The projection symbol (a truncated cone seen from the side and end on) as lines, its
/// lower-left corner at `at`, `height` tall and `height * 2.7` wide. It follows the drawing's
/// projection angle, so it is not part of a sheet format: whatever draws the `projection`
/// field draws it beside the text.
pub fn projection_symbol(first_angle: bool, at: [f64; 2], height: f64) -> Vec<[[f64; 2]; 2]> {
    const SIDES: u32 = 32;
    let (long, gap, half) = (1.3 * height, 0.4 * height, height / 2.0);
    let middle = at[1] + half;
    // Third angle has the end view next to the narrow end, first angle next to the wide one.
    let (cone, circles) = if first_angle {
        (at[0], at[0] + long + gap + half)
    } else {
        (at[0] + height + gap, at[0] + half)
    };
    let corners = [
        [cone, middle - height / 4.0],
        [cone + long, middle - half],
        [cone + long, middle + half],
        [cone, middle + height / 4.0],
    ];
    let mut out: Vec<[[f64; 2]; 2]> = (0..4).map(|i| [corners[i], corners[(i + 1) % 4]]).collect();
    for radius in [half, height / 4.0] {
        let point = |i: u32| {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(SIDES);
            [circles + radius * a.cos(), middle + radius * a.sin()]
        };
        out.extend((0..SIDES).map(|i| [point(i), point(i + 1)]));
    }
    out
}

/// Where [`projection_symbol`] goes for the `projection` text of a format: at its right end.
pub fn projection_symbol_at(text: &SheetText) -> ([f64; 2], f64) {
    let height = 7.0;
    ([text.at[0] + text.width + 2.0, text.at[1] - 2.5], height)
}

/// The built-in sheet format for `paper` at `width` by `height`.
pub fn built_in(paper: &str, width: f64, height: f64) -> SheetFormat {
    let iso = paper.starts_with("iso-");
    // ISO 5457 keeps 20 mm on the filing edge.
    let (left, rest) = if iso { (20.0, 10.0) } else { (6.35, 6.35) };
    let (x0, y0) = (left, rest);
    let (x1, y1) = (width - rest, height - rest);
    let mut lines = vec![
        line([x0, y0], [x1, y0], true),
        line([x1, y0], [x1, y1], true),
        line([x1, y1], [x0, y1], true),
        line([x0, y1], [x0, y0], true),
    ];
    let mut texts = Vec::new();

    let block = BLOCK_WIDTH.min(x1 - x0);
    let start = x1 - block;
    let tall = BLOCK_HEIGHT.min(y1 - y0);
    // A sheet too small for the block gets the border only.
    if block >= 100.0 && tall >= BLOCK_HEIGHT {
        lines.push(line([start, y0], [start, y0 + tall], true));
        let mut y = y0;
        for (row, cells) in ROWS {
            let mut x = start;
            for (index, (share, label, field, content)) in cells.iter().enumerate() {
                let wide = block * f64::from(*share) / 100.0;
                if index > 0 {
                    lines.push(line([x, y], [x, y + row], false));
                }
                texts.push(text("", [x + 1.0, y + row - 2.8], 1.8, wide - 2.0, label));
                let size = if *field == "title" || *field == "number" {
                    4.5
                } else {
                    3.0
                };
                texts.push(text(field, [x + 2.0, y + 1.8], size, wide - 4.0, content));
                x += wide;
            }
            y += row;
            lines.push(line([start, y], [x1, y], false));
        }
        notes(
            iso,
            [x0, y0],
            [start, y0 + tall],
            block,
            &mut lines,
            &mut texts,
        );
    }
    SheetFormat {
        name: paper.to_owned(),
        lines,
        texts,
        pictures: Vec::new(),
        extra: Object::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_stays_on_its_paper_both_ways_up() {
        for p in PAPERS {
            for (w, h) in [(p.long, p.short), (p.short, p.long)] {
                let format = built_in(p.name, w, h);
                let inside =
                    |at: [f64; 2]| at[0] >= 0.0 && at[0] <= w && at[1] >= 0.0 && at[1] <= h;
                assert!(format.lines.iter().all(|l| inside(l.from) && inside(l.to)));
                assert!(format.texts.iter().all(|t| inside(t.at)));
                assert!(
                    format.texts.iter().any(|t| t.field == "title"),
                    "{}",
                    p.name
                );
            }
        }
    }

    #[test]
    fn the_notes_clear_the_title_block_and_the_symbol_follows_the_angle() {
        // Beside the title block where there is room, above it on a narrow sheet.
        for (paper, w, h, beside) in [
            ("asme-b", 431.8, 279.4, true),
            ("iso-a4", 210.0, 297.0, false),
        ] {
            let format = built_in(paper, w, h);
            let at = |field: &str| format.texts.iter().find(|t| t.field == field).map(|t| t.at);
            let (title, units) = (
                at("title").unwrap_or_default(),
                at("units").unwrap_or_default(),
            );
            assert_eq!(units[0] < title[0] - 5.0, beside, "{paper}");
            assert!(beside || units[1] > title[1] + 30.0, "{paper}");
        }
        // Third angle has the two circles left of the cone, first angle right of it.
        for (first, circles_left) in [(false, true), (true, false)] {
            let lines = projection_symbol(first, [0.0, 0.0], 7.0);
            let (cone, circles) = lines.split_at(4);
            let left = |l: &[[[f64; 2]; 2]]| l.iter().map(|s| s[0][0]).fold(f64::MAX, f64::min);
            assert_eq!(left(circles) < left(cone), circles_left);
            assert!(
                lines
                    .iter()
                    .flatten()
                    .all(|p| p[0] > -1e-9 && p[1] > -1e-9 && p[1] < 7.0 + 1e-9)
            );
        }
    }
}
