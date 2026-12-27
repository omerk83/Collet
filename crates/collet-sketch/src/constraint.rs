//! Constraints and driving dimensions, as data, and their JSON form.
//!
//! ```json
//! {"id": "c_1", "coincident": ["e_a1.end", "e_a2.start"]}
//! {"id": "c_2", "horizontal": ["e_a1"]}
//! {"id": "c_3", "fix": ["e_a1.start"], "at": [0, 0]}
//! {"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "width"}
//! {"id": "c_d2", "distance": {"of": ["origin", "e_c1.center"], "direction": "horizontal"}, "value": "20 mm"}
//! {"id": "c_d3", "angle": {"of": ["e_a1", "e_a2"]}, "value": "30 deg"}
//! {"id": "c_d4", "distance": {"of": ["e_a2"]}, "driven": true, "at": [0, -22]}
//! ```
//!
//! A dimension may carry two more keys, both optional: `"driven": true` makes it a reference
//! dimension that shows the measured value and is never solved for (it has no `value`), and
//! `"at": [x, y]` is where it is drawn, as an offset in millimetres from its anchor. A
//! dimension has a `"name"` (`"D1"`), by which expressions refer to it; one without is called
//! `D<position>`, counting from 1.
//!
//! What a constraint refers to ([`Ref`]) is written as text: `origin`, an entity (`e_a1`), or
//! a point of an entity (`e_a1.start`, `e_a1.end`, `e_a5.center`; an ellipse has `.center`,
//! `.major` and `.minor`; a spline has `.p1`, `.p2`, ... and, when open, `.start` and `.end`).
//!
//! | Key | Refers to | Meaning |
//! |---|---|---|
//! | `coincident` | two points | the same position |
//! | `on` | a point, then a line, arc or circle | the point lies on the curve (line, arc, circle or ellipse; the whole of it, not only the drawn part) |
//! | `horizontal`, `vertical` | a line, or two points | same Y, same X |
//! | `parallel`, `perpendicular` | two lines | |
//! | `collinear` | two lines | both lie on one line (parallel, and no distance between them) |
//! | `on_edge` | an entity, then the reference entity it was converted from | same shape, same place (what Convert Entities makes) |
//! | `equal` | two lines, or two arcs or circles | same length, same radius |
//! | `tangent` | a line and an arc or circle, or two arcs or circles | |
//! | `concentric` | two arcs or circles | same centre |
//! | `midpoint` | a point, then a line | the point is the middle of the line |
//! | `symmetric` | two points, then a line | mirror images in the line |
//! | `fix` | a point, with `at` | the point is at that position |
//! | `distance` | a line (its length), two points, or a point and a line; two points may add `direction` | driving dimension |
//! | `radius`, `diameter` | an arc or circle | driving dimension |
//! | `angle` | two lines | driving dimension, from the first line's direction to the second's |

use collet_core::expr::{is_reserved, is_valid_name};
use collet_core::{ConstraintId, EntityId};
use serde_json::{Map, Value, json};

use crate::entity::{P2, SketchError};

/// A point of an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Which {
    /// Where a line or arc starts.
    Start,
    /// Where a line or arc ends.
    End,
    /// The centre of an arc, circle or ellipse.
    Center,
    /// The end of an ellipse's first axis.
    Major,
    /// The end of an ellipse's second axis.
    Minor,
    /// A point a spline runs through, counted from 1 (`.p1`).
    Fit(u16),
}

/// What a constraint refers to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ref {
    /// The sketch origin.
    Origin,
    /// A whole entity: a line, an arc, a circle, or a point entity.
    Entity(EntityId),
    /// A point of a line, arc, circle, ellipse or spline.
    Point(EntityId, Which),
}

impl Ref {
    /// The entity referred to, if any.
    pub fn entity(&self) -> Option<&EntityId> {
        match self {
            Ref::Origin => None,
            Ref::Entity(id) | Ref::Point(id, _) => Some(id),
        }
    }
}

