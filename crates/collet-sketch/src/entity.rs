//! Sketch entities and their JSON form.
//!
//! ```json
//! {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}}
//! {"id": "e_a5", "arc": {"center": [0, 0], "from": [5, 0], "to": [0, 5]}}
//! {"id": "e_a6", "circle": {"center": [20, 10], "radius": 5}}
//! {"id": "e_a7", "point": {"at": [3, 4]}, "construction": true}
//! ```
//!
//! An ellipse is its centre and the ends of its two axes, `minor` at a right angle to
//! `major` (which need not be the longer one):
//!
//! ```json
//! {"id": "e_a8", "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 8]}}
//! {"id": "e_a9", "spline": {"points": [[0, 0], [10, 8], [25, 6]]}}
//! ```
//!
//! A spline runs through its points in order; `"closed": true` joins the last to the first.
//! See [`crate::curve`] for the curve it is.
//!
//! Text is its anchor, on the baseline, and what it says; `height` is that of a capital:
//!
//! ```json
//! {"id": "e_b2", "text": {"at": [0, 0], "string": "PART 7", "height": 5}}
//! ```
//!
//! `angle` (degrees), `bold` and `align` (`left`, `center`, `right`) are optional. See
//! [`crate::text`].
//!
//! An arc runs counter-clockwise from `from` to `to`. Coordinates are the last solved
//! positions; dimensions (stored beside the entities) drive them through the solver.

use std::f64::consts::TAU;

use collet_core::EntityId;
use serde_json::{Map, Value, json};

use crate::text::{Align, TextSpec};

/// A point in sketch coordinates, millimetres.
pub type P2 = [f64; 2];

/// The shape of an entity.
#[derive(Debug, Clone, PartialEq)]
pub enum Geom {
    /// A point.
    Point {
        /// Where it is.
        at: P2,
    },
    /// A straight segment.
    Line {
        /// Start.
        from: P2,
        /// End.
        to: P2,
    },
    /// A circular arc, counter-clockwise from `from` to `to`.
    Arc {
        /// Centre.
        center: P2,
        /// Start.
        from: P2,
        /// End.
        to: P2,
    },
    /// A full circle.
    Circle {
        /// Centre.
        center: P2,
        /// Radius.
        radius: f64,
    },
    /// A full ellipse.
    Ellipse {
        /// Centre.
        center: P2,
        /// The end of one axis.
        major: P2,
        /// The end of the other, at a right angle to the first.
        minor: P2,
        /// For an elliptical arc, the parameters (radians, see [`crate::curve::ellipse_point`])
        /// it runs from and to, the second the larger and less than a turn on.
        trim: Option<[f64; 2]>,
    },
    /// A spline through points.
    Spline {
        /// The points it runs through, in order: two or more, three or more if closed.
        points: Vec<P2>,
        /// True if it runs on from the last point back to the first.
        closed: bool,
        /// For a trimmed spline, where the drawn part runs from and to, counted in spans from
        /// the first point (1.5 is half way from the second point to the third). The part
        /// that is left is exactly the same curve. On a closed spline the second number may
        /// run past the number of points, never a whole turn past the first.
        trim: Option<[f64; 2]>,
    },
    /// Text.
    Text {
        /// Where it is: a point on the baseline of its first line.
        at: P2,
        /// What it says and how it looks. The sketch solver does not change this.
        spec: TextSpec,
    },
}

impl Geom {
    /// How many numbers place the shape: its degrees of freedom when nothing constrains it.
    pub fn unknowns(&self) -> usize {
        match self {
            Geom::Point { .. } | Geom::Text { .. } => 2,
            Geom::Line { .. } => 4,
            // Six coordinates, less the condition that both ends are on one circle.
            Geom::Arc { .. } => 5,
            Geom::Circle { .. } => 3,
            // Six coordinates, less the right angle between the axes.
            // A trimmed curve also has where it starts and where it ends.
            Geom::Ellipse { trim, .. } => 5 + 2 * usize::from(trim.is_some()),
            Geom::Spline { points, trim, .. } => 2 * points.len() + 2 * usize::from(trim.is_some()),
        }
    }
}

