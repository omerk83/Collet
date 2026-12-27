//! Sketch geometry as the editor sees it: planes, the entities read from the build report,
//! distances for picking, and the points a pointer snaps to.

use collet_sketch::{Align, TextSpec};
use glam::{DQuat, DVec2, DVec3};
use serde_json::{Value, json};

/// A datum plane of a part, under SolidWorks' names with Z up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Datum {
    /// The XZ plane.
    Front,
    /// The XY plane.
    Top,
    /// The YZ plane.
    Right,
}

impl Datum {
    /// The three planes, in the order of the feature tree.
    pub const ALL: [Datum; 3] = [Datum::Front, Datum::Top, Datum::Right];

    /// The name in the tree.
    pub fn name(self) -> &'static str {
        match self {
            Datum::Front => "Front Plane",
            Datum::Top => "Top Plane",
            Datum::Right => "Right Plane",
        }
    }

    /// The name a sketch definition uses (`plane.datum`).
    pub fn key(self) -> &'static str {
        match self {
            Datum::Front => "XZ",
            Datum::Top => "XY",
            Datum::Right => "YZ",
        }
    }

    /// The datum a sketch definition names.
    pub fn of_key(key: &str) -> Option<Datum> {
        Datum::ALL.into_iter().find(|d| d.key() == key)
    }

    /// The plane, as `builtin/sketch` places it (`collet-features/src/sketch.rs`).
    pub fn plane(self) -> Plane {
        let (x, normal) = match self {
            Datum::Front => (DVec3::X, DVec3::NEG_Y),
            Datum::Top => (DVec3::X, DVec3::Z),
            Datum::Right => (DVec3::Y, DVec3::X),
        };
        Plane {
            origin: DVec3::ZERO,
            x,
            normal,
        }
    }
}

/// A plane in the part: where sketch coordinates `(0, 0)` are, sketch X, and the normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// The point of sketch `(0, 0)`.
    pub origin: DVec3,
    /// Sketch X, unit length.
    pub x: DVec3,
    /// The normal, unit length. Sketch Y is `normal × x`.
    pub normal: DVec3,
}

impl Plane {
    /// Sketch Y.
    pub fn y(&self) -> DVec3 {
        self.normal.cross(self.x)
    }

    /// The point in space of sketch point `p`.
    pub fn at(&self, p: DVec2) -> DVec3 {
        self.origin + self.x * p.x + self.y() * p.y
    }

    /// Where a line of sight meets the plane, in sketch coordinates.
    pub fn hit(&self, (from, along): (DVec3, DVec3)) -> Option<DVec2> {
        let facing = along.dot(self.normal);
        if facing.abs() < 1e-9 {
            return None;
        }
        let t = (self.origin - from).dot(self.normal) / facing;
        let point = from + along * t - self.origin;
        Some(DVec2::new(point.dot(self.x), point.dot(self.y())))
    }

    /// How far along a line of sight the plane is; `None` if the line runs along it.
    pub fn depth(&self, (from, along): (DVec3, DVec3)) -> Option<f64> {
        let facing = along.dot(self.normal);
        (facing.abs() > 1e-9).then(|| (self.origin - from).dot(self.normal) / facing)
    }

    /// A camera orientation that looks at the plane from the side its normal points to,
    /// with sketch Y up: SolidWorks' Normal To.
    pub fn facing(&self) -> DQuat {
        let back = self.normal;
        let up = self.y();
        let right = up.cross(back);
        DQuat::from_mat3(&glam::DMat3::from_cols(right, up, back)).normalize()
    }

    /// The plane as the report gives it (`sketch.plane`).
    pub fn from_json(value: &Value) -> Option<Plane> {
        let vector = |key: &str| {
            let n: Vec<f64> = value[key]
                .as_array()?
                .iter()
                .filter_map(Value::as_f64)
                .collect();
            match n[..] {
                [x, y, z] => Some(DVec3::new(x, y, z)),
                _ => None,
            }
        };
        Some(Plane {
            origin: vector("origin")?,
            x: vector("x")?,
            normal: vector("normal")?,
        })
    }
}

