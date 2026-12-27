//! Equations between dimensions (ADR-0025).
//!
//! A driving dimension of a sketch has a name (`D1`, stored as `"name"` in the file, or
//! `D<n>` by position when the file has none) and a value expression. An expression may use
//! another dimension: `D1` for one of the same sketch, `D1@Sketch1` for one of an earlier
//! sketch of the part (`"D1@Base plate"` when the sketch's name is not an identifier). A
//! feature after a sketch can use its dimensions too.
//!
//! The value of a dimension is what its expression evaluates to, so the values are known
//! before any sketch is solved. Sketches are visited in tree order; within one sketch the
//! dimensions may refer to each other in any order and a circle is an error on the
//! dimensions in it.

use std::collections::BTreeSet;
use std::sync::Arc;

use collet_core::expr::{
    dimension_key, eval_message, is_reserved, is_valid_name, plain_in, rewrite_names,
};
use collet_core::{Dim, EvalError, Expr, ParamError, Quantity, Scope, Unit, evaluate_table_with};
use serde_json::Value;

use crate::configuration::rewrite_overrides;
use crate::eval::ParameterValues;
use crate::model::{Object, Part, Project};

/// The type name of a sketch feature.
pub const SKETCH: &str = "builtin/sketch";
/// The 3D sketch: its dimensions work as a sketch's do (ADR-0072).
pub const SKETCH3D: &str = "builtin/sketch3d";

/// True for a sketch of either kind: a feature with `dimensions` that equations may use.
pub fn is_sketch(feature_type: &str) -> bool {
    feature_type == SKETCH || feature_type == SKETCH3D
}

/// What kind of quantity a dimension is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A distance, a radius or a diameter.
    Length,
    /// An angle.
    Angle,
}

/// One driving dimension of a sketch, as the equations see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Position of its sketch in the part's feature list.
    pub index: usize,
    /// The sketch's name in the tree.
    pub sketch: String,
    /// The dimension's id in the sketch.
    pub id: String,
    /// Its name: `D1`.
    pub name: String,
    /// Its value expression as typed.
    pub expr: String,
    /// Length or angle.
    pub kind: Kind,
    /// Its value, or why it has none.
    pub value: Result<Quantity, String>,
    /// The dimensions its expression uses, as `D1@Sketch1`.
    pub uses: Vec<String>,
}

impl Entry {
    /// The name other sketches and features use for it: `D1@Sketch1`.
    pub fn key(&self) -> String {
        dimension_key(&self.name, &self.sketch)
    }
}

