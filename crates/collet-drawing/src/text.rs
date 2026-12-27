//! What a dimension says (ASME Y14.5 style): numbers in the drawing's units, tolerances and
//! fits, and the note of a hole.

use collet_core::Unit;
use collet_doc::DimensionText;

use crate::fits::limits;

/// The text of a dimension, in the parts that are laid out differently.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    /// The lines, top first: the value, or each line of a hole note.
    pub lines: Vec<String>,
    /// Two smaller figures after the first line, the upper over the lower: deviations or
    /// limits.
    pub stack: Option<(String, String)>,
    /// In a box: a basic dimension.
    pub boxed: bool,
}

/// What kind of figure a value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Figure {
    /// A length.
    Length,
    /// A diameter.
    Diameter,
    /// A radius.
    Radius,
    /// An angle, degrees.
    Angle,
    /// A chamfer with its angle in thousandths of a degree.
    Chamfer(i64),
}

/// The decimal places a unit is written with when none are asked for.
pub fn default_precision(unit: Unit) -> u8 {
    match unit {
        Unit::In => 3,
        Unit::Ft => 4,
        Unit::Cm => 3,
        Unit::M => 4,
        Unit::Um => 0,
        _ => 2,
    }
}

/// Inch drawings keep trailing zeros and drop the zero before the point; metric ones do the
/// opposite.
fn inch_style(unit: Unit) -> bool {
    matches!(unit, Unit::In | Unit::Ft)
}

fn figures(value: f64, precision: u8, pad: bool, leading_zero: bool) -> String {
    let mut text = format!("{value:.*}", usize::from(precision));
    if !pad && text.contains('.') {
        text = text.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    if text.trim_start_matches(['-', '0', '.']).is_empty() {
        // Not "-0".
        text = text.trim_start_matches('-').to_owned();
    }
    if !leading_zero {
        if let Some(rest) = text.strip_prefix("0.") {
            text = format!(".{rest}");
        } else if let Some(rest) = text.strip_prefix("-0.") {
            text = format!("-.{rest}");
        }
    }
    text
}

/// A length of `mm` millimetres as written on a drawing in `unit`.
pub fn length(mm: f64, unit: Unit, precision: Option<u8>) -> String {
    let inch = inch_style(unit);
    let places = precision.unwrap_or_else(|| default_precision(unit)).min(8);
    figures(mm / unit.scale(), places, inch, !inch)
}

/// An angle of `degrees`.
pub fn angle(degrees: f64, precision: Option<u8>) -> String {
    format!(
        "{}°",
        figures(degrees, precision.unwrap_or(2).min(8), false, true)
    )
}

/// A deviation, always signed unless it is zero.
fn signed(mm: f64, unit: Unit, places: u8) -> String {
    if mm == 0.0 {
        return "0".to_owned();
    }
    let inch = inch_style(unit);
    let text = figures(mm.abs() / unit.scale(), places, inch, !inch);
    format!("{}{text}", if mm < 0.0 { "-" } else { "+" })
}

/// What a dimension of `value` (millimetres or degrees) says.
///
/// Fails if a fit cannot be looked up: the class is unknown or the size is over 500 mm.
pub fn write(
    value: f64,
    figure: Figure,
    unit: Unit,
    text: &DimensionText,
) -> Result<Written, String> {
    let is_angle = figure == Figure::Angle;
    let number = |v: f64| {
        if is_angle {
            angle(v, text.precision)
        } else {
            length(v, unit, text.precision)
        }
    };
    let places = text
        .precision
        .unwrap_or_else(|| if is_angle { 2 } else { default_precision(unit) })
        .min(8);
    let deviation = |v: f64, places: u8| {
        if is_angle {
            let text = signed(v, Unit::Mm, places);
            if v == 0.0 { text } else { format!("{text}°") }
        } else {
            signed(v, unit, places)
        }
    };
    let symbol = match figure {
        Figure::Diameter => "⌀",
        Figure::Radius => "R",
        _ => "",
    };
    let mut out = Written::default();
    let mut main = format!("{symbol}{}", number(value));
    if let Figure::Chamfer(thousandths) = figure {
        let at = angle(thousandths as f64 / 1000.0, None);
        main = format!("{main} × {at}");
    }
    if let Some(tolerance) = &text.tolerance {
        match tolerance.kind.as_str() {
            "symmetric" => {
                let by = number(tolerance.upper.abs());
                main = format!("{main} ±{by}");
            }
            "deviation" => {
                out.stack = Some((
                    deviation(tolerance.upper, places),
                    deviation(tolerance.lower, places),
                ));
            }
            "limits" => {
                main = symbol.to_owned();
                out.stack = Some((
                    number(value + tolerance.upper),
                    number(value + tolerance.lower),
                ));
            }
            "basic" => out.boxed = true,
            "min" => main.push_str(" MIN"),
            "max" => main.push_str(" MAX"),
            "fit" => {
                let show = tolerance.show.as_str();
                if show != "limits" {
                    main = format!("{main} {}", tolerance.class);
                }
                if matches!(show, "limits" | "both") {
                    let found = limits(value, &tolerance.class)?;
                    // Micrometres must not be rounded away.
                    let places = places.max(if inch_style(unit) { 4 } else { 3 });
                    out.stack = Some((
                        deviation(found.upper, places),
                        deviation(found.lower, places),
                    ));
                } else {
                    for class in tolerance.class.split('/') {
                        limits(value, class)?;
                    }
                }
            }
            other => return Err(format!("`{other}` is not a tolerance this version knows")),
        }
    }
    let mut line = format!("{}{main}{}", text.prefix, text.suffix);
    if text.reference {
        line = format!("({line})");
    }
    out.lines = vec![line];
    Ok(out)
}

/// The thread of a tapped hole, as a note names it.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadNote {
    /// The screw size, such as `M6` or `#6-32`.
    pub size: String,
    /// The pitch of a metric thread, millimetres.
    pub pitch: Option<f64>,
    /// How deep the thread goes; `None` with the hole.
    pub depth: Option<f64>,
}

