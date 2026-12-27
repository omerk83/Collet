//! The sheet metal requirements (Block 11, task 27-d), measured on the flat pattern, so that
//! they hold for parts made by sheet metal features and for converted or imported ones.
//!
//! | Kind | Number |
//! |---|---|
//! | `bend_radius_above` | the smallest inside bend radius |
//! | `flange_above` | the shortest leg next to a bend, from the outside virtual sharp |
//! | `relief_above` | how near a sharp inside corner of the blank comes to a bend |
//!
//! All in millimetres. A leg is the flat material square to the bend line, over the middle
//! half of the bend (so that a relief notch at an end does not count), plus the setback
//! `(r + t) tan(a / 2)`, with `a` held to 90 degrees. Between two bends it has both setbacks.
//!
//! A blank tears where a bend ends on a sharp inside corner: a flange narrower than its web,
//! or two bends meeting, with no relief. A relief notch moves the corner away from the bend.

use collet_kernel_api::{FlatBend, FlatBoundary, FlatCurve, FlatPattern, P2};

/// The kinds measured here.
pub(crate) const KINDS: [&str; 3] = ["bend_radius_above", "flange_above", "relief_above"];

/// Ends of the outline closer than this are the same point, mm.
const SAME: f64 = 1e-4;
/// The outline has to turn inwards by more than this to be a corner, radians.
const CORNER: f64 = 0.17;

/// What a measurement gave.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Measured {
    /// The number the limit is about.
    Value(f64),
    /// Nothing for the limit to apply to: a flat sheet, or a blank with no inside corner.
    Nothing,
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// A bend's strip in the flat: from `from`, `length` along `along`, `half` to either side.
struct Zone {
    from: P2,
    along: P2,
    length: f64,
    half: f64,
    /// How much the outer face reaches past the tangent line, up to the virtual sharp.
    setback: f64,
}

impl Zone {
    fn new(bend: &FlatBend, thickness: f64) -> Option<Self> {
        let [from, to] = bend.line;
        let run = sub(to, from);
        let length = run[0].hypot(run[1]);
        (length > SAME).then(|| Self {
            from,
            along: [run[0] / length, run[1] / length],
            length,
            half: bend.allowance / 2.0,
            setback: (bend.radius + thickness)
                * (bend.angle.abs().min(std::f64::consts::FRAC_PI_2) / 2.0).tan(),
        })
    }

    /// The point `u` along the line and `v` to its left.
    fn at(&self, u: f64, v: f64) -> P2 {
        let [x, y] = self.along;
        [self.from[0] + u * x - v * y, self.from[1] + u * y + v * x]
    }

    fn distance(&self, p: P2) -> f64 {
        let d = sub(p, self.from);
        let (u, v) = (dot(d, self.along), cross(self.along, d));
        let past = (-u).max(u - self.length).max(0.0);
        past.hypot((v.abs() - self.half).max(0.0))
    }
}

/// The points of a curve, in order, as straight pieces.
fn points(curve: &FlatCurve) -> Vec<P2> {
    match curve {
        FlatCurve::Line { from, to } => vec![*from, *to],
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            // One piece for every two degrees.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let pieces = (sweep.abs() / 0.035).ceil().max(1.0) as u32;
            (0..=pieces)
                .map(|i| {
                    let a = start + sweep * f64::from(i) / f64::from(pieces);
                    [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
                })
                .collect()
        }
        FlatCurve::Polyline(points) => points.clone(),
    }
}

/// The directions a curve leaves its start and arrives at its end, not normalised.
fn tangents(curve: &FlatCurve) -> Option<(P2, P2)> {
    if let FlatCurve::Arc { start, sweep, .. } = curve {
        let way = sweep.signum();
        let at = |a: f64| [-way * a.sin(), way * a.cos()];
        return Some((at(*start), at(start + sweep)));
    }
    let p = points(curve);
    match p[..] {
        [a, b, ..] => {
            let n = p.len();
            Some((sub(b, a), sub(p[n - 1], p[n - 2])))
        }
        _ => None,
    }
}