impl Geom {
    /// The two ends of a trimmed ellipse or spline.
    pub fn trimmed_ends(&self) -> Option<[P2; 2]> {
        match self {
            &Geom::Ellipse {
                center,
                major,
                minor,
                trim: Some(trim),
            } => Some(trim.map(|t| crate::curve::ellipse_point(center, major, minor, t))),
            Geom::Spline {
                points,
                closed,
                trim: Some(trim),
            } => {
                let spans = crate::curve::spline_beziers(points, *closed);
                Some(trim.map(|u| crate::curve::spline_at(&spans, *closed, u)))
            }
            _ => None,
        }
    }
}

/// One sketch entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// Its stable id. Faces swept from the entity are named after it, so it must survive
    /// every edit that modifies the entity rather than replaces it.
    pub id: EntityId,
    /// Its shape.
    pub geom: Geom,
    /// Construction geometry helps to constrain a sketch and is never part of a profile.
    pub construction: bool,
    /// For a reference entity, the selection of the model edge or vertex it follows (the
    /// JSON of a `Selection`). The geometry above is then where that edge or vertex was last
    /// seen projected into the sketch plane; a rebuild replaces it with where it is now, and
    /// the solver never moves it.
    pub reference: Option<Value>,
    /// For a spline that is the offset of another curve of the sketch, which curve and how
    /// far. The spline's points are worked out again from that curve at every solve.
    pub follows: Option<Follows>,
}

/// What an offset curve follows.
#[derive(Debug, Clone, PartialEq)]
pub struct Follows {
    /// The ellipse or spline it is the offset of.
    pub of: EntityId,
    /// How far, millimetres: to the left of the direction of that curve, or, if negative,
    /// to the right.
    pub distance: f64,
}

impl Entity {
    /// True for an entity that follows an edge or a vertex of the model.
    pub fn is_reference(&self) -> bool {
        self.reference.is_some()
    }
}

/// Why JSON is not a list of sketch entities.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{path}: {message}")]
pub struct SketchError {
    /// Where in the JSON.
    pub path: String,
    /// What is wrong.
    pub message: String,
}

fn bad<T>(path: &str, message: impl Into<String>) -> Result<T, SketchError> {
    Err(SketchError {
        path: path.to_owned(),
        message: message.into(),
    })
}

fn point(value: Option<&Value>, path: &str) -> Result<P2, SketchError> {
    let numbers: Option<Vec<f64>> = value
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect());
    match numbers.as_deref() {
        Some([x, y]) if x.is_finite() && y.is_finite() => Ok([*x, *y]),
        _ => bad(path, "expected two numbers, [x, y]"),
    }
}

fn only_keys(map: &Map<String, Value>, allowed: &[&str], path: &str) -> Result<(), SketchError> {
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => bad(path, format!("unknown key `{key}`")),
        None => Ok(()),
    }
}

/// How far apart an arc's two radii may be, in millimetres.
const ARC_TOLERANCE: f64 = 1e-6;

/// The most points one spline may have.
pub const MAX_SPLINE_POINTS: usize = 200;

/// The shape keys of an entity.
pub const SHAPES: [&str; 7] = [
    "point", "line", "arc", "circle", "ellipse", "spline", "text",
];