/// What a hole callout says about one hole; lengths are millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct HoleNote {
    /// How many holes are like this one.
    pub count: usize,
    /// The hole's own diameter (the tap drill of a tapped hole).
    pub diameter: f64,
    /// Its depth; `None` goes through.
    pub depth: Option<f64>,
    /// What the end says instead of a depth, such as `UP TO NEXT`.
    pub end: Option<String>,
    /// Counterbore diameter and depth.
    pub bore: Option<(f64, f64)>,
    /// Countersink diameter and included angle in degrees.
    pub sink: Option<(f64, f64)>,
    /// A countersink where the hole leaves.
    pub far_sink: Option<(f64, f64)>,
    /// Its thread.
    pub thread: Option<ThreadNote>,
    /// The screw of a self-clinching nut's hole.
    pub pem: Option<String>,
}

/// The note of a hole, ASME Y14.5 style, one line per feature of it.
pub fn hole_note(hole: &HoleNote, unit: Unit, text: &DimensionText) -> Written {
    let n = |mm: f64| length(mm, unit, text.precision);
    let end = match (&hole.end, hole.depth) {
        (Some(end), _) => end.clone(),
        (None, Some(depth)) => format!("↧{}", n(depth)),
        (None, None) => "THRU".to_owned(),
    };
    let mut lines = vec![format!("⌀{} {end}", n(hole.diameter))];
    if let Some(thread) = &hole.thread {
        let name = match thread.pitch {
            Some(pitch) => format!("{}X{} - 6H", thread.size, length(pitch, Unit::Mm, Some(2))),
            None => format!("{} UNC - 2B", thread.size),
        };
        let deep = match thread.depth {
            Some(depth) => format!("↧{}", n(depth)),
            None => end.clone(),
        };
        lines.push(format!("{name} {deep}"));
    }
    if let Some((diameter, depth)) = hole.bore {
        lines.push(format!("⌴ ⌀{} ↧{}", n(diameter), n(depth)));
    }
    let sink = |(d, a): (f64, f64)| format!("⌵ ⌀{} × {}", n(d), angle(a, None));
    if let Some(s) = hole.sink {
        lines.push(sink(s));
    }
    if let Some(s) = hole.far_sink {
        lines.push(format!("FAR SIDE {}", sink(s)));
    }
    if let Some(size) = &hole.pem {
        lines.push(format!("FOR PEM NUT {size}"));
    }
    if hole.count > 1 {
        lines[0] = format!("{}X {}", hole.count, lines[0]);
    }
    if !text.prefix.is_empty() {
        lines[0] = format!("{}{}", text.prefix, lines[0]);
    }
    if let Some(last) = lines.last_mut() {
        last.push_str(&text.suffix);
    }
    Written {
        lines,
        stack: None,
        boxed: false,
    }
}