impl std::fmt::Display for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ref::Origin => f.write_str("origin"),
            Ref::Entity(id) => write!(f, "{id}"),
            Ref::Point(id, Which::Start) => write!(f, "{id}.start"),
            Ref::Point(id, Which::End) => write!(f, "{id}.end"),
            Ref::Point(id, Which::Center) => write!(f, "{id}.center"),
            Ref::Point(id, Which::Major) => write!(f, "{id}.major"),
            Ref::Point(id, Which::Minor) => write!(f, "{id}.minor"),
            Ref::Point(id, Which::Fit(n)) => write!(f, "{id}.p{n}"),
        }
    }
}

impl std::str::FromStr for Ref {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        if text == "origin" {
            return Ok(Ref::Origin);
        }
        let (id, which) = match text.split_once('.') {
            None => (text, None),
            Some((id, "start")) => (id, Some(Which::Start)),
            Some((id, "end")) => (id, Some(Which::End)),
            Some((id, "center")) => (id, Some(Which::Center)),
            Some((id, "major")) => (id, Some(Which::Major)),
            Some((id, "minor")) => (id, Some(Which::Minor)),
            Some((id, other)) if fit_number(other).is_some() => {
                (id, fit_number(other).map(Which::Fit))
            }
            Some((_, other)) => {
                return Err(format!(
                    "`.{other}` is not a point: use .start, .end, .center, .major, .minor or .p1"
                ));
            }
        };
        let id = EntityId::parse(id).map_err(|e| e.to_string())?;
        Ok(match which {
            None => Ref::Entity(id),
            Some(which) => Ref::Point(id, which),
        })
    }
}

/// The number of a spline point written `p3`.
fn fit_number(text: &str) -> Option<u16> {
    let digits = text.strip_prefix('p')?;
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| *n > 0)
}

/// What a constraint demands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// Two points at the same position.
    Coincident,
    /// A point on a line, arc or circle.
    On,
    /// A line, or two points, at the same Y.
    Horizontal,
    /// A line, or two points, at the same X.
    Vertical,
    /// Two lines parallel.
    Parallel,
    /// Two lines at a right angle.
    Perpendicular,
    /// Two lines on one line.
    Collinear,
    /// An entity that is the same shape in the same place as a reference entity.
    OnEdge,
    /// Two lines of equal length, or two arcs or circles of equal radius.
    Equal,
    /// A line and a circle, or two circles, touching.
    Tangent,
    /// Two arcs or circles about the same centre.
    Concentric,
    /// A point at the middle of a line.
    Midpoint,
    /// Two points mirrored in a line.
    Symmetric,
    /// A point at a given position.
    Fix,
    /// A driving distance.
    Distance,
    /// A driving radius.
    Radius,
    /// A driving diameter.
    Diameter,
    /// A driving angle.
    Angle,
}

/// Along which axis a distance between two points is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Along {
    /// Along X.
    Horizontal,
    /// Along Y.
    Vertical,
}

const RULES: [(&str, Rule); 18] = [
    ("coincident", Rule::Coincident),
    ("on", Rule::On),
    ("horizontal", Rule::Horizontal),
    ("vertical", Rule::Vertical),
    ("parallel", Rule::Parallel),
    ("perpendicular", Rule::Perpendicular),
    ("collinear", Rule::Collinear),
    ("on_edge", Rule::OnEdge),
    ("equal", Rule::Equal),
    ("tangent", Rule::Tangent),
    ("concentric", Rule::Concentric),
    ("midpoint", Rule::Midpoint),
    ("symmetric", Rule::Symmetric),
    ("fix", Rule::Fix),
    ("distance", Rule::Distance),
    ("radius", Rule::Radius),
    ("diameter", Rule::Diameter),
    ("angle", Rule::Angle),
];

impl Rule {
    /// The key used in files.
    pub fn key(self) -> &'static str {
        RULES
            .iter()
            .find(|(_, rule)| *rule == self)
            .map_or("", |(key, _)| key)
    }

    /// True for driving dimensions, which carry a value.
    pub fn is_dimension(self) -> bool {
        matches!(
            self,
            Rule::Distance | Rule::Radius | Rule::Diameter | Rule::Angle
        )
    }
}