/// Reads the `entities` array of a sketch definition. Reading is strict: an unknown key or
/// shape is an error, and ids must be unique.
pub fn entities_from_json(value: &Value) -> Result<Vec<Entity>, SketchError> {
    let Some(items) = value.as_array() else {
        return bad("entities", "expected an array");
    };
    let mut out: Vec<Entity> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let path = format!("entities[{i}]");
        let Some(map) = item.as_object() else {
            return bad(&path, "expected an object");
        };
        let id = match map.get("id").and_then(Value::as_str).map(EntityId::parse) {
            Some(Ok(id)) => id,
            Some(Err(e)) => return bad(&format!("{path}.id"), e.to_string()),
            None => {
                return bad(
                    &format!("{path}.id"),
                    "expected an entity id such as `e_a1`",
                );
            }
        };
        if out.iter().any(|e| e.id == id) {
            return bad(&format!("{path}.id"), format!("`{id}` is used twice"));
        }
        let construction = match map.get("construction") {
            None => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return bad(&format!("{path}.construction"), "expected true or false"),
        };
        let reference = match map.get("reference") {
            None => None,
            Some(value @ Value::Object(_)) => Some(value.clone()),
            Some(_) => {
                return bad(
                    &format!("{path}.reference"),
                    "expected a selection of a model edge or vertex",
                );
            }
        };
        let follows = match map.get("offset_of") {
            None => None,
            Some(value) => {
                let of = value["of"].as_str().and_then(|t| EntityId::parse(t).ok());
                let distance = value["distance"].as_f64().filter(|d| *d != 0.0);
                match (of, distance) {
                    (Some(of), Some(distance)) if map.contains_key("spline") && of != id => {
                        Some(Follows { of, distance })
                    }
                    _ => {
                        return bad(
                            &format!("{path}.offset_of"),
                            "expected `of`, another curve, and a `distance`, on a spline",
                        );
                    }
                }
            }
        };
        let shapes: Vec<&str> = SHAPES
            .into_iter()
            .filter(|k| map.contains_key(*k))
            .collect();
        let [shape] = shapes[..] else {
            return bad(
                &path,
                "expected exactly one of `point`, `line`, `arc`, `circle`, `ellipse`, `spline`, \
                 `text`",
            );
        };
        only_keys(
            map,
            &["id", "construction", "reference", "offset_of", shape],
            &path,
        )?;
        let path = format!("{path}.{shape}");
        let Some(body) = map.get(shape).and_then(Value::as_object) else {
            return bad(&path, "expected an object");
        };
        let at = |key: &str| point(body.get(key), &format!("{path}.{key}"));
        let geom = match shape {
            "point" => {
                only_keys(body, &["at"], &path)?;
                Geom::Point { at: at("at")? }
            }
            "line" => {
                only_keys(body, &["from", "to"], &path)?;
                Geom::Line {
                    from: at("from")?,
                    to: at("to")?,
                }
            }
            "arc" => {
                only_keys(body, &["center", "from", "to"], &path)?;
                let (center, from, to) = (at("center")?, at("from")?, at("to")?);
                let radius = |p: P2| (p[0] - center[0]).hypot(p[1] - center[1]);
                if (radius(from) - radius(to)).abs() > ARC_TOLERANCE {
                    return bad(
                        &path,
                        "`from` and `to` are not at the same distance from `center`",
                    );
                }
                Geom::Arc { center, from, to }
            }
            "ellipse" => {
                only_keys(body, &["center", "major", "minor", "trim"], &path)?;
                let (center, major, minor) = (at("center")?, at("major")?, at("minor")?);
                let u = [major[0] - center[0], major[1] - center[1]];
                let v = [minor[0] - center[0], minor[1] - center[1]];
                let (a, b) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
                if a <= 0.0 || b <= 0.0 {
                    return bad(&path, "`major` and `minor` must be away from `center`");
                }
                if ((u[0] * v[0] + u[1] * v[1]) / (a * b)).abs() > ARC_TOLERANCE {
                    return bad(&path, "`minor` is not at a right angle to `major`");
                }
                Geom::Ellipse {
                    center,
                    major,
                    minor,
                    trim: trim_of(body, &path, Some(TAU), None)?,
                }
            }
            "spline" => {
                only_keys(body, &["points", "closed", "trim"], &path)?;
                let closed = match body.get("closed") {
                    None => false,
                    Some(Value::Bool(flag)) => *flag,
                    Some(_) => return bad(&format!("{path}.closed"), "expected true or false"),
                };
                let Some(list) = body.get("points").and_then(Value::as_array) else {
                    return bad(&format!("{path}.points"), "expected a list of [x, y]");
                };
                let least = if closed { 3 } else { 2 };
                if list.len() < least || list.len() > MAX_SPLINE_POINTS {
                    return bad(
                        &format!("{path}.points"),
                        format!("expected {least} to {MAX_SPLINE_POINTS} points"),
                    );
                }
                let points = list
                    .iter()
                    .enumerate()
                    .map(|(n, p)| point(Some(p), &format!("{path}.points[{n}]")))
                    .collect::<Result<Vec<_>, _>>()?;
                let trim = if closed {
                    trim_of(body, &path, Some(points.len() as f64), None)?
                } else {
                    trim_of(body, &path, None, Some((points.len() - 1) as f64))?
                };
                Geom::Spline {
                    points,
                    closed,
                    trim,
                }
            }
            "text" => {
                only_keys(
                    body,
                    &["at", "string", "height", "angle", "bold", "align"],
                    &path,
                )?;
                let Some(string) = body.get("string").and_then(Value::as_str) else {
                    return bad(&format!("{path}.string"), "expected a string");
                };
                let number_at = |key: &str, default: f64| match body.get(key) {
                    None => Ok(default),
                    Some(value) => match value.as_f64() {
                        Some(n) => Ok(n),
                        None => bad(&format!("{path}.{key}"), "expected a number"),
                    },
                };
                let bold = match body.get("bold") {
                    None => false,
                    Some(Value::Bool(flag)) => *flag,
                    Some(_) => return bad(&format!("{path}.bold"), "expected true or false"),
                };
                let align = match body.get("align") {
                    None => Align::Left,
                    Some(value) => match value.as_str().and_then(Align::parse) {
                        Some(align) => align,
                        None => {
                            return bad(
                                &format!("{path}.align"),
                                "expected `left`, `center` or `right`",
                            );
                        }
                    },
                };
                let spec = TextSpec {
                    string: string.to_owned(),
                    height: number_at("height", 0.0)?,
                    angle: number_at("angle", 0.0)?,
                    bold,
                    align,
                };
                if let Err(message) = spec.check() {
                    return bad(&path, message);
                }
                Geom::Text {
                    at: at("at")?,
                    spec,
                }
            }
            _ => {
                only_keys(body, &["center", "radius"], &path)?;
                let radius = body.get("radius").and_then(Value::as_f64);
                match radius {
                    Some(radius) if radius.is_finite() && radius > 0.0 => Geom::Circle {
                        center: at("center")?,
                        radius,
                    },
                    _ => return bad(&format!("{path}.radius"), "expected a positive number"),
                }
            }
        };
        out.push(Entity {
            id,
            geom,
            construction,
            reference,
            follows,
        });
    }
    Ok(out)
}

