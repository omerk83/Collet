//! Every equation of a project and where each name is used: what the equations manager
//! shows, and what stops a parameter from being renamed or deleted from under its users.
//!
//! An equation is a driving sketch dimension whose expression uses a name (or has no
//! value), or a feature field that does. A field counts when it uses a parameter or a
//! dimension that exists, or writes `@`; other text in a definition (`join`, an id) is not
//! an expression.

use std::sync::Arc;

use collet_core::expr::{dimension_key, eval_message, rewrite_names};
use collet_core::{DocId, Expr, FeatureId, ParamId, Quantity};
use serde_json::Value;

use super::{Equations, SKETCH, dimension_names, equations, value_text};
use crate::configuration::rewrite_overrides;
use crate::eval::parameter_values;
use crate::model::{Document, Parameter, Part, Project};

/// A parameter of the project or of a part (a global variable, in SolidWorks' words).
#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    /// The part that owns it; `None` for a project parameter.
    pub part: Option<DocId>,
    /// Its id.
    pub id: ParamId,
    /// Its name.
    pub name: String,
    /// Its expression.
    pub expr: String,
    /// Its note.
    pub note: Option<String>,
    /// Its value, or why it has none.
    pub value: Result<Quantity, String>,
    /// What uses it: `width`, `D1@Sketch1`, `Extrude1 depth`.
    pub used_by: Vec<String>,
}

/// Where the expression of an equation is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A dimension of a sketch.
    Dimension {
        /// The dimension's id.
        id: String,
        /// Its name.
        name: String,
    },
    /// A field of a feature's definition.
    Field {
        /// The JSON pointer of the field in the definition: `/depth`.
        pointer: String,
    },
}

/// A dimension or a feature field driven by names.
#[derive(Debug, Clone, PartialEq)]
pub struct Equation {
    /// The part.
    pub part: DocId,
    /// The feature.
    pub feature: FeatureId,
    /// The feature's name.
    pub feature_name: String,
    /// Which expression of the feature.
    pub place: Place,
    /// What people call it: `D2@Sketch1` or `Extrude1 depth`.
    pub label: String,
    /// The expression.
    pub expr: String,
    /// Its value, or why it has none.
    pub value: Result<Quantity, String>,
    /// What uses this dimension, by label. Empty for a field.
    pub used_by: Vec<String>,
}

/// Every parameter and equation of a project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    /// The project's parameters, then each part's, in table order.
    pub globals: Vec<Global>,
    /// The equations of each part, in tree order.
    pub equations: Vec<Equation>,
}

/// What a name in an expression stands for.
#[derive(PartialEq, Eq)]
enum Target {
    Global(Option<DocId>, String),
    Dimension(DocId, String),
}

/// The expression fields of a definition: every string, with its JSON pointer.
fn strings<'a>(value: &'a Value, pointer: &str, out: &mut Vec<(String, &'a str)>) {
    match value {
        Value::String(text) => out.push((pointer.to_owned(), text)),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                strings(item, &format!("{pointer}/{i}"), out);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                let key = key.replace('~', "~0").replace('/', "~1");
                strings(item, &format!("{pointer}/{key}"), out);
            }
        }
        _ => {}
    }
}