/// The names of the dimensions of a sketch definition, in list order: the stored name, or
/// `D<position>` (counting from 1) for a dimension without one.
pub fn dimension_names(definition: &Object) -> Vec<String> {
    definition
        .get("dimensions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    item.get("name")
                        .and_then(Value::as_str)
                        .map_or_else(|| format!("D{}", i + 1), str::to_owned)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The first `D<n>` that none of `taken` has.
pub fn next_dimension_name(taken: &[String]) -> String {
    (1..)
        .map(|n| format!("D{n}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_default()
}

/// Why `name` cannot be a dimension's name, if it cannot.
pub fn check_dimension_name(name: &str) -> Result<(), String> {
    if !is_valid_name(name) {
        Err(format!(
            "`{name}` is not a valid name: use letters, digits and `_`, not starting with a digit"
        ))
    } else if is_reserved(name) {
        Err(format!(
            "`{name}` is a unit, a function or a constant and cannot be a dimension's name"
        ))
    } else {
        Ok(())
    }
}

/// The evaluated dimensions of one part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Equations {
    /// Every driving dimension with a value expression, in tree order.
    pub entries: Vec<Entry>,
    /// The name of each feature of the part and whether it is a sketch, in tree order.
    features: Vec<(String, bool)>,
    /// What a plain number means in a sum: the project's length and angle units, in base units.
    plain: Option<(f64, f64)>,
}

impl Equations {
    /// The dimensions whose expression uses another dimension, for the Equations list.
    pub fn linked(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| !e.uses.is_empty())
    }

    /// What the feature at position `index` of the part sees: the part's parameters, the
    /// dimensions of the sketches before it, and, for a sketch, its own.
    pub fn scope<'a>(&'a self, parameters: &'a ParameterValues, index: usize) -> EquationScope<'a> {
        EquationScope {
            parameters,
            equations: self,
            index,
        }
    }

    /// The entry with `key` as the feature at `index` sees it; `None` if there is none or
    /// two sketches share the name.
    fn find(&self, key: &str, index: usize) -> Result<Option<&Entry>, ()> {
        let mut matches = self
            .entries
            .iter()
            .filter(|e| e.index <= index && e.key() == key);
        let first = matches.next();
        let Some(first) = first else {
            return Ok(None);
        };
        // A sketch's own dimensions come first when it shares its name with an earlier one.
        if let Some(own) = self
            .entries
            .iter()
            .find(|e| e.index == index && e.key() == key)
        {
            return Ok(Some(own));
        }
        match matches.find(|e| e.index != first.index) {
            Some(_) => Err(()),
            None => Ok(Some(first)),
        }
    }
}

/// The names a feature may use in its expressions. See [`Equations::scope`].
#[derive(Clone, Copy)]
pub struct EquationScope<'a> {
    parameters: &'a ParameterValues,
    equations: &'a Equations,
    index: usize,
}

impl Scope for EquationScope<'_> {
    fn get(&self, name: &str) -> Option<Quantity> {
        if name.contains('@') {
            return match self.equations.find(name, self.index) {
                Ok(Some(entry)) => entry.value.as_ref().ok().copied(),
                _ => None,
            };
        }
        let own = self
            .equations
            .entries
            .iter()
            .find(|e| e.index == self.index && e.name == name);
        match own {
            // A dimension hides a parameter of the same name inside its own sketch.
            Some(entry) => entry.value.as_ref().ok().copied(),
            None => self.parameters.get(name),
        }
    }

    fn plain_scale(&self, dim: Dim) -> Option<f64> {
        let (length, angle) = self.equations.plain.unwrap_or((1.0, Unit::Deg.scale()));
        Some(if dim == Dim::ANGLE { angle } else { length })
    }

    fn why_missing(&self, name: &str) -> Option<String> {
        let equations = self.equations;
        if let Some((dimension, sketch)) = name.split_once('@') {
            return match equations.find(name, self.index) {
                Err(()) => Some(format!(
                    "two sketches are called `{sketch}`: rename one of them to use `{name}`"
                )),
                Ok(Some(entry)) => entry.value.as_ref().err().cloned(),
                Ok(None) => {
                    let named = |(i, (n, is_sketch)): (usize, &(String, bool))| {
                        (*is_sketch && n == sketch).then_some(i)
                    };
                    let at = equations.features.iter().enumerate().find_map(named);
                    match at {
                        Some(i) if i > self.index => Some(format!(
                            "sketch `{sketch}` comes later in the tree; an equation can only \
                             use dimensions of sketches before it"
                        )),
                        Some(_) => {
                            Some(format!("sketch `{sketch}` has no dimension `{dimension}`"))
                        }
                        None => Some(format!("there is no sketch called `{sketch}`")),
                    }
                }
            };
        }
        equations
            .entries
            .iter()
            .find(|e| e.index == self.index && e.name == name)
            .and_then(|e| e.value.as_ref().err().cloned())
    }
}

fn kind_of(item: &Value) -> Kind {
    if item.get("angle").is_some() {
        Kind::Angle
    } else {
        Kind::Length
    }
}

