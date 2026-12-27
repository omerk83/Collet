//! ISO 286 limits and fits: how far the limits of a hole or shaft of a class such as `H7` or
//! `g6` are from its nominal size. Sizes up to 500 mm, grades IT5 to IT11.
//!
//! The tables are those of ISO 286-1 (standard tolerance grades and fundamental deviations),
//! in micrometres.

/// The upper end of each size range, millimetres; a range is over the one before up to and
/// including its own.
const RANGES: [f64; 13] = [
    3.0, 6.0, 10.0, 18.0, 30.0, 50.0, 80.0, 120.0, 180.0, 250.0, 315.0, 400.0, 500.0,
];

/// IT4 to IT11 for each range of [`RANGES`].
const IT: [[i32; 13]; 8] = [
    [3, 4, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20],
    [4, 5, 6, 8, 9, 11, 13, 15, 18, 20, 23, 25, 27],
    [6, 8, 9, 11, 13, 16, 19, 22, 25, 29, 32, 36, 40],
    [10, 12, 15, 18, 21, 25, 30, 35, 40, 46, 52, 57, 63],
    [14, 18, 22, 27, 33, 39, 46, 54, 63, 72, 81, 89, 97],
    [25, 30, 36, 43, 52, 62, 74, 87, 100, 115, 130, 140, 155],
    [40, 48, 58, 70, 84, 100, 120, 140, 160, 185, 210, 230, 250],
    [60, 75, 90, 110, 130, 160, 190, 220, 250, 290, 320, 360, 400],
];

// The deviation nearer the size of each shaft letter. `d` to `g` are upper deviations
// (negative); `k` to `p` lower ones.
const D: [i32; 13] = [
    -20, -30, -40, -50, -65, -80, -100, -120, -145, -170, -190, -210, -230,
];
const E: [i32; 13] = [
    -14, -20, -25, -32, -40, -50, -60, -72, -85, -100, -110, -125, -135,
];
const F: [i32; 13] = [
    -6, -10, -13, -16, -20, -25, -30, -36, -43, -50, -56, -62, -68,
];
const G: [i32; 13] = [-2, -4, -5, -6, -7, -9, -10, -12, -14, -15, -17, -18, -20];
/// `k` in grades IT4 to IT7; zero in the others.
const K: [i32; 13] = [0, 1, 1, 1, 2, 2, 2, 3, 3, 4, 4, 4, 5];
const M: [i32; 13] = [2, 4, 6, 7, 8, 9, 11, 13, 15, 17, 20, 21, 23];
const N: [i32; 13] = [4, 8, 10, 12, 15, 17, 20, 23, 27, 31, 34, 37, 40];
const P: [i32; 13] = [6, 12, 15, 18, 22, 26, 32, 37, 43, 50, 56, 62, 68];

/// `r` and `s` have narrower ranges above 50 mm: the upper end, then `r` and `s`.
const RS: [(f64, i32, i32); 22] = [
    (3.0, 10, 14),
    (6.0, 15, 19),
    (10.0, 19, 23),
    (18.0, 23, 28),
    (30.0, 28, 35),
    (50.0, 34, 43),
    (65.0, 41, 53),
    (80.0, 43, 59),
    (100.0, 51, 71),
    (120.0, 54, 79),
    (140.0, 63, 92),
    (160.0, 65, 100),
    (180.0, 68, 108),
    (200.0, 77, 122),
    (225.0, 80, 130),
    (250.0, 84, 140),
    (280.0, 94, 158),
    (315.0, 98, 170),
    (355.0, 108, 190),
    (400.0, 114, 208),
    (450.0, 126, 232),
    (500.0, 132, 252),
];

/// The limits of one class at one size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// How far the largest size is above the nominal, millimetres (negative: below).
    pub upper: f64,
    /// The same for the smallest size.
    pub lower: f64,
    /// True for a hole (a capital letter).
    pub hole: bool,
}

