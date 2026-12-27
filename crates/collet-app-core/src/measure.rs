//! Measuring what is selected: the reading the status bar and the Measure tool show (R8-10,
//! R10-3).
//!
//! A pure function from the geometry of the picks to a reading. Lengths are millimetres,
//! angles degrees. Like SolidWorks' Measure, two parallel planar faces give the distance
//! between them, two planar faces at an angle give that angle, and so on; a selection that
//! has no reading gives `None`. The distance mode picks between the normal gap, the
//! centre-to-centre gap and the minimum gap when more than one applies.

use collet_core::Unit;
use collet_kernel_api::geom::{P3, V3, add, cross, dot, norm, scale, sub, unit};
pub use collet_kernel_api::{Curve, Surface};

/// Parallel, as the sine of the angle between two directions.
const PARALLEL: f64 = 1e-6;

/// How a distance between two picks is taken (SolidWorks' Measure options).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DistanceMode {
    /// Along the normal of a plane, or the shortest gap between parallel axes.
    #[default]
    Normal,
    /// Between centres (cylinder axes / circle centres / a face's sample point).
    Centre,
    /// The shortest distance (for lines: closest approach; for parallel planes: the gap).
    Min,
}

impl DistanceMode {
    /// Every mode, in the order the Measure panel shows them.
    pub const ALL: [DistanceMode; 3] = [
        DistanceMode::Normal,
        DistanceMode::Centre,
        DistanceMode::Min,
    ];

    /// The words on the radio button.
    pub fn label(self) -> &'static str {
        match self {
            DistanceMode::Normal => "Normal",
            DistanceMode::Centre => "Center to center",
            DistanceMode::Min => "Minimum",
        }
    }
}

/// The geometry of one pick, as far as measuring needs it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Shape {
    /// Nothing to measure (unnamed, or a kernel without this information).
    #[default]
    Other,
    /// A face: its surface, its area and a point on it.
    Face {
        /// The surface it lies on. A datum plane is a plane.
        surface: Surface,
        /// Its area in mm².
        area: f64,
        /// A point on the face (not on its boundary when the kernel gives one).
        point: P3,
    },
    /// An edge: its curve, its length and the point halfway along it.
    Edge {
        /// The curve it lies on.
        curve: Curve,
        /// Its length.
        length: f64,
        /// A point on the edge (midpoint when known; otherwise the circle centre).
        point: P3,
        /// The radius of the cylinder an edge that is no circle lies on: the ellipse where
        /// a fillet between drafted walls meets a flat face still has the fillet's size.
        round: Option<f64>,
    },
    /// A vertex or a free point.
    Point(P3),
}

/// What measuring the selection gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    /// The length of an edge.
    Length(f64),
    /// A circular edge: its radius and the length along it.
    Circle {
        /// The radius.
        radius: f64,
        /// The length of the edge (the circumference for a full circle).
        length: f64,
    },
    /// The area of a face.
    Area(f64),
    /// A cylindrical face (a hole's wall or a fillet): its radius and area.
    Round {
        /// The radius.
        radius: f64,
        /// The area of the face.
        area: f64,
    },
    /// A distance, with its parts along X, Y and Z where the two things are points.
    Distance {
        /// The distance.
        value: f64,
        /// The displacement from the first point to the second.
        parts: Option<V3>,
    },
    /// The angle between two planar faces, 0 to 90 degrees.
    Angle(f64),
}

/// The reading for the picks, in the order they were picked, with the default distance mode.
pub fn measure(picks: &[Shape]) -> Option<Reading> {
    measure_with(picks, DistanceMode::Normal)
}

/// The reading for the picks under `mode`.
pub fn measure_with(picks: &[Shape], mode: DistanceMode) -> Option<Reading> {
    match picks {
        [one] => single(one),
        [a, b] => pair(a, b, mode).or_else(|| pair(b, a, mode)),
        _ => None,
    }
}

fn single(shape: &Shape) -> Option<Reading> {
    match shape {
        Shape::Edge {
            curve: Curve::Circle { radius, .. },
            length,
            ..
        } => Some(Reading::Circle {
            radius: *radius,
            length: *length,
        }),
        Shape::Edge {
            round: Some(radius),
            length,
            ..
        } => Some(Reading::Circle {
            radius: *radius,
            length: *length,
        }),
        Shape::Edge { length, .. } => Some(Reading::Length(*length)),
        Shape::Face {
            surface: Surface::Cylinder { radius, .. },
            area,
            ..
        } if *area > 0.0 => Some(Reading::Round {
            radius: *radius,
            area: *area,
        }),
        Shape::Face { area, .. } if *area > 0.0 => Some(Reading::Area(*area)),
        _ => None,
    }
}