/// One constraint or driving dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    /// Its stable id.
    pub id: ConstraintId,
    /// What it demands.
    pub rule: Rule,
    /// What it refers to, in the order the rule defines.
    pub of: Vec<Ref>,
    /// The position, for [`Rule::Fix`].
    pub at: Option<P2>,
    /// The axis, for a [`Rule::Distance`] between two points measured along one axis.
    pub along: Option<Along>,
    /// The value of a dimension: an expression (`"width"`, `"30 deg"`). A driven dimension
    /// has none.
    pub value: Option<String>,
    /// True for a driven (reference) dimension: it shows what the sketch measures and is
    /// never solved for.
    pub driven: bool,
    /// Where a dimension is drawn, as an offset from its anchor (millimetres).
    pub place: Option<P2>,
    /// The name of a dimension (`D1`), by which other expressions refer to it. A dimension
    /// without one is `D<position>`, counting from 1.
    pub name: Option<String>,
}

fn bad<T>(path: &str, message: impl Into<String>) -> Result<T, SketchError> {
    Err(SketchError {
        path: path.to_owned(),
        message: message.into(),
    })
}

fn refs(value: Option<&Value>, path: &str) -> Result<Vec<Ref>, SketchError> {
    let Some(list) = value.and_then(Value::as_array) else {
        return bad(
            path,
            "expected a list such as [\"e_a1.end\", \"e_a2.start\"]",
        );
    };
    list.iter()
        .enumerate()
        .map(|(i, item)| {
            let Some(text) = item.as_str() else {
                return bad(
                    &format!("{path}[{i}]"),
                    "expected text such as \"e_a1.end\"",
                );
            };
            text.parse()
                .or_else(|e: String| bad(&format!("{path}[{i}]"), e))
        })
        .collect()
}

fn only(map: &Map<String, Value>, allowed: &[&str], path: &str) -> Result<(), SketchError> {
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => bad(path, format!("unknown key `{key}`")),
        None => Ok(()),
    }
}

