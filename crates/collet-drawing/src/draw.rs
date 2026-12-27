//! What a view actually puts on the sheet: its lines in their drafting styles with nothing
//! drawn twice, centre marks and centre lines.
//!
//! The projection keeps every line the kernel found, for picking and dimensions. This is the
//! tidied copy of it that is drawn.

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{PI, TAU};

use collet_kernel_api::geom::{P2, dot, norm};
use collet_kernel_api::{Convexity, Curve, FaceId, FlatCurve, LineSource, Projection, Surface};

use crate::lines::{Shape, ViewLines, distance};
use crate::thread::{Thread, symbols};

/// Sheet coordinates closer than this are the same, millimetres of the model.
const SAME: f64 = 1e-6;
/// The size of the cells that look-alike lines are gathered in; far above [`SAME`].
const CELL: f64 = 1e-3;

/// How edges between faces that meet smoothly are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tangent {
    /// As any other edge.
    #[default]
    Visible,
    /// With the phantom line type.
    Phantom,
    /// Not at all.
    Removed,
}

/// What a view shows besides its visible edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Hidden lines are dashed rather than left out.
    pub hidden: bool,
    /// Tangent edges.
    pub tangent: Tangent,
    /// Crosses on circles seen face on.
    pub centre_marks: bool,
    /// Axes of round faces seen from the side.
    pub centre_lines: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            hidden: false,
            tangent: Tangent::Visible,
            centre_marks: true,
            centre_lines: true,
        }
    }
}

/// The line type of a stroke. Earlier ones cover later ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Style {
    /// Continuous, thick.
    Visible,
    /// A tangent edge in the phantom type.
    Phantom,
    /// Dashed.
    Hidden,
}

/// One line to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Its shape on the sheet.
    pub curve: FlatCurve,
    /// Its line type.
    pub style: Style,
    /// Which of [`Projection::curves`] it is (part of); `None` for a drafting symbol.
    pub source: Option<usize>,
}

/// The cross of a circle seen face on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CentreMark {
    /// The centre.
    pub center: P2,
    /// The largest radius of the circles about it.
    pub radius: f64,
}

/// The axis of a round face seen from the side, between the face's ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CentreLine {
    /// One end.
    pub from: P2,
    /// The other.
    pub to: P2,
}

/// The filled head of a cutting-plane arrow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrow {
    /// Its point.
    pub tip: P2,
    /// The unit way it points.
    pub way: P2,
}

impl Arrow {
    /// Length of the head, paper millimetres; a third as wide.
    pub const LENGTH: f64 = 6.0;

    /// Its corners, the head `length` long.
    pub fn corners(&self, length: f64) -> [P2; 3] {
        let ([x, y], [dx, dy]) = (self.tip, self.way);
        let [bx, by] = [x - dx * length, y - dy * length];
        let half = length / 6.0;
        [
            self.tip,
            [bx - dy * half, by + dx * half],
            [bx + dy * half, by - dx * half],
        ]
    }
}

/// A view ready to draw.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    /// The lines.
    pub strokes: Vec<Stroke>,
    /// Centre marks.
    pub marks: Vec<CentreMark>,
    /// Centre lines.
    pub axes: Vec<CentreLine>,
    /// Thin continuous lines of the drawing itself, not of the model: detail circles and
    /// break lines.
    pub thin: Vec<FlatCurve>,
    /// Cutting-plane lines, thick and chained, with the stems of their arrows.
    pub cutting: Vec<FlatCurve>,
    /// The arrowheads of the cutting-plane lines.
    pub arrows: Vec<Arrow>,
    /// Section lining on the faces a cut left.
    pub hatch: Vec<CentreLine>,
    /// A box that counts towards [`Drawn::bounds`] though nothing may be drawn there: a
    /// section view is placed by the whole model's outline.
    pub frame: Option<(P2, P2)>,
}

impl Drawn {
    /// The box round the strokes: lower left and upper right. `None` if there are none.
    pub fn bounds(&self) -> Option<(P2, P2)> {
        let mut bounds: Option<(P2, P2)> = None;
        let mut take = |p: P2| {
            let (low, high) = bounds.get_or_insert((p, p));
            *low = [low[0].min(p[0]), low[1].min(p[1])];
            *high = [high[0].max(p[0]), high[1].max(p[1])];
        };
        if let Some((low, high)) = self.frame {
            take(low);
            take(high);
        }
        for stroke in &self.strokes {
            match &stroke.curve {
                FlatCurve::Line { from, to } => {
                    take(*from);
                    take(*to);
                }
                FlatCurve::Polyline(points) => points.iter().copied().for_each(&mut take),
                FlatCurve::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                } => {
                    let at = |a: f64| [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
                    take(at(*start));
                    take(at(start + sweep));
                    let low = start.min(start + sweep);
                    for quarter in 0..4 {
                        let a = f64::from(quarter) * PI / 2.0;
                        if (a - low).rem_euclid(TAU) <= sweep.abs() {
                            take(at(a));
                        }
                    }
                }
            }
        }
        bounds
    }
}

