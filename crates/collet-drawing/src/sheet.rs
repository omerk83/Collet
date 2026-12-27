//! What is on a sheet of paper, as plain lines and texts: what a window draws and what PDF,
//! DXF and printing write out.
//!
//! Everything is in millimetres on the sheet from its lower-left corner, `x` right and `y`
//! up. Angles are radians, counter-clockwise. No kernel types: a view's lines, the sheet
//! format and the dimensions all end up as [`Item`]s.

use std::f64::consts::TAU;
use std::sync::Arc;

use collet_doc::{Scale, Sheet, SheetText};
use collet_kernel_api::FlatCurve;
use collet_kernel_api::geom::P2;
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

use crate::draw::{Arrow, Drawn, Style};
use crate::raster::{Raster, raster};

/// The font of every text on a sheet: Liberation Sans, under the SIL Open Font License.
pub const FONT: &[u8] = include_bytes!("../../collet-sketch/fonts/LiberationSans-Regular.ttf");

/// How far a centre line runs past what it is the axis of.
const OVERHANG: f64 = 2.5;

/// What a line is for. Widths and dash patterns follow from it (ASME Y14.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pen {
    /// The border and the outline of the title block.
    Border,
    /// The lines between title block fields.
    Frame,
    /// A visible edge.
    Visible,
    /// A tangent edge in the phantom type.
    Phantom,
    /// A hidden edge.
    Hidden,
    /// A centre line or centre mark.
    Centre,
    /// Thin and continuous: dimension, extension and leader lines.
    Dimension,
    /// Section hatching.
    Hatch,
    /// Cutting-plane lines.
    Cutting,
}

impl Pen {
    /// Every pen.
    pub const ALL: [Pen; 9] = [
        Pen::Border,
        Pen::Frame,
        Pen::Visible,
        Pen::Phantom,
        Pen::Hidden,
        Pen::Centre,
        Pen::Dimension,
        Pen::Hatch,
        Pen::Cutting,
    ];

    /// Line width, millimetres.
    pub fn width(self) -> f64 {
        match self {
            Pen::Border | Pen::Cutting => 0.7,
            Pen::Visible => 0.5,
            Pen::Frame | Pen::Hidden => 0.3,
            Pen::Phantom | Pen::Centre | Pen::Dimension => 0.25,
            Pen::Hatch => 0.18,
        }
    }

    /// Whether it is a chain line, whose dashes are fitted to each length.
    pub fn is_chain(self) -> bool {
        matches!(self, Pen::Centre | Pen::Phantom | Pen::Cutting)
    }

    /// The dashes for a straight line `length` long. A chain line begins and ends with a long
    /// dash of the same length, so its pattern is stretched to fit; one too short for two of
    /// them is continuous.
    pub fn fitted(self, length: f64) -> Vec<f64> {
        let dashes = self.dashes();
        if !self.is_chain() {
            return dashes.to_vec();
        }
        let (long, period) = (dashes[0], dashes.iter().sum::<f64>());
        let whole = ((length - long) / period).round().max(1.0);
        let by = length / (whole * period + long);
        if by < 0.75 {
            Vec::new()
        } else {
            dashes.iter().map(|d| d * by).collect()
        }
    }

    /// Lengths drawn and left out, in turn; empty for a continuous line.
    pub fn dashes(self) -> &'static [f64] {
        match self {
            Pen::Hidden => &[3.0, 1.5],
            Pen::Centre => &[12.0, 2.0, 2.0, 2.0],
            Pen::Phantom | Pen::Cutting => &[12.0, 2.0, 2.0, 2.0, 2.0, 2.0],
            _ => &[],
        }
    }
}

/// Where [`Label::at`] is along the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    /// At its start.
    #[default]
    Left,
    /// In its middle.
    Centre,
    /// At its end.
    Right,
}

/// One line of text. `⌀`, `↧`, `⌴` and `⌵`, which the font lacks, are drawn as strokes.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// The point of the baseline that [`Label::align`] says.
    pub at: P2,
    /// Capital height.
    pub height: f64,
    /// How far the baseline is turned, radians.
    pub angle: f64,
    /// Where `at` is along the text.
    pub align: Align,
    /// The width it must fit in; longer text is drawn narrower. Zero is no limit.
    pub width: f64,
    /// What it says.
    pub text: String,
}

