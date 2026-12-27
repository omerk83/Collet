//! Relations and driving dimensions of a 3D sketch.
//!
//! | Key | Refers to | Meaning |
//! |---|---|---|
//! | `coincident` | two points | the same position |
//! | `on` | a point, then a line or arc | the point lies on the line, or on the arc's circle |
//! | `along_x`, `along_y`, `along_z` | a line, or two points | parallel to that axis |
//! | `parallel_xy`, `parallel_yz`, `parallel_zx` | a line, or two points | parallel to that plane |
//! | `on_xy`, `on_yz`, `on_zx` | a point or a line | lies in that origin plane |
//! | `parallel`, `perpendicular`, `collinear` | two lines | |
//! | `equal` | two lines, or two arcs | same length, same radius |
//! | `tangent` | a line and an arc, or two arcs, joined by a `coincident` of their ends | |
//! | `midpoint` | a point, then a line | |
//! | `fix` | a point, with `at: [x, y, z]` | |
//! | `distance` | a line (its length), two points, or a point and a line; two points may add `direction`: `x`, `y` or `z` | |
//! | `radius`, `diameter` | an arc | |
//! | `angle` | two lines | from 0 to 180 degrees |

use collet_core::ConstraintId;
use collet_core::expr::{is_reserved, is_valid_name};
use serde_json::{Map, Value};

use super::entity::P3;
use crate::constraint::Ref;
use crate::entity::SketchError;

/// A part axis. A plane is named by the axis square to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// X; as a plane, YZ.
    X,
    /// Y; as a plane, ZX.
    Y,
    /// Z; as a plane, XY.
    Z,
}

impl Axis {
    /// 0, 1 or 2.
    pub fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }
}

/// What a 3D relation or dimension demands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule3 {
    /// Two points at the same position.
    Coincident,
    /// A point on a line or arc.
    On,
    /// Parallel to an axis.
    Along(Axis),
    /// Parallel to the plane square to an axis.
    ParallelPlane(Axis),
    /// In the origin plane square to an axis.
    OnPlane(Axis),
    /// Two lines parallel.
    Parallel,
    /// Two lines at a right angle.
    Perpendicular,
    /// Two lines on one line.
    Collinear,
    /// Two lines of one length, or two arcs of one radius.
    Equal,
    /// A line and an arc, or two arcs, touching at their joint.
    Tangent,
    /// A point at the middle of a line.
    Midpoint,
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

const RULES: [(&str, Rule3); 22] = [
    ("coincident", Rule3::Coincident),
    ("on", Rule3::On),
    ("along_x", Rule3::Along(Axis::X)),
    ("along_y", Rule3::Along(Axis::Y)),
    ("along_z", Rule3::Along(Axis::Z)),
    ("parallel_xy", Rule3::ParallelPlane(Axis::Z)),
    ("parallel_yz", Rule3::ParallelPlane(Axis::X)),
    ("parallel_zx", Rule3::ParallelPlane(Axis::Y)),
    ("on_xy", Rule3::OnPlane(Axis::Z)),
    ("on_yz", Rule3::OnPlane(Axis::X)),
    ("on_zx", Rule3::OnPlane(Axis::Y)),
    ("parallel", Rule3::Parallel),
    ("perpendicular", Rule3::Perpendicular),
    ("collinear", Rule3::Collinear),
    ("equal", Rule3::Equal),
    ("tangent", Rule3::Tangent),
    ("midpoint", Rule3::Midpoint),
    ("fix", Rule3::Fix),
    ("distance", Rule3::Distance),
    ("radius", Rule3::Radius),
    ("diameter", Rule3::Diameter),
    ("angle", Rule3::Angle),
];

impl Rule3 {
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
            Rule3::Distance | Rule3::Radius | Rule3::Diameter | Rule3::Angle
        )
    }
}

/// One relation or dimension of a 3D sketch.
#[derive(Debug, Clone, PartialEq)]
pub struct Constraint3 {
    /// Its stable id.
    pub id: ConstraintId,
    /// What it demands.
    pub rule: Rule3,
    /// What it refers to.
    pub of: Vec<Ref>,
    /// The position, for [`Rule3::Fix`].
    pub at: Option<P3>,
    /// The axis of a distance between two points measured along it.
    pub along: Option<Axis>,
    /// The expression of a driving dimension.
    pub value: Option<String>,
    /// True for a reference dimension, which is never solved for.
    pub driven: bool,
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
        .map(|item| {
            let Some(text) = item.as_str() else {
                return bad(path, "expected text such as \"e_a1.end\"");
            };
            text.parse().or_else(|e: String| bad(path, e))
        })
        .collect()
}