/// Draws a projection. `parts` are its bodies, in order; `threads` are their threads, which
/// are not modelled and are drawn as the drafting symbol.
pub fn draw(
    projection: &Projection,
    parts: &[ViewLines<'_>],
    threads: &[Thread],
    options: Options,
) -> Drawn {
    let styled = |curve: &collet_kernel_api::ProjectedCurve| -> Option<Style> {
        let tangent = match curve.source {
            LineSource::Edge(e) => parts
                .get(curve.part)
                .and_then(|p| p.topology.edge(e))
                .is_some_and(|e| e.convexity == Some(Convexity::Smooth)),
            LineSource::Outline(_) => false,
        };
        if tangent && options.tangent == Tangent::Removed {
            return None;
        }
        if !curve.visible {
            return options.hidden.then_some(Style::Hidden);
        }
        Some(if tangent && options.tangent == Tangent::Phantom {
            Style::Phantom
        } else {
            Style::Visible
        })
    };
    let mut wanted: Vec<(Style, usize)> = projection
        .curves
        .iter()
        .enumerate()
        .filter_map(|(i, c)| Some((styled(c)?, i)))
        .collect();
    wanted.sort_unstable();
    let mut wanted: Vec<(Style, Option<usize>, FlatCurve)> = wanted
        .into_iter()
        .map(|(style, i)| (style, Some(i), projection.curves[i].curve.clone()))
        .collect();
    wanted.extend(
        symbols(projection, parts, threads, options)
            .into_iter()
            .map(|(style, curve)| (style, None, curve)),
    );
    // Stable, so that real lines cover symbols of the same type.
    wanted.sort_by_key(|w| w.0);

    let mut out = Drawn::default();
    let mut lines = Carriers::default();
    let mut circles = Carriers::default();
    let mut others: HashMap<Vec<(i64, i64)>, ()> = HashMap::new();
    for &(style, source, ref curve) in &wanted {
        let mut push = |curve| {
            out.strokes.push(Stroke {
                curve,
                style,
                source,
            });
        };
        match curve {
            FlatCurve::Line { from, to } => {
                let Some((carrier, span)) = lines.line(*from, *to) else {
                    continue;
                };
                let (dir, foot) = (carrier.dir, carrier.foot);
                let at = |t: f64| [foot[0] + dir[0] * t, foot[1] + dir[1] * t];
                for (a, b) in carrier.cover(span) {
                    push(FlatCurve::Line {
                        from: at(a),
                        to: at(b),
                    });
                }
            }
            FlatCurve::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let carrier = circles.circle(*center, *radius);
                let begin = start.min(start + sweep).rem_euclid(TAU);
                let end = begin + sweep.abs().min(TAU);
                // Angles are kept in one turn; an arc across zero is two spans of it.
                let slack = SAME / radius.max(SAME);
                let mut left = carrier.cover_within((begin, end.min(TAU)), slack);
                if end > TAU + slack {
                    let again = carrier.cover_within((0.0, end - TAU), slack);
                    // Rejoin what was only cut at zero.
                    match (left.iter().position(|s| s.1 >= TAU - slack), again.first()) {
                        (Some(i), Some(&(a, b))) if a <= slack => {
                            left[i].1 = TAU + b;
                            left.extend_from_slice(&again[1..]);
                        }
                        _ => left.extend(again),
                    }
                }
                for (a, b) in left {
                    push(FlatCurve::Arc {
                        center: *center,
                        radius: *radius,
                        start: a,
                        sweep: b - a,
                    });
                }
            }
            FlatCurve::Polyline(points) => {
                let cell = |p: &P2| ((p[0] / CELL).round() as i64, (p[1] / CELL).round() as i64);
                let mut key: Vec<_> = points.iter().map(cell).collect();
                if key.iter().rev().lt(key.iter()) {
                    key.reverse();
                }
                if others.insert(key, ()).is_none() {
                    push(FlatCurve::Polyline(points.clone()));
                }
            }
        }
    }

    if options.centre_marks {
        out.marks = marks(projection, parts, &out);
    }
    if options.centre_lines {
        out.axes = axes(projection, parts, options.hidden);
    }
    out
}

