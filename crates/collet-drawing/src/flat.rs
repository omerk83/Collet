//! What a drawing says about the bends of a flat pattern: a note on each bend line, or a
//! letter there with a row in a bend table (ASME, and as SolidWorks lays them out).

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use collet_core::Unit;
use collet_kernel_api::geom::{P2, P3, sub, unit};
use collet_kernel_api::{
    Curve, Edge, EdgeId, FlatBend, FlatCurve, FlatPattern, LineSource, ProjectedCurve, Projection,
    Surface, Topology, Vertex, VertexId,
};

use crate::draw::{CentreLine, CentreMark, Drawn, Stroke, Style};
use crate::sheet::{Align, Item, Label};
use crate::text::{angle, length};

/// Capital height of a bend note or tag.
const HEIGHT: f64 = 3.5;
/// How far a note's baseline is off its bend line.
const OFF: f64 = 1.0;

/// One bend as a drawing says it.
#[derive(Debug, Clone, PartialEq)]
pub struct BendEntry {
    /// Its letter: `A`, `B`, … from the left of the view, then from the bottom.
    pub tag: String,
    /// True if it folds towards the reader.
    pub up: bool,
    /// The angle, degrees, as written.
    pub angle: String,
    /// The inside radius as written, in the drawing's units.
    pub radius: String,
    /// Its bend line, in the pattern's coordinates.
    pub line: [P2; 2],
}

impl BendEntry {
    /// `UP` or `DOWN`.
    pub fn direction(&self) -> &'static str {
        if self.up { "UP" } else { "DOWN" }
    }

    /// `UP 90° R 3`.
    pub fn note(&self) -> String {
        format!("{} {} R {}", self.direction(), self.angle, self.radius)
    }
}

/// The lines of a flat pattern as a view: the cut lines of the blank, in the order of
/// [`FlatPattern::edges`] as [`flat_geometry`] lists them, centre marks on its round holes,
/// and its bend lines as centre lines.
pub fn flat_drawn(pattern: &FlatPattern, centre_marks: bool) -> Drawn {
    let mut round: Vec<(P2, f64, f64)> = Vec::new();
    for edge in &pattern.edges {
        if let FlatCurve::Arc {
            center,
            radius,
            sweep,
            ..
        } = edge.curve
        {
            match round
                .iter_mut()
                .find(|r| same(r.0, center) && (r.1 - radius).abs() < SAME)
            {
                Some(found) => found.2 += sweep.abs(),
                None => round.push((center, radius, sweep.abs())),
            }
        }
    }
    Drawn {
        strokes: pattern
            .edges
            .iter()
            .enumerate()
            .map(|(i, edge)| Stroke {
                curve: edge.curve.clone(),
                style: Style::Visible,
                source: Some(i),
            })
            .collect(),
        marks: round
            .into_iter()
            .filter(|&(.., sweep)| centre_marks && sweep > TAU - 1e-6)
            .map(|(center, radius, _)| CentreMark { center, radius })
            .collect(),
        axes: pattern
            .bends
            .iter()
            .map(
                |&FlatBend {
                     line: [from, to], ..
                 }| CentreLine { from, to },
            )
            .collect(),
        ..Drawn::default()
    }
}

/// Points closer than this, millimetres, are one.
const SAME: f64 = 1e-6;

fn same(a: P2, b: P2) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < SAME
}