/// The shape of a sketch entity.
#[derive(Debug, Clone, PartialEq)]
pub enum Geom {
    /// A point.
    Point(DVec2),
    /// A segment.
    Line(DVec2, DVec2),
    /// An arc, counter-clockwise from `from` to `to`.
    Arc {
        /// Centre.
        center: DVec2,
        /// Start.
        from: DVec2,
        /// End.
        to: DVec2,
    },
    /// A circle.
    Circle {
        /// Centre.
        center: DVec2,
        /// Radius.
        radius: f64,
    },
    /// A full ellipse: its centre and the ends of its axes.
    Ellipse {
        /// Centre.
        center: DVec2,
        /// The end of one axis.
        major: DVec2,
        /// The end of the other.
        minor: DVec2,
        /// For an arc of it, the parameters it runs from and to.
        trim: Option<[f64; 2]>,
    },
    /// A spline through points; `true` if closed; the part drawn, if it is trimmed.
    Spline(Vec<DVec2>, bool, Option<[f64; 2]>),
    /// Text, anchored at `at` on its baseline.
    Text {
        /// The anchor.
        at: DVec2,
        /// What it says and how it looks.
        spec: TextSpec,
    },
}

/// Straight pieces to one span of a spline on screen.
const SPAN_PIECES: usize = 24;

fn range(value: &Value) -> Option<[f64; 2]> {
    Some([value.get(0)?.as_f64()?, value.get(1)?.as_f64()?])
}

fn flat(p: DVec2) -> [f64; 2] {
    [p.x, p.y]
}

fn p2(value: &Value) -> Option<DVec2> {
    let n: Vec<f64> = value.as_array()?.iter().filter_map(Value::as_f64).collect();
    match n[..] {
        [x, y] => Some(DVec2::new(x, y)),
        _ => None,
    }
}

/// `[x, y]` as a sketch definition stores it.
pub fn json_point(p: DVec2) -> Value {
    json!([p.x, p.y])
}

impl Geom {
    /// The shape of an entity in a sketch's JSON form.
    pub fn from_json(entity: &Value) -> Option<Geom> {
        if let Some(line) = entity.get("line") {
            return Some(Geom::Line(p2(&line["from"])?, p2(&line["to"])?));
        }
        if let Some(arc) = entity.get("arc") {
            return Some(Geom::Arc {
                center: p2(&arc["center"])?,
                from: p2(&arc["from"])?,
                to: p2(&arc["to"])?,
            });
        }
        if let Some(circle) = entity.get("circle") {
            return Some(Geom::Circle {
                center: p2(&circle["center"])?,
                radius: circle["radius"].as_f64()?,
            });
        }
        if let Some(ellipse) = entity.get("ellipse") {
            return Some(Geom::Ellipse {
                center: p2(&ellipse["center"])?,
                major: p2(&ellipse["major"])?,
                minor: p2(&ellipse["minor"])?,
                trim: range(&ellipse["trim"]),
            });
        }
        if let Some(spline) = entity.get("spline") {
            let points = spline["points"].as_array()?.iter().map(p2);
            return Some(Geom::Spline(
                points.collect::<Option<Vec<_>>>()?,
                spline["closed"] == true,
                range(&spline["trim"]),
            ));
        }
        if let Some(text) = entity.get("text") {
            return Some(Geom::Text {
                at: p2(&text["at"])?,
                spec: TextSpec {
                    string: text["string"].as_str()?.to_owned(),
                    height: text["height"].as_f64()?,
                    angle: text["angle"].as_f64().unwrap_or(0.0),
                    bold: text["bold"] == true,
                    align: text["align"]
                        .as_str()
                        .and_then(Align::parse)
                        .unwrap_or_default(),
                },
            });
        }
        let point = entity.get("point")?;
        Some(Geom::Point(p2(&point["at"])?))
    }

    /// The entity in a sketch's JSON form, without its id.
    pub fn to_json(&self) -> Value {
        match *self {
            Geom::Point(at) => json!({"point": {"at": json_point(at)}}),
            Geom::Line(from, to) => {
                json!({"line": {"from": json_point(from), "to": json_point(to)}})
            }
            Geom::Arc { center, from, to } => json!({"arc": {
                "center": json_point(center), "from": json_point(from), "to": json_point(to)}}),
            Geom::Circle { center, radius } => {
                json!({"circle": {"center": json_point(center), "radius": radius}})
            }
            Geom::Ellipse {
                center,
                major,
                minor,
                trim,
            } => {
                let mut out = json!({"ellipse": {
                    "center": json_point(center), "major": json_point(major),
                    "minor": json_point(minor)}});
                if let Some(trim) = trim {
                    out["ellipse"]["trim"] = json!(trim);
                }
                out
            }
            Geom::Text { at, ref spec } => super::text::to_json(at, spec),
            Geom::Spline(ref points, closed, trim) => {
                let points: Vec<Value> = points.iter().copied().map(json_point).collect();
                let mut out = json!({"spline": {"points": points}});
                if closed {
                    out["spline"]["closed"] = json!(true);
                }
                if let Some(trim) = trim {
                    out["spline"]["trim"] = json!(trim);
                }
                out
            }
        }
    }