/// A part of a [`Label`] as it is to be drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// Letters of the font, starting at this point of the baseline, turned by the label's
    /// angle and narrowed by [`Label::squeeze`].
    Letters {
        /// Start of the baseline.
        at: P2,
        /// The letters.
        text: String,
    },
    /// A line through these points: part of a symbol.
    Stroke(Vec<P2>),
}

/// Something on a sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A straight line.
    Line {
        /// One end.
        from: P2,
        /// The other.
        to: P2,
        /// Its type.
        pen: Pen,
    },
    /// An arc, or a whole circle when `sweep` is a turn.
    Arc {
        /// The centre.
        center: P2,
        /// The radius.
        radius: f64,
        /// The angle it starts at.
        start: f64,
        /// How far it goes, counter-clockwise if positive.
        sweep: f64,
        /// Its type.
        pen: Pen,
    },
    /// A line through several points.
    Polyline {
        /// The points.
        points: Vec<P2>,
        /// Its type.
        pen: Pen,
    },
    /// A filled polygon, such as an arrowhead.
    Fill {
        /// Its corners.
        points: Vec<P2>,
    },
    /// Text.
    Text(Label),
    /// A picture of a sheet format.
    Picture {
        /// The lower-left corner.
        at: P2,
        /// Width, millimetres.
        width: f64,
        /// Height, millimetres.
        height: f64,
        /// Its pixels.
        image: Arc<Raster>,
    },
}

/// The strokes of a symbol in units of the capital height, and how far it advances.
fn symbol(c: char) -> Option<(f64, Vec<Vec<P2>>)> {
    Some(match c {
        // Diameter.
        '⌀' => {
            let circle = (0..=24)
                .map(|i| {
                    let a = TAU * f64::from(i) / 24.0;
                    [0.55 + 0.42 * a.cos(), 0.5 + 0.42 * a.sin()]
                })
                .collect();
            (1.15, vec![circle, vec![[0.13, -0.04], [0.97, 1.04]]])
        }
        // Depth.
        '↧' => (
            0.95,
            vec![
                vec![[0.15, 1.0], [0.75, 1.0]],
                vec![[0.45, 1.0], [0.45, 0.0]],
                vec![[0.2, 0.3], [0.45, 0.0], [0.7, 0.3]],
            ],
        ),
        // Counterbore.
        '⌴' => (
            1.15,
            vec![vec![[0.15, 0.75], [0.15, 0.1], [0.95, 0.1], [0.95, 0.75]]],
        ),
        // Countersink.
        '⌵' => (1.15, vec![vec![[0.1, 0.8], [0.55, 0.1], [1.0, 0.8]]]),
        _ => return None,
    })
}

/// A run of a label before it is placed: where it starts from the label's start, in mm
/// before narrowing.
enum Run {
    Letters(f64, String),
    /// Already at its place along the label.
    Symbol(Vec<Vec<P2>>),
}

impl Label {
    /// Text at `at`, upright, left-aligned and unlimited.
    pub fn new(at: P2, height: f64, text: impl Into<String>) -> Label {
        Label {
            at,
            height,
            angle: 0.0,
            align: Align::Left,
            width: 0.0,
            text: text.into(),
        }
    }

