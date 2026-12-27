//! The structural profile library: ISO and European metric sections.
//!
//! A designation is the profile's name everywhere (`SHS 40x40x3`). Outlines are in the
//! cross-section's own axes, millimetres, centred on the bounding box: `x` is the width and
//! `y` the height.
//!
//! - `SHS`, `RHS`: cold-formed hollow sections, EN 10219-2 (outer corner radius 2 t up to
//!   6 mm wall, 2.5 t up to 10 mm; inner radius one wall less).
//! - `CHS`: circular tubes, ISO 4200 sizes (outer diameter x wall).
//! - `L`: equal angles, EN 10056-1 (root radius from the table, toe radius half of it).
//! - `UPE`: parallel flange channels, EN 10365.
//! - `FB`: flat bar (width x thickness).

use collet_core::EntityId;
use collet_sketch::{Loop, P2, Path, Segment};

/// Every designation, grouped by kind.
pub(crate) const SIZES: &[&str] = &[
    "SHS 20x20x2",
    "SHS 25x25x2",
    "SHS 30x30x2",
    "SHS 30x30x3",
    "SHS 40x40x2",
    "SHS 40x40x3",
    "SHS 40x40x4",
    "SHS 50x50x3",
    "SHS 50x50x4",
    "SHS 50x50x5",
    "SHS 60x60x3",
    "SHS 60x60x4",
    "SHS 60x60x5",
    "SHS 80x80x4",
    "SHS 80x80x5",
    "SHS 80x80x6",
    "SHS 100x100x4",
    "SHS 100x100x5",
    "SHS 100x100x6",
    "SHS 100x100x8",
    "RHS 40x20x2",
    "RHS 50x30x3",
    "RHS 60x40x3",
    "RHS 60x40x4",
    "RHS 80x40x3",
    "RHS 80x40x4",
    "RHS 100x50x4",
    "RHS 100x50x5",
    "RHS 120x60x5",
    "CHS 21.3x2.6",
    "CHS 26.9x2.6",
    "CHS 33.7x2.6",
    "CHS 42.4x2.6",
    "CHS 48.3x3.2",
    "CHS 60.3x3.2",
    "CHS 76.1x3.2",
    "CHS 88.9x4",
    "CHS 114.3x4",
    "L 20x20x3",
    "L 25x25x3",
    "L 30x30x3",
    "L 40x40x4",
    "L 50x50x5",
    "L 60x60x6",
    "L 70x70x7",
    "L 80x80x8",
    "L 100x100x10",
    "UPE 80",
    "UPE 100",
    "UPE 120",
    "UPE 140",
    "UPE 160",
    "UPE 180",
    "UPE 200",
    "FB 20x5",
    "FB 30x5",
    "FB 40x5",
    "FB 50x6",
    "FB 60x8",
    "FB 80x8",
    "FB 100x10",
];

/// A cross-section: one outline and its holes, as drawn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Section {
    /// Counter-clockwise.
    pub outer: Vec<Path>,
    /// Clockwise.
    pub holes: Vec<Vec<Path>>,
}

/// `(height, flange width, web, flange, root radius)`.
fn upe(height: &str) -> Option<[f64; 5]> {
    Some(match height {
        "80" => [80.0, 50.0, 4.0, 7.0, 10.0],
        "100" => [100.0, 55.0, 4.5, 7.5, 10.0],
        "120" => [120.0, 60.0, 5.0, 8.0, 12.0],
        "140" => [140.0, 65.0, 5.0, 9.0, 12.0],
        "160" => [160.0, 70.0, 5.5, 9.5, 12.0],
        "180" => [180.0, 75.0, 5.5, 10.5, 12.0],
        "200" => [200.0, 80.0, 6.0, 11.0, 13.0],
        _ => return None,
    })
}

/// The root radius of an equal angle by its leg.
fn angle_root(leg: f64) -> f64 {
    match leg as u32 {
        0..=25 => 3.5,
        26..=30 => 5.0,
        31..=40 => 6.0,
        41..=50 => 7.0,
        51..=60 => 8.0,
        61..=70 => 9.0,
        71..=80 => 10.0,
        _ => 12.0,
    }
}

