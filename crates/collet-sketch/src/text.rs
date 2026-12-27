//! Sketch text and the outlines of its letters (ADR-0038).
//!
//! The font is Liberation Sans, built into the program, so that a part is the same on every
//! computer. `height` is the height of a capital letter, as on a drawing. The baseline of the
//! first line passes through the anchor; further lines (`\n`) follow below it.

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

use crate::entity::P2;

const REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");

/// The most characters one text entity may have.
pub const MAX_TEXT_CHARS: usize = 500;

/// Where the anchor is along each line of the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    /// At its start.
    #[default]
    Left,
    /// In its middle.
    Center,
    /// At its end.
    Right,
}

impl Align {
    /// The name in a file.
    pub fn name(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        }
    }

    /// The alignment called `name`.
    pub fn parse(name: &str) -> Option<Align> {
        [Align::Left, Align::Center, Align::Right]
            .into_iter()
            .find(|a| a.name() == name)
    }
}

/// What a text entity says and how it looks. Where it is, is the entity's anchor.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpec {
    /// The text. `\n` starts a new line.
    pub string: String,
    /// The height of a capital letter, millimetres.
    pub height: f64,
    /// How far the baseline is turned counter-clockwise, degrees.
    pub angle: f64,
    /// The bold face.
    pub bold: bool,
    /// Where the anchor is along each line.
    pub align: Align,
}

impl TextSpec {
    /// Upright, regular, left-aligned text.
    pub fn new(string: impl Into<String>, height: f64) -> Self {
        TextSpec {
            string: string.into(),
            height,
            angle: 0.0,
            bold: false,
            align: Align::Left,
        }
    }

    /// Why this cannot be drawn, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        if !(self.height.is_finite() && self.height > 0.0) {
            return Err("`height` must be a positive number".to_owned());
        }
        if !self.angle.is_finite() {
            return Err("`angle` must be a number of degrees".to_owned());
        }
        if self.string.chars().count() > MAX_TEXT_CHARS {
            return Err(format!(
                "`string` is longer than {MAX_TEXT_CHARS} characters"
            ));
        }
        if self.string.chars().all(char::is_whitespace) {
            return Err("`string` has nothing to draw".to_owned());
        }
        let font = font(self.bold)?;
        let map = font.charmap();
        match self
            .string
            .chars()
            .find(|c| *c != '\n' && (c.is_control() || map.map(*c).is_none()))
        {
            Some(c) => Err(format!("the font has no letter for {c:?}")),
            None => Ok(()),
        }
    }
}

/// One side of a letter's outline, in sketch coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Piece {
    /// A straight side.
    Line(P2, P2),
    /// A curved side: a cubic Bézier, as [`crate::curve::spline_beziers`] gives.
    Bezier([P2; 4]),
}

/// A closed loop of a letter's outline: each piece starts where the one before ends, and the
/// last ends where the first starts. A letter such as `O` has two.
pub type Contour = Vec<Piece>;

fn font(bold: bool) -> Result<FontRef<'static>, String> {
    FontRef::new(if bold { BOLD } else { REGULAR }).map_err(|e| format!("the built-in font: {e}"))
}

/// Collects a glyph's outline, in font units, and places it in the sketch.
struct Pen<'a> {
    place: &'a dyn Fn(f64, f64) -> P2,
    contours: &'a mut Vec<Contour>,
    open: Contour,
    start: (f64, f64),
    at: (f64, f64),
}

impl Pen<'_> {
    fn line(&mut self, to: (f64, f64)) {
        if (to.0 - self.at.0).abs() > 1e-9 || (to.1 - self.at.1).abs() > 1e-9 {
            let (a, b) = (self.at, to);
            self.open
                .push(Piece::Line((self.place)(a.0, a.1), (self.place)(b.0, b.1)));
        }
        self.at = to;
    }

    fn cubic(&mut self, c1: (f64, f64), c2: (f64, f64), to: (f64, f64)) {
        let at = |p: (f64, f64)| (self.place)(p.0, p.1);
        self.open
            .push(Piece::Bezier([at(self.at), at(c1), at(c2), at(to)]));
        self.at = to;
    }

    fn end(&mut self) {
        self.line(self.start);
        if !self.open.is_empty() {
            self.contours.push(std::mem::take(&mut self.open));
        }
    }
}