/// The corners of the outline that turn into the material.
fn inside_corners(pattern: &FlatPattern) -> Vec<P2> {
    let outline: Vec<(P2, P2, P2, P2)> = pattern
        .edges
        .iter()
        .filter(|e| e.boundary == FlatBoundary::Outline)
        .filter_map(|e| {
            let p = points(&e.curve);
            let (out, into) = tangents(&e.curve)?;
            Some((*p.first()?, *p.last()?, out, into))
        })
        .collect();
    let mut corners = Vec::new();
    for &(_, end, _, into) in &outline {
        for &(start, _, out, _) in &outline {
            let gap = sub(end, start);
            // The material is on the left, so a right turn is an inside corner.
            if gap[0].hypot(gap[1]) <= SAME && cross(into, out).atan2(dot(into, out)) < -CORNER {
                corners.push(end);
            }
        }
    }
    corners
}

/// How far the ray from `p` along `way` goes before it meets `a`-`b`.
fn hit(p: P2, way: P2, a: P2, b: P2) -> Option<f64> {
    let side = sub(b, a);
    let spread = cross(way, side);
    if spread.abs() < 1e-12 {
        return None;
    }
    let to = sub(a, p);
    let (t, s) = (cross(to, side) / spread, cross(to, way) / spread);
    (t >= -SAME && (-1e-9..=1.0 + 1e-9).contains(&s)).then_some(t.max(0.0))
}

/// The leg on one side (`side` is 1 or -1) of zone `index`.
fn leg(pattern: &FlatPattern, zones: &[Zone], index: usize, side: f64) -> Option<f64> {
    let zone = &zones[index];
    let way = [-zone.along[1] * side, zone.along[0] * side];
    let outline: Vec<Vec<P2>> = pattern
        .edges
        .iter()
        .filter(|e| e.boundary == FlatBoundary::Outline)
        .map(|e| points(&e.curve))
        .collect();
    let mut shortest: Option<f64> = None;
    for step in 0..=8 {
        let u = zone.length * (0.25 + 0.0625 * f64::from(step));
        let p = zone.at(u, side * zone.half);
        let edge = outline
            .iter()
            .flat_map(|line| line.windows(2))
            .filter_map(|w| hit(p, way, w[0], w[1]))
            .map(|d| (d, 0.0));
        let bends = zones
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .flat_map(|(_, other)| {
                let corners = [
                    other.at(0.0, other.half),
                    other.at(other.length, other.half),
                    other.at(other.length, -other.half),
                    other.at(0.0, -other.half),
                ];
                (0..4).filter_map(move |k| {
                    hit(p, way, corners[k], corners[(k + 1) % 4]).map(|d| (d, other.setback))
                })
            });
        if let Some((straight, far)) = edge.chain(bends).min_by(|a, b| a.0.total_cmp(&b.0)) {
            let length = straight + zone.setback + far;
            shortest = Some(shortest.map_or(length, |s: f64| s.min(length)));
        }
    }
    shortest
}