fn only(map: &Map<String, Value>, allowed: &[&str], path: &str) -> Result<(), SketchError> {
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => bad(path, format!("unknown key `{key}`")),
        None => Ok(()),
    }
}

/// Reads the `constraints` or `dimensions` array of a 3D sketch definition; `name` is the
/// array's key, for messages. Reading is strict.
///
/// # Errors
///
/// Where the JSON is not such a list, and why.
pub fn constraints_from_json(value: &Value, name: &str) -> Result<Vec<Constraint3>, SketchError> {
    let Some(items) = value.as_array() else {
        return bad(name, "expected an array");
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| read(item, &format!("{name}[{i}]")))
        .collect()
}

fn read(item: &Value, path: &str) -> Result<Constraint3, SketchError> {
    let Some(map) = item.as_object() else {
        return bad(path, "expected an object");
    };
    let Some(Ok(id)) = map
        .get("id")
        .and_then(Value::as_str)
        .map(ConstraintId::parse)
    else {
        return bad(
            &format!("{path}.id"),
            "expected a constraint id such as `c_1`",
        );
    };
    let found: Vec<(&str, Rule3)> = RULES
        .iter()
        .copied()
        .filter(|(key, _)| map.contains_key(*key))
        .collect();
    let [(key, rule)] = found[..] else {
        return bad(
            path,
            "expected exactly one kind of relation a 3D sketch has",
        );
    };
    let inner = format!("{path}.{key}");
    let mut out = Constraint3 {
        id,
        rule,
        of: Vec::new(),
        at: None,
        along: None,
        value: None,
        driven: false,
    };
    if rule.is_dimension() {
        // `at` is where the window draws it; `name` is read by the document.
        only(map, &["id", key, "name", "value", "driven", "at"], path)?;
        match map.get("name") {
            None => {}
            Some(Value::String(text)) if is_valid_name(text) && !is_reserved(text) => {}
            Some(_) => return bad(&format!("{path}.name"), "expected a name such as \"D1\""),
        }
        let Some(body) = map.get(key).and_then(Value::as_object) else {
            return bad(&inner, "expected an object with `of`");
        };
        only(body, &["of", "direction"], &inner)?;
        out.of = refs(body.get("of"), &format!("{inner}.of"))?;
        out.along = match body.get("direction").map(Value::as_str) {
            None => None,
            Some(Some(word)) if rule == Rule3::Distance && word == "x" => Some(Axis::X),
            Some(Some(word)) if rule == Rule3::Distance && word == "y" => Some(Axis::Y),
            Some(Some(word)) if rule == Rule3::Distance && word == "z" => Some(Axis::Z),
            Some(_) => {
                return bad(
                    &format!("{inner}.direction"),
                    "expected \"x\", \"y\" or \"z\", on a distance",
                );
            }
        };
        out.driven = match map.get("driven") {
            None => false,
            Some(Value::Bool(true)) => true,
            Some(_) => return bad(&format!("{path}.driven"), "expected true"),
        };
        out.value = match map.get("value") {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            None if out.driven => None,
            _ => return bad(&format!("{path}.value"), "expected an expression"),
        };
    } else {
        let allowed: &[&str] = if rule == Rule3::Fix {
            &["id", key, "at"]
        } else {
            &["id", key]
        };
        only(map, allowed, path)?;
        out.of = refs(map.get(key), &inner)?;
        if rule == Rule3::Fix {
            let numbers: Option<Vec<f64>> = map
                .get("at")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 3)
                .map(|a| a.iter().filter_map(Value::as_f64).collect());
            out.at = match numbers.as_deref() {
                Some(&[x, y, z]) => Some([x, y, z]),
                _ => return bad(&format!("{path}.at"), "expected three numbers, [x, y, z]"),
            };
        }
    }
    let count = out.of.len();
    let fits = match rule {
        Rule3::Fix | Rule3::Radius | Rule3::Diameter | Rule3::OnPlane(_) => count == 1,
        Rule3::Along(_) | Rule3::ParallelPlane(_) | Rule3::Distance => count == 1 || count == 2,
        _ => count == 2,
    };
    if !fits {
        return bad(&inner, format!("`{key}` does not take {count} references"));
    }
    if out.along.is_some() && count != 2 {
        return bad(&inner, "a `direction` is between two points");
    }
    Ok(out)
}