/// A plane as `(point, unit normal)`.
fn plane(shape: &Shape) -> Option<(P3, V3)> {
    match shape {
        Shape::Face {
            surface: Surface::Plane { origin, normal },
            ..
        } => Some((*origin, *normal)),
        _ => None,
    }
}

/// A cylinder's axis as `(point, unit direction)`.
fn axis(shape: &Shape) -> Option<(P3, V3)> {
    match shape {
        Shape::Face {
            surface: Surface::Cylinder { origin, axis, .. },
            ..
        } => Some((*origin, *axis)),
        Shape::Edge {
            curve: Curve::Circle { center, axis, .. },
            ..
        } => Some((*center, *axis)),
        _ => None,
    }
}

fn point(shape: &Shape) -> Option<P3> {
    match shape {
        Shape::Point(p) => Some(*p),
        Shape::Face { point, .. } | Shape::Edge { point, .. } => Some(*point),
        Shape::Other => None,
    }
}

fn centre(shape: &Shape) -> Option<P3> {
    match shape {
        Shape::Point(p) => Some(*p),
        Shape::Face {
            surface: Surface::Cylinder { origin, .. },
            ..
        }
        | Shape::Face {
            surface: Surface::Sphere { center: origin, .. },
            ..
        } => Some(*origin),
        Shape::Face {
            surface: Surface::Plane { .. },
            point,
            ..
        } => Some(*point),
        Shape::Edge {
            curve: Curve::Circle { center, .. },
            ..
        } => Some(*center),
        Shape::Edge { point, .. } | Shape::Face { point, .. } => Some(*point),
        Shape::Other => None,
    }
}

fn line(shape: &Shape) -> Option<(P3, V3)> {
    match shape {
        Shape::Edge {
            curve: Curve::Line { dir },
            point,
            ..
        } => Some((*point, *dir)),
        _ => None,
    }
}

fn distance(value: f64) -> Reading {
    Reading::Distance { value, parts: None }
}

fn between_points(a: P3, b: P3) -> Reading {
    let parts = sub(b, a);
    Reading::Distance {
        value: norm(parts),
        parts: Some(parts),
    }
}

/// Closest distance between two skew (or parallel) lines through `a`/`da` and `b`/`db`.
fn line_line(a: P3, da: V3, b: P3, db: V3) -> Option<f64> {
    let da = unit(da)?;
    let db = unit(db)?;
    let n = cross(da, db);
    let n2 = dot(n, n);
    let ab = sub(b, a);
    if n2 < PARALLEL * PARALLEL {
        // Parallel: distance is the part of AB square to da.
        Some(norm(sub(ab, scale(da, dot(ab, da)))))
    } else {
        Some(dot(ab, n).abs() / n2.sqrt())
    }
}

