//! Showing part of a view: clipping to a circle or a polygon (detail and crop views) and
//! taking spans out of a long part (break views). All of it is flat work on the drawn lines,
//! in the view's own coordinates, millimetres of the model.

use std::f64::consts::TAU;

use collet_kernel_api::FlatCurve;
use collet_kernel_api::geom::P2;

use crate::draw::{CentreLine, Drawn, Stroke};
use crate::lines::distance;

/// Pieces shorter than this (as a fraction of their curve) are dropped.
const SLIVER: f64 = 1e-9;
/// Closer than this to a boundary is on it, millimetres of the model. A line along the edge of
/// a crop or a break stays.
const ON: f64 = 1e-6;

/// The part of a view that is kept.
#[derive(Debug, Clone, PartialEq)]
pub enum Region {
    /// Inside a circle.
    Circle {
        /// Its centre.
        centre: P2,
        /// Its radius.
        radius: f64,
    },
    /// Inside a closed polygon.
    Polygon(Vec<P2>),
}

/// A span taken out of a view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    /// 0 takes out a span of `x`, 1 of `y`.
    pub axis: usize,
    /// Where it starts.
    pub from: f64,
    /// Where it ends.
    pub to: f64,
}

/// What a curve can cross.
enum Edge {
    Segment(P2, P2),
    Circle(P2, f64),
    At(usize, f64),
}

impl Region {
    fn holds(&self, p: P2) -> bool {
        match self {
            Region::Circle { centre, radius } => distance(p, *centre) <= *radius + ON,
            Region::Polygon(points) => {
                if sides(points).any(|(a, b)| off(p, a, b) <= ON) {
                    return true;
                }
                let mut inside = false;
                for (a, b) in sides(points) {
                    if (a[1] > p[1]) != (b[1] > p[1])
                        && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                    {
                        inside = !inside;
                    }
                }
                inside
            }
        }
    }

    fn edges(&self) -> Vec<Edge> {
        match self {
            Region::Circle { centre, radius } => vec![Edge::Circle(*centre, *radius)],
            Region::Polygon(points) => sides(points).map(|(a, b)| Edge::Segment(a, b)).collect(),
        }
    }

    /// Its boundary, to draw as a thin line.
    pub fn outline(&self) -> Vec<FlatCurve> {
        match self {
            Region::Circle { centre, radius } => vec![FlatCurve::Arc {
                center: *centre,
                radius: *radius,
                start: 0.0,
                sweep: TAU,
            }],
            Region::Polygon(points) => sides(points)
                .map(|(from, to)| FlatCurve::Line { from, to })
                .collect(),
        }
    }
}

/// How far `p` is from the segment `a` to `b`.
fn off(p: P2, a: P2, b: P2) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let squared = d[0] * d[0] + d[1] * d[1];
    let t = if squared > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    distance(p, [a[0] + t * d[0], a[1] + t * d[1]])
}

fn sides(points: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    (0..points.len()).map(|i| (points[i], points[(i + 1) % points.len()]))
}

/// Where the line from `a` to `b` (`t` from 0 to 1) crosses `edge`.
fn line_cuts(a: P2, b: P2, edge: &Edge, out: &mut Vec<f64>) {
    let d = [b[0] - a[0], b[1] - a[1]];
    match edge {
        Edge::At(axis, value) => {
            if d[*axis] != 0.0 {
                out.push((value - a[*axis]) / d[*axis]);
            }
        }
        Edge::Segment(p, q) => {
            let e = [q[0] - p[0], q[1] - p[1]];
            let across = d[0] * e[1] - d[1] * e[0];
            if across != 0.0 {
                let w = [p[0] - a[0], p[1] - a[1]];
                let t = (w[0] * e[1] - w[1] * e[0]) / across;
                let u = (w[0] * d[1] - w[1] * d[0]) / across;
                // Rounding must not let a line slip through a corner between two sides.
                if (-SLIVER..=1.0 + SLIVER).contains(&u) {
                    out.push(t);
                }
            }
        }
        Edge::Circle(c, r) => {
            let f = [a[0] - c[0], a[1] - c[1]];
            let qa = d[0] * d[0] + d[1] * d[1];
            let qb = 2.0 * (f[0] * d[0] + f[1] * d[1]);
            let qc = f[0] * f[0] + f[1] * f[1] - r * r;
            let under = qb * qb - 4.0 * qa * qc;
            if qa > 0.0 && under > 0.0 {
                out.extend([-1.0, 1.0].map(|s| (-qb + s * under.sqrt()) / (2.0 * qa)));
            }
        }
    }
}