    /// The two ends of a trimmed ellipse or spline.
    pub fn trimmed_ends(&self) -> Option<[DVec2; 2]> {
        match *self {
            Geom::Ellipse {
                center,
                major,
                minor,
                trim: Some(trim),
            } => Some(trim.map(|t| {
                DVec2::from(collet_sketch::curve::ellipse_point(
                    flat(center),
                    flat(major),
                    flat(minor),
                    t,
                ))
            })),
            Geom::Spline(ref points, closed, Some(trim)) => {
                let points: Vec<[f64; 2]> = points.iter().copied().map(flat).collect();
                let spans = collet_sketch::curve::spline_beziers(&points, closed);
                Some(trim.map(|u| DVec2::from(collet_sketch::curve::spline_at(&spans, closed, u))))
            }
            _ => None,
        }
    }

    /// The runs of straight pieces that draw the shape: one, except for text, which has one
    /// closed run to each outline of its letters.
    pub fn runs(&self) -> Vec<Vec<DVec2>> {
        match *self {
            Geom::Text { at, ref spec } => collet_sketch::text::polylines(flat(at), spec, 6)
                .into_iter()
                .map(|run| run.into_iter().map(DVec2::from).collect())
                .collect(),
            _ => vec![self.polyline()],
        }
    }

    /// Points along the shape, close enough together to draw it with straight pieces.
    /// Draw text with [`Geom::runs`]: here its outlines run into each other.
    pub fn polyline(&self) -> Vec<DVec2> {
        let around = |center: DVec2, radius: f64, start: f64, sweep: f64| {
            let steps = ((sweep.abs() / std::f64::consts::TAU) * 96.0)
                .ceil()
                .max(4.0) as usize;
            (0..=steps)
                .map(|i| {
                    let a = start + sweep * i as f64 / steps as f64;
                    center + DVec2::new(a.cos(), a.sin()) * radius
                })
                .collect()
        };
        let back = |points: Vec<[f64; 2]>| points.into_iter().map(DVec2::from).collect();
        match *self {
            Geom::Ellipse {
                center,
                major,
                minor,
                trim,
            } => {
                let [from, to] = trim.unwrap_or([0.0, std::f64::consts::TAU]);
                let steps = (((to - from) / std::f64::consts::TAU) * 96.0)
                    .ceil()
                    .max(4.0) as usize;
                (0..=steps)
                    .map(|i| {
                        DVec2::from(collet_sketch::curve::ellipse_point(
                            flat(center),
                            flat(major),
                            flat(minor),
                            from + (to - from) * i as f64 / steps as f64,
                        ))
                    })
                    .collect()
            }
            Geom::Spline(ref points, closed, trim) => {
                let points: Vec<[f64; 2]> = points.iter().copied().map(flat).collect();
                match trim {
                    None => back(collet_sketch::curve::spline_polyline(
                        &points,
                        closed,
                        SPAN_PIECES,
                    )),
                    Some([from, to]) => {
                        let spans = collet_sketch::curve::spline_beziers(&points, closed);
                        let steps = ((to - from) * SPAN_PIECES as f64).ceil().max(4.0) as usize;
                        (0..=steps)
                            .map(|i| {
                                let u = from + (to - from) * i as f64 / steps as f64;
                                DVec2::from(collet_sketch::curve::spline_at(&spans, closed, u))
                            })
                            .collect()
                    }
                }
            }
            Geom::Point(at) => vec![at],
            Geom::Text { .. } => self.runs().concat(),
            Geom::Line(from, to) => vec![from, to],
            Geom::Circle { center, radius } => around(center, radius, 0.0, std::f64::consts::TAU),
            Geom::Arc { center, from, to } => {
                let (start, sweep) = arc_angles(center, from, to);
                around(center, (from - center).length(), start, sweep)
            }
        }
    }