fn value_text(item: &Value) -> Option<String> {
    match item.get("value")? {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Evaluates the driving dimensions of every sketch of `part`.
pub fn equations(project: &Project, part: &Part, parameters: &ParameterValues) -> Equations {
    let mut result = Equations {
        entries: Vec::new(),
        features: part
            .features
            .iter()
            .map(|f| (f.name.clone(), is_sketch(f.feature_type.as_str())))
            .collect(),
        plain: Some((project.units.length.scale(), project.units.angle.scale())),
    };
    for (index, feature) in part.features.iter().enumerate() {
        if !is_sketch(feature.feature_type.as_str()) {
            continue;
        }
        let items: &[Value] = feature
            .definition
            .get("dimensions")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice);
        let names = dimension_names(&feature.definition);
        // The driving dimensions that have a value expression.
        let mine: Vec<(usize, String)> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.get("driven").is_none())
            .filter_map(|(i, item)| value_text(item).map(|text| (i, text)))
            .collect();
        let plain: BTreeSet<&str> = mine.iter().map(|(i, _)| names[*i].as_str()).collect();
        let sketch = &feature.name;
        let keyed = |name: &str| plain.contains(name).then(|| dimension_key(name, sketch));

        let parsed: Vec<Result<Expr, String>> = mine
            .iter()
            .map(|(_, text)| {
                let text = rewrite_names(text, &keyed).unwrap_or_else(|| text.clone());
                Expr::parse(&text).map_err(|e| e.to_string())
            })
            .collect();
        let keys: Vec<String> = mine
            .iter()
            .map(|(i, _)| dimension_key(&names[*i], sketch))
            .collect();
        let defs: Vec<(&str, &Expr)> = keys
            .iter()
            .zip(&parsed)
            .filter_map(|(key, expr)| expr.as_ref().ok().map(|e| (key.as_str(), e)))
            .collect();
        let outer = result.scope(parameters, index);
        // The kind of each expression that parsed, in the order of `defs`.
        let kinds: Vec<Kind> = mine
            .iter()
            .zip(&parsed)
            .filter(|(_, expr)| expr.is_ok())
            .map(|((i, _), _)| kind_of(&items[*i]))
            .collect();
        let settle = |n: usize, q: Quantity| as_kind(q, kinds[n], project);
        let mut values = evaluate_table_with(&defs, &outer, &settle).into_iter();
        let mut entries = Vec::new();
        for (n, (i, text)) in mine.iter().enumerate() {
            let kind = kind_of(&items[*i]);
            let value = match &parsed[n] {
                Err(message) => Err(message.clone()),
                Ok(expr) => match values.next() {
                    Some(Ok(q)) => Ok(q),
                    Some(Err(ParamError::Eval(EvalError::UnknownName(name)))) => {
                        Err(eval_message(&EvalError::UnknownName(name), &outer))
                    }
                    Some(Err(e)) => Err(e.to_string()),
                    None => Err(format!("`{expr}` was not evaluated")),
                },
            };
            let uses = match &parsed[n] {
                Ok(expr) => expr
                    .idents()
                    .into_iter()
                    .filter(|name| {
                        name.contains('@')
                            && (keys.iter().any(|k| k == name) || exists(&result, name))
                    })
                    .map(str::to_owned)
                    .collect(),
                Err(_) => Vec::new(),
            };
            entries.push(Entry {
                index,
                sketch: sketch.clone(),
                id: items[*i]
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                name: names[*i].clone(),
                expr: text.clone(),
                kind,
                value,
                uses,
            });
        }
        result.entries.extend(entries);
    }
    result
}

fn exists(equations: &Equations, key: &str) -> bool {
    equations.entries.iter().any(|e| e.key() == key)
}

/// The value as the kind of dimension it is: a plain number is in the project's unit.
fn as_kind(q: Quantity, kind: Kind, project: &Project) -> Result<Quantity, EvalError> {
    let (expected, length, angle) = match kind {
        Kind::Length => (Dim::LENGTH, Some(project.units.length), None),
        Kind::Angle => (Dim::ANGLE, None, Some(project.units.angle)),
    };
    plain_in(q, expected, length, angle)
}