/// The angles at which the circle about `center` crosses `edge`.
fn circle_angles(center: P2, radius: f64, edge: &Edge) -> Vec<f64> {
    let angle = |p: P2| (p[1] - center[1]).atan2(p[0] - center[0]);
    match edge {
        Edge::At(axis, value) => {
            let c = (value - center[*axis]) / radius;
            if c.abs() >= 1.0 {
                Vec::new()
            } else if *axis == 0 {
                vec![c.acos(), -c.acos()]
            } else {
                vec![c.asin(), std::f64::consts::PI - c.asin()]
            }
        }
        Edge::Segment(p, q) => {
            let mut ts = Vec::new();
            line_cuts(*p, *q, &Edge::Circle(center, radius), &mut ts);
            ts.into_iter()
                .filter(|t| (-SLIVER..=1.0 + SLIVER).contains(t))
                .map(|t| angle([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]))
                .collect()
        }
        Edge::Circle(c, r) => {
            let apart = distance(center, *c);
            if apart == 0.0 {
                return Vec::new();
            }
            let cos = (apart * apart + radius * radius - r * r) / (2.0 * apart * radius);
            if cos.abs() >= 1.0 {
                return Vec::new();
            }
            let toward = angle(*c);
            vec![toward + cos.acos(), toward - cos.acos()]
        }
    }
}

/// The stretches of `0..1` between the crossings whose middle `keep` wants.
fn stretches(mut cuts: Vec<f64>, keep: impl Fn(f64) -> bool) -> Vec<(f64, f64)> {
    cuts.retain(|t| (0.0..1.0).contains(t));
    cuts.extend([0.0, 1.0]);
    cuts.sort_by(f64::total_cmp);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b - a <= SLIVER || !keep((a + b) / 2.0) {
            continue;
        }
        match out.last_mut() {
            Some(last) if a - last.1 <= SLIVER => last.1 = b,
            _ => out.push((a, b)),
        }
    }
    out
}

/// The pieces of `curve` that `keep` wants, cut where it crosses `edges`.
fn cut(curve: &FlatCurve, edges: &[Edge], keep: &impl Fn(P2) -> bool) -> Vec<FlatCurve> {
    let between = |a: P2, b: P2, t: f64| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
    let line = |a: P2, b: P2| {
        let mut cuts = Vec::new();
        for edge in edges {
            line_cuts(a, b, edge, &mut cuts);
        }
        stretches(cuts, |t| keep(between(a, b, t)))
            .into_iter()
            .map(|(s, e)| (between(a, b, s), between(a, b, e), s, e))
            .collect::<Vec<_>>()
    };
    match curve {
        FlatCurve::Line { from, to } => line(*from, *to)
            .into_iter()
            .map(|(from, to, ..)| FlatCurve::Line { from, to })
            .collect(),
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let (center, radius, start, sweep) = (*center, *radius, *start, *sweep);
            if sweep == 0.0 || radius <= 0.0 {
                return Vec::new();
            }
            let at = |t: f64| {
                let a = start + t * sweep;
                [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
            };
            let cuts = edges
                .iter()
                .flat_map(|e| circle_angles(center, radius, e))
                .map(|a| ((a - start) * sweep.signum()).rem_euclid(TAU) / sweep.abs())
                .collect();
            stretches(cuts, |t| keep(at(t)))
                .into_iter()
                .map(|(a, b)| FlatCurve::Arc {
                    center,
                    radius,
                    start: start + a * sweep,
                    sweep: (b - a) * sweep,
                })
                .collect()
        }
        FlatCurve::Polyline(points) => {
            let mut runs: Vec<Vec<P2>> = Vec::new();
            // Whether the last run reaches the end of the segment before.
            let mut open = false;
            for pair in points.windows(2) {
                let pieces = line(pair[0], pair[1]);
                let goes_on = pieces.last().is_some_and(|p| p.3 >= 1.0 - SLIVER);
                for (from, to, s, _) in pieces {
                    match runs.last_mut() {
                        Some(run) if open && s <= SLIVER => run.push(to),
                        _ => runs.push(vec![from, to]),
                    }
                }
                open = goes_on;
            }
            runs.into_iter().map(FlatCurve::Polyline).collect()
        }
    }
}