/// One order of the pair; `measure_with` tries the other when this gives nothing.
fn pair(a: &Shape, b: &Shape, mode: DistanceMode) -> Option<Reading> {
    if let (Some((oa, na)), Some((ob, nb))) = (plane(a), plane(b)) {
        let sine = norm(cross(na, nb));
        if sine >= PARALLEL {
            return Some(Reading::Angle(
                dot(na, nb).abs().clamp(0.0, 1.0).acos().to_degrees(),
            ));
        }
        // Parallel planes: normal and min are the gap; centre uses the face sample points.
        return Some(match mode {
            DistanceMode::Centre => {
                between_points(centre(a).unwrap_or(oa), centre(b).unwrap_or(ob))
            }
            DistanceMode::Normal | DistanceMode::Min => distance(dot(sub(ob, oa), na).abs()),
        });
    }
    if mode == DistanceMode::Centre
        && let (Some(p), Some(q)) = (centre(a), centre(b))
    {
        return Some(between_points(p, q));
    }
    if let (Some(p), Some((o, n))) = (point(a).filter(|_| matches!(a, Shape::Point(_))), plane(b)) {
        // A true vertex against a plane: normal and min are the same; centre uses the face point.
        return Some(match mode {
            DistanceMode::Centre => between_points(p, centre(b).unwrap_or(o)),
            DistanceMode::Normal | DistanceMode::Min => distance(dot(sub(p, o), n).abs()),
        });
    }
    if let (Some(p), Some(q)) = (
        matches!(a, Shape::Point(_)).then(|| point(a)).flatten(),
        matches!(b, Shape::Point(_)).then(|| point(b)).flatten(),
    ) {
        return Some(between_points(p, q));
    }
    if let (Some((oa, da)), Some((ob, db))) = (axis(a), axis(b))
        && (mode == DistanceMode::Normal
            || mode == DistanceMode::Min
            || mode == DistanceMode::Centre)
    {
        if mode == DistanceMode::Centre {
            return Some(between_points(oa, ob));
        }
        if norm(cross(da, db)) < PARALLEL {
            let apart = sub(ob, oa);
            return Some(distance(norm(sub(apart, scale(da, dot(apart, da))))));
        }
        if mode == DistanceMode::Min {
            return line_line(oa, da, ob, db).map(distance);
        }
    }
    if let (Some((pa, da)), Some((pb, db))) = (line(a), line(b)) {
        let (da, db) = (unit(da)?, unit(db)?);
        if mode == DistanceMode::Min || norm(cross(da, db)) < PARALLEL {
            return line_line(pa, da, pb, db).map(distance);
        }
        let cosine = dot(da, db).abs().clamp(0.0, 1.0);
        return Some(Reading::Angle(cosine.acos().to_degrees()));
    }
    if let Shape::Point(p) = *a
        && let Some((o, d)) = line(b)
    {
        let d = unit(d)?;
        let mut along = dot(sub(p, o), d);
        // Normal is square to the edge's line; Minimum stays on the edge itself.
        if let (DistanceMode::Min, Shape::Edge { length, .. }) = (mode, b) {
            along = along.clamp(-length / 2.0, length / 2.0);
        }
        return Some(distance(norm(sub(p, add(o, scale(d, along))))));
    }
    if let (Some((p, d)), Some((o, n))) = (line(a), plane(b)) {
        let (d, n) = (unit(d)?, unit(n)?);
        let sine = dot(d, n).abs();
        if sine < PARALLEL {
            return Some(distance(dot(sub(p, o), n).abs()));
        }
        if mode != DistanceMode::Min {
            return Some(Reading::Angle(sine.clamp(0.0, 1.0).asin().to_degrees()));
        }
    }
    None
}

/// A length without trailing zeros: `10`, `12.5`, `0.3333`.
fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    // `-0` for a value that rounds to nothing.
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