/// Gives every dimension of a sketch definition its name, so that the numbering no longer
/// depends on position: deleting `D1` does not turn `D2` into `D1`.
pub fn materialize_dimension_names(definition: &mut Object) {
    let names = dimension_names(definition);
    let Some(items) = definition
        .get_mut("dimensions")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for (item, name) in items.iter_mut().zip(names) {
        let Some(map) = item.as_object_mut() else {
            continue;
        };
        if map.contains_key("name") {
            continue;
        }
        // After the id and the rule, as the file format writes it.
        let old = std::mem::take(map);
        for (n, (key, value)) in old.into_iter().enumerate() {
            map.insert(key, value);
            if n == 1 {
                map.insert("name".to_owned(), Value::String(name.clone()));
            }
        }
        map.entry("name").or_insert(Value::String(name));
    }
}

/// Applies `change` to every expression held in a feature definition: each string that
/// parses as an expression. Returns true if anything was rewritten.
fn rewrite_definition(value: &mut Value, change: &dyn Fn(&str) -> Option<String>) -> bool {
    match value {
        Value::String(text) => {
            if Expr::parse(text).is_err() {
                return false;
            }
            match rewrite_names(text, change) {
                Some(new) => {
                    *text = new;
                    true
                }
                None => false,
            }
        }
        Value::Array(items) => {
            let mut changed = false;
            for item in items {
                changed |= rewrite_definition(item, change);
            }
            changed
        }
        Value::Object(map) => {
            let mut changed = false;
            for item in map.values_mut() {
                changed |= rewrite_definition(item, change);
            }
            changed
        }
        _ => false,
    }
}

/// Rewrites the dimensions of sketch `old` used in the expressions of `part` for a sketch
/// that is now called `new`. Renaming a sketch must not break the equations that use it.
pub fn rename_sketch_uses(part: &mut Part, old: &str, new: &str) {
    if old == new {
        return;
    }
    let change = |name: &str| {
        let (dimension, sketch) = name.split_once('@')?;
        (sketch == old).then(|| dimension_key(dimension, new))
    };
    for feature in part.features.iter_mut().chain(part.detached.iter_mut()) {
        let mut definition = feature.definition.clone();
        if rewrite_object(&mut definition, &change) {
            Arc::make_mut(feature).definition = definition;
        }
    }
    rewrite_overrides(part, &|_, name| change(name));
}

/// Rewrites the uses of dimension `old` of sketch `sketch` (called `sketch_name`) for a
/// dimension that is now called `new`: `old` in the sketch's own expressions, `old@sketch`
/// everywhere.
pub fn rename_dimension_uses(
    part: &mut Part,
    sketch: &collet_core::FeatureId,
    sketch_name: &str,
    old: &str,
    new: &str,
) {
    if old == new {
        return;
    }
    let qualified = |name: &str| {
        let (dimension, owner) = name.split_once('@')?;
        (owner == sketch_name && dimension == old).then(|| dimension_key(new, owner))
    };
    let own = |name: &str| {
        if name == old {
            Some(new.to_owned())
        } else {
            qualified(name)
        }
    };
    for feature in part.features.iter_mut().chain(part.detached.iter_mut()) {
        let change: &dyn Fn(&str) -> Option<String> = if feature.id == *sketch {
            &own
        } else {
            &qualified
        };
        let mut definition = feature.definition.clone();
        if rewrite_object(&mut definition, change) {
            Arc::make_mut(feature).definition = definition;
        }
    }
    rewrite_overrides(part, &|owner, name| {
        if owner == Some(sketch.as_str()) {
            own(name)
        } else {
            qualified(name)
        }
    });
}