fn xy(x: f32, y: f32) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.open.clear();
        self.start = xy(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(xy(x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        // The same curve as a cubic.
        let (c, to, from) = (xy(cx0, cy0), xy(x, y), self.at);
        let toward = |a: (f64, f64)| (a.0 + (c.0 - a.0) * 2.0 / 3.0, a.1 + (c.1 - a.1) * 2.0 / 3.0);
        self.cubic(toward(from), toward(to), to);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.cubic(xy(cx0, cy0), xy(cx1, cy1), xy(x, y));
    }

    fn close(&mut self) {
        self.end();
    }
}

/// The outlines of the text anchored at `at`: line by line, letter by letter. Characters the
/// font lacks are left out ([`TextSpec::check`] refuses them).
pub fn outlines(at: P2, spec: &TextSpec) -> Vec<Contour> {
    by_letter(at, spec)
        .into_iter()
        .flat_map(|(_, contours)| contours)
        .collect()
}

/// [`outlines`], letter by letter: each with its place in the string (counting characters,
/// spaces and line breaks included).
pub fn by_letter(at: P2, spec: &TextSpec) -> Vec<(usize, Vec<Contour>)> {
    let mut letters_drawn = Vec::new();
    let Ok(font) = font(spec.bold) else {
        return letters_drawn;
    };
    let size = Size::unscaled();
    let location = LocationRef::default();
    let metrics = font.metrics(size, location);
    let advances = font.glyph_metrics(size, location);
    let glyphs = font.outline_glyphs();
    let map = font.charmap();
    let cap = metrics
        .cap_height
        .map_or(0.7 * f64::from(metrics.units_per_em), f64::from);
    let scale = spec.height / cap;
    // Descent is negative, below the baseline.
    let line_step = f64::from(metrics.ascent - metrics.descent + metrics.leading);
    let (sin, cos) = spec.angle.to_radians().sin_cos();
    let mut place_in_string = 0;
    for (row, line) in spec.string.split('\n').enumerate() {
        let first = place_in_string;
        place_in_string += line.chars().count() + 1;
        let letters: Vec<_> = line
            .chars()
            .enumerate()
            .filter_map(|(i, c)| map.map(c).map(|g| (first + i, g)))
            .collect();
        let width: f64 = letters
            .iter()
            .map(|(_, g)| f64::from(advances.advance_width(*g).unwrap_or(0.0)))
            .sum();
        let mut x0 = match spec.align {
            Align::Left => 0.0,
            Align::Center => -width / 2.0,
            Align::Right => -width,
        };
        let y0 = -(row as f64) * line_step;
        for (place_of_letter, glyph) in letters {
            let mut contours = Vec::new();
            if let Some(outline) = glyphs.get(glyph) {
                let place = |x: f64, y: f64| {
                    let (u, v) = ((x0 + x) * scale, (y0 + y) * scale);
                    [at[0] + u * cos - v * sin, at[1] + u * sin + v * cos]
                };
                let mut pen = Pen {
                    place: &place,
                    contours: &mut contours,
                    open: Vec::new(),
                    start: (0.0, 0.0),
                    at: (0.0, 0.0),
                };
                // A glyph that cannot be read is left out, like a missing one.
                if outline
                    .draw(DrawSettings::unhinted(size, location), &mut pen)
                    .is_err()
                {
                    continue;
                }
            }
            x0 += f64::from(advances.advance_width(glyph).unwrap_or(0.0));
            if !contours.is_empty() {
                letters_drawn.push((place_of_letter, contours));
            }
        }
    }
    letters_drawn
}

/// The outlines as closed runs of points, `per_curve` straight pieces to a curve.
pub fn polylines(at: P2, spec: &TextSpec, per_curve: usize) -> Vec<Vec<P2>> {
    outlines(at, spec)
        .iter()
        .map(|contour| {
            let mut run = Vec::new();
            for (n, piece) in contour.iter().enumerate() {
                match *piece {
                    Piece::Line(a, b) => {
                        if n == 0 {
                            run.push(a);
                        }
                        run.push(b);
                    }
                    Piece::Bezier(b) => {
                        if n == 0 {
                            run.push(b[0]);
                        }
                        run.extend(
                            (1..=per_curve).map(|i| {
                                crate::curve::bezier_point(&b, i as f64 / per_curve as f64)
                            }),
                        );
                    }
                }
            }
            run
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(piece: &Piece) -> (P2, P2) {
        match *piece {
            Piece::Line(a, b) => (a, b),
            Piece::Bezier(b) => (b[0], b[3]),
        }
    }

    fn bounds(lines: &[Vec<P2>]) -> (P2, P2) {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for p in lines.iter().flatten() {
            for a in 0..2 {
                low[a] = low[a].min(p[a]);
                high[a] = high[a].max(p[a]);
            }
        }
        (low, high)
    }

    #[test]
    fn a_capital_is_as_tall_as_asked_and_sits_on_the_anchor() {
        for bold in [false, true] {
            let spec = TextSpec {
                bold,
                ..TextSpec::new("H", 10.0)
            };
            let (low, high) = bounds(&polylines([3.0, 4.0], &spec, 4));
            assert!((low[1] - 4.0).abs() < 0.01, "{low:?}");
            assert!((high[1] - 14.0).abs() < 0.01, "{high:?}");
            assert!(low[0] > 3.0 && low[0] < 5.0);
        }
    }

    #[test]
    fn contours_are_closed_and_counted_by_letter() {
        // O has an outside and a counter; i has a stem and a dot; a space draws nothing.
        let contours = outlines([0.0, 0.0], &TextSpec::new("O i", 5.0));
        assert_eq!(contours.len(), 4);
        for contour in &contours {
            for (n, piece) in contour.iter().enumerate() {
                let next = &contour[(n + 1) % contour.len()];
                let (end, start) = (ends(piece).1, ends(next).0);
                assert!((end[0] - start[0]).hypot(end[1] - start[1]) < 1e-9);
            }
        }
    }

    #[test]
    fn alignment_angle_and_lines_move_the_letters() {
        let lines = |spec: &TextSpec| bounds(&polylines([0.0, 0.0], spec, 4));
        let left = TextSpec::new("HH", 10.0);
        let right = TextSpec {
            align: Align::Right,
            ..left.clone()
        };
        let center = TextSpec {
            align: Align::Center,
            ..left.clone()
        };
        assert!(lines(&right).1[0] < 0.0);
        let (low, high) = lines(&center);
        assert!((low[0] + high[0]).abs() < 0.01);
        let turned = TextSpec {
            angle: 90.0,
            ..left.clone()
        };
        let (low, high) = lines(&turned);
        assert!(high[0].abs() < 0.01 && (low[0] + 10.0).abs() < 0.01);
        let (low, _) = lines(&TextSpec::new("H\nH", 10.0));
        assert!(low[1] < -10.0, "{low:?}");
    }

    #[test]
    fn features_take_text_unless_it_is_construction() {
        let text = |construction| crate::Entity {
            id: collet_core::EntityId::mint(),
            geom: crate::Geom::Text {
                at: [0.0, 0.0],
                spec: TextSpec::new("A", 5.0),
            },
            construction,
            reference: None,
            follows: None,
        };
        // The letter and its counter.
        assert_eq!(crate::regions(&[text(false)], 1e-7).map(|r| r.len()), Ok(2));
        assert_eq!(
            crate::regions(&[text(true)], 1e-7),
            Err(crate::ProfileError::Empty)
        );
    }

    #[test]
    fn what_cannot_be_drawn_is_refused() {
        assert!(TextSpec::new("Ø5 ±0.1 µm", 3.0).check().is_ok());
        for (spec, word) in [
            (TextSpec::new("A", 0.0), "height"),
            (TextSpec::new("  ", 3.0), "nothing"),
            (TextSpec::new("A\tB", 3.0), "no letter"),
            (TextSpec::new("漢", 3.0), "no letter"),
            (TextSpec::new("x".repeat(501), 3.0), "longer"),
        ] {
            let error = spec.check().expect_err(&spec.string);
            assert!(error.contains(word), "{error}");
        }
    }
}