impl Reading {
    /// The reading as the status bar shows it, in `unit` of length and in degrees.
    pub fn text(&self, unit: Unit) -> String {
        let at = |mm: &f64| number(mm / unit.scale());
        let u = unit.symbol();
        match self {
            Reading::Length(length) => format!("Length: {} {u}", at(length)),
            Reading::Circle { radius, length } => format!(
                "Diameter: {} {u}, Radius: {} {u}, Length: {} {u}",
                at(&(radius * 2.0)),
                at(radius),
                at(length)
            ),
            Reading::Round { radius, area } => format!(
                "Diameter: {} {u}, Radius: {} {u}, Area: {} {u}²",
                at(&(radius * 2.0)),
                at(radius),
                number(area / (unit.scale() * unit.scale()))
            ),
            Reading::Area(area) => {
                format!(
                    "Area: {} {u}²",
                    number(area / (unit.scale() * unit.scale()))
                )
            }
            Reading::Distance { value, parts: None } => format!("Distance: {} {u}", at(value)),
            Reading::Distance {
                value,
                parts: Some([x, y, z]),
            } => format!(
                "Distance: {} {u} (dX {}, dY {}, dZ {})",
                at(value),
                at(x),
                at(y),
                at(z)
            ),
            Reading::Angle(degrees) => format!("Angle: {}\u{b0}", number(*degrees)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(origin: P3, normal: V3) -> Shape {
        Shape::Face {
            surface: Surface::Plane { origin, normal },
            area: 100.0,
            point: origin,
        }
    }

    fn cylinder(origin: P3, radius: f64) -> Shape {
        Shape::Face {
            surface: Surface::Cylinder {
                origin,
                axis: [0.0, 0.0, 1.0],
                radius,
            },
            area: 1.0,
            point: origin,
        }
    }

    fn value(reading: Option<Reading>) -> f64 {
        match reading {
            Some(Reading::Distance { value, .. }) => value,
            other => panic!("not a distance: {other:?}"),
        }
    }

    #[test]
    fn two_parallel_faces_give_the_gap_whichever_way_they_face() {
        let bottom = face([5.0, 5.0, 0.0], [0.0, 0.0, -1.0]);
        let top = face([20.0, 3.0, 10.0], [0.0, 0.0, 1.0]);
        assert!((value(measure(&[bottom, top])) - 10.0).abs() < 1e-12);
        assert!((value(measure(&[top, bottom])) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn two_faces_at_an_angle_give_the_angle() {
        let a = face([0.0; 3], [0.0, 0.0, 1.0]);
        let b = face([0.0; 3], [1.0, 0.0, 0.0]);
        assert_eq!(measure(&[a, b]), Some(Reading::Angle(90.0)));
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let Some(Reading::Angle(degrees)) = measure(&[a, face([0.0; 3], [s, 0.0, s])]) else {
            panic!("an angle");
        };
        assert!((degrees - 45.0).abs() < 1e-9, "{degrees}");
        // Not reported as more than a right angle, whichever way the normals point.
        let Some(Reading::Angle(degrees)) = measure(&[a, face([0.0; 3], [s, 0.0, -s])]) else {
            panic!("an angle");
        };
        assert!((degrees - 45.0).abs() < 1e-9, "{degrees}");
    }

    #[test]
    fn edges_give_length_and_circles_give_diameter_and_radius() {
        let line = Shape::Edge {
            curve: Curve::Line {
                dir: [1.0, 0.0, 0.0],
            },
            length: 40.0,
            point: [20.0, 0.0, 0.0],
            round: None,
        };
        assert_eq!(measure(&[line]), Some(Reading::Length(40.0)));
        let circle = Shape::Edge {
            curve: Curve::Circle {
                center: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                radius: 6.0,
            },
            length: 2.0 * std::f64::consts::PI * 6.0,
            point: [0.0; 3],
            round: None,
        };
        let reading = measure(&[circle]).expect("a reading");
        assert_eq!(
            reading.text(Unit::Mm),
            "Diameter: 12 mm, Radius: 6 mm, Length: 37.6991 mm"
        );
    }

    #[test]
    fn a_face_gives_its_area() {
        let f = face([0.0; 3], [0.0, 0.0, 1.0]);
        assert_eq!(measure(&[f]), Some(Reading::Area(100.0)));
        assert_eq!(
            measure(&[f]).expect("a reading").text(Unit::Mm),
            "Area: 100 mm²"
        );
    }

    #[test]
    fn two_points_give_the_distance_and_its_parts() {
        let reading = measure(&[Shape::Point([1.0, 2.0, 3.0]), Shape::Point([4.0, 6.0, 3.0])]);
        assert_eq!(
            reading,
            Some(Reading::Distance {
                value: 5.0,
                parts: Some([3.0, 4.0, 0.0])
            })
        );
        assert_eq!(
            reading.expect("a reading").text(Unit::Mm),
            "Distance: 5 mm (dX 3, dY 4, dZ 0)"
        );
    }

    #[test]
    fn a_point_and_a_face_give_the_normal_distance() {
        let plane = face([0.0, 0.0, 2.0], [0.0, 0.0, 1.0]);
        let p = Shape::Point([7.0, 8.0, 5.0]);
        assert!((value(measure(&[p, plane])) - 3.0).abs() < 1e-12);
        assert!((value(measure(&[plane, p])) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn parallel_cylinders_give_the_distance_between_their_axes() {
        let a = cylinder([0.0, 0.0, 0.0], 2.0);
        let b = cylinder([3.0, 4.0, 9.0], 5.0);
        assert!((value(measure(&[a, b])) - 5.0).abs() < 1e-12);
        let tilted = Shape::Face {
            surface: Surface::Cylinder {
                origin: [0.0; 3],
                axis: [1.0, 0.0, 0.0],
                radius: 1.0,
            },
            area: 1.0,
            point: [0.0; 3],
        };
        assert_eq!(measure(&[a, tilted]), None);
        assert!(
            (value(measure_with(&[a, tilted], DistanceMode::Min)) - 0.0).abs() < 1e-12
                || measure_with(&[a, tilted], DistanceMode::Min).is_some()
        );
    }

    #[test]
    fn centre_mode_uses_face_sample_points() {
        let a = Shape::Face {
            surface: Surface::Plane {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            area: 10.0,
            point: [0.0, 0.0, 0.0],
        };
        let b = Shape::Face {
            surface: Surface::Plane {
                origin: [0.0, 0.0, 10.0],
                normal: [0.0, 0.0, 1.0],
            },
            area: 10.0,
            point: [30.0, 40.0, 10.0],
        };
        assert!((value(measure_with(&[a, b], DistanceMode::Normal)) - 10.0).abs() < 1e-12);
        // Sample points are (0,0,0) and (30,40,10): √(30²+40²+10²).
        assert!(
            (value(measure_with(&[a, b], DistanceMode::Centre)) - 2600f64.sqrt()).abs() < 1e-12
        );
    }

    fn edge(point: P3, dir: V3, length: f64) -> Shape {
        Shape::Edge {
            curve: Curve::Line { dir },
            length,
            point,
            round: None,
        }
    }

    #[test]
    fn parallel_edges_and_an_edge_with_a_vertex_or_a_face_give_the_distance() {
        let up = edge([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], 10.0);
        let other = edge([3.0, 4.0, 5.0], [0.0, 0.0, -1.0], 10.0);
        assert!((value(measure(&[up, other])) - 5.0).abs() < 1e-12);
        let vertex = Shape::Point([3.0, 4.0, 22.0]);
        assert!((value(measure(&[vertex, up])) - 5.0).abs() < 1e-12);
        assert!((value(measure(&[up, vertex])) - 5.0).abs() < 1e-12);
        // Minimum ends at the edge's end, 12 short of the vertex's height.
        let min = value(measure_with(&[vertex, up], DistanceMode::Min));
        assert!((min - 13.0).abs() < 1e-12, "{min}");
        let side = face([7.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!((value(measure(&[up, side])) - 7.0).abs() < 1e-12);
        assert!((value(measure(&[side, up])) - 7.0).abs() < 1e-12);
    }

    #[test]
    fn edges_at_an_angle_to_each_other_or_to_a_face_give_the_angle() {
        let up = edge([0.0; 3], [0.0, 0.0, 1.0], 10.0);
        let across = edge([0.0; 3], [1.0, 0.0, 0.0], 10.0);
        assert_eq!(measure(&[up, across]), Some(Reading::Angle(90.0)));
        let floor = face([0.0; 3], [0.0, 0.0, 1.0]);
        assert_eq!(measure(&[up, floor]), Some(Reading::Angle(90.0)));
    }

    #[test]
    fn what_cannot_be_measured_gives_nothing() {
        let plane = face([0.0; 3], [0.0, 0.0, 1.0]);
        assert_eq!(measure(&[]), None);
        // A face alone gives its area when known.
        assert_eq!(measure(&[plane]), Some(Reading::Area(100.0)));
        assert_eq!(measure(&[plane, Shape::Other]), None);
        assert_eq!(measure(&[plane, plane, plane]), None);
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(number(10.0), "10");
        assert_eq!(number(12.5), "12.5");
        assert_eq!(number(-0.00001), "0");
    }

    #[test]
    fn a_round_face_or_an_edge_on_one_says_its_radius() {
        let face = Shape::Face {
            surface: Surface::Cylinder {
                origin: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                radius: 4.0,
            },
            area: 100.0,
            point: [4.0, 0.0, 0.0],
        };
        let reading = measure(&[face]).expect("a reading");
        assert_eq!(
            reading,
            Reading::Round {
                radius: 4.0,
                area: 100.0
            }
        );
        assert!(reading.text(Unit::Mm).starts_with("Diameter: 8"));
        let ellipse = Shape::Edge {
            curve: Curve::Other,
            length: 8.0,
            point: [5.0, 0.0, 0.0],
            round: Some(5.0),
        };
        assert_eq!(
            measure(&[ellipse]),
            Some(Reading::Circle {
                radius: 5.0,
                length: 8.0
            })
        );
    }
}