/// Reads a `constraints` or `dimensions` array of a sketch definition. `name` is the
/// array's key, for messages. Reading is strict.
pub fn constraints_from_json(value: &Value, name: &str) -> Result<Vec<Constraint>, SketchError> {
    let Some(items) = value.as_array() else {
        return bad(name, "expected an array");
    };
    let mut out: Vec<Constraint> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let path = format!("{name}[{i}]");
        let Some(map) = item.as_object() else {
            return bad(&path, "expected an object");
        };
        let id = match map
            .get("id")
            .and_then(Value::as_str)
            .map(ConstraintId::parse)
        {
            Some(Ok(id)) => id,
            Some(Err(e)) => return bad(&format!("{path}.id"), e.to_string()),
            None => {
                return bad(
                    &format!("{path}.id"),
                    "expected a constraint id such as `c_1`",
                );
            }
        };
        if out.iter().any(|c| c.id == id) {
            return bad(&format!("{path}.id"), format!("`{id}` is used twice"));
        }
        let found: Vec<(&str, Rule)> = RULES
            .iter()
            .copied()
            .filter(|(key, _)| map.contains_key(*key))
            .collect();
        let [(key, rule)] = found[..] else {
            return bad(&path, "expected exactly one kind of constraint");
        };
        let inner = format!("{path}.{key}");
        let mut constraint = Constraint {
            id,
            rule,
            of: Vec::new(),
            at: None,
            along: None,
            value: None,
            driven: false,
            place: None,
            name: None,
        };
        if rule.is_dimension() {
            only(map, &["id", key, "name", "value", "driven", "at"], &path)?;
            constraint.name = match map.get("name") {
                None => None,
                Some(Value::String(text)) if is_valid_name(text) && !is_reserved(text) => {
                    Some(text.clone())
                }
                Some(_) => {
                    return bad(
                        &format!("{path}.name"),
                        "expected a name such as \"D1\": letters, digits and `_`, not a unit \
                         or function name",
                    );
                }
            };
            let Some(body) = map.get(key).and_then(Value::as_object) else {
                return bad(&inner, "expected an object with `of`");
            };
            only(body, &["of", "direction"], &inner)?;
            constraint.of = refs(body.get("of"), &format!("{inner}.of"))?;
            constraint.along = match body.get("direction").map(Value::as_str) {
                None => None,
                Some(Some("horizontal")) if rule == Rule::Distance => Some(Along::Horizontal),
                Some(Some("vertical")) if rule == Rule::Distance => Some(Along::Vertical),
                Some(_) => {
                    return bad(
                        &format!("{inner}.direction"),
                        "expected \"horizontal\" or \"vertical\", on a distance",
                    );
                }
            };
            constraint.driven = match map.get("driven") {
                None => false,
                Some(Value::Bool(true)) => true,
                Some(_) => return bad(&format!("{path}.driven"), "expected true"),
            };
            constraint.value = match map.get("value") {
                Some(Value::String(text)) => Some(text.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                None if constraint.driven => None,
                _ => return bad(&format!("{path}.value"), "expected an expression"),
            };
            if let Some(at) = map.get("at") {
                let numbers: Option<Vec<f64>> = at
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).collect());
                constraint.place = match numbers.as_deref() {
                    Some([x, y]) if x.is_finite() && y.is_finite() => Some([*x, *y]),
                    _ => return bad(&format!("{path}.at"), "expected two numbers, [x, y]"),
                };
            }
        } else {
            let allowed: &[&str] = if rule == Rule::Fix {
                &["id", key, "at"]
            } else {
                &["id", key]
            };
            only(map, allowed, &path)?;
            constraint.of = refs(map.get(key), &inner)?;
            if rule == Rule::Fix {
                let numbers: Option<Vec<f64>> = map
                    .get("at")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_f64).collect());
                constraint.at = match numbers.as_deref() {
                    Some([x, y]) if x.is_finite() && y.is_finite() => Some([*x, *y]),
                    _ => return bad(&format!("{path}.at"), "expected two numbers, [x, y]"),
                };
            }
        }
        let count = constraint.of.len();
        let fits = match rule {
            Rule::Fix | Rule::Radius | Rule::Diameter => count == 1,
            Rule::Horizontal | Rule::Vertical => count == 1 || count == 2,
            Rule::Distance => count == 1 || count == 2,
            Rule::Symmetric => count == 3,
            _ => count == 2,
        };
        if !fits {
            return bad(&inner, format!("`{key}` does not take {count} references"));
        }
        out.push(constraint);
    }
    Ok(out)
}

fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