#[cfg(test)]
mod tests {
    use collet_doc::Tolerance;

    use super::*;

    fn with(kind: &str, upper: f64, lower: f64, class: &str, show: &str) -> DimensionText {
        DimensionText {
            tolerance: Some(Tolerance {
                kind: kind.to_owned(),
                upper,
                lower,
                class: class.to_owned(),
                show: show.to_owned(),
                extra: Default::default(),
            }),
            ..DimensionText::default()
        }
    }

    fn said(value: f64, figure: Figure, unit: Unit, text: &DimensionText) -> String {
        let w = write(value, figure, unit, text).expect("writes");
        match w.stack {
            Some((up, low)) => format!("{} [{up}|{low}]", w.lines[0]),
            None => w.lines[0].clone(),
        }
    }

    #[test]
    fn metric_drops_zeros_and_inch_keeps_them() {
        let plain = DimensionText::default();
        assert_eq!(said(25.0, Figure::Length, Unit::Mm, &plain), "25");
        assert_eq!(said(0.5, Figure::Radius, Unit::Mm, &plain), "R0.5");
        assert_eq!(said(12.7, Figure::Diameter, Unit::In, &plain), "⌀.500");
        assert_eq!(said(90.0, Figure::Angle, Unit::In, &plain), "90°");
        assert_eq!(
            said(2.0, Figure::Chamfer(45_000), Unit::Mm, &plain),
            "2 × 45°"
        );
    }

    #[test]
    fn tolerances_and_fits() {
        let mm = |v: f64, t: &DimensionText| said(v, Figure::Diameter, Unit::Mm, t);
        assert_eq!(mm(10.0, &with("symmetric", 0.1, 0.0, "", "")), "⌀10 ±0.1");
        assert_eq!(
            mm(10.0, &with("deviation", 0.2, -0.1, "", "")),
            "⌀10 [+0.2|-0.1]"
        );
        assert_eq!(mm(10.0, &with("limits", 0.2, -0.1, "", "")), "⌀ [10.2|9.9]");
        assert_eq!(mm(25.0, &with("fit", 0.0, 0.0, "H7", "")), "⌀25 H7");
        assert_eq!(
            mm(25.0, &with("fit", 0.0, 0.0, "H7", "both")),
            "⌀25 H7 [+0.021|0]"
        );
        assert_eq!(
            mm(25.0, &with("fit", 0.0, 0.0, "g6", "limits")),
            "⌀25 [-0.007|-0.02]"
        );
        assert_eq!(mm(25.0, &with("fit", 0.0, 0.0, "H7/g6", "")), "⌀25 H7/g6");
        assert!(
            write(
                600.0,
                Figure::Diameter,
                Unit::Mm,
                &with("fit", 0.0, 0.0, "H7", "")
            )
            .is_err()
        );
        let mut reference = DimensionText {
            reference: true,
            prefix: "2X ".to_owned(),
            ..DimensionText::default()
        };
        assert_eq!(mm(5.0, &reference), "(2X ⌀5)");
        reference.reference = false;
        reference.suffix = " TYP".to_owned();
        assert_eq!(mm(5.0, &reference), "2X ⌀5 TYP");
    }

    #[test]
    fn a_hole_note_lists_its_parts() {
        let hole = HoleNote {
            count: 4,
            diameter: 6.6,
            depth: None,
            end: None,
            bore: Some((11.0, 6.8)),
            sink: None,
            far_sink: Some((8.0, 90.0)),
            thread: None,
            pem: None,
        };
        assert_eq!(
            hole_note(&hole, Unit::Mm, &DimensionText::default()).lines,
            ["4X ⌀6.6 THRU", "⌴ ⌀11 ↧6.8", "FAR SIDE ⌵ ⌀8 × 90°"]
        );
        let tapped = HoleNote {
            count: 1,
            diameter: 5.0,
            depth: Some(12.0),
            bore: None,
            far_sink: None,
            thread: Some(ThreadNote {
                size: "M6".to_owned(),
                pitch: Some(1.0),
                depth: Some(10.0),
            }),
            ..hole
        };
        assert_eq!(
            hole_note(&tapped, Unit::Mm, &DimensionText::default()).lines,
            ["⌀5 ↧12", "M6X1 - 6H ↧10"]
        );
    }
}
