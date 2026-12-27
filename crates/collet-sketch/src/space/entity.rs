//! The entities of a 3D sketch and their JSON form.

use collet_core::EntityId;
use serde_json::{Map, Value, json};

use crate::entity::SketchError;

/// A point in part coordinates, millimetres.
pub type P3 = [f64; 3];

/// The shape of a 3D entity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Geom3 {
    /// A point.
    Point {
        /// Where it is.
        at: P3,
    },
    /// A straight segment.
    Line {
        /// Start.
        from: P3,
        /// End.
        to: P3,
    },
    /// A circular arc, counter-clockwise about `normal` from `from` to `to`.
    Arc {
        /// Centre.
        center: P3,
        /// Start.
        from: P3,
        /// End.
        to: P3,
        /// The direction of its axis, unit length once solved.
        normal: P3,
    },
}

impl Geom3 {
    /// How many numbers place the shape: its degrees of freedom when nothing holds it.
    pub fn unknowns(&self) -> usize {
        match self {
            Geom3::Point { .. } => 3,
            Geom3::Line { .. } => 6,
            // Centre, plane, radius and two angles.
            Geom3::Arc { .. } => 8,
        }
    }
}

/// One entity of a 3D sketch.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity3 {
    /// Its stable id. Members built along a line are named after it.
    pub id: EntityId,
    /// Its shape.
    pub geom: Geom3,
    /// Construction geometry takes part in relations but nothing is built along it.
    pub construction: bool,
}

fn bad<T>(path: &str, message: impl Into<String>) -> Result<T, SketchError> {
    Err(SketchError {
        path: path.to_owned(),
        message: message.into(),
    })
}

fn triple(map: &Map<String, Value>, key: &str, path: &str) -> Result<P3, SketchError> {
    let numbers: Option<Vec<f64>> = map
        .get(key)
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .map(|a| a.iter().filter_map(Value::as_f64).collect());
    match numbers.as_deref() {
        Some(&[x, y, z]) if x.is_finite() && y.is_finite() && z.is_finite() => Ok([x, y, z]),
        _ => bad(
            &format!("{path}.{key}"),
            "expected three numbers, [x, y, z]",
        ),
    }
}

const SHAPES: [(&str, &[&str]); 3] = [
    ("point", &["at"]),
    ("line", &["from", "to"]),
    ("arc", &["center", "from", "to", "normal"]),
];

/// Reads the `entities` array of a 3D sketch definition. Reading is strict.
///
/// # Errors
///
/// Where the JSON is not a list of 3D entities, and why.
pub fn entities_from_json(value: &Value) -> Result<Vec<Entity3>, SketchError> {
    let Some(items) = value.as_array() else {
        return bad("entities", "expected an array");
    };
    let mut out: Vec<Entity3> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let path = format!("entities[{i}]");
        let Some(map) = item.as_object() else {
            return bad(&path, "expected an object");
        };
        let Some(Ok(id)) = map.get("id").and_then(Value::as_str).map(EntityId::parse) else {
            return bad(
                &format!("{path}.id"),
                "expected an entity id such as `e_a1`",
            );
        };
        if out.iter().any(|e| e.id == id) {
            return bad(&format!("{path}.id"), format!("`{id}` is used twice"));
        }
        let found: Vec<_> = SHAPES
            .iter()
            .filter(|(key, _)| map.contains_key(*key))
            .collect();
        let [(shape, keys)] = found[..] else {
            return bad(&path, "expected one of `point`, `line` or `arc`");
        };
        if let Some(key) = map
            .keys()
            .find(|k| !["id", "construction", shape].contains(&k.as_str()))
        {
            return bad(&path, format!("unknown key `{key}`"));
        }
        let inner = format!("{path}.{shape}");
        let Some(body) = map.get(*shape).and_then(Value::as_object) else {
            return bad(&inner, "expected an object");
        };
        if let Some(key) = body.keys().find(|k| !keys.contains(&k.as_str())) {
            return bad(&inner, format!("unknown key `{key}`"));
        }
        let at = |key: &str| triple(body, key, &inner);
        let geom = match *shape {
            "point" => Geom3::Point { at: at("at")? },
            "line" => Geom3::Line {
                from: at("from")?,
                to: at("to")?,
            },
            _ => {
                let normal = at("normal")?;
                if normal.iter().all(|v| v.abs() < 1e-9) {
                    return bad(&format!("{inner}.normal"), "expected a direction");
                }
                Geom3::Arc {
                    center: at("center")?,
                    from: at("from")?,
                    to: at("to")?,
                    normal,
                }
            }
        };
        let construction = match map.get("construction") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return bad(&format!("{path}.construction"), "expected true or false"),
        };
        out.push(Entity3 {
            id,
            geom,
            construction,
        });
    }
    Ok(out)
}

fn numbers(p: P3) -> Value {
    Value::Array(
        p.iter()
            .map(|&v| {
                if v.fract() == 0.0 && v.abs() < 9.0e15 {
                    json!(v as i64)
                } else {
                    json!(v)
                }
            })
            .collect(),
    )
}

/// Writes entities as the `entities` array of a definition.
pub fn entities_to_json(entities: &[Entity3]) -> Value {
    Value::Array(
        entities
            .iter()
            .map(|e| {
                let (key, body) = match e.geom {
                    Geom3::Point { at } => ("point", json!({"at": numbers(at)})),
                    Geom3::Line { from, to } => {
                        ("line", json!({"from": numbers(from), "to": numbers(to)}))
                    }
                    Geom3::Arc {
                        center,
                        from,
                        to,
                        normal,
                    } => (
                        "arc",
                        json!({"center": numbers(center), "from": numbers(from),
                               "to": numbers(to), "normal": numbers(normal)}),
                    ),
                };
                let mut map = Map::new();
                map.insert("id".to_owned(), json!(e.id.to_string()));
                map.insert(key.to_owned(), body);
                if e.construction {
                    map.insert("construction".to_owned(), Value::Bool(true));
                }
                Value::Object(map)
            })
            .collect(),
    )
}