fn names_of(text: &str) -> Vec<String> {
    Expr::parse(text)
        .map(|e| e.idents().into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The parameter `name` stands for in `part` (`None`: in the project's own table).
fn global_of(project: &Project, part: Option<&Part>, name: &str) -> Option<Target> {
    if let Some(part) = part
        && part.parameters.iter().any(|p| p.name == name)
    {
        return Some(Target::Global(Some(part.id.clone()), name.to_owned()));
    }
    project
        .parameters
        .iter()
        .any(|p| p.name == name)
        .then(|| Target::Global(None, name.to_owned()))
}

fn part_equations(project: &Project, part: &Part) -> (Vec<Equation>, Vec<(String, Target)>) {
    let values = parameter_values(project, Some(part));
    let dimensions: Equations = equations(project, part, &values);
    let mut rows = Vec::new();
    // (label of the user, what it uses)
    let mut uses = Vec::new();
    for (index, feature) in part.features.iter().enumerate() {
        let row = |place, label: String, expr: &str, value| Equation {
            part: part.id.clone(),
            feature: feature.id.clone(),
            feature_name: feature.name.clone(),
            place,
            label,
            expr: expr.to_owned(),
            value,
            used_by: Vec::new(),
        };
        if feature.feature_type.as_str() == SKETCH {
            let own = dimension_names(&feature.definition);
            for entry in dimensions.entries.iter().filter(|e| e.index == index) {
                let names = names_of(&entry.expr);
                if names.is_empty() && entry.value.is_ok() {
                    continue;
                }
                let label = entry.key();
                for name in &names {
                    let target = if name.contains('@') {
                        Some(Target::Dimension(part.id.clone(), name.clone()))
                    } else if own.contains(name) {
                        let key = dimension_key(name, &feature.name);
                        Some(Target::Dimension(part.id.clone(), key))
                    } else {
                        global_of(project, Some(part), name)
                    };
                    uses.extend(target.map(|t| (label.clone(), t)));
                }
                let place = Place::Dimension {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                };
                rows.push(row(place, label, &entry.expr, entry.value.clone()));
            }
            continue;
        }
        let definition = Value::Object(feature.definition.clone());
        let mut fields = Vec::new();
        strings(&definition, "", &mut fields);
        let scope = dimensions.scope(&values, index);
        for (pointer, text) in fields {
            let mut targets = Vec::new();
            let mut qualified = false;
            for name in names_of(text) {
                if name.contains('@') {
                    qualified = true;
                    targets.push(Target::Dimension(part.id.clone(), name));
                } else {
                    targets.extend(global_of(project, Some(part), &name));
                }
            }
            if targets.is_empty() && !qualified {
                continue;
            }
            let field = pointer.trim_start_matches('/').replace('/', " ");
            let label = format!("{} {field}", feature.name);
            uses.extend(targets.into_iter().map(|t| (label.clone(), t)));
            let value = Expr::parse(text)
                .map_err(|e| e.to_string())
                .and_then(|e| e.eval(&scope).map_err(|e| eval_message(&e, &scope)));
            rows.push(row(Place::Field { pointer }, label, text, value));
        }
    }
    (rows, uses)
}

fn globals(
    owner: Option<&DocId>,
    table: &[Parameter],
    values: &[Result<Quantity, String>],
) -> impl Iterator<Item = Global> {
    table.iter().zip(values).map(move |(p, v)| Global {
        part: owner.cloned(),
        id: p.id.clone(),
        name: p.name.clone(),
        expr: p.expr.clone(),
        note: p.note.clone(),
        value: v.clone(),
        used_by: Vec::new(),
    })
}

/// The report of the whole project.
pub fn report(project: &Project) -> Report {
    let mut out = Report::default();
    let mut uses: Vec<(String, Target)> = Vec::new();
    let values = parameter_values(project, None);
    out.globals
        .extend(globals(None, &project.parameters, &values.project));
    for p in &project.parameters {
        for name in names_of(&p.expr) {
            uses.extend(global_of(project, None, &name).map(|t| (p.name.clone(), t)));
        }
    }
    for part in project.parts() {
        let values = parameter_values(project, Some(part));
        out.globals
            .extend(globals(Some(&part.id), &part.parameters, &values.part));
        for p in &part.parameters {
            for name in names_of(&p.expr) {
                uses.extend(global_of(project, Some(part), &name).map(|t| (p.name.clone(), t)));
            }
        }
        let (rows, used) = part_equations(project, part);
        out.equations.extend(rows);
        uses.extend(used);
    }
    let users = |target: &Target| {
        let mut labels: Vec<String> = Vec::new();
        for (label, used) in &uses {
            if used == target && !labels.contains(label) {
                labels.push(label.clone());
            }
        }
        labels
    };
    for global in &mut out.globals {
        global.used_by = users(&Target::Global(global.part.clone(), global.name.clone()));
    }
    for equation in &mut out.equations {
        if matches!(equation.place, Place::Dimension { .. }) {
            equation.used_by = users(&Target::Dimension(
                equation.part.clone(),
                equation.label.clone(),
            ));
        }
    }
    out
}

/// An equation that had a value in `before` and has none, or is gone, in `after`: its label
/// and why.
pub fn broken_by(before: &Report, after: &Report) -> Option<(String, String)> {
    before
        .equations
        .iter()
        .filter(|e| e.value.is_ok())
        .find_map(|was| {
            let now = after.equations.iter().find(|now| {
                now.part == was.part && now.feature == was.feature && now.place == was.place
            });
            match now.map(|n| &n.value) {
                Some(Ok(_)) => None,
                Some(Err(message)) => Some((was.label.clone(), message.clone())),
                None => Some((was.label.clone(), "a name it uses is gone".to_owned())),
            }
        })
}

fn rename_in(value: &mut Value, change: &dyn Fn(&str) -> Option<String>) -> bool {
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
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |any, item| rename_in(item, change) | any),
        Value::Object(map) => map
            .values_mut()
            .fold(false, |any, item| rename_in(item, change) | any),
        _ => false,
    }
}

/// Renames parameter `old` of `owner` (`None`: the project) to `new` and rewrites every
/// expression that means it: other parameters, sketch dimensions and feature fields. A part
/// with its own `old`, and a sketch with a dimension called `old`, keep their meaning.
/// Returns the features whose definition changed, or why the rename would change a meaning.
pub fn rename_parameter(
    project: &mut Project,
    owner: Option<&DocId>,
    old: &str,
    new: &str,
) -> Result<Vec<(DocId, FeatureId)>, String> {
    let change = |name: &str| (name == old).then(|| new.to_owned());
    let rewrite = |table: &mut [Parameter]| {
        for p in table {
            if let Some(expr) = rewrite_names(&p.expr, &change) {
                p.expr = expr;
            }
        }
    };
    let rename = |table: &mut [Parameter]| {
        for p in table {
            if p.name == old {
                new.clone_into(&mut p.name);
            }
        }
    };
    if owner.is_none() {
        rewrite(&mut project.parameters);
        rename(&mut project.parameters);
    }
    let mut changed = Vec::new();
    for document in &mut project.documents {
        let Document::Part(part) = document else {
            continue;
        };
        let applies = match owner {
            Some(id) => part.id == *id,
            None => !part.parameters.iter().any(|p| p.name == old),
        };
        if !applies {
            continue;
        }
        let part = Arc::make_mut(part);
        rewrite(&mut part.parameters);
        if owner.is_some() {
            rename(&mut part.parameters);
        }
        for feature in part.features.iter_mut().chain(part.detached.iter_mut()) {
            let sketch = feature.feature_type.as_str() == SKETCH;
            let mut definition = feature.definition.clone();
            let mut any = false;
            if sketch {
                // Only the values of dimensions are expressions of parameters here.
                let own = dimension_names(&definition);
                if own.iter().any(|n| n == old) {
                    continue;
                }
                let items = definition.get_mut("dimensions");
                for item in items.and_then(Value::as_array_mut).into_iter().flatten() {
                    let uses =
                        value_text(item).is_some_and(|t| names_of(&t).iter().any(|n| n == old));
                    if !uses {
                        continue;
                    }
                    if own.iter().any(|n| n == new) {
                        return Err(format!(
                            "sketch `{}` has a dimension called `{new}`, which would be \
                             read instead of the parameter",
                            feature.name
                        ));
                    }
                    if let Some(value) = item.get_mut("value") {
                        any |= rename_in(value, &change);
                    }
                }
            } else {
                for value in definition.values_mut() {
                    any |= rename_in(value, &change);
                }
            }
            if any {
                changed.push((part.id.clone(), feature.id.clone()));
                Arc::make_mut(feature).definition = definition;
            }
        }
        // The same in the expressions of the configurations.
        let shadowed: Vec<String> = part
            .features
            .iter()
            .chain(&part.detached)
            .filter(|f| {
                f.feature_type.as_str() == SKETCH
                    && dimension_names(&f.definition).iter().any(|n| n == old)
            })
            .map(|f| f.id.to_string())
            .collect();
        rewrite_overrides(part, &|owner, name| {
            if owner.is_some_and(|o| shadowed.iter().any(|s| s == o)) {
                return None;
            }
            change(name)
        });
    }
    Ok(changed)
}