/// The point halfway along a flat curve, and its two ends if it has ends.
fn middle_and_ends(curve: &FlatCurve) -> (P2, Option<[P2; 2]>) {
    let at = |center: P2, radius: f64, a: f64| {
        [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
    };
    match curve {
        &FlatCurve::Line { from, to } => (
            [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
            Some([from, to]),
        ),
        &FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => (
            at(center, radius, start + sweep / 2.0),
            (sweep.abs() < TAU - 1e-9)
                .then(|| [at(center, radius, start), at(center, radius, start + sweep)]),
        ),
        FlatCurve::Polyline(points) => (
            points.get(points.len() / 2).copied().unwrap_or_default(),
            points.first().zip(points.last()).map(|(&a, &b)| [a, b]),
        ),
    }
}

fn flat_point([x, y]: P2) -> P3 {
    [x, y, 0.0]
}

/// The body laid flat, as dimensions see it: `topology` with each edge of the pattern where
/// the blank has it, and each bend face a cylinder about its bend line, so that the names of
/// the body find them. What the blank does not show is nowhere: nothing can be measured to
/// where it was on the folded part. With it, the lines of the view.
pub fn flat_geometry(topology: &Topology, pattern: &FlatPattern) -> (Topology, Projection) {
    let mut out = topology.clone();
    for edge in &mut out.edges {
        edge.curve = Curve::Other;
        edge.vertices = Vec::new();
    }
    for face in &mut out.faces {
        face.surface = Surface::Other;
    }
    for vertex in &mut out.vertices {
        vertex.point = [f64::NAN; 3];
    }
    let mut projection = Projection::default();
    let mut drawn: Vec<EdgeId> = Vec::new();
    // Where the two edges that shared a corner on the part still meet on the blank.
    let mut corners: BTreeMap<u32, Vec<[P2; 2]>> = BTreeMap::new();
    for piece in &pattern.edges {
        let (middle, ends) = middle_and_ends(&piece.curve);
        projection.curves.push(ProjectedCurve {
            part: 0,
            source: LineSource::Edge(piece.source),
            visible: true,
            middle: flat_point(middle),
            curve: piece.curve.clone(),
        });
        let index = piece.source.0 as usize;
        let Some(before) = topology.edges.get(index) else {
            continue;
        };
        let curve = match (&piece.curve, ends) {
            (&FlatCurve::Line { from, to }, _) => Curve::Line {
                dir: unit(flat_point([to[0] - from[0], to[1] - from[1]]))
                    .unwrap_or([1.0, 0.0, 0.0]),
            },
            (&FlatCurve::Arc { center, radius, .. }, _) => Curve::Circle {
                center: flat_point(center),
                axis: [0.0, 0.0, 1.0],
                radius,
            },
            _ => Curve::Other,
        };
        let mut vertices = Vec::new();
        for point in ends.into_iter().flatten() {
            vertices.push(VertexId(out.vertices.len() as u32));
            out.vertices.push(Vertex {
                point: flat_point(point),
                edges: vec![piece.source],
            });
        }
        // An edge that comes as two pieces is one only if both are of one circle.
        let again = drawn.contains(&piece.source);
        let one =
            !again || out.edges[index].curve == curve && matches!(curve, Curve::Circle { .. });
        drawn.push(piece.source);
        let edge = &mut out.edges[index];
        edge.curve = if one { curve } else { Curve::Other };
        edge.midpoint = flat_point(middle);
        edge.vertices = vertices;
        if let Some(ends) = ends {
            for vertex in &before.vertices {
                corners.entry(vertex.0).or_default().push(ends);
            }
        }
    }
    for (vertex, pieces) in corners {
        let [a, rest @ ..] = &pieces[..] else {
            continue;
        };
        let shared: Vec<P2> = a
            .iter()
            .copied()
            .filter(|p| !rest.is_empty() && rest.iter().all(|b| b.iter().any(|q| same(*p, *q))))
            .collect();
        if let ([point], Some(found)) = (&shared[..], out.vertices.get_mut(vertex as usize)) {
            found.point = flat_point(*point);
        }
    }
    for bend in &pattern.bends {
        let [from, to] = bend.line.map(flat_point);
        let along = unit(sub(to, from)).unwrap_or([1.0, 0.0, 0.0]);
        // The ends of the bend line, as edges of the face: they say how long its axis is.
        let ends: Vec<EdgeId> = [from, to]
            .into_iter()
            .map(|end| {
                out.edges.push(Edge {
                    curve: Curve::Line { dir: along },
                    faces: vec![bend.face],
                    vertices: Vec::new(),
                    length: 0.0,
                    midpoint: end,
                    convexity: None,
                });
                EdgeId(out.edges.len() as u32 - 1)
            })
            .collect();
        if let Some(face) = out.faces.get_mut(bend.face.0 as usize) {
            face.surface = Surface::Cylinder {
                origin: from,
                axis: along,
                radius: bend.radius,
            };
            face.loops = vec![ends];
        }
    }
    (out, projection)
}

/// `pattern` turned over: seen from its other side, so left and right swap, and up and down.
pub fn turned_over(mut pattern: FlatPattern) -> FlatPattern {
    let over = |p: &mut P2| p[0] = -p[0];
    for edge in &mut pattern.edges {
        match &mut edge.curve {
            FlatCurve::Line { from, to } => {
                over(from);
                over(to);
            }
            FlatCurve::Arc {
                center,
                start,
                sweep,
                ..
            } => {
                over(center);
                *start = PI - *start;
                *sweep = -*sweep;
            }
            FlatCurve::Polyline(points) => points.iter_mut().for_each(over),
        }
    }
    for bend in &mut pattern.bends {
        bend.line.iter_mut().for_each(over);
        bend.angle = -bend.angle;
    }
    pattern
}

fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.iter().rev().map(|&b| char::from(b)).collect()
}

/// The middle of a bend line, rounded so that the order of the letters does not turn on the
/// last figure of a number.
fn place_of(bend: &FlatBend) -> [i64; 4] {
    let [a, b] = bend.line;
    let round = |v: f64| (v * 1e4).round() as i64;
    let (low, high) = (round(a[0]).min(round(b[0])), round(a[1]).min(round(b[1])));
    [round(a[0] + b[0]), round(a[1] + b[1]), low, high]
}

/// The bends of `pattern` in the order of their letters, written in `unit`.
pub fn bend_entries(pattern: &FlatPattern, unit: Unit) -> Vec<BendEntry> {
    let mut ordered: Vec<&FlatBend> = pattern.bends.iter().collect();
    ordered.sort_by_key(|b| place_of(b));
    ordered
        .into_iter()
        .enumerate()
        .map(|(n, bend)| BendEntry {
            tag: letters(n),
            up: bend.angle >= 0.0,
            angle: angle(bend.angle.abs() * 180.0 / PI, None),
            radius: length(bend.radius, unit, None),
            line: bend.line,
        })
        .collect()
}

/// `text` along the bend line from `from` to `to`, sheet points, to be read from the bottom
/// or from the right.
pub fn bend_label(from: P2, to: P2, text: String) -> Item {
    let mut turn = (to[1] - from[1]).atan2(to[0] - from[0]);
    if turn > FRAC_PI_2 + 1e-9 {
        turn -= PI;
    } else if turn <= -FRAC_PI_2 + 1e-9 {
        turn += PI;
    }
    let at = [
        (from[0] + to[0]) / 2.0 - turn.sin() * OFF,
        (from[1] + to[1]) / 2.0 + turn.cos() * OFF,
    ];
    let mut label = Label::new(at, HEIGHT, text);
    label.align = Align::Centre;
    label.angle = turn;
    Item::Text(label)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use collet_kernel_api::{FaceId, FlatBoundary, FlatEdge};

    use super::*;

    /// A 100 by 40 blank with two bends across it, one each way.
    fn blank() -> FlatPattern {
        let corners = [[0.0, 0.0], [100.0, 0.0], [100.0, 40.0], [0.0, 40.0]];
        let edges = (0..4)
            .map(|i| FlatEdge {
                curve: FlatCurve::Line {
                    from: corners[i],
                    to: corners[(i + 1) % 4],
                },
                source: EdgeId(0),
                boundary: FlatBoundary::Outline,
            })
            .collect();
        let bend = |x: f64, angle: f64| FlatBend {
            face: FaceId(0),
            angle,
            radius: 2.54,
            allowance: 5.0,
            line: [[x, 0.0], [x, 40.0]],
        };
        FlatPattern {
            thickness: 2.0,
            edges,
            bends: vec![bend(70.0, -FRAC_PI_2), bend(30.0, FRAC_PI_2)],
        }
    }

    #[test]
    fn bends_go_from_the_left_and_are_written_in_the_drawings_units() {
        let found = bend_entries(&blank(), Unit::In);
        assert_eq!(found[0].note(), "UP 90° R .100");
        assert_eq!(found[1].note(), "DOWN 90° R .100");
        assert_eq!((found[0].tag.as_str(), found[1].tag.as_str()), ("A", "B"));
        assert_eq!(bend_entries(&blank(), Unit::Mm)[0].radius, "2.54");
        assert_eq!(letters(27), "AB");
    }

    #[test]
    fn a_note_reads_up_an_upright_line() {
        let Item::Text(label) = bend_label([5.0, 40.0], [5.0, 0.0], "A".to_owned()) else {
            panic!("a text");
        };
        assert!((label.angle - FRAC_PI_2).abs() < 1e-9);
        assert_eq!(label.at, [4.0, 20.0]);
    }

    #[test]
    fn turned_over_mirrors_and_swaps_up_and_down() {
        let over = turned_over(blank());
        assert_eq!(over.bends[1].line[0], [-30.0, 0.0]);
        assert!(over.bends[1].angle < 0.0);
        let bounds = flat_drawn(&over, true).bounds().unwrap();
        assert_eq!(bounds, ([-100.0, 0.0], [0.0, 40.0]));
    }
}
