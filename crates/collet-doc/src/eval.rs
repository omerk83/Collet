//! Values of a project's parameters.

use std::collections::BTreeMap;

use collet_core::{Expr, Quantity, Scope, evaluate_table};

use crate::model::{Parameter, Part, Project};

/// The evaluated parameters visible from one part (or from the project alone).
///
/// A part's parameters may use the project's; a part parameter hides a project parameter of
/// the same name. Each entry is the parameter's value or the reason it has none.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterValues {
    /// One result per project parameter, in table order.
    pub project: Vec<Result<Quantity, String>>,
    /// One result per parameter of the part, in table order. Empty without a part.
    pub part: Vec<Result<Quantity, String>>,
    by_name: BTreeMap<String, Quantity>,
}

impl Scope for ParameterValues {
    fn get(&self, name: &str) -> Option<Quantity> {
        self.by_name.get(name).copied()
    }
}

fn evaluate(parameters: &[Parameter], outer: &dyn Scope) -> Vec<Result<Quantity, String>> {
    let parsed: Vec<Result<Expr, String>> = parameters
        .iter()
        .map(|p| Expr::parse(&p.expr).map_err(|e| e.to_string()))
        .collect();
    let defs: Vec<(&str, &Expr)> = parameters
        .iter()
        .zip(&parsed)
        .filter_map(|(p, e)| e.as_ref().ok().map(|e| (p.name.as_str(), e)))
        .collect();
    let mut values = evaluate_table(&defs, outer).into_iter();
    parsed
        .iter()
        .map(|e| match e {
            Err(message) => Err(message.clone()),
            Ok(_) => match values.next() {
                Some(Ok(q)) => Ok(q),
                Some(Err(e)) => Err(e.to_string()),
                None => Err("not evaluated".to_owned()),
            },
        })
        .collect()
}

fn named<'a>(
    parameters: &'a [Parameter],
    values: &'a [Result<Quantity, String>],
) -> impl Iterator<Item = (String, Quantity)> + 'a {
    parameters
        .iter()
        .zip(values)
        .filter_map(|(p, v)| v.as_ref().ok().map(|q| (p.name.clone(), *q)))
}

/// Evaluates the project's parameters and, if given, the part's.
pub fn parameter_values(project: &Project, part: Option<&Part>) -> ParameterValues {
    values_of(&project.parameters, part.map(|p| p.parameters.as_slice()))
}

/// Evaluates two parameter tables: the project's and, if given, a part's.
pub fn values_of(project: &[Parameter], part: Option<&[Parameter]>) -> ParameterValues {
    let globals = evaluate(project, &collet_core::expr::EmptyScope);
    let mut by_name: BTreeMap<String, Quantity> = BTreeMap::new();
    // The first of two parameters with one name wins; the second carries a "duplicate" error.
    for (name, q) in named(project, &globals) {
        by_name.entry(name).or_insert(q);
    }
    let mut locals = Vec::new();
    if let Some(part) = part {
        let outer = by_name.clone();
        locals = evaluate(part, &|name: &str| outer.get(name).copied());
        let mut local_names = BTreeMap::new();
        for (name, q) in named(part, &locals) {
            local_names.entry(name).or_insert(q);
        }
        by_name.extend(local_names);
    }
    ParameterValues {
        project: globals,
        part: locals,
        by_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collet_core::Scope;

    #[test]
    fn part_parameters_see_and_shadow_project_parameters() {
        let mut project = Project::new("P");
        project.parameters = vec![Parameter::new("wall", "3 mm"), Parameter::new("n", "4")];
        let mut part = Part::new("A", "parts/a");
        part.parameters = vec![
            Parameter::new("width", "10 * wall"),
            Parameter::new("n", "6"),
            Parameter::new("broken", "width +"),
            Parameter::new("uses_missing", "nothing + 1"),
        ];
        let values = parameter_values(&project, Some(&part));
        assert_eq!(
            values.project,
            vec![Ok(Quantity::mm(3.0)), Ok(Quantity::number(4.0))]
        );
        assert_eq!(values.part[0], Ok(Quantity::mm(30.0)));
        assert_eq!(values.get("n"), Some(Quantity::number(6.0)));
        assert!(values.part[2].is_err() && values.part[3].is_err());
        assert_eq!(values.get("broken"), None);

        let alone = parameter_values(&project, None);
        assert_eq!(alone.get("n"), Some(Quantity::number(4.0)));
        assert_eq!(alone.get("width"), None);
    }
}