fn moved(curve: FlatCurve, by: P2) -> FlatCurve {
    let at = |p: P2| [p[0] + by[0], p[1] + by[1]];
    match curve {
        FlatCurve::Line { from, to } => FlatCurve::Line {
            from: at(from),
            to: at(to),
        },
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => FlatCurve::Arc {
            center: at(center),
            radius,
            start,
            sweep,
        },
        FlatCurve::Polyline(points) => FlatCurve::Polyline(points.into_iter().map(at).collect()),
    }
}

/// Where a point of the whole view lands once the gaps are taken out and the two sides of each
/// drawn `width` apart.
pub fn broken_point(p: P2, gaps: &[Gap], width: f64) -> P2 {
    let mut out = p;
    for gap in gaps {
        if p[gap.axis] >= gap.to - ON {
            out[gap.axis] -= gap.to - gap.from - width;
        }
    }
    out
}

impl Drawn {
    fn cut_by(&self, edges: &[Edge], keep: impl Fn(P2) -> bool) -> Drawn {
        let strokes = self
            .strokes
            .iter()
            .flat_map(|s| {
                cut(&s.curve, edges, &keep)
                    .into_iter()
                    .map(|curve| Stroke { curve, ..s.clone() })
            })
            .collect();
        let straight = |lines: &[CentreLine]| -> Vec<CentreLine> {
            lines
                .iter()
                .flat_map(|a| {
                    let line = FlatCurve::Line {
                        from: a.from,
                        to: a.to,
                    };
                    cut(&line, edges, &keep)
                })
                .filter_map(|c| match c {
                    FlatCurve::Line { from, to } => Some(CentreLine { from, to }),
                    _ => None,
                })
                .collect()
        };
        let axes = straight(&self.axes);
        let hatch = straight(&self.hatch);
        // A centre mark stays only where its whole circle does.
        let marks = self
            .marks
            .iter()
            .copied()
            .filter(|m| {
                let [x, y] = m.center;
                let r = m.radius;
                [[x, y], [x - r, y], [x + r, y], [x, y - r], [x, y + r]]
                    .into_iter()
                    .all(&keep)
            })
            .collect();
        let thin = self
            .thin
            .iter()
            .flat_map(|c| cut(c, edges, &keep))
            .collect();
        let cutting = self
            .cutting
            .iter()
            .flat_map(|c| cut(c, edges, &keep))
            .collect();
        let arrows = self
            .arrows
            .iter()
            .copied()
            .filter(|a| keep(a.tip))
            .collect();
        Drawn {
            strokes,
            marks,
            axes,
            thin,
            cutting,
            arrows,
            hatch,
            frame: None,
        }
    }

    /// Only what is inside `region`.
    pub fn clipped(&self, region: &Region) -> Drawn {
        self.cut_by(&region.edges(), |p| region.holds(p))
    }