/// The limits of `class`, such as `H7`, `JS9` or `k6`, at the nominal size `size`
/// (millimetres).
pub fn limits(size: f64, class: &str) -> Result<Limits, String> {
    let split = class
        .find(|c: char| c.is_ascii_digit())
        .ok_or_else(|| format!("`{class}` has no grade, as in H7 or g6"))?;
    let (letters, grade) = class.split_at(split);
    let grade: usize = grade
        .parse()
        .ok()
        .filter(|g| (5..=11).contains(g))
        .ok_or_else(|| format!("`{class}`: grades 5 to 11 are known"))?;
    if !(size > 0.0 && size <= 500.0) {
        return Err(format!("fits are known up to 500 mm, not for {size} mm"));
    }
    // A size that is a range's end to within rounding belongs to that range.
    let at = |end: f64| size <= end + 1e-6;
    let range = RANGES.iter().position(|end| at(*end)).unwrap_or(12);
    let it = IT[grade - 4][range];
    // The difference to the next finer grade, which some holes add.
    let delta = if range == 0 {
        0
    } else {
        it - IT[grade - 5][range]
    };
    let hole = letters.chars().all(|c| c.is_ascii_uppercase());
    let shaft = letters.chars().all(|c| c.is_ascii_lowercase());
    if letters.is_empty() || !(hole || shaft) {
        return Err(format!(
            "`{class}`: a capital letter is a hole, a small one a shaft"
        ));
    }
    let lower = letters.to_ascii_lowercase();
    let rs = || RS.iter().find(|r| at(r.0)).copied().unwrap_or(RS[21]);
    let clearance = |table: &[i32; 13]| table[range];
    let (upper, low) = match lower.as_str() {
        "js" => {
            let half = f64::from(it) / 2.0;
            return Ok(Limits {
                upper: half / 1000.0,
                lower: -half / 1000.0,
                hole,
            });
        }
        "d" | "e" | "f" | "g" | "h" => {
            let es = match lower.as_str() {
                "d" => clearance(&D),
                "e" => clearance(&E),
                "f" => clearance(&F),
                "g" => clearance(&G),
                _ => 0,
            };
            // A hole mirrors the shaft of its letter.
            if hole { (-es + it, -es) } else { (es, es - it) }
        }
        "k" | "m" | "n" | "p" | "r" | "s" => {
            let ei = match lower.as_str() {
                "k" if grade <= 7 || hole => K[range],
                "k" => 0,
                "m" => M[range],
                "n" => N[range],
                "p" => P[range],
                "r" => rs().1,
                _ => rs().2,
            };
            if !hole {
                (ei + it, ei)
            } else {
                let es = match lower.as_str() {
                    "k" | "m" | "n" if grade <= 8 => {
                        // The one exception of the standard's table.
                        if lower == "m" && grade == 6 && size > 250.0 && !at(250.0) && at(315.0) {
                            -9
                        } else {
                            -ei + delta
                        }
                    }
                    "n" if range > 0 => 0,
                    "n" => -ei,
                    "p" | "r" | "s" if grade <= 7 => -ei + delta,
                    "p" | "r" | "s" => -ei,
                    _ => return Err(format!("there is no class `{class}`")),
                };
                (es, es - it)
            }
        }
        _ => {
            return Err(format!(
                "`{class}`: the letters known are D, E, F, G, H, JS, K, M, N, P, R and S"
            ));
        }
    };
    Ok(Limits {
        upper: f64::from(upper) / 1000.0,
        lower: f64::from(low) / 1000.0,
        hole,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_fits_match_the_standard() {
        for (size, class, upper, lower) in [
            (25.0, "H7", 21.0, 0.0),
            (25.0, "g6", -7.0, -20.0),
            (25.0, "k6", 15.0, 2.0),
            (25.0, "K7", 6.0, -15.0),
            (25.0, "M7", 0.0, -21.0),
            (25.0, "N7", -7.0, -28.0),
            (25.0, "P7", -14.0, -35.0),
            (25.0, "P6", -18.0, -31.0),
            (10.0, "f7", -13.0, -28.0),
            (10.0, "h9", 0.0, -36.0),
            (40.0, "n6", 33.0, 17.0),
            (50.0, "p6", 42.0, 26.0),
            (100.0, "s6", 93.0, 71.0),
            (100.0, "H11", 220.0, 0.0),
            (8.0, "JS7", 7.5, -7.5),
            (12.0, "E9", 75.0, 32.0),
            (3.0, "K7", 0.0, -10.0),
            (280.0, "M6", -9.0, -41.0),
            (20.0, "N9", 0.0, -52.0),
        ] {
            let found = limits(size, class).unwrap_or_else(|e| panic!("{class}: {e}"));
            let got = [found.upper * 1000.0, found.lower * 1000.0];
            assert!(
                (got[0] - upper).abs() < 1e-9 && (got[1] - lower).abs() < 1e-9,
                "{size} {class}: {got:?}"
            );
        }
    }

    #[test]
    fn what_is_not_in_the_tables_is_refused() {
        for (size, class) in [
            (600.0, "H7"),
            (0.0, "H7"),
            (10.0, "H"),
            (10.0, "7"),
            (10.0, "H4"),
            (10.0, "Q7"),
            (10.0, "Hg7"),
        ] {
            assert!(limits(size, class).is_err(), "{size} {class}");
        }
    }
}