fn number(value: f64) -> Value {
    // Whole numbers are written without a fraction, as everywhere in the file format.
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn pair(p: P2) -> Value {
    Value::Array(vec![number(p[0]), number(p[1])])
}

/// Writes entities as the `entities` array of a sketch definition.
pub fn entities_to_json(entities: &[Entity]) -> Value {
    Value::Array(
        entities
            .iter()
            .map(|entity| {
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(entity.id.to_string()));
                let (shape, body) = match &entity.geom {
                    Geom::Point { at } => ("point", json!({ "at": pair(*at) })),
                    Geom::Line { from, to } => {
                        ("line", json!({ "from": pair(*from), "to": pair(*to) }))
                    }
                    Geom::Arc { center, from, to } => (
                        "arc",
                        json!({ "center": pair(*center), "from": pair(*from), "to": pair(*to) }),
                    ),
                    Geom::Circle { center, radius } => (
                        "circle",
                        json!({ "center": pair(*center), "radius": number(*radius) }),
                    ),
                    Geom::Ellipse {
                        center,
                        major,
                        minor,
                        trim,
                    } => {
                        let mut body = Map::new();
                        body.insert("center".to_owned(), pair(*center));
                        body.insert("major".to_owned(), pair(*major));
                        body.insert("minor".to_owned(), pair(*minor));
                        if let Some([a, b]) = *trim {
                            body.insert("trim".to_owned(), json!([number(a), number(b)]));
                        }
                        ("ellipse", Value::Object(body))
                    }
                    Geom::Spline {
                        points,
                        closed,
                        trim,
                    } => {
                        let points: Vec<Value> = points.iter().copied().map(pair).collect();
                        let mut body = Map::new();
                        body.insert("points".to_owned(), Value::Array(points));
                        if *closed {
                            body.insert("closed".to_owned(), json!(true));
                        }
                        if let Some([a, b]) = *trim {
                            body.insert("trim".to_owned(), json!([number(a), number(b)]));
                        }
                        ("spline", Value::Object(body))
                    }
                    Geom::Text { at, spec } => {
                        let mut body = Map::new();
                        body.insert("at".to_owned(), pair(*at));
                        body.insert("string".to_owned(), json!(spec.string));
                        body.insert("height".to_owned(), number(spec.height));
                        if spec.angle != 0.0 {
                            body.insert("angle".to_owned(), number(spec.angle));
                        }
                        if spec.bold {
                            body.insert("bold".to_owned(), json!(true));
                        }
                        if spec.align != Align::Left {
                            body.insert("align".to_owned(), json!(spec.align.name()));
                        }
                        ("text", Value::Object(body))
                    }
                };
                map.insert(shape.to_owned(), body);
                if entity.construction {
                    map.insert("construction".to_owned(), json!(true));
                }
                if let Some(reference) = &entity.reference {
                    map.insert("reference".to_owned(), reference.clone());
                }
                if let Some(follows) = &entity.follows {
                    map.insert(
                        "offset_of".to_owned(),
                        json!({ "of": follows.of.to_string(), "distance": number(follows.distance) }),
                    );
                }
                Value::Object(map)
            })
            .collect(),
    )
}

