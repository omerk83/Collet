//! The design table of a part (ADR-0039): a grid over the values of its configurations, a row
//! per configuration and a column per thing that differs. Headers follow SolidWorks
//! (`D1@Sketch1`, `$STATE@Extrude1`, `$PRP@Number`). Nothing but the configurations is
//! stored; the grid, CSV export and CSV import all work on them.

use std::collections::BTreeMap;

use collet_core::{ConfigId, DocId, Expr, FeatureId};
use collet_doc::equations::{dimension_names, is_sketch};
use collet_doc::{Configuration, Material, Part, Project, csv, materials};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::body::colour;
use super::configuration::{configuration_mut, free_name};
use super::parameter::{configured_value, nothing_else_breaks};
use super::property::checked_kind;
use super::{edit_part, part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::query(
            "configuration.table",
            "Design table",
            "The design table of a part: a row for Default and for each configuration, a \
             column for each value that differs in some configuration (plus the `columns` \
             asked for), all the headers that can be added (`available`) and the table as \
             CSV. An empty cell follows Default.",
            table,
        ),
        Command::mutation(
            "configuration.set_cell",
            "Set design table cell",
            "Sets one cell of the design table: the value of `column` (a header from \
             `configuration.table`, such as `D1@Sketch1` or `$STATE@Extrude1`) in \
             configuration `id`. Leave `value` out to follow Default.",
            set_cell,
        ),
        Command::mutation(
            "configuration.import_csv",
            "Import design table",
            "Reads a design table from CSV text: the first row holds the headers of \
             `configuration.table`, each later row a configuration's name and its cells. \
             Configurations that do not exist are added; an empty cell follows Default; the \
             Default row and configurations that are not listed are left alone. One undo \
             step, and nothing changes if any cell is wrong.",
            import,
        ),
    ]
}

/// What a column of the table sets.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Column {
    Parameter(String),
    State(FeatureId),
    Dimension(FeatureId, String),
    Field(FeatureId, String),
    Property(String),
    Material,
    Colour,
}

const MATERIAL: &str = "$MATERIAL";
const COLOUR: &str = "$COLOR";

/// Every column a part's table can have, with its header, in the order they are offered:
/// global variables, then each feature in tree order, then properties, material and colour.
fn columns(project: &Project, part: &Part) -> Vec<(String, Column)> {
    let mut out: Vec<(String, Column)> = Vec::new();
    let own = |name: &str| part.parameters.iter().any(|p| p.name == name);
    let globals = project.parameters.iter().filter(|p| !own(&p.name));
    for p in part.parameters.iter().chain(globals) {
        out.push((
            format!("$VALUE@{}@equations", p.name),
            Column::Parameter(p.id.to_string()),
        ));
    }
    let overridden = |f: &FeatureId, key: &str| {
        part.configurations.iter().any(|c| {
            c.features
                .get(f.as_str())
                .is_some_and(|o| o.values.contains_key(key))
        })
    };
    for feature in &part.features {
        let (id, name) = (&feature.id, &feature.name);
        out.push((format!("$STATE@{name}"), Column::State(id.clone())));
        if is_sketch(feature.feature_type.as_str()) {
            let names = dimension_names(&feature.definition);
            let items = feature
                .definition
                .get("dimensions")
                .and_then(Value::as_array);
            for (item, dimension) in items.into_iter().flatten().zip(names) {
                let driving = item.get("driven").is_none() && item.get("value").is_some();
                if let (true, Some(cid)) = (driving, item.get("id").and_then(Value::as_str)) {
                    out.push((
                        format!("{dimension}@{name}"),
                        Column::Dimension(id.clone(), cid.to_owned()),
                    ));
                }
            }
            continue;
        }
        for (key, value) in &feature.definition {
            let scalar = matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_));
            if scalar || overridden(id, key) {
                out.push((
                    format!("{key}@{name}"),
                    Column::Field(id.clone(), key.clone()),
                ));
            }
        }
    }
    for property in &part.properties {
        out.push((
            format!("$PRP@{}", property.name),
            Column::Property(property.id.clone()),
        ));
    }
    out.push((MATERIAL.to_owned(), Column::Material));
    out.push((COLOUR.to_owned(), Column::Colour));
    // Two things with one header (two features of one name) are told apart by their ids.
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (header, _) in &out {
        *seen.entry(header.clone()).or_default() += 1;
    }
    for (header, column) in &mut out {
        if seen[header.as_str()] > 1 {
            let id = match column {
                Column::State(f) | Column::Dimension(f, _) | Column::Field(f, _) => f.to_string(),
                Column::Parameter(id) | Column::Property(id) => id.clone(),
                Column::Material | Column::Colour => continue,
            };
            header.push('#');
            header.push_str(&id);
        }
    }
    out
}