/// A circle of a body with a round face on it, and how much of it its edges go round.
struct Round {
    radius: f64,
    arc: f64,
}

fn is_round(surface: &Surface) -> bool {
    matches!(surface, Surface::Cylinder { .. } | Surface::Cone { .. })
}

/// Crosses for the circles of round faces that are seen face on, drawn, and go at least half
/// way round (so that a fillet's quarter circle has none).
fn marks(projection: &Projection, parts: &[ViewLines<'_>], drawn: &Drawn) -> Vec<CentreMark> {
    let mut found: BTreeMap<(i64, i64), CentreMark> = BTreeMap::new();
    for (number, part) in parts.iter().enumerate() {
        let toward = part.own_view().toward;
        let shown: Vec<u32> = drawn
            .strokes
            .iter()
            .filter_map(|s| {
                let curve = &projection.curves[s.source?];
                match curve.source {
                    LineSource::Edge(e) if curve.part == number => Some(e.0),
                    _ => None,
                }
            })
            .collect();
        // By circle of the body, so that the arcs of one add up and two rims behind one
        // another do not.
        let mut circles: HashMap<[i64; 4], (Round, P2, bool)> = HashMap::new();
        for (i, edge) in part.topology.edges.iter().enumerate() {
            let Curve::Circle {
                center,
                axis,
                radius,
            } = edge.curve
            else {
                continue;
            };
            let face_on = (dot(axis, toward).abs() / norm(axis) - 1.0).abs() < 1e-9;
            let round = edge
                .faces
                .iter()
                .filter_map(|f| part.topology.face(*f))
                .any(|f| is_round(&f.surface));
            if !face_on || !round {
                continue;
            }
            let p = part.at(center);
            let key = [center[0], center[1], center[2], radius].map(cell);
            let entry = circles
                .entry(key)
                .or_insert((Round { radius, arc: 0.0 }, p, false));
            entry.0.arc += edge.length;
            entry.2 |= shown.contains(&(i as u32));
        }
        for (round, center, seen) in circles.into_values() {
            if !seen || round.arc < PI * round.radius - SAME {
                continue;
            }
            let mark = found
                .entry((cell(center[0]), cell(center[1])))
                .or_insert(CentreMark {
                    center,
                    radius: round.radius,
                });
            mark.radius = mark.radius.max(round.radius);
        }
    }
    found.into_values().collect()
}

fn cell(x: f64) -> i64 {
    (x / CELL).round() as i64
}

/// True if the arcs of round face `face` of body `number` go at least half way round: a face
/// that goes less far, such as a fillet, has no axis to show. A face an aligned section left
/// in two pieces counts with both.
fn goes_round(parts: &[ViewLines<'_>], number: usize, face: FaceId) -> bool {
    // By circle where it stands: the arcs on it, and its radius.
    let arcs = |part: &ViewLines<'_>, face: FaceId| {
        let mut circles: HashMap<[i64; 4], (f64, f64)> = HashMap::new();
        for edge in part.topology.edges_of(face) {
            let Some(edge) = part.topology.edge(edge) else {
                continue;
            };
            if let Curve::Circle { center, radius, .. } = edge.curve {
                let center = part.placement.map_or(center, |m| m.point(center));
                let key = [center[0], center[1], center[2], radius].map(cell);
                circles.entry(key).or_insert((0.0, radius)).0 += edge.length;
            }
        }
        circles
    };
    let half = |arc: f64, radius: f64| arc >= PI * radius - SAME;
    let own = arcs(&parts[number], face);
    if own.values().any(|&(arc, radius)| half(arc, radius)) {
        return true;
    }
    let Some(name) = parts[number].names.face_name(face) else {
        return false;
    };
    let mut all = own;
    for (other, part) in parts.iter().enumerate() {
        if other == number {
            continue;
        }
        for i in 0..part.topology.faces.len() {
            let id = FaceId(i as u32);
            if part.names.face_name(id) != Some(name) {
                continue;
            }
            for (circle, (arc, _)) in arcs(part, id) {
                if let Some(sum) = all.get_mut(&circle) {
                    sum.0 += arc;
                }
            }
        }
    }
    all.values().any(|&(arc, radius)| half(arc, radius))
}

/// True if the side of round face `face` shows: its silhouette, or a straight edge along it
/// (as where a section cuts a hole open), is in sight. Its rims do not count, which can lie on
/// an edge of the face in front.
fn seen(projection: &Projection, part: &ViewLines<'_>, number: usize, face: FaceId) -> bool {
    projection.curves.iter().any(|c| {
        c.part == number
            && c.visible
            && match c.source {
                LineSource::Outline(f) => f == face,
                LineSource::Edge(e) => part.topology.edge(e).is_some_and(|edge| {
                    matches!(edge.curve, Curve::Line { .. }) && edge.faces.contains(&face)
                }),
            }
    })
}

/// The axes of round faces seen from the side; with hidden lines off, only of those in sight.
fn axes(projection: &Projection, parts: &[ViewLines<'_>], hidden: bool) -> Vec<CentreLine> {
    let mut lines = Carriers::default();
    for (number, part) in parts.iter().enumerate() {
        let toward = part.own_view().toward;
        for (i, face) in part.topology.faces.iter().enumerate() {
            let axis = match face.surface {
                Surface::Cylinder { axis, .. } | Surface::Cone { axis, .. } => axis,
                _ => continue,
            };
            let id = FaceId(i as u32);
            if (dot(axis, toward) / norm(axis)).abs() > 1e-9
                || !goes_round(parts, number, id)
                || !(hidden || seen(projection, part, number, id))
            {
                continue;
            }
            if let crate::lines::Found::Shown {
                shape: Shape::Line { from, to, .. },
                ..
            } = part.axis(&[id])
                && let Some((carrier, span)) = lines.line(from, to)
            {
                carrier.join(span);
            }
        }
    }
    let mut out: Vec<CentreLine> = lines
        .all()
        .flat_map(|c| {
            let at = |t: f64| [c.foot[0] + c.dir[0] * t, c.foot[1] + c.dir[1] * t];
            c.spans.iter().map(move |&(a, b)| CentreLine {
                from: at(a),
                to: at(b),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.from, a.to)
            .partial_cmp(&(b.from, b.to))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// An endless line or a circle, and the stretches of it that are taken.
struct Carrier {
    /// The line's direction, or the circle's centre.
    dir: P2,
    /// The line's nearest point to the origin, or (radius, 0).
    foot: P2,
    /// Disjoint, in order.
    spans: Vec<(f64, f64)>,
}

impl Carrier {
    /// Takes `span` and returns the parts of it that were still free.
    fn cover(&mut self, span: (f64, f64)) -> Vec<(f64, f64)> {
        self.cover_within(span, SAME)
    }

    fn cover_within(&mut self, span: (f64, f64), slack: f64) -> Vec<(f64, f64)> {
        let mut free = Vec::new();
        let mut from = span.0;
        for &(a, b) in &self.spans {
            if a > from + slack && from < span.1 - slack {
                free.push((from, a.min(span.1)));
            }
            from = from.max(b);
        }
        if from < span.1 - slack {
            free.push((from, span.1));
        }
        free.retain(|(a, b)| b - a > slack);
        self.join(span);
        free
    }

    fn join(&mut self, span: (f64, f64)) {
        self.spans.push(span);
        self.spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut joined: Vec<(f64, f64)> = Vec::with_capacity(self.spans.len());
        for &(a, b) in &self.spans {
            match joined.last_mut() {
                Some(last) if a <= last.1 + SAME => last.1 = last.1.max(b),
                _ => joined.push((a, b)),
            }
        }
        self.spans = joined;
    }
}

/// Carriers found by where they are, without comparing every line with every other.
#[derive(Default)]
struct Carriers {
    list: Vec<Carrier>,
    cells: HashMap<[i64; 3], Vec<usize>>,
}

impl Carriers {
    fn find(&mut self, key: [f64; 3], same: impl Fn(&Carrier) -> bool) -> Option<usize> {
        let at = key.map(|k| k.floor() as i64);
        (0..27).find_map(|n| {
            let near = [at[0] + n % 3 - 1, at[1] + n / 3 % 3 - 1, at[2] + n / 9 - 1];
            self.cells
                .get(&near)?
                .iter()
                .copied()
                .find(|i| same(&self.list[*i]))
        })
    }

    fn add(&mut self, key: [f64; 3], carrier: Carrier) -> usize {
        self.list.push(carrier);
        let at = key.map(|k| k.floor() as i64);
        self.cells.entry(at).or_default().push(self.list.len() - 1);
        self.list.len() - 1
    }

    /// The line through `from` and `to`, and where they are along it. `None` if they are one.
    fn line(&mut self, from: P2, to: P2) -> Option<(&mut Carrier, (f64, f64))> {
        let length = distance(from, to);
        if length <= SAME {
            return None;
        }
        let mut dir = [(to[0] - from[0]) / length, (to[1] - from[1]) / length];
        // One sense for both ways along it; the cut is away from the common directions.
        if dir[1] < -0.01 || (dir[1] <= 0.01 && dir[0] < 0.0) {
            dir = [-dir[0], -dir[1]];
        }
        let off = from[0] * dir[1] - from[1] * dir[0];
        let angle = dir[1].atan2(dir[0]);
        let key = [angle / 1e-3, off / CELL, 0.0];
        let same = |c: &Carrier| {
            let beyond =
                |p: P2| ((p[0] - c.foot[0]) * c.dir[1] - (p[1] - c.foot[1]) * c.dir[0]).abs();
            beyond(from) < 1e-5 && beyond(to) < 1e-5
        };
        let i = match self.find(key, same) {
            Some(i) => i,
            None => self.add(
                key,
                Carrier {
                    dir,
                    foot: [off * dir[1], -off * dir[0]],
                    spans: Vec::new(),
                },
            ),
        };
        let carrier = &mut self.list[i];
        let along = |p: P2| p[0] * carrier.dir[0] + p[1] * carrier.dir[1];
        let (a, b) = (along(from), along(to));
        Some((carrier, (a.min(b), a.max(b))))
    }

    /// The circle about `center`; its spans are angles.
    fn circle(&mut self, center: P2, radius: f64) -> &mut Carrier {
        let key = [center[0] / CELL, center[1] / CELL, radius / CELL];
        let same =
            |c: &Carrier| distance(c.dir, center) < SAME && (c.foot[0] - radius).abs() < SAME;
        let i = match self.find(key, same) {
            Some(i) => i,
            None => self.add(
                key,
                Carrier {
                    dir: center,
                    foot: [radius, 0.0],
                    spans: Vec::new(),
                },
            ),
        };
        &mut self.list[i]
    }

    fn all(&self) -> impl Iterator<Item = &Carrier> {
        self.list.iter()
    }
}

#[cfg(test)]
mod tests {
    use collet_kernel_api::ProjectedCurve;

    use super::*;

    fn curve(visible: bool, curve: FlatCurve) -> ProjectedCurve {
        ProjectedCurve {
            part: 0,
            source: LineSource::Outline(FaceId(0)),
            visible,
            middle: [0.0; 3],
            curve,
        }
    }

    fn line(visible: bool, from: P2, to: P2) -> ProjectedCurve {
        curve(visible, FlatCurve::Line { from, to })
    }

    fn drawn(curves: Vec<ProjectedCurve>) -> Vec<Stroke> {
        let projection = Projection {
            curves,
            untraced: 0,
        };
        let options = Options {
            hidden: true,
            ..Options::default()
        };
        draw(&projection, &[], &[], options).strokes
    }

    #[test]
    fn hidden_lines_under_visible_ones_are_cut_away() {
        let out = drawn(vec![
            line(false, [10.0, 0.0], [0.0, 0.0]),
            line(true, [2.0, 0.0], [4.0, 0.0]),
            line(true, [3.0, 0.0], [5.0, 0.0]),
            line(false, [3.0, 0.0], [6.0, 0.0]),
        ]);
        let spans: Vec<(Style, f64, f64)> = out
            .iter()
            .map(|s| match s.curve {
                FlatCurve::Line { from, to } => (s.style, from[0], to[0]),
                _ => panic!("a line"),
            })
            .collect();
        assert_eq!(
            spans,
            [
                (Style::Visible, 2.0, 4.0),
                (Style::Visible, 4.0, 5.0),
                (Style::Hidden, 0.0, 2.0),
                (Style::Hidden, 5.0, 10.0),
            ]
        );
    }

    #[test]
    fn an_arc_across_zero_is_cut_and_rejoined() {
        let arc = |visible, start: f64, sweep: f64| {
            curve(
                visible,
                FlatCurve::Arc {
                    center: [1.0, 2.0],
                    radius: 3.0,
                    start,
                    sweep,
                },
            )
        };
        let out = drawn(vec![arc(true, 1.0, 1.0), arc(false, -1.0, 4.0)]);
        let spans: Vec<(Style, f64, f64)> = out
            .iter()
            .map(|s| match s.curve {
                FlatCurve::Arc { start, sweep, .. } => (s.style, start, sweep),
                _ => panic!("an arc"),
            })
            .collect();
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].0, Style::Visible);
        // From 2 to 3, and from -1 round through zero to 1.
        let hidden: f64 = spans[1..].iter().map(|s| s.2).sum();
        assert!((hidden - 3.0).abs() < 1e-9, "{spans:?}");
        assert!(spans.iter().any(|s| (s.2 - 2.0).abs() < 1e-9));
    }
}