    /// With the spans of `gaps` (which do not overlap) taken out, their two sides `width`
    /// apart, and a thin break line along each side.
    pub fn broken(&self, gaps: &[Gap], width: f64) -> Drawn {
        // A span that misses the view does nothing to it.
        let Some((low, high)) = self.bounds() else {
            return self.clone();
        };
        let gaps: &[Gap] = &gaps
            .iter()
            .copied()
            .filter(|g| g.to > low[g.axis] + ON && g.from < high[g.axis] - ON)
            .collect::<Vec<_>>();
        let edges: Vec<Edge> = gaps
            .iter()
            .flat_map(|g| [Edge::At(g.axis, g.from), Edge::At(g.axis, g.to)])
            .collect();
        let inside = |p: P2| {
            gaps.iter()
                .any(|g| p[g.axis] > g.from + ON && p[g.axis] < g.to - ON)
        };
        let mut out = self.cut_by(&edges, |p| !inside(p));
        // Pieces end on the gaps, so each lies wholly on one side: move it by its middle.
        let shift = |p: P2| {
            let to = broken_point(p, gaps, width);
            [to[0] - p[0], to[1] - p[1]]
        };
        for stroke in &mut out.strokes {
            let by = shift(middle(&stroke.curve));
            stroke.curve = moved(stroke.curve.clone(), by);
        }
        for axis in out.axes.iter_mut().chain(&mut out.hatch) {
            let by = shift([
                (axis.from[0] + axis.to[0]) / 2.0,
                (axis.from[1] + axis.to[1]) / 2.0,
            ]);
            axis.from = [axis.from[0] + by[0], axis.from[1] + by[1]];
            axis.to = [axis.to[0] + by[0], axis.to[1] + by[1]];
        }
        for mark in &mut out.marks {
            let by = shift(mark.center);
            mark.center = [mark.center[0] + by[0], mark.center[1] + by[1]];
        }
        out.thin = std::mem::take(&mut out.thin)
            .into_iter()
            .map(|c| {
                let by = shift(middle(&c));
                moved(c, by)
            })
            .collect();
        for curve in &mut out.cutting {
            let by = shift(middle(curve));
            *curve = moved(curve.clone(), by);
        }
        for arrow in &mut out.arrows {
            let by = shift(arrow.tip);
            arrow.tip = [arrow.tip[0] + by[0], arrow.tip[1] + by[1]];
        }
        if let Some((low, high)) = out.bounds() {
            for gap in gaps {
                let other = 1 - gap.axis;
                let start = broken_point(on(gap.axis, gap.from), gaps, width)[gap.axis];
                for side in [start, start + width] {
                    let mut from = [0.0; 2];
                    let mut to = [0.0; 2];
                    (from[gap.axis], to[gap.axis]) = (side, side);
                    (from[other], to[other]) = (low[other] - width, high[other] + width);
                    out.thin.push(FlatCurve::Line { from, to });
                }
            }
        }
        out
    }
}

/// The point with `value` on `axis`.
fn on(axis: usize, value: f64) -> P2 {
    let mut p = [0.0; 2];
    p[axis] = value;
    p
}

