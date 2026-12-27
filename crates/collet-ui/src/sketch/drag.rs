//! Dragging sketch geometry with no tool active.
//!
//! Each frame calls [`collet_sketch::drag`] on the sketch as the last frame left it; nothing
//! is written to the document while the pointer moves. On release the new positions go
//! through one `sketch.move`, so the drag is one undo step. Dimension values are read off
//! the solved sketch when the drag starts (see [`super::measure`]), so the window never
//! evaluates an expression itself.

use std::collections::HashMap;
use std::str::FromStr;

use collet_sketch::{Constraint, Entity, Ref, constraints_from_json, entities_from_json};
use glam::DVec2;
use serde_json::Value;

use super::geometry::Shape;
use super::measure::Measure;

/// A drag in progress.
#[derive(Debug, Clone)]
pub struct Dragging {
    /// What is held.
    held: Ref,
    /// Where the pointer was at the last frame, in sketch coordinates.
    last: DVec2,
    /// The entities as the drag started.
    start: Vec<Entity>,
    /// The entities now.
    entities: Vec<Entity>,
    /// The constraints followed by the dimensions.
    constraints: Vec<Constraint>,
    /// The value of each dimension, by id.
    values: HashMap<String, f64>,
}

impl Dragging {
    /// Starts a drag of `held` (a point reference or an entity id) from `at`, on the sketch
    /// whose solved entities (in the report's JSON form) are `entities`. `None` if it cannot
    /// be dragged (the origin, or a sketch that cannot be read).
    pub fn start(
        held: &str,
        at: DVec2,
        entities: &Value,
        constraints: &Value,
        dimensions: &Value,
        shapes: &[Shape],
    ) -> Option<Dragging> {
        let held = Ref::from_str(held).ok()?;
        if held == Ref::Origin {
            return None;
        }
        let entities = entities_from_json(entities).ok()?;
        let mut all = Vec::new();
        let mut values = HashMap::new();
        for (key, list) in [("constraints", constraints), ("dimensions", dimensions)] {
            if list.is_null() {
                continue;
            }
            all.extend(constraints_from_json(list, key).ok()?);
        }
        for dimension in dimensions.as_array().map_or(&[][..], Vec::as_slice) {
            let id = dimension["id"].as_str()?.to_owned();
            values.insert(id, Measure::of(dimension, shapes)?.value());
        }
        Some(Dragging {
            held,
            last: at,
            start: entities.clone(),
            entities,
            constraints: all,
            values,
        })
    }

    /// One frame: the pointer is at `to`. Returns false if the sketch cannot follow (the
    /// frame is refused and the sketch stays as it was).
    pub fn to(&mut self, to: DVec2) -> bool {
        if (to - self.last).length() < 1e-12 {
            return true;
        }
        let values = &self.values;
        let mut value = |c: &Constraint| {
            values
                .get(&c.id.to_string())
                .copied()
                .ok_or_else(|| format!("no value for `{}`", c.id))
        };
        let dragged = collet_sketch::drag(
            &self.entities,
            &self.constraints,
            &mut value,
            &self.held,
            [self.last.x, self.last.y],
            [to.x, to.y],
        );
        match dragged {
            Ok(dragged) if dragged.converged => {
                self.entities = dragged.entities;
                self.last = to;
                true
            }
            _ => false,
        }
    }

    /// The entities as they are now, as the editor draws them.
    pub fn shapes(&self) -> Vec<Shape> {
        let json = collet_sketch::entities_to_json(&self.entities);
        json.as_array()
            .map(|list| list.iter().filter_map(Shape::from_json).collect())
            .unwrap_or_default()
    }

    /// The `entities` of the `sketch.move` that stores the drag: the entities that moved,
    /// with their id and shape only. Empty if nothing moved.
    pub fn moved(&self) -> Vec<Value> {
        let now = collet_sketch::entities_to_json(&self.entities);
        let before = collet_sketch::entities_to_json(&self.start);
        let (Some(now), Some(before)) = (now.as_array(), before.as_array()) else {
            return Vec::new();
        };
        now.iter()
            .zip(before)
            // A linked offset is worked out from its source, so a drag does not store it.
            .filter(|(a, b)| a.get("offset_of").is_none() && !close(a, b))
            .map(|(a, _)| {
                let mut a = a.clone();
                if let Some(map) = a.as_object_mut() {
                    map.remove("construction");
                }
                a
            })
            .collect()
    }
}

/// True if two entities in JSON form are the same up to the solver's noise (1e-9 mm).
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * (1.0 + x.abs().max(y.abs())),
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| close(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w)))
        }
        _ => a == b,
    }
}
