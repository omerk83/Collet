//! Section lining: thin parallel lines filling the faces a cut leaves (ASME Y14.3).

use collet_kernel_api::geom::P2;

use crate::draw::CentreLine;

/// How the lining of a material looks (the usual ANSI patterns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// Single lines: iron, and whatever has no pattern of its own.
    General,
    /// Lines in pairs.
    Steel,
    /// Full and dashed lines in turn: copper, brass and bronze.
    Copper,
    /// Lines both ways: plastics and rubber.
    Plastic,
    /// Full lines with dashed ones across them: aluminium and magnesium.
    Aluminium,
}

impl Pattern {
    /// The pattern for a material called `name`.
    pub fn of(name: Option<&str>) -> Pattern {
        let name = name.unwrap_or_default().to_ascii_lowercase();
        let any = |words: &[&str]| words.iter().any(|w| name.contains(w));
        if any(&["alum", "magnesium"]) {
            Pattern::Aluminium
        } else if any(&["steel", "stainless"]) {
            Pattern::Steel
        } else if any(&["brass", "bronze", "copper"]) {
            Pattern::Copper
        } else if any(&[
            "abs", "pla", "petg", "nylon", "plastic", "rubber", "delrin", "acetal", "polycarb",
            "peek", "tpu", "resin", "asa",
        ]) && !any(&["plate", "platinum"])
        {
            Pattern::Plastic
        } else {
            Pattern::General
        }
    }
}

/// The lining of the area inside `boundary` in `pattern`: lines at 45 degrees plus `turn`,
/// `spacing` apart.
pub fn lining(boundary: &[[P2; 2]], pattern: Pattern, turn: f64, spacing: f64) -> Vec<CentreLine> {
    let main = 45.0 + turn;
    let across = main + 90.0;
    match pattern {
        Pattern::General => hatch(boundary, main, spacing),
        Pattern::Steel => [0.0, 0.25]
            .iter()
            .flat_map(|by| shifted(boundary, main, 1.5 * spacing, by * spacing))
            .collect(),
        Pattern::Copper => {
            let mut out = shifted(boundary, main, 2.0 * spacing, 0.0);
            out.extend(dashed(
                shifted(boundary, main, 2.0 * spacing, spacing),
                spacing,
            ));
            out
        }
        Pattern::Plastic => {
            let mut out = hatch(boundary, main, 1.5 * spacing);
            out.extend(hatch(boundary, across, 1.5 * spacing));
            out
        }
        Pattern::Aluminium => {
            let mut out = hatch(boundary, main, spacing);
            out.extend(dashed(hatch(boundary, across, 2.0 * spacing), spacing));
            out
        }
    }
}

/// Each line cut into dashes `length` long with half that between them.
fn dashed(lines: Vec<CentreLine>, length: f64) -> Vec<CentreLine> {
    let mut out = Vec::new();
    for line in lines {
        let by = [line.to[0] - line.from[0], line.to[1] - line.from[1]];
        let long = by[0].hypot(by[1]);
        let mut at = 0.0;
        while at < long && length > 0.0 {
            let point = |s: f64| {
                [
                    line.from[0] + by[0] * s / long,
                    line.from[1] + by[1] * s / long,
                ]
            };
            out.push(CentreLine {
                from: point(at),
                to: point((at + length).min(long)),
            });
            at += 1.5 * length;
        }
    }
    out
}

/// The lines at `degrees` to the sheet's `x`, `spacing` apart, that fill the area inside
/// `boundary`: the sides, in any order, of closed outlines. Outlines within outlines are
/// holes. The lines are placed from the origin, so those of one part line up across its faces.
pub fn hatch(boundary: &[[P2; 2]], degrees: f64, spacing: f64) -> Vec<CentreLine> {
    shifted(boundary, degrees, spacing, 0.0)
}

/// [`hatch`] with every line moved `shift` to its left.
fn shifted(boundary: &[[P2; 2]], degrees: f64, spacing: f64, shift: f64) -> Vec<CentreLine> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |p: P2| [p[0] * cos + p[1] * sin, p[1] * cos - p[0] * sin];
    let back = |p: P2| [p[0] * cos - p[1] * sin, p[1] * cos + p[0] * sin];
    let sides: Vec<[P2; 2]> = boundary.iter().map(|s| [turn(s[0]), turn(s[1])]).collect();
    let low = sides
        .iter()
        .flatten()
        .map(|p| p[1])
        .fold(f64::MAX, f64::min);
    let high = sides
        .iter()
        .flatten()
        .map(|p| p[1])
        .fold(f64::MIN, f64::max);
    let lines = (high - low) / spacing;
    // A face far larger than its sheet, or nothing at all.
    if !(spacing > 0.0 && (0.0..=10_000.0).contains(&lines)) {
        return Vec::new();
    }
    let mut out = Vec::new();
    // Half a step off, so that no line runs along the faces' usual level sides.
    let mut k = ((low - shift) / spacing - 0.5).ceil();
    while (k + 0.5) * spacing + shift < high {
        let y = (k + 0.5) * spacing + shift;
        let mut crossings: Vec<f64> = sides
            .iter()
            .filter(|[a, b]| (a[1] > y) != (b[1] > y))
            .map(|[a, b]| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
            .collect();
        crossings.sort_by(f64::total_cmp);
        for pair in crossings.chunks_exact(2) {
            if pair[1] - pair[0] > 1e-6 {
                out.push(CentreLine {
                    from: back([pair[0], y]),
                    to: back([pair[1], y]),
                });
            }
        }
        k += 1.0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(low: f64, high: f64) -> Vec<[P2; 2]> {
        let c = [[low, low], [high, low], [high, high], [low, high]];
        (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect()
    }

    #[test]
    fn materials_have_their_own_lining() {
        for (name, pattern) in [
            (Some("Aluminium 6061-T6"), Pattern::Aluminium),
            (Some("Stainless steel 304"), Pattern::Steel),
            (Some("Brass C360"), Pattern::Copper),
            (Some("PLA"), Pattern::Plastic),
            (Some("Titanium"), Pattern::General),
            (None, Pattern::General),
        ] {
            assert_eq!(Pattern::of(name), pattern, "{name:?}");
        }
        let square = square(0.0, 10.0);
        let count = |p| lining(&square, p, 0.0, 1.0).len();
        assert!(count(Pattern::Plastic) > count(Pattern::General));
        assert!(count(Pattern::Copper) > count(Pattern::General));
    }

    #[test]
    fn the_lines_times_their_spacing_give_the_area_and_leave_holes_empty() {
        let mut ring = square(0.0, 10.0);
        ring.extend(square(3.0, 7.0));
        let lines = hatch(&ring, 45.0, 0.01);
        let length: f64 = lines
            .iter()
            .map(|l| (l.to[0] - l.from[0]).hypot(l.to[1] - l.from[1]))
            .sum();
        assert!((length * 0.01 - 84.0).abs() < 0.5, "{}", length * 0.01);
        assert!(hatch(&[], 45.0, 1.0).is_empty());
        assert!(hatch(&ring, 45.0, 0.0).is_empty());
    }
}