/// The number `kind` is about on `pattern`; `None` for a kind that is not measured here.
pub(crate) fn measure(kind: &str, pattern: &FlatPattern) -> Option<Measured> {
    let zones: Vec<Zone> = pattern
        .bends
        .iter()
        .filter_map(|b| Zone::new(b, pattern.thickness))
        .collect();
    let least = |all: &mut dyn Iterator<Item = f64>| {
        all.min_by(f64::total_cmp)
            .map_or(Measured::Nothing, Measured::Value)
    };
    match kind {
        "bend_radius_above" => Some(least(&mut pattern.bends.iter().map(|b| b.radius))),
        "flange_above" => Some(least(&mut (0..zones.len()).flat_map(|i| {
            [1.0, -1.0]
                .into_iter()
                .filter_map(|side| leg(pattern, &zones, i, side))
                .collect::<Vec<_>>()
        }))),
        "relief_above" => {
            let corners = inside_corners(pattern);
            Some(least(
                &mut corners
                    .iter()
                    .flat_map(|&c| zones.iter().map(move |z| z.distance(c))),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use collet_kernel_api::{EdgeId, FaceId, FlatEdge};

    use super::*;

    /// A blank from the corners of its outline, counter-clockwise, with bends given as their
    /// centre lines; thickness 2, inside radius 3, 90 degrees, 6 mm of allowance.
    fn blank(outline: &[P2], bends: &[[P2; 2]]) -> FlatPattern {
        let n = outline.len();
        FlatPattern {
            thickness: 2.0,
            edges: (0..n)
                .map(|i| FlatEdge {
                    curve: FlatCurve::Line {
                        from: outline[i],
                        to: outline[(i + 1) % n],
                    },
                    source: EdgeId(0),
                    boundary: FlatBoundary::Outline,
                })
                .collect(),
            bends: bends
                .iter()
                .map(|&line| FlatBend {
                    face: FaceId(0),
                    angle: std::f64::consts::FRAC_PI_2,
                    radius: 3.0,
                    allowance: 6.0,
                    line,
                })
                .collect(),
        }
    }

    fn value(kind: &str, pattern: &FlatPattern) -> f64 {
        match measure(kind, pattern) {
            Some(Measured::Value(v)) => v,
            other => panic!("{kind}: {other:?}"),
        }
    }

    #[test]
    fn a_strip_with_one_bend() {
        // Web 30, bend 6, flange 10.
        let strip = blank(
            &[[0.0, 0.0], [46.0, 0.0], [46.0, 20.0], [0.0, 20.0]],
            &[[[33.0, 0.0], [33.0, 20.0]]],
        );
        assert!((value("bend_radius_above", &strip) - 3.0).abs() < 1e-9);
        // The shorter leg is 10, plus r + t.
        assert!((value("flange_above", &strip) - 15.0).abs() < 1e-9);
        assert_eq!(measure("relief_above", &strip), Some(Measured::Nothing));
        assert_eq!(measure("mass_below", &strip), None);
    }

    #[test]
    fn a_leg_between_two_bends_has_both_setbacks() {
        // 20, bend, 4, bend, 20.
        let strip = blank(
            &[[0.0, 0.0], [56.0, 0.0], [56.0, 20.0], [0.0, 20.0]],
            &[[[23.0, 0.0], [23.0, 20.0]], [[33.0, 0.0], [33.0, 20.0]]],
        );
        assert!((value("flange_above", &strip) - 14.0).abs() < 1e-9);
    }

    /// A web 40 x 30 with a flange 20 wide on its right edge, x = 40, and a notch `depth`
    /// deep and 2 wide at each end of the bend.
    fn tab(depth: f64) -> FlatPattern {
        let mut outline = vec![[0.0, 0.0], [40.0, 0.0]];
        if depth > 0.0 {
            outline.extend([[40.0, 3.0], [40.0 - depth, 3.0], [40.0 - depth, 5.0]]);
        } else {
            outline.push([40.0, 5.0]);
        }
        outline.extend([[56.0, 5.0], [56.0, 25.0]]);
        if depth > 0.0 {
            outline.extend([[40.0 - depth, 25.0], [40.0 - depth, 27.0], [40.0, 27.0]]);
        } else {
            outline.push([40.0, 25.0]);
        }
        outline.extend([[40.0, 30.0], [0.0, 30.0]]);
        blank(&outline, &[[[43.0, 5.0], [43.0, 25.0]]])
    }

    #[test]
    fn a_narrow_flange_wants_a_relief() {
        assert!(value("relief_above", &tab(0.0)) < 1e-9);
        // The notch's inner corners are `depth` from where the bend starts.
        assert!((value("relief_above", &tab(2.5)) - 2.5).abs() < 1e-9);
        // The relief does not shorten the flange or the web.
        assert!((value("flange_above", &tab(2.5)) - 15.0).abs() < 1e-9);
    }
}