    /// How far `p` is from the shape.
    pub fn distance(&self, p: DVec2) -> f64 {
        match *self {
            Geom::Ellipse { .. } | Geom::Spline(..) | Geom::Text { .. } => self
                .runs()
                .iter()
                .flat_map(|run| run.windows(2))
                .map(|w| segment_distance(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min),
            Geom::Point(at) => (p - at).length(),
            Geom::Line(a, b) => segment_distance(p, a, b),
            Geom::Circle { center, radius } => ((p - center).length() - radius).abs(),
            Geom::Arc { center, from, to } => {
                let (start, sweep) = arc_angles(center, from, to);
                let angle = (p - center).to_angle();
                let into = (angle - start).rem_euclid(std::f64::consts::TAU);
                if into <= sweep {
                    ((p - center).length() - (from - center).length()).abs()
                } else {
                    (p - from).length().min((p - to).length())
                }
            }
        }
    }
}

/// The start angle and the counter-clockwise sweep of an arc.
fn arc_angles(center: DVec2, from: DVec2, to: DVec2) -> (f64, f64) {
    let start = (from - center).to_angle();
    let end = (to - center).to_angle();
    let mut sweep = (end - start).rem_euclid(std::f64::consts::TAU);
    if sweep < 1e-12 {
        sweep = std::f64::consts::TAU;
    }
    (start, sweep)
}

fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let along = b - a;
    let t = if along.length_squared() < 1e-24 {
        0.0
    } else {
        ((p - a).dot(along) / along.length_squared()).clamp(0.0, 1.0)
    };
    (p - (a + along * t)).length()
}

/// One entity of the sketch on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Its id.
    pub id: String,
    /// Where it is.
    pub geom: Geom,
    /// Construction geometry.
    pub construction: bool,
    /// Follows an edge or vertex of the model: nothing in the sketch moves it.
    pub reference: bool,
    /// For an offset curve, the curve it follows and how far to its left.
    pub follows: Option<(String, f64)>,
}

impl Shape {
    /// An entity in a sketch's JSON form.
    pub fn from_json(entity: &Value) -> Option<Shape> {
        Some(Shape {
            id: entity["id"].as_str()?.to_owned(),
            geom: Geom::from_json(entity)?,
            construction: entity["construction"] == true,
            reference: entity["reference"].is_object(),
            follows: entity["offset_of"]["of"]
                .as_str()
                .map(str::to_owned)
                .zip(entity["offset_of"]["distance"].as_f64()),
        })
    }
}

/// What a point snaps to.
#[derive(Debug, Clone, PartialEq)]
pub enum Snap {
    /// A point of the sketch: the origin (`origin`), the end or centre of an entity
    /// (`e_x.end`), or a point entity (`e_x`). Snapping adds a coincident relation.
    Point {
        /// Where it is.
        at: DVec2,
        /// How a constraint refers to it.
        reference: String,
    },
    /// The middle of a line. Snapping adds a midpoint relation.
    Middle {
        /// Where it is.
        at: DVec2,
        /// The line.
        line: String,
    },
    /// A place on a line, arc or circle. Snapping adds an on-curve relation.
    Curve {
        /// Where it is.
        at: DVec2,
        /// The entity.
        entity: String,
    },
}

impl Snap {
    /// Where the point goes.
    pub fn at(&self) -> DVec2 {
        match self {
            Snap::Point { at, .. } | Snap::Middle { at, .. } | Snap::Curve { at, .. } => *at,
        }
    }

    /// The relation that keeps point `me` (`e_x.start`, or a point entity's id) here.
    pub fn relation(&self, me: &str) -> Value {
        match self {
            Snap::Point { reference, .. } => json!({"coincident": [me, reference]}),
            Snap::Middle { line, .. } => json!({"midpoint": [me, line]}),
            Snap::Curve { entity, .. } => json!({"on": [me, entity]}),
        }
    }
}

