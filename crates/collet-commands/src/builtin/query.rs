//! Queries: read the document, never change it.

use collet_core::{ConfigId, DocId, FeatureId, ParamId, Quantity, SheetId};
use collet_doc::{Feature, Object, Parameter, Place, equations, parameter_values, report};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::parameter::ValueOut;
use super::{no_feature, part};
use crate::registry::{Command, CommandError};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::query(
            "model.tree",
            "Model tree",
            "Returns the project as a tree: parameters with their values, parts, and each \
             part's features in rebuild order with id, type, name, state and, where the \
             definition has one, operation. Use it to find ids before editing.",
            tree,
        ),
        Command::query(
            "equations.list",
            "Equations",
            "Returns every parameter (global variable) with its value and what uses it, and \
             every equation: each sketch dimension or feature field driven by a name, with its \
             value or why it has none.",
            list_equations,
        ),
        Command::query(
            "feature.get",
            "Get feature",
            "Returns one feature with its full definition.",
            get,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Debug, Serialize, JsonSchema)]
struct ParameterOut {
    #[schemars(with = "String")]
    id: ParamId,
    name: String,
    expr: String,
    /// The value, if the expression has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<ValueOut>,
    /// Why there is no value.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// A dimension whose value uses another dimension.
#[derive(Debug, Serialize, JsonSchema)]
struct EquationOut {
    /// The sketch.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The sketch's name, as an expression writes it after `@`.
    sketch_name: String,
    /// The dimension's id in the sketch.
    id: String,
    /// The dimension's name (`D2`).
    name: String,
    /// What other expressions call it: `D2@Sketch1`.
    key: String,
    /// Its expression.
    expr: String,
    /// The dimensions it uses, as `D1@Sketch1`.
    uses: Vec<String>,
    /// The value, if the expression has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<ValueOut>,
    /// Why there is no value.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct FeatureOut {
    #[schemars(with = "String")]
    id: FeatureId,
    #[serde(rename = "type")]
    feature_type: String,
    name: String,
    suppressed: bool,
    /// False if the feature is suppressed or behind the rollback bar.
    active: bool,
    /// The definition's `operation` (`new`, `join`, `cut`, `intersect`), for features that
    /// have one.
    #[serde(skip_serializing_if = "Option::is_none")]
    operation: Option<String>,
    /// A pattern's `kind` (`linear` or `circular`), when the definition gives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct PartOut {
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    path: String,
    parameters: Vec<ParameterOut>,
    /// The sketch dimensions that use other dimensions (equations), in tree order.
    equations: Vec<EquationOut>,
    /// Features in rebuild order.
    features: Vec<FeatureOut>,
    /// Features that have no place in the order yet.
    detached: Vec<FeatureOut>,
    /// The feature the rollback bar sits in front of, if the bar is not at the end.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    rollback_before: Option<FeatureId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Tree {
    name: String,
    /// Project parameters, usable from every part.
    parameters: Vec<ParameterOut>,
    parts: Vec<PartOut>,
    /// The assemblies; `assembly.get` gives one in full.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    assemblies: Vec<AssemblyRow>,
    /// The drawings; `drawing.get` gives one in full.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drawings: Vec<DrawingRow>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct DrawingRow {
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    sheets: Vec<SheetRow>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct SheetRow {
    #[schemars(with = "String")]
    id: SheetId,
    name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct AssemblyRow {
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    components: usize,
    mates: usize,
}

fn parameters(table: &[Parameter], values: &[Result<Quantity, String>]) -> Vec<ParameterOut> {
    table
        .iter()
        .zip(values)
        .map(|(p, v)| ParameterOut {
            id: p.id.clone(),
            name: p.name.clone(),
            expr: p.expr.clone(),
            value: v.as_ref().ok().map(|q| (*q).into()),
            error: v.as_ref().err().cloned(),
        })
        .collect()
}

fn feature(f: &Feature, active: bool) -> FeatureOut {
    FeatureOut {
        id: f.id.clone(),
        feature_type: f.feature_type.as_str().to_owned(),
        name: f.name.clone(),
        suppressed: f.suppressed,
        active: active && !f.suppressed,
        operation: f
            .definition
            .get("operation")
            .and_then(|o| o.as_str())
            .map(str::to_owned),
        kind: (f.feature_type.as_str() == "builtin/pattern")
            .then(|| f.definition.get("kind")?.as_str().map(str::to_owned))
            .flatten(),
    }
}

fn tree(snapshot: &Snapshot, _params: NoParams) -> Result<Tree, CommandError> {
    let project = &snapshot.project;
    let globals = parameter_values(project, None);
    let parts = project
        .parts()
        .map(|part| {
            let values = parameter_values(project, Some(part));
            let linked = equations(project, part, &values);
            let bar = snapshot.rollback.get(&part.id);
            let built = bar
                .and_then(|b| part.position(b))
                .unwrap_or(part.features.len());
            PartOut {
                id: part.id.clone(),
                name: part.name.clone(),
                path: part.path.clone(),
                parameters: parameters(&part.parameters, &values.part),
                equations: linked
                    .linked()
                    .filter_map(|e| {
                        Some(EquationOut {
                            sketch: part.features.get(e.index)?.id.clone(),
                            sketch_name: e.sketch.clone(),
                            id: e.id.clone(),
                            name: e.name.clone(),
                            key: e.key(),
                            expr: e.expr.clone(),
                            uses: e.uses.clone(),
                            value: e.value.as_ref().ok().map(|q| (*q).into()),
                            error: e.value.as_ref().err().cloned(),
                        })
                    })
                    .collect(),
                features: part
                    .features
                    .iter()
                    .enumerate()
                    .map(|(i, f)| feature(f, i < built))
                    .collect(),
                detached: part.detached.iter().map(|f| feature(f, false)).collect(),
                rollback_before: bar.cloned(),
            }
        })
        .collect();
    Ok(Tree {
        name: project.name.clone(),
        parameters: parameters(&project.parameters, &globals.project),
        parts,
        assemblies: project
            .assemblies()
            .map(|a| AssemblyRow {
                id: a.id.clone(),
                name: a.name.clone(),
                components: a.components.len(),
                mates: a.mates.len(),
            })
            .collect(),
        drawings: project
            .drawings()
            .map(|d| DrawingRow {
                id: d.id.clone(),
                name: d.name.clone(),
                sheets: d
                    .sheets
                    .iter()
                    .map(|s| SheetRow {
                        id: s.id.clone(),
                        name: s.name.clone(),
                    })
                    .collect(),
            })
            .collect(),
    })
}

#[derive(Debug, Serialize, JsonSchema)]
struct GlobalOut {
    /// The part that owns it; absent for a project parameter.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    part: Option<DocId>,
    #[schemars(with = "String")]
    id: ParamId,
    name: String,
    expr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<ValueOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// What uses it: `width`, `D1@Sketch1`, `Extrude1 depth`.
    used_by: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct DrivenOut {
    #[schemars(with = "String")]
    part: DocId,
    #[schemars(with = "String")]
    feature: FeatureId,
    feature_name: String,
    /// `D2@Sketch1` or `Extrude1 depth`.
    label: String,
    /// For a sketch dimension, its id (change it with `sketch.set_dimension`).
    #[serde(skip_serializing_if = "Option::is_none")]
    dimension: Option<String>,
    /// For a feature field, its JSON pointer in the definition (change it with
    /// `feature.edit`).
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
    expr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<ValueOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    used_by: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct EquationsOut {
    /// The project's parameters, then each part's.
    globals: Vec<GlobalOut>,
    /// Each part's equations in tree order.
    equations: Vec<DrivenOut>,
}

fn list_equations(snapshot: &Snapshot, _params: NoParams) -> Result<EquationsOut, CommandError> {
    let report = report(&snapshot.project);
    Ok(EquationsOut {
        globals: report
            .globals
            .into_iter()
            .map(|g| GlobalOut {
                part: g.part,
                id: g.id,
                name: g.name,
                expr: g.expr,
                note: g.note,
                value: g.value.as_ref().ok().map(|q| (*q).into()),
                error: g.value.err(),
                used_by: g.used_by,
            })
            .collect(),
        equations: report
            .equations
            .into_iter()
            .map(|e| {
                let (dimension, field) = match e.place {
                    Place::Dimension { id, .. } => (Some(id), None),
                    Place::Field { pointer } => (None, Some(pointer)),
                };
                DrivenOut {
                    part: e.part,
                    feature: e.feature,
                    feature_name: e.feature_name,
                    label: e.label,
                    dimension,
                    field,
                    expr: e.expr,
                    value: e.value.as_ref().ok().map(|q| (*q).into()),
                    error: e.value.err(),
                    used_by: e.used_by,
                }
            })
            .collect(),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Get {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature.
    #[schemars(with = "String")]
    id: FeatureId,
    /// The definition as this configuration has it.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct FeatureFull {
    #[schemars(with = "String")]
    id: FeatureId,
    #[serde(rename = "type")]
    feature_type: String,
    name: String,
    suppressed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    definition: Object,
}

fn get(snapshot: &Snapshot, params: Get) -> Result<FeatureFull, CommandError> {
    let part = part(snapshot, &params.part)?;
    let f = part
        .features
        .iter()
        .chain(&part.detached)
        .find(|f| f.id == params.id)
        .ok_or_else(|| no_feature(&params.id))?;
    let change = match &params.configuration {
        Some(id) => part
            .configuration(id)
            .ok_or(CommandError::NotFound {
                what: "configuration",
                id: id.to_string(),
            })?
            .features
            .get(params.id.as_str()),
        None => None,
    };
    Ok(FeatureFull {
        id: f.id.clone(),
        feature_type: f.feature_type.as_str().to_owned(),
        name: f.name.clone(),
        suppressed: change.and_then(|c| c.suppressed).unwrap_or(f.suppressed),
        note: f.note.clone(),
        definition: change.map_or_else(|| f.definition.clone(), |c| c.apply_to(&f.definition).0),
    })
}