    /// The runs of the text and its width before narrowing.
    fn runs(&self) -> (Vec<Run>, f64) {
        // The built-in font is fixed, so this only fails if the build is broken; text then
        // has no width and no letters.
        let Ok(font) = FontRef::new(FONT) else {
            return (Vec::new(), 0.0);
        };
        let size = Size::unscaled();
        let location = LocationRef::default();
        let metrics = font.metrics(size, location);
        let advances = font.glyph_metrics(size, location);
        let map = font.charmap();
        let cap = metrics
            .cap_height
            .map_or(0.7 * f64::from(metrics.units_per_em), f64::from);
        let unit = self.height / cap;
        let mut runs = Vec::new();
        let mut letters = String::new();
        let (mut x, mut from) = (0.0, 0.0);
        for c in self.text.chars() {
            if let Some((advance, strokes)) = symbol(c) {
                if !letters.is_empty() {
                    runs.push(Run::Letters(from, std::mem::take(&mut letters)));
                }
                let strokes = strokes
                    .iter()
                    .map(|s| {
                        s.iter()
                            .map(|p| [x + p[0] * self.height, p[1] * self.height])
                            .collect()
                    })
                    .collect();
                runs.push(Run::Symbol(strokes));
                x += advance * self.height;
                continue;
            }
            let c = match c {
                c if c.is_control() => ' ',
                c if map.map(c).is_none() => '?',
                c => c,
            };
            if letters.is_empty() {
                from = x;
            }
            letters.push(c);
            if let Some(glyph) = map.map(c) {
                x += f64::from(advances.advance_width(glyph).unwrap_or(0.0)) * unit;
            }
        }
        if !letters.is_empty() {
            runs.push(Run::Letters(from, letters));
        }
        (runs, x)
    }

    fn squeeze_of(&self, natural: f64) -> f64 {
        if self.width > 0.0 && natural > self.width {
            self.width / natural
        } else {
            1.0
        }
    }

    /// How much narrower than usual the letters are drawn to fit [`Label::width`].
    pub fn squeeze(&self) -> f64 {
        self.squeeze_of(self.runs().1)
    }

    /// How wide it is drawn.
    pub fn advance(&self) -> f64 {
        let natural = self.runs().1;
        natural * self.squeeze_of(natural)
    }

    /// The sheet point `along` the baseline from `at` and `up` from it.
    fn place(&self, along: f64, up: f64) -> P2 {
        let (sin, cos) = self.angle.sin_cos();
        [
            self.at[0] + along * cos - up * sin,
            self.at[1] + along * sin + up * cos,
        ]
    }

    fn start(&self, drawn: f64) -> f64 {
        match self.align {
            Align::Left => 0.0,
            Align::Centre => -drawn / 2.0,
            Align::Right => -drawn,
        }
    }

    /// The box round the text, `margin` outside it, counter-clockwise from lower left: what
    /// frames a basic dimension.
    pub fn corners(&self, margin: f64) -> [P2; 4] {
        let drawn = self.advance();
        let left = self.start(drawn) - margin;
        let right = self.start(drawn) + drawn + margin;
        let (low, high) = (-margin, self.height + margin);
        [
            self.place(left, low),
            self.place(right, low),
            self.place(right, high),
            self.place(left, high),
        ]
    }

    /// What to draw, in order.
    pub fn pieces(&self) -> Vec<Piece> {
        let (runs, natural) = self.runs();
        let squeeze = self.squeeze_of(natural);
        let start = self.start(natural * squeeze);
        let mut out = Vec::new();
        for run in runs {
            match run {
                Run::Letters(x, text) => out.push(Piece::Letters {
                    at: self.place(start + x * squeeze, 0.0),
                    text,
                }),
                Run::Symbol(strokes) => out.extend(strokes.into_iter().map(|s| {
                    Piece::Stroke(
                        s.iter()
                            .map(|p| self.place(start + p[0] * squeeze, p[1]))
                            .collect(),
                    )
                })),
            }
        }
        out
    }
}

/// Where a view's lines, which are in millimetres of the model, go on the sheet. The view's
/// position is the middle of the box round its lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewFrame {
    /// The middle of the box round the lines, in the model's millimetres.
    pub middle: P2,
    /// Where that goes on the sheet.
    pub position: P2,
    /// Sheet millimetres for one millimetre of the model.
    pub scale: f64,
}

impl ViewFrame {
    /// The frame of `drawn` at `position` and `scale`.
    pub fn new(drawn: &Drawn, position: P2, scale: Scale) -> ViewFrame {
        let middle = drawn.bounds().map_or([0.0, 0.0], |(low, high)| {
            [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0]
        });
        ViewFrame {
            middle,
            position,
            scale: f64::from(scale.0) / f64::from(scale.1),
        }
    }

    /// The sheet point of a point of the view.
    pub fn to_sheet(&self, p: P2) -> P2 {
        [
            self.position[0] + (p[0] - self.middle[0]) * self.scale,
            self.position[1] + (p[1] - self.middle[1]) * self.scale,
        ]
    }
}