/// The section of a designation from [`SIZES`].
pub(crate) fn section(designation: &str) -> Option<Section> {
    if !SIZES.contains(&designation) {
        return None;
    }
    let (kind, size) = designation.split_once(' ')?;
    if kind == "UPE" {
        let [h, b, web, flange, r] = upe(size)?;
        let points = [
            ([0.0, 0.0], 0.0),
            ([b, 0.0], 0.0),
            ([b, flange], 0.0),
            ([web, flange], r),
            ([web, h - flange], r),
            ([b, h - flange], 0.0),
            ([b, h], 0.0),
            ([0.0, h], 0.0),
        ];
        return Some(solid(rounded(&centred(&points, b, h))));
    }
    let numbers: Vec<f64> = size
        .split('x')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    Some(match (kind, &numbers[..]) {
        ("SHS" | "RHS", &[w, h, t]) => {
            let outer = if t <= 6.0 { 2.0 * t } else { 2.5 * t };
            let mut hole = rectangle(w - 2.0 * t, h - 2.0 * t, outer - t);
            hole.reverse();
            Section {
                outer: rounded(&rectangle(w, h, outer)),
                holes: vec![rounded(&hole)],
            }
        }
        ("CHS", &[d, t]) => Section {
            outer: vec![circle(d / 2.0)],
            holes: vec![vec![circle(d / 2.0 - t)]],
        },
        ("L", &[leg, _, t]) => {
            let root = angle_root(leg);
            let toe = root / 2.0;
            let points = [
                ([0.0, 0.0], 0.0),
                ([leg, 0.0], 0.0),
                ([leg, t], toe.min(t)),
                ([t, t], root),
                ([t, leg], toe.min(t)),
                ([0.0, leg], 0.0),
            ];
            solid(rounded(&centred(&points, leg, leg)))
        }
        ("FB", &[w, t]) => solid(rounded(&rectangle(w, t, 0.0))),
        _ => return None,
    })
}

fn solid(outer: Vec<Path>) -> Section {
    Section {
        outer,
        holes: Vec::new(),
    }
}

fn circle(radius: f64) -> Path {
    Path::Circle {
        center: [0.0, 0.0],
        radius,
    }
}

/// A polygon's corners, counter-clockwise, each with the radius it is rounded by.
type Corners = Vec<(P2, f64)>;

fn centred(points: &[(P2, f64)], width: f64, height: f64) -> Corners {
    points
        .iter()
        .map(|&([x, y], r)| ([x - width / 2.0, y - height / 2.0], r))
        .collect()
}

fn rectangle(width: f64, height: f64, radius: f64) -> Corners {
    centred(
        &[
            ([0.0, 0.0], radius),
            ([width, 0.0], radius),
            ([width, height], radius),
            ([0.0, height], radius),
        ],
        width,
        height,
    )
}

/// A corner's two tangent points and, if it is rounded, its arc's centre and direction.
type Turned = (P2, P2, Option<(P2, bool)>);

/// The lines and arcs round a polygon with its corners rounded.
fn rounded(corners: &[(P2, f64)]) -> Vec<Path> {
    let n = corners.len();
    let unit = |from: P2, to: P2| {
        let d = [to[0] - from[0], to[1] - from[1]];
        let len = d[0].hypot(d[1]);
        [d[0] / len, d[1] / len]
    };
    // Each corner's two tangent points and, if it is rounded, its arc.
    let turned: Vec<Turned> = (0..n)
        .map(|i| {
            let (at, radius) = corners[i];
            if radius <= 0.0 {
                return (at, at, None);
            }
            let into = unit(corners[(i + n - 1) % n].0, at);
            let out = unit(at, corners[(i + 1) % n].0);
            let cross = into[0] * out[1] - into[1] * out[0];
            let dot = into[0] * out[0] + into[1] * out[1];
            let back = radius * (cross.abs().atan2(dot) / 2.0).tan();
            let start = [at[0] - into[0] * back, at[1] - into[1] * back];
            let end = [at[0] + out[0] * back, at[1] + out[1] * back];
            let side = cross.signum();
            let center = [
                start[0] - into[1] * radius * side,
                start[1] + into[0] * radius * side,
            ];
            (start, end, Some((center, cross > 0.0)))
        })
        .collect();
    let mut paths = Vec::new();
    for i in 0..n {
        let (from, to, arc) = turned[i];
        if let Some((center, ccw)) = arc {
            paths.push(Path::Arc {
                center,
                from,
                to,
                ccw,
            });
        }
        let next = turned[(i + 1) % n].0;
        if (next[0] - to[0]).hypot(next[1] - to[1]) > 1e-9 {
            paths.push(Path::Line { from: to, to: next });
        }
    }
    paths
}