/// The `trim` of an ellipse or spline. `period` is the length of a closed curve's parameter,
/// `length` that of an open one's.
fn trim_of(
    body: &Map<String, Value>,
    path: &str,
    period: Option<f64>,
    length: Option<f64>,
) -> Result<Option<[f64; 2]>, SketchError> {
    let Some(value) = body.get("trim") else {
        return Ok(None);
    };
    let path = format!("{path}.trim");
    let range = value.as_array().and_then(|list| match list.as_slice() {
        [a, b] => Some([a.as_f64()?, b.as_f64()?]),
        _ => None,
    });
    let Some([from, to]) = range else {
        return bad(&path, "expected [from, to]");
    };
    let fits = match (period, length) {
        (Some(period), _) => (0.0..period).contains(&from) && to - from < period,
        (None, Some(length)) => from >= 0.0 && to <= length,
        (None, None) => false,
    };
    if !(from < to && fits) {
        return bad(&path, "expected a part of the curve, `from` before `to`");
    }
    Ok(Some([from, to]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_round_trip_through_json() {
        let text = r#"[
            {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
            {"id": "e_a5", "arc": {"center": [0, 0], "from": [5, 0], "to": [0, 5]}},
            {"id": "e_a6", "circle": {"center": [20, 10], "radius": 5}},
            {"id": "e_a7", "point": {"at": [3.5, 4]}, "construction": true},
            {"id": "e_a8", "ellipse": {"center": [0, 0], "major": [8, 6], "minor": [-3, 4]}},
            {"id": "e_a9", "spline": {"points": [[0, 0], [10, 8], [25, 6]]}},
            {"id": "e_b1", "spline": {"points": [[0, 0], [10, 8], [25, 6]], "closed": true}},
            {"id": "e_b2", "text": {"at": [1, 2], "string": "A\nB", "height": 5}},
            {"id": "e_b3", "text": {"at": [0, 0], "string": "Ø5", "height": 2.5, "angle": 90,
             "bold": true, "align": "center"}},
            {"id": "e_r1", "line": {"from": [0, 0], "to": [10, 0]}, "construction": true,
             "reference": {"ref": "f_p03hz1vd/cap-end"}}
        ]"#;
        let value: Value = serde_json::from_str(text).expect("valid JSON");
        let entities = entities_from_json(&value).expect("valid entities");
        assert_eq!(entities.len(), 10);
        assert!(entities[3].construction);
        assert!(entities[9].is_reference() && !entities[0].is_reference());
        assert_eq!(entities_to_json(&entities), value);
    }

    #[test]
    fn reading_is_strict() {
        let read = |text: &str| {
            entities_from_json(&serde_json::from_str(text).expect("valid JSON"))
                .map_err(|e| e.to_string())
        };
        let cases = [
            (
                r#"[{"id": "e_a", "ellipse": {"center": [0, 0], "major": [8, 0], "minor": [1, 4]}}]"#,
                "not at a right angle",
            ),
            (
                r#"[{"id": "e_a", "ellipse": {"center": [0, 0], "major": [0, 0], "minor": [0, 4]}}]"#,
                "away from `center`",
            ),
            (
                r#"[{"id": "e_a", "spline": {"points": [[0, 0]]}}]"#,
                "2 to 200 points",
            ),
            (
                r#"[{"id": "e_a", "spline": {"points": [[0, 0], [1, 0]], "closed": true}}]"#,
                "3 to 200 points",
            ),
            (
                r#"[{"id": "e_a", "text": {"at": [0, 0], "string": "A"}}]"#,
                "`height` must be a positive number",
            ),
            (
                r#"[{"id": "e_a", "text": {"at": [0, 0], "string": "", "height": 5}}]"#,
                "nothing to draw",
            ),
            (
                r#"[{"id": "e_a", "text": {"at": [0, 0], "string": "A", "height": 5, "font": "x"}}]"#,
                "unknown key `font`",
            ),
            (r#"{}"#, "entities: expected an array"),
            (
                r#"[{"line": {"from": [0, 0], "to": [1, 0]}}]"#,
                "entities[0].id: expected",
            ),
            (
                r#"[{"id": "e_a", "line": {"from": [0, 0], "to": [1]}}]"#,
                "entities[0].line.to: expected two numbers",
            ),
            (
                r#"[{"id": "e_a", "line": {"from": [0, 0], "to": [1, 0], "index": 3}}]"#,
                "unknown key `index`",
            ),
            (
                r#"[{"id": "e_a", "line": {"from": [0, 0], "to": [1, 0]}, "circle": {}}]"#,
                "exactly one of",
            ),
            (
                r#"[{"id": "e_a", "circle": {"center": [0, 0], "radius": 0}}]"#,
                "expected a positive number",
            ),
            (
                r#"[{"id": "e_a", "arc": {"center": [0, 0], "from": [5, 0], "to": [0, 4]}}]"#,
                "not at the same distance",
            ),
            (
                r#"[{"id": "e_a", "point": {"at": [0, 0]}}, {"id": "e_a", "point": {"at": [1, 0]}}]"#,
                "`e_a` is used twice",
            ),
            (
                r#"[{"id": "e_a", "point": {"at": [0, 0]}, "nearest": true}]"#,
                "unknown key `nearest`",
            ),
        ];
        for (text, expected) in cases {
            let error = read(text).expect_err(text);
            assert!(error.contains(expected), "{text}: {error}");
        }
    }
}