/// The lines, centre marks and centre lines of a view, on the sheet.
pub fn view_items(drawn: &Drawn, frame: &ViewFrame) -> Vec<Item> {
    let at = |p| frame.to_sheet(p);
    let shaped = |curve: &FlatCurve, pen| match curve {
        FlatCurve::Line { from, to } => Item::Line {
            from: at(*from),
            to: at(*to),
            pen,
        },
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => Item::Arc {
            center: at(*center),
            radius: radius * frame.scale,
            start: *start,
            sweep: *sweep,
            pen,
        },
        FlatCurve::Polyline(points) => Item::Polyline {
            points: points.iter().map(|p| at(*p)).collect(),
            pen,
        },
    };
    let mut out: Vec<Item> = drawn
        .strokes
        .iter()
        .map(|stroke| {
            let pen = match stroke.style {
                Style::Visible => Pen::Visible,
                Style::Phantom => Pen::Phantom,
                Style::Hidden => Pen::Hidden,
            };
            shaped(&stroke.curve, pen)
        })
        .collect();
    // Detail circles and break lines.
    out.extend(drawn.thin.iter().map(|c| shaped(c, Pen::Dimension)));
    out.extend(drawn.cutting.iter().map(|c| shaped(c, Pen::Cutting)));
    out.extend(drawn.arrows.iter().map(|a| {
        let head = Arrow {
            tip: at(a.tip),
            way: a.way,
        };
        Item::Fill {
            points: head.corners(Arrow::LENGTH).to_vec(),
        }
    }));
    out.extend(drawn.hatch.iter().map(|h| Item::Line {
        from: at(h.from),
        to: at(h.to),
        pen: Pen::Hatch,
    }));
    let line = |from, to| Item::Line {
        from,
        to,
        pen: Pen::Centre,
    };
    for mark in &drawn.marks {
        let [x, y] = at(mark.center);
        let radius = mark.radius * frame.scale;
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
            let along = |t: f64| [x + dx * t, y + dy * t];
            if radius < 4.0 {
                // Too small for a cross and arms: one line each way.
                out.push(line(along(-radius - 1.5), along(radius + 1.5)));
            } else {
                out.push(line(along(-1.5), along(1.5)));
                out.push(line(along(2.5), along(radius + OVERHANG)));
                out.push(line(along(-2.5), along(-radius - OVERHANG)));
            }
        }
    }
    for axis in &drawn.axes {
        let (from, to) = (at(axis.from), at(axis.to));
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        if length > 0.0 {
            let by = [
                (to[0] - from[0]) / length * OVERHANG,
                (to[1] - from[1]) / length * OVERHANG,
            ];
            out.push(line(
                [from[0] - by[0], from[1] - by[1]],
                [to[0] + by[0], to[1] + by[1]],
            ));
        }
    }
    out
}