/// A definition value as a cell shows it.
/// A field that a configuration leaves out although Default has it.
const LEFT_OUT: &str = "(none)";

fn shown(value: &Value) -> String {
    match value {
        Value::Null => LEFT_OUT.to_owned(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn state(suppressed: bool) -> String {
    (if suppressed { "S" } else { "U" }).to_owned()
}

/// A material as a cell shows it: its library name, or the name with the density.
fn material_text(material: &Material) -> String {
    let library = materials::find(&material.name);
    if library.is_some_and(|l| l.density == material.density) {
        material.name.clone()
    } else {
        format!("{} ({} g/cm3)", material.name, material.density)
    }
}

fn material_of(part: &Part, text: &str) -> Result<Material, CommandError> {
    // A material the part already uses under this name keeps its colour and source.
    let used = part
        .material
        .iter()
        .chain(part.bodies.values().filter_map(|b| b.material.as_ref()))
        .chain(
            part.configurations
                .iter()
                .filter_map(|c| c.material.as_ref()),
        )
        .find(|m| material_text(m) == text);
    if let Some(found) = used {
        return Ok(found.clone());
    }
    if let Some(library) = materials::find(text) {
        return Ok(library.material());
    }
    let custom = text
        .strip_suffix(" g/cm3)")
        .and_then(|rest| rest.rsplit_once(" ("))
        .and_then(|(name, density)| Some((name.trim(), density.trim().parse::<f64>().ok()?)));
    match custom {
        Some((name, density)) if !name.is_empty() && density.is_finite() && density > 0.0 => {
            Ok(Material {
                name: name.to_owned(),
                density,
                color: None,
                source: None,
                extra: Default::default(),
            })
        }
        _ => Err(rejected(format!(
            "`{text}` is not in the material library; write it as `{text} (2.7 g/cm3)`"
        ))),
    }
}

/// What a configuration says in a column, if anything.
fn cell(configuration: &Configuration, column: &Column) -> Option<String> {
    let feature = |id: &FeatureId| configuration.features.get(id.as_str());
    match column {
        Column::Parameter(id) => configuration.parameters.get(id).cloned(),
        Column::State(f) => feature(f)?.suppressed.map(state),
        Column::Dimension(f, id) => feature(f)?.dimensions.get(id).cloned(),
        Column::Field(f, key) => feature(f)?.values.get(key).map(shown),
        Column::Property(id) => configuration.properties.get(id).cloned(),
        Column::Material => configuration.material.as_ref().map(material_text),
        Column::Colour => configuration.color.clone(),
    }
}

/// What the part itself says in a column; empty if nothing.
fn default_cell(project: &Project, part: &Part, column: &Column) -> String {
    let found = match column {
        Column::Parameter(id) => part
            .parameters
            .iter()
            .chain(&project.parameters)
            .find(|p| p.id.as_str() == id)
            .map(|p| p.expr.clone()),
        Column::State(f) => part.feature(f).map(|f| state(f.suppressed)),
        Column::Dimension(f, id) => part.feature(f).and_then(|f| {
            f.definition
                .get("dimensions")?
                .as_array()?
                .iter()
                .find(|d| d.get("id").and_then(Value::as_str) == Some(id))?
                .get("value")
                .map(shown)
        }),
        Column::Field(f, key) => part
            .feature(f)
            .and_then(|f| f.definition.get(key).map(shown)),
        Column::Property(id) => part
            .properties
            .iter()
            .find(|p| &p.id == id)
            .map(|p| p.value.clone()),
        Column::Material => part.material.as_ref().map(material_text),
        Column::Colour => part.color.clone(),
    };
    found.unwrap_or_default()
}

/// Puts `value` (`None`: follow Default) into one cell of configuration `id`. Checks what can
/// be checked about the cell by itself; [`checked`] checks what the values give together.
fn write(
    snapshot: &Snapshot,
    part_id: &DocId,
    id: &ConfigId,
    column: &Column,
    value: Option<&str>,
    ctx: &Ctx<'_>,
) -> Result<Snapshot, CommandError> {
    let expression = |text: &str| {
        Expr::parse(text)
            .map(|_| text.to_owned())
            .map_err(|e| rejected(format!("`{text}`: {e}")))
    };
    let (next, ()) = edit_part(snapshot, part_id, |part| {
        let source = part.clone();
        let configuration = configuration_mut(part, id)?;
        match column {
            Column::Parameter(p) => {
                match value {
                    Some(v) => configuration.parameters.insert(p.clone(), expression(v)?),
                    None => configuration.parameters.remove(p),
                };
            }
            Column::Property(p) => {
                match value {
                    Some(v) => {
                        let property = source.properties.iter().find(|x| &x.id == p);
                        checked_kind(property.and_then(|x| x.kind.as_deref()), v)?;
                        configuration.properties.insert(p.clone(), v.to_owned())
                    }
                    None => configuration.properties.remove(p),
                };
            }
            Column::Material => {
                configuration.material = value.map(|v| material_of(&source, v)).transpose()?;
            }
            Column::Colour => configuration.color = value.map(colour).transpose()?,
            Column::State(f) | Column::Dimension(f, _) | Column::Field(f, _) => {
                let feature = source.feature(f).ok_or_else(|| super::no_feature(f))?;
                let mut change = configuration
                    .features
                    .remove(f.as_str())
                    .unwrap_or_default();
                match (column, value) {
                    (Column::State(_), v) => {
                        change.suppressed = match v.map(str::to_ascii_lowercase).as_deref() {
                            None => None,
                            Some("s" | "suppressed" | "1") => Some(true),
                            Some("u" | "unsuppressed" | "0") => Some(false),
                            Some(other) => {
                                return Err(rejected(format!(
                                    "`{other}` is not a state; write S (suppressed) or U"
                                )));
                            }
                        };
                    }
                    (Column::Dimension(_, c), Some(v)) => {
                        change.dimensions.insert(c.clone(), expression(v)?);
                    }
                    (Column::Dimension(_, c), None) => {
                        change.dimensions.remove(c);
                    }
                    (Column::Field(_, key), Some(v)) => {
                        // Text stays text where Default has text; a number or a switch is
                        // read as one.
                        let parsed = match feature.definition.get(key) {
                            _ if v == LEFT_OUT => Value::Null,
                            Some(Value::String(_)) => Value::String(v.to_owned()),
                            _ => serde_json::from_str(v)
                                .unwrap_or_else(|_| Value::String(v.to_owned())),
                        };
                        change.values.insert(key.clone(), parsed);
                    }
                    (Column::Field(_, key), None) => {
                        change.values.shift_remove(key);
                    }
                    _ => {}
                }
                let (definition, _) = change.apply_to(&feature.definition);
                ctx.features
                    .check(&feature.feature_type, definition)
                    .map_err(|m| rejected(format!("definition of `{}`: {m}", feature.name)))?;
                if !change.is_default() {
                    configuration.features.insert(f.to_string(), change);
                }
            }
        }
        Ok(())
    })?;
    Ok(next)
}

/// Checks the values that were written together: every parameter a configuration sets has a
/// value, and nothing that worked is broken.
fn checked(
    before: &Snapshot,
    after: &Snapshot,
    part_id: &DocId,
    written: &[(ConfigId, Column)],
) -> Result<(), CommandError> {
    let found = part(after, part_id)?;
    for (id, column) in written {
        let Column::Parameter(parameter) = column else {
            continue;
        };
        let Some(configuration) = found.configuration(id) else {
            continue;
        };
        if let Some(expr) = configuration.parameters.get(parameter) {
            let parsed = parameter.parse().map_err(|_| rejected("not a parameter"))?;
            configured_value(after, part_id, id, &parsed).map_err(|m| {
                rejected(format!(
                    "`{expr}` in configuration `{}`: {m}",
                    configuration.name
                ))
            })?;
        }
    }
    nothing_else_breaks(before, after)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Table {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// Headers to show although no configuration differs in them.
    #[serde(default)]
    columns: Vec<String>,
}

fn table(snapshot: &Snapshot, params: Table) -> Result<Map<String, Value>, CommandError> {
    let part = part(snapshot, &params.part)?;
    let project = &snapshot.project;
    let all = columns(project, part);
    for wanted in &params.columns {
        if !all.iter().any(|(h, _)| h == wanted) {
            return Err(rejected(format!("there is no column `{wanted}`")));
        }
    }
    let shown: Vec<&(String, Column)> = all
        .iter()
        .filter(|(header, column)| {
            params.columns.contains(header)
                || part
                    .configurations
                    .iter()
                    .any(|c| cell(c, column).is_some())
        })
        .collect();
    let defaults: Vec<String> = shown
        .iter()
        .map(|(_, c)| default_cell(project, part, c))
        .collect();
    let mut text = vec![
        std::iter::once("Configuration".to_owned())
            .chain(shown.iter().map(|(h, _)| h.clone()))
            .collect::<Vec<_>>(),
        std::iter::once("Default".to_owned())
            .chain(defaults.iter().cloned())
            .collect(),
    ];
    let mut rows = Vec::new();
    for configuration in &part.configurations {
        let cells: Vec<Option<String>> =
            shown.iter().map(|(_, c)| cell(configuration, c)).collect();
        text.push(
            std::iter::once(configuration.name.clone())
                .chain(cells.iter().map(|c| c.clone().unwrap_or_default()))
                .collect(),
        );
        rows.push(
            json!({"id": configuration.id.as_str(), "name": configuration.name,
                         "cells": cells}),
        );
    }
    let mut out = Map::new();
    out.insert(
        "columns".to_owned(),
        shown
            .iter()
            .zip(&defaults)
            .map(|((header, _), default)| json!({"header": header, "default": default}))
            .collect(),
    );
    out.insert("rows".to_owned(), rows.into());
    out.insert(
        "available".to_owned(),
        all.iter().map(|(h, _)| json!(h)).collect(),
    );
    out.insert("csv".to_owned(), csv::write(&text).into());
    Ok(out)
}

fn column_named(all: &[(String, Column)], header: &str) -> Result<Column, CommandError> {
    all.iter()
        .find(|(h, _)| h == header)
        .map(|(_, c)| c.clone())
        .ok_or_else(|| {
            rejected(format!(
                "there is no column `{header}`; see `available` of configuration.table"
            ))
        })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetCell {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The configuration.
    #[schemars(with = "String")]
    id: ConfigId,
    /// The column's header.
    column: String,
    /// The value; leave out to follow Default.
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set_cell(
    snapshot: &Snapshot,
    params: SetCell,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let found = part(snapshot, &params.part)?;
    let column = column_named(&columns(&snapshot.project, found), &params.column)?;
    let value = params
        .value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let next = write(snapshot, &params.part, &params.id, &column, value, ctx)?;
    checked(snapshot, &next, &params.part, &[(params.id, column)])?;
    Ok((next, Done {}))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Import {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The table as CSV text.
    csv: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Imported {
    /// The names of the configurations that were added.
    added: Vec<String>,
    /// How many configurations the table listed.
    rows: usize,
    /// What the table said that was not applied.
    ignored: Vec<String>,
}

fn import(
    snapshot: &Snapshot,
    params: Import,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Imported), CommandError> {
    let table = csv::parse(&params.csv).map_err(rejected)?;
    let Some((headers, rows)) = table.split_first() else {
        return Err(rejected("the table is empty"));
    };
    let found = part(snapshot, &params.part)?;
    let all = columns(&snapshot.project, found);
    let mut chosen: Vec<(String, Column)> = Vec::new();
    for header in headers.iter().skip(1) {
        let header = header.trim();
        if header.is_empty() {
            return Err(rejected("a column has no header"));
        }
        if chosen.iter().any(|(h, _)| h == header) {
            return Err(rejected(format!("the column `{header}` appears twice")));
        }
        chosen.push((header.to_owned(), column_named(&all, header)?));
    }
    let mut next = snapshot.clone();
    let mut written = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut out = Imported {
        added: Vec::new(),
        rows: 0,
        ignored: Vec::new(),
    };
    for row in rows {
        let name = row.first().map(|n| n.trim()).unwrap_or_default();
        let cells = |i: usize| row.get(i + 1).map(|c| c.trim()).filter(|c| !c.is_empty());
        if name.eq_ignore_ascii_case(collet_doc::DEFAULT_CONFIGURATION) {
            for (i, (header, column)) in chosen.iter().enumerate() {
                let own = default_cell(&snapshot.project, found, column);
                if cells(i).unwrap_or_default() != own {
                    out.ignored.push(format!(
                        "the Default value of `{header}`: change it in the part itself"
                    ));
                }
            }
            continue;
        }
        if row.len() > chosen.len() + 1 && row[chosen.len() + 1..].iter().any(|c| !c.is_empty()) {
            return Err(rejected(format!(
                "the row `{name}` has more cells than there are headers"
            )));
        }
        if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return Err(rejected(format!(
                "the configuration `{name}` appears twice"
            )));
        }
        names.push(name.to_owned());
        let existing = part(&next, &params.part)?
            .configurations
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .map(|c| c.id.clone());
        let id = match existing {
            Some(id) => id,
            None => {
                let id = ConfigId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
                let (with, ()) = edit_part(&next, &params.part, |part| {
                    let name = free_name(part, name, None)?;
                    if part.configuration(&id).is_some() {
                        return Err(rejected(format!("id `{id}` is already used")));
                    }
                    part.configurations
                        .push(Configuration::new(id.clone(), name));
                    Ok(())
                })?;
                next = with;
                out.added.push(name.to_owned());
                id
            }
        };
        for (i, (header, column)) in chosen.iter().enumerate() {
            next = write(&next, &params.part, &id, column, cells(i), ctx)
                .map_err(|e| rejected(format!("row `{name}`, column `{header}`: {e}")))?;
            written.push((id.clone(), column.clone()));
        }
        out.rows += 1;
    }
    checked(snapshot, &next, &params.part, &written)?;
    Ok((next, out))
}