/// The loop of `paths` with its sides called `e_<stem>x0`, `x1`, ...: the faces a member
/// sweeps from them are named after the line it follows.
pub(crate) fn named_loop(paths: &[Path], stem: &str, first: &mut usize) -> Option<Loop> {
    let segments = paths
        .iter()
        .map(|path| {
            let entity = EntityId::parse(&format!("e_{stem}x{first}")).ok()?;
            *first += 1;
            Some(Segment {
                entity,
                path: path.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Loop { segments })
}

/// The flat sides of a section's outer outline: the segment's number (the `n` of the face
/// `side/e_<line>x<n>`), its outward normal and how far it is from the middle.
pub fn flat_sides(designation: &str) -> Vec<(usize, P2, f64)> {
    let Some(section) = section(designation) else {
        return Vec::new();
    };
    section
        .outer
        .iter()
        .enumerate()
        .filter_map(|(n, path)| {
            let Path::Line { from, to } = *path else {
                return None;
            };
            let run = [to[0] - from[0], to[1] - from[1]];
            let length = run[0].hypot(run[1]);
            // The outline is counter-clockwise.
            let out = [run[1] / length, -run[0] / length];
            (length > 1e-9).then_some((n, out, out[0] * from[0] + out[1] * from[1]))
        })
        .collect()
}

/// The farthest the outer outline of a designation reaches in the direction `v` (not
/// necessarily unit length).
pub fn section_reach(designation: &str, v: P2) -> Option<f64> {
    section(designation).map(|s| support(&s.outer, v))
}

/// The farthest the outline reaches in the direction `v` (not necessarily unit length).
pub(crate) fn support(outline: &[Path], v: P2) -> f64 {
    let at = |p: P2| p[0] * v[0] + p[1] * v[1];
    let turn = std::f64::consts::TAU;
    outline
        .iter()
        .map(|path| match *path {
            Path::Line { from, to } => at(from).max(at(to)),
            Path::Circle { center, radius } => at(center) + radius * v[0].hypot(v[1]),
            Path::Arc {
                center,
                from,
                to,
                ccw,
            } => {
                let angle = |p: P2| (p[1] - center[1]).atan2(p[0] - center[0]);
                let (start, end) = if ccw {
                    (angle(from), angle(to))
                } else {
                    (angle(to), angle(from))
                };
                let inside =
                    (v[1].atan2(v[0]) - start).rem_euclid(turn) <= (end - start).rem_euclid(turn);
                let bulge = if inside {
                    let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
                    at(center) + radius * v[0].hypot(v[1])
                } else {
                    f64::NEG_INFINITY
                };
                bulge.max(at(from)).max(at(to))
            }
            Path::Ellipse { .. } | Path::Spline { .. } => f64::NEG_INFINITY,
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The area inside a loop, positive if it runs counter-clockwise.
    fn area(paths: &[Path]) -> f64 {
        paths
            .iter()
            .map(|path| match *path {
                Path::Line { from, to } => (from[0] * to[1] - to[0] * from[1]) / 2.0,
                Path::Circle { radius, .. } => std::f64::consts::PI * radius * radius,
                Path::Arc {
                    center: c,
                    from,
                    to,
                    ccw,
                } => {
                    let angle = |p: P2| (p[1] - c[1]).atan2(p[0] - c[0]);
                    let mut sweep = angle(to) - angle(from);
                    if ccw && sweep < 0.0 {
                        sweep += std::f64::consts::TAU;
                    }
                    if !ccw && sweep > 0.0 {
                        sweep -= std::f64::consts::TAU;
                    }
                    let r = (from[0] - c[0]).hypot(from[1] - c[1]);
                    (r * r * sweep + c[0] * (to[1] - from[1]) - c[1] * (to[0] - from[0])) / 2.0
                }
                _ => f64::NAN,
            })
            .sum()
    }

    fn net(designation: &str) -> f64 {
        let s = section(designation).unwrap();
        let holes: f64 = s
            .holes
            .iter()
            .map(|h| match h[0] {
                // A circle has no direction.
                Path::Circle { .. } => -area(h),
                _ => area(h),
            })
            .sum();
        area(&s.outer) + holes
    }

    #[test]
    fn every_size_has_a_closed_outline() {
        for size in SIZES {
            let s = section(size).unwrap_or_else(|| panic!("{size}"));
            assert!(net(size) > 0.0, "{size}");
            for outline in std::iter::once(&s.outer).chain(&s.holes) {
                if let [Path::Circle { .. }] = outline[..] {
                    continue;
                }
                let ends = |p: &Path| match *p {
                    Path::Line { from, to } | Path::Arc { from, to, .. } => (from, to),
                    _ => panic!("{size}"),
                };
                for (i, path) in outline.iter().enumerate() {
                    let next = &outline[(i + 1) % outline.len()];
                    let (end, start) = (ends(path).1, ends(next).0);
                    assert!(
                        (end[0] - start[0]).hypot(end[1] - start[1]) < 1e-9,
                        "{size}"
                    );
                }
            }
        }
    }

    /// Section areas as the standards' tables print them, in mm².
    #[test]
    fn areas_match_the_published_tables() {
        for (size, published) in [
            ("SHS 40x40x3", 421.0),
            ("CHS 48.3x3.2", 453.0),
            ("L 40x40x4", 308.0),
            ("L 100x100x10", 1920.0),
            ("UPE 80", 1010.0),
            ("UPE 100", 1250.0),
            ("UPE 200", 2900.0),
            ("FB 40x5", 200.0),
        ] {
            let got = net(size);
            assert!((got / published - 1.0).abs() < 0.005, "{size}: {got}");
        }
    }

    #[test]
    fn the_support_of_a_rounded_tube_is_its_flat_face() {
        let s = section("RHS 60x40x3").unwrap();
        assert!((support(&s.outer, [1.0, 0.0]) - 30.0).abs() < 1e-9);
        assert!((support(&s.outer, [0.0, -1.0]) - 20.0).abs() < 1e-9);
    }
}