/// A point of the curve away from its ends.
fn middle(curve: &FlatCurve) -> P2 {
    let half = |a: P2, b: P2| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    match curve {
        FlatCurve::Line { from, to } => half(*from, *to),
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let a = start + sweep / 2.0;
            [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
        }
        FlatCurve::Polyline(points) => match points.len() {
            0 => [0.0; 2],
            1 => points[0],
            n => half(points[(n - 1) / 2], points[(n - 1) / 2 + 1]),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Style;

    fn drawn(curves: Vec<FlatCurve>) -> Drawn {
        Drawn {
            strokes: curves
                .into_iter()
                .map(|curve| Stroke {
                    curve,
                    style: Style::Visible,
                    source: None,
                })
                .collect(),
            ..Drawn::default()
        }
    }

    fn length(d: &Drawn) -> f64 {
        d.strokes
            .iter()
            .map(|s| match &s.curve {
                FlatCurve::Line { from, to } => distance(*from, *to),
                FlatCurve::Arc { radius, sweep, .. } => radius * sweep.abs(),
                FlatCurve::Polyline(p) => p.windows(2).map(|w| distance(w[0], w[1])).sum(),
            })
            .sum()
    }

    fn line(from: P2, to: P2) -> FlatCurve {
        FlatCurve::Line { from, to }
    }

    #[test]
    fn a_circle_keeps_the_chord_and_the_arc_inside_it() {
        let circle = |sweep| FlatCurve::Arc {
            center: [10.0, 0.0],
            radius: 10.0,
            start: 0.5,
            sweep,
        };
        let region = Region::Circle {
            centre: [0.0, 0.0],
            radius: 10.0,
        };
        let chord = drawn(vec![line([-20.0, 6.0], [20.0, 6.0])]).clipped(&region);
        assert!((length(&chord) - 16.0).abs() < 1e-9);
        // Equal circles a radius apart: a third of one lies inside the other, both ways round.
        for sweep in [TAU, -TAU] {
            let arc = drawn(vec![circle(sweep)]).clipped(&region);
            assert!((length(&arc) - 10.0 * TAU / 3.0).abs() < 1e-9, "{arc:?}");
        }
    }

    #[test]
    fn a_polygon_keeps_what_is_inside_even_when_it_is_not_convex() {
        // A U: two arms of width 2 with a gap of 4 between them.
        let u = Region::Polygon(vec![
            [0.0, 0.0],
            [8.0, 0.0],
            [8.0, 8.0],
            [6.0, 8.0],
            [6.0, 2.0],
            [2.0, 2.0],
            [2.0, 8.0],
            [0.0, 8.0],
        ]);
        let across = drawn(vec![line([-5.0, 5.0], [15.0, 5.0])]).clipped(&u);
        assert_eq!(across.strokes.len(), 2);
        assert!((length(&across) - 4.0).abs() < 1e-9);
        let bent = FlatCurve::Polyline(vec![[1.0, 4.0], [1.0, 1.0], [7.0, 1.0], [7.0, 4.0]]);
        let kept = drawn(vec![bent.clone()]).clipped(&u);
        assert_eq!(kept.strokes.len(), 1);
        assert!((length(&kept) - 12.0).abs() < 1e-9);
    }

    #[test]
    fn lines_on_the_edge_of_a_crop_or_break_stay_and_a_span_that_misses_does_nothing() {
        let box_lines = drawn(vec![
            line([0.0, 0.0], [20.0, 0.0]),
            line([20.0, 0.0], [20.0, 5.0]),
            line([20.0, 5.0], [0.0, 5.0]),
            line([0.0, 5.0], [0.0, 0.0]),
        ]);
        let same = Region::Polygon(vec![[0.0, 0.0], [20.0, 0.0], [20.0, 5.0], [0.0, 5.0]]);
        assert!((length(&box_lines.clipped(&same)) - 50.0).abs() < 1e-9);
        // A line through two corners of a slanted outline keeps its inner half.
        let slant = Region::Polygon(vec![[1.7, 4.3], [7.2, 17.5], [20.0, 0.0]]);
        let through = drawn(vec![line([4.45, 10.9], [9.95, 24.1])]).clipped(&slant);
        assert!((length(&through) - distance([4.45, 10.9], [7.2, 17.5])).abs() < 1e-6);
        let miss = Gap {
            axis: 0,
            from: -100.0,
            to: -50.0,
        };
        assert_eq!(box_lines.broken(&[miss], 2.0), box_lines);
    }

    #[test]
    fn a_break_takes_the_span_out_and_closes_up() {
        let long = drawn(vec![
            line([0.0, 0.0], [100.0, 0.0]),
            line([100.0, 0.0], [100.0, 5.0]),
            FlatCurve::Arc {
                center: [50.0, 2.0],
                radius: 1.0,
                start: 0.0,
                sweep: TAU,
            },
        ]);
        let gaps = [
            Gap {
                axis: 0,
                from: 20.0,
                to: 80.0,
            },
            Gap {
                axis: 0,
                from: 85.0,
                to: 90.0,
            },
        ];
        let short = long.broken(&gaps, 2.0);
        // 100 long, less 65, plus the two gaps; the circle was all inside the first span.
        let (low, high) = short.bounds().expect("lines");
        assert!((high[0] - low[0] - 39.0).abs() < 1e-9);
        assert!((length(&short) - (20.0 + 5.0 + 10.0 + 5.0)).abs() < 1e-9);
        assert_eq!(short.thin.len(), 4);
        assert_eq!(broken_point([100.0, 1.0], &gaps, 2.0), [39.0, 1.0]);
    }
}