/// Writes constraints as a `constraints` or `dimensions` array.
pub fn constraints_to_json(constraints: &[Constraint]) -> Value {
    Value::Array(
        constraints
            .iter()
            .map(|c| {
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(c.id.to_string()));
                let of: Vec<Value> = c.of.iter().map(|r| json!(r.to_string())).collect();
                if c.rule.is_dimension() {
                    let mut body = Map::new();
                    body.insert("of".to_owned(), Value::Array(of));
                    if let Some(along) = c.along {
                        let word = match along {
                            Along::Horizontal => "horizontal",
                            Along::Vertical => "vertical",
                        };
                        body.insert("direction".to_owned(), json!(word));
                    }
                    map.insert(c.rule.key().to_owned(), Value::Object(body));
                    if let Some(name) = &c.name {
                        map.insert("name".to_owned(), json!(name));
                    }
                    if let Some(value) = &c.value {
                        map.insert("value".to_owned(), json!(value));
                    } else if !c.driven {
                        map.insert("value".to_owned(), json!(""));
                    }
                    if c.driven {
                        map.insert("driven".to_owned(), json!(true));
                    }
                    if let Some(at) = c.place {
                        map.insert("at".to_owned(), json!([number(at[0]), number(at[1])]));
                    }
                } else {
                    map.insert(c.rule.key().to_owned(), Value::Array(of));
                    if let Some(at) = c.at {
                        map.insert("at".to_owned(), json!([number(at[0]), number(at[1])]));
                    }
                }
                Value::Object(map)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constraints_round_trip_through_json() {
        let text = r#"[
            {"id": "c_1", "coincident": ["e_a1.end", "e_a2.start"]},
            {"id": "c_2", "horizontal": ["e_a1"]},
            {"id": "c_3", "fix": ["e_a1.start"], "at": [0, 0.5]},
            {"id": "c_4", "symmetric": ["e_a1.start", "e_a3.end", "e_m1"]},
            {"id": "c_5", "on": ["origin", "e_c1"]},
            {"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "width"},
            {"id": "c_d2", "distance": {"of": ["origin", "e_c1.center"], "direction": "horizontal"}, "value": "20 mm"},
            {"id": "c_d3", "angle": {"of": ["e_a1", "e_a2"]}, "value": "30 deg"},
            {"id": "c_d4", "radius": {"of": ["e_c1"]}, "value": "corner_r"},
            {"id": "c_d5", "distance": {"of": ["e_a1"]}, "driven": true},
            {"id": "c_d6", "distance": {"of": ["e_a1"]}, "value": "5", "at": [3, -22.5]},
            {"id": "c_d7", "radius": {"of": ["e_c1"]}, "driven": true, "at": [0, 4]}
        ]"#;
        let value: Value = serde_json::from_str(text).expect("valid JSON");
        let constraints = constraints_from_json(&value, "constraints").expect("valid");
        assert_eq!(constraints.len(), 12);
        assert!(constraints[9].driven && constraints[9].value.is_none());
        assert_eq!(constraints[10].place, Some([3.0, -22.5]));
        assert_eq!(constraints[6].along, Some(Along::Horizontal));
        assert_eq!(constraints_to_json(&constraints), value);
    }

    #[test]
    fn reading_is_strict() {
        let cases = [
            (r#"[{"coincident": ["e_a.end", "e_b.start"]}]"#, "c[0].id"),
            (
                r#"[{"id": "c_1", "coincident": ["e_a.end"]}]"#,
                "does not take 1 references",
            ),
            (
                r#"[{"id": "c_1", "coincident": ["e_a.middle", "e_b"]}]"#,
                "`.middle` is not a point",
            ),
            (
                r#"[{"id": "c_1", "coincident": ["e_a", "e_b"], "nearest": 1}]"#,
                "unknown key `nearest`",
            ),
            (
                r#"[{"id": "c_1", "coincident": ["e_a", "e_b"], "parallel": ["e_a", "e_b"]}]"#,
                "exactly one kind",
            ),
            (r#"[{"id": "c_1", "fix": ["e_a.start"]}]"#, "c[0].at"),
            (
                r#"[{"id": "c_1", "distance": {"of": ["e_a"]}}]"#,
                "c[0].value",
            ),
            (
                r#"[{"id": "c_1", "radius": {"of": ["e_a"], "direction": "horizontal"}, "value": "1"}]"#,
                "on a distance",
            ),
            (
                r#"[{"id": "c_1", "distance": ["e_a"], "value": "1"}]"#,
                "expected an object with `of`",
            ),
            (
                r#"[{"id": "c_1", "distance": {"of": ["e_a"]}, "value": "1", "driven": false}]"#,
                "c[0].driven",
            ),
            (
                r#"[{"id": "c_1", "distance": {"of": ["e_a"]}, "value": "1", "at": [1]}]"#,
                "c[0].at",
            ),
            (
                r#"[{"id": "c_1", "horizontal": ["e_a"]}, {"id": "c_1", "vertical": ["e_b"]}]"#,
                "used twice",
            ),
        ];
        for (text, expected) in cases {
            let value: Value = serde_json::from_str(text).expect("valid JSON");
            let error = constraints_from_json(&value, "c")
                .expect_err(text)
                .to_string();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }
}