/// Replaces the uses of dimension `old` of sketch `sketch` (called `sketch_name`) by `value`
/// (`30 mm`): `old` in the sketch's own expressions, `old@sketch` everywhere. The equations
/// that used the dimension keep their result when it is deleted.
pub fn freeze_dimension_uses(
    part: &mut Part,
    sketch: &collet_core::FeatureId,
    sketch_name: &str,
    old: &str,
    value: &str,
) {
    const MARK: &str = "frozenvalue";
    let replacement = format!("({value})");
    let qualified = |name: &str| {
        let (dimension, owner) = name.split_once('@')?;
        (owner == sketch_name && dimension == old).then(|| MARK.to_owned())
    };
    let own = |name: &str| {
        if name == old {
            Some(MARK.to_owned())
        } else {
            qualified(name)
        }
    };
    for feature in part.features.iter_mut().chain(part.detached.iter_mut()) {
        let change: &dyn Fn(&str) -> Option<String> = if feature.id == *sketch {
            &own
        } else {
            &qualified
        };
        let mut definition = feature.definition.clone();
        if rewrite_object(&mut definition, change) {
            let mut value = Value::Object(definition);
            put_in_place_of(&mut value, MARK, &replacement);
            if let Value::Object(map) = value {
                Arc::make_mut(feature).definition = map;
            }
        }
    }
}

/// Replaces `mark` by `text` in every string of `value`.
fn put_in_place_of(value: &mut Value, mark: &str, text: &str) {
    match value {
        Value::String(s) if s.contains(mark) => *s = s.replace(mark, text),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|i| put_in_place_of(i, mark, text)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|i| put_in_place_of(i, mark, text)),
        _ => {}
    }
}

fn rewrite_object(definition: &mut Object, change: &dyn Fn(&str) -> Option<String>) -> bool {
    let mut value = Value::Object(std::mem::take(definition));
    let changed = rewrite_definition(&mut value, change);
    if let Value::Object(map) = value {
        *definition = map;
    }
    changed
}

fn expr_uses(text: &str, matches: &dyn Fn(&str) -> bool) -> bool {
    Expr::parse(text)
        .ok()
        .is_some_and(|expr| expr.idents().into_iter().any(matches))
}

fn value_uses(value: &Value, matches: &dyn Fn(&str) -> bool) -> bool {
    match value {
        Value::String(text) => expr_uses(text, matches),
        Value::Array(items) => items.iter().any(|item| value_uses(item, matches)),
        Value::Object(map) => map.values().any(|v| value_uses(v, matches)),
        _ => false,
    }
}

/// Expressions in `part` that use dimension `dim_name` of sketch `sketch` (ignoring any
/// dimensions of `sketch` whose id is in `removing_ids`, since they are being removed in the
/// same edit). Returns human-readable labels such as `D2`, `D1@Sketch2` or `Extrude1 depth`.
pub fn dimension_users(
    part: &Part,
    sketch: &collet_core::FeatureId,
    sketch_name: &str,
    dim_name: &str,
    removing_ids: &[String],
) -> Vec<String> {
    let qualified = dimension_key(dim_name, sketch_name);
    let mut users = Vec::new();
    let mut push = |label: String| {
        if !users.contains(&label) {
            users.push(label);
        }
    };
    for feature in part.features.iter().chain(part.detached.iter()) {
        if is_sketch(feature.feature_type.as_str()) {
            let same = feature.id == *sketch;
            let items: &[Value] = feature
                .definition
                .get("dimensions")
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice);
            let names = dimension_names(&feature.definition);
            for (item, name) in items.iter().zip(names) {
                if same
                    && item
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| removing_ids.iter().any(|r| r == id))
                {
                    continue;
                }
                let Some(text) = value_text(item) else {
                    continue;
                };
                let used = if same {
                    expr_uses(&text, &|n| n == dim_name || n == qualified)
                } else {
                    expr_uses(&text, &|n| n == qualified)
                };
                if used {
                    let label = if same {
                        name
                    } else {
                        dimension_key(&name, &feature.name)
                    };
                    push(label);
                }
            }
        } else {
            for (field, value) in &feature.definition {
                if value_uses(value, &|n| n == qualified) {
                    push(format!("{} {field}", feature.name));
                }
            }
        }
    }
    users
}

mod report;
pub use report::{Equation, Global, Place, Report, broken_by, rename_parameter, report};

#[cfg(test)]
mod tests;