/// The border and title block of a sheet. `filled` says what a text reads once its `$`
/// references are filled in ([`crate::fill`]).
pub fn format_items(sheet: &Sheet, filled: &dyn Fn(&SheetText) -> String) -> Vec<Item> {
    let format = &sheet.sheet_format;
    let lines = format.lines.iter().map(|l| Item::Line {
        from: l.from,
        to: l.to,
        pen: if l.thick { Pen::Border } else { Pen::Frame },
    });
    let texts = format.texts.iter().filter_map(|t| {
        let text = filled(t);
        if text.is_empty() {
            return None;
        }
        let align = if t.centred {
            Align::Centre
        } else {
            Align::Left
        };
        Some(Item::Text(Label {
            align,
            width: t.width,
            ..Label::new(t.at, t.height, text)
        }))
    });
    // Under the lines and texts; one that cannot be read is left out.
    let pictures = format.pictures.iter().filter_map(|p| {
        Some(Item::Picture {
            at: p.at,
            width: p.width,
            height: p.height,
            image: Arc::new(raster(&p.data).ok()?),
        })
    });
    pictures.chain(lines).chain(texts).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{CentreLine, CentreMark, Stroke};

    fn near(a: P2, b: P2) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9
    }

    #[test]
    fn a_view_is_placed_by_the_middle_of_its_lines_at_its_scale() {
        let drawn = Drawn {
            strokes: vec![Stroke {
                curve: FlatCurve::Line {
                    from: [10.0, 0.0],
                    to: [30.0, 40.0],
                },
                style: Style::Visible,
                source: None,
            }],
            thin: Vec::new(),
            cutting: Vec::new(),
            arrows: Vec::new(),
            hatch: Vec::new(),
            frame: None,
            marks: vec![CentreMark {
                center: [20.0, 20.0],
                radius: 2.0,
            }],
            axes: vec![CentreLine {
                from: [20.0, 0.0],
                to: [20.0, 40.0],
            }],
        };
        let frame = ViewFrame::new(&drawn, [100.0, 50.0], Scale(1, 2));
        let items = view_items(&drawn, &frame);
        assert_eq!(
            items[0],
            Item::Line {
                from: [95.0, 40.0],
                to: [105.0, 60.0],
                pen: Pen::Visible
            }
        );
        // The mark of a small hole is one line each way, 1.5 past the circle.
        assert_eq!(
            items[1],
            Item::Line {
                from: [97.5, 50.0],
                to: [102.5, 50.0],
                pen: Pen::Centre
            }
        );
        // The axis runs past its face.
        assert_eq!(
            items[3],
            Item::Line {
                from: [100.0, 37.5],
                to: [100.0, 62.5],
                pen: Pen::Centre
            }
        );
    }

    #[test]
    fn text_has_the_font_s_width_and_fits_its_limit() {
        // Liberation Sans is metric-compatible with Arial: H is 1479 of 2048 units wide and
        // its capitals 1409 tall.
        let label = Label::new([0.0, 0.0], 10.0, "HH");
        let wide = 2.0 * 1479.0 / 1409.0 * 10.0;
        assert!((label.advance() - wide).abs() < 0.05, "{}", label.advance());
        let narrow = Label {
            width: wide / 2.0,
            align: Align::Right,
            ..label
        };
        assert!((narrow.advance() - wide / 2.0).abs() < 1e-9);
        assert!((narrow.squeeze() - 0.5).abs() < 1e-3);
        let [low_left, low_right, ..] = narrow.corners(1.0);
        assert!(near(low_right, [1.0, -1.0]));
        assert!(near(low_left, [-wide / 2.0 - 1.0, -1.0]));
    }

    #[test]
    fn symbols_the_font_lacks_are_strokes_between_the_letters() {
        let label = Label {
            angle: std::f64::consts::FRAC_PI_2,
            ..Label::new([5.0, 5.0], 2.0, "4× ⌀8 ↧3")
        };
        let letters: Vec<String> = label
            .pieces()
            .into_iter()
            .filter_map(|p| match p {
                Piece::Letters { at, text } => {
                    // Turned a quarter: the baseline goes up.
                    assert!((at[0] - 5.0).abs() < 1e-9, "{at:?}");
                    Some(text)
                }
                Piece::Stroke(_) => None,
            })
            .collect();
        assert_eq!(letters, ["4× ", "8 ", "3"]);
        let strokes = label
            .pieces()
            .into_iter()
            .filter(|p| matches!(p, Piece::Stroke(_)))
            .count();
        assert_eq!(strokes, 5);
        // A letter nothing has is shown as one, not left out.
        let odd = Label::new([0.0, 0.0], 2.0, "\u{10FFFF}");
        assert_eq!(
            odd.pieces(),
            [Piece::Letters {
                at: [0.0, 0.0],
                text: "?".to_owned()
            }]
        );
    }

    #[test]
    fn a_chain_line_ends_in_equal_long_dashes_and_a_short_one_is_continuous() {
        for length in [24.0, 30.0, 37.0, 126.0] {
            let dashes = Pen::Centre.fitted(length);
            let (long, period) = (dashes[0], dashes.iter().sum::<f64>());
            let whole = (length - long) / period;
            assert!((whole - whole.round()).abs() < 1e-9, "{length}: {dashes:?}");
        }
        assert!(Pen::Centre.fitted(18.0).is_empty());
        assert_eq!(Pen::Hidden.fitted(7.0), Pen::Hidden.dashes());
    }
}