/// Every point of `shapes` a pointer can snap to, the origin first.
pub fn snap_points(shapes: &[Shape]) -> Vec<Snap> {
    let mut points = vec![Snap::Point {
        at: DVec2::ZERO,
        reference: "origin".to_owned(),
    }];
    let point = |at: DVec2, reference: String| Snap::Point { at, reference };
    for shape in shapes {
        let id = &shape.id;
        match shape.geom {
            Geom::Ellipse {
                center,
                major,
                minor,
                ..
            } => {
                if let Some([from, to]) = shape.geom.trimmed_ends() {
                    points.push(point(from, format!("{id}.start")));
                    points.push(point(to, format!("{id}.end")));
                }
                points.push(point(center, format!("{id}.center")));
                points.push(point(major, format!("{id}.major")));
                points.push(point(minor, format!("{id}.minor")));
            }
            Geom::Spline(ref through, closed, trim) => {
                // A trimmed spline's `start` and `end` are where it is cut; all the points
                // it runs through then go by number.
                if let Some([from, to]) = shape.geom.trimmed_ends() {
                    points.push(point(from, format!("{id}.start")));
                    points.push(point(to, format!("{id}.end")));
                }
                let whole = !closed && trim.is_none();
                // An offset curve is one curve: only its ends can be taken hold of.
                let through = match &shape.follows {
                    Some(_) => &through[..0],
                    None => &through[..],
                };
                if shape.follows.is_some() && !closed {
                    let line = shape.geom.polyline();
                    for (at, name) in [(line.first(), "start"), (line.last(), "end")] {
                        if let Some(at) = at {
                            points.push(point(*at, format!("{id}.{name}")));
                        }
                    }
                }
                for (n, at) in through.iter().enumerate() {
                    let name = match n {
                        0 if whole => "start".to_owned(),
                        n if whole && n + 1 == through.len() => "end".to_owned(),
                        n => format!("p{}", n + 1),
                    };
                    points.push(point(*at, format!("{id}.{name}")));
                }
            }
            Geom::Point(at) | Geom::Text { at, .. } => points.push(point(at, id.clone())),
            Geom::Line(from, to) => {
                points.push(point(from, format!("{id}.start")));
                points.push(point(to, format!("{id}.end")));
                points.push(Snap::Middle {
                    at: (from + to) / 2.0,
                    line: id.clone(),
                });
            }
            Geom::Arc { center, from, to } => {
                points.push(point(center, format!("{id}.center")));
                points.push(point(from, format!("{id}.start")));
                points.push(point(to, format!("{id}.end")));
            }
            Geom::Circle { center, .. } => points.push(point(center, format!("{id}.center"))),
        }
    }
    points
}

/// The snap point nearest to `p` within `reach`. Points of the sketch win over middles at
/// the same distance, as they are listed first for each entity.
pub fn nearest_snap(points: &[Snap], p: DVec2, reach: f64) -> Option<Snap> {
    points
        .iter()
        .map(|snap| ((snap.at() - p).length(), snap))
        .filter(|(distance, _)| *distance <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, snap)| snap.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datum_planes_match_the_sketch_feature_and_face_the_viewer() {
        for datum in Datum::ALL {
            let plane = datum.plane();
            let turned = plane.facing();
            // The camera looks against the normal, with sketch X to the right.
            assert!((turned * DVec3::NEG_Z + plane.normal).length() < 1e-12);
            assert!((turned * DVec3::X - plane.x).length() < 1e-12);
            assert!((turned * DVec3::Y - plane.y()).length() < 1e-12);
        }
        // With Z up, the Front Plane's sketch Y is Z, as in SolidWorks.
        assert!((Datum::Front.plane().y() - DVec3::Z).length() < 1e-12);
        assert!((Datum::Right.plane().y() - DVec3::Z).length() < 1e-12);
    }

    #[test]
    fn a_line_of_sight_meets_the_plane_in_sketch_coordinates() {
        let plane = Datum::Front.plane();
        let hit = plane.hit((DVec3::new(3.0, -50.0, 7.0), DVec3::Y));
        assert_eq!(hit, Some(DVec2::new(3.0, 7.0)));
        assert_eq!(plane.hit((DVec3::ZERO, DVec3::X)), None);
    }

    #[test]
    fn distances_and_snaps() {
        let line = Geom::Line(DVec2::ZERO, DVec2::new(10.0, 0.0));
        assert!((line.distance(DVec2::new(5.0, 2.0)) - 2.0).abs() < 1e-12);
        assert!((line.distance(DVec2::new(13.0, 4.0)) - 5.0).abs() < 1e-12);
        let arc = Geom::Arc {
            center: DVec2::ZERO,
            from: DVec2::new(5.0, 0.0),
            to: DVec2::new(0.0, 5.0),
        };
        assert!((arc.distance(DVec2::new(4.0, 4.0)) - (32f64.sqrt() - 5.0)).abs() < 1e-12);
        // Outside the sweep the nearest end counts.
        assert!((arc.distance(DVec2::new(-5.0, 0.0)) - 50f64.sqrt()).abs() < 1e-12);
        let shapes = vec![Shape {
            id: "e_a".to_owned(),
            geom: line,
            construction: false,
            reference: false,
            follows: None,
        }];
        let points = snap_points(&shapes);
        let near = |p: DVec2| nearest_snap(&points, p, 1.0);
        assert_eq!(
            near(DVec2::new(0.3, 0.2)).map(|s| s.relation("e_b.start")),
            Some(json!({"coincident": ["e_b.start", "origin"]}))
        );
        assert_eq!(
            near(DVec2::new(5.2, 0.1)).map(|s| s.relation("e_b.start")),
            Some(json!({"midpoint": ["e_b.start", "e_a"]}))
        );
        assert_eq!(near(DVec2::new(7.5, 0.0)), None);
    }
}
