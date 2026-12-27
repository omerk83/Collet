//! Commands on the custom properties of a part (ADR-0040), and the settings of a part as a
//! template for new ones.

use collet_core::{ConfigId, DocId, PropId};
use collet_doc::{PROPERTY_KINDS, Property};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{configuration::configuration_mut, edit_part, non_empty, part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "property.set",
            "Set property",
            "Adds a custom property to a part, or changes the one with the same `name` (part \
             number, finish, revision...). `type` is `text` (default), `number`, `yes_no` \
             (`yes` or `no`) or `date` (YYYY-MM-DD). A value starting with `=` is an \
             expression over the part's parameters, such as `=2 * wall`. With `configuration` \
             the value of an existing property is set for that configuration only.",
            set,
        ),
        Command::mutation(
            "property.delete",
            "Delete property",
            "Deletes a part's custom property by its name. With `configuration` only that \
             configuration's value is removed, so it shows Default's again.",
            delete,
        ),
        Command::query(
            "part.template",
            "Part template",
            "The settings of a part that a new part can start from: parameters, material, \
             colour, custom properties and which planes are shown. Pass it to `part.create` \
             as `template`.",
            template,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Set {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The property's name.
    name: String,
    /// The value.
    value: String,
    /// `text`, `number`, `yes_no` or `date`.
    #[serde(default, rename = "type")]
    kind: Option<String>,
    /// Set the value for this configuration only.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct SetResult {
    /// The property's id.
    #[schemars(with = "String")]
    id: PropId,
    /// True if the property is new.
    created: bool,
}

/// The kind to store (`None` for text) once `value` fits it.
pub(super) fn checked_kind(
    kind: Option<&str>,
    value: &str,
) -> Result<Option<String>, CommandError> {
    let kind = kind.unwrap_or("text");
    if !PROPERTY_KINDS.contains(&kind) {
        return Err(rejected(format!(
            "`{kind}` is not a property type; use {}",
            PROPERTY_KINDS.join(", ")
        )));
    }
    // An expression is checked when the part is built.
    if !value.starts_with('=') {
        let fits = match kind {
            "number" => value.trim().parse::<f64>().is_ok_and(f64::is_finite),
            "yes_no" => matches!(value, "yes" | "no"),
            "date" => is_date(value),
            _ => true,
        };
        if !fits {
            return Err(rejected(format!("`{value}` is not a {kind} value")));
        }
    }
    Ok((kind != "text").then(|| kind.to_owned()))
}

/// Whether `text` is `YYYY-MM-DD` with a month and day in range.
fn is_date(text: &str) -> bool {
    let digits = |r: std::ops::Range<usize>| {
        text.get(r)
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u32>().ok())
    };
    let dash = |i: usize| text.as_bytes().get(i) == Some(&b'-');
    text.len() == 10
        && dash(4)
        && dash(7)
        && digits(0..4).is_some()
        && digits(5..7).is_some_and(|m| (1..=12).contains(&m))
        && digits(8..10).is_some_and(|d| (1..=31).contains(&d))
}

fn set(
    snapshot: &Snapshot,
    params: Set,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, SetResult), CommandError> {
    let name = non_empty(&params.name, "a property name")?;
    let kind = match params.configuration {
        // Checked against the property's own type below.
        Some(_) => None,
        None => checked_kind(params.kind.as_deref(), &params.value)?,
    };
    let fresh = PropId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    edit_part(snapshot, &params.part, |part| {
        if let Some(id) = &params.configuration {
            let found = part
                .properties
                .iter()
                .find(|p| p.name == name)
                .ok_or_else(|| {
                    rejected(format!(
                        "there is no property `{name}`; add it to Default first"
                    ))
                })?;
            let property = PropId::parse(&found.id).map_err(|e| rejected(e.to_string()))?;
            let own = found.kind.as_deref().unwrap_or("text");
            if params.kind.as_deref().is_some_and(|k| k != own) {
                return Err(rejected("a configuration cannot change a property's type"));
            }
            checked_kind(Some(own), &params.value)?;
            configuration_mut(part, id)?
                .properties
                .insert(property.to_string(), params.value);
            return Ok(SetResult {
                id: property,
                created: false,
            });
        }
        if let Some(found) = part.properties.iter_mut().find(|p| p.name == name) {
            let id = PropId::parse(&found.id).map_err(|e| rejected(e.to_string()))?;
            found.value = params.value;
            found.kind = kind;
            return Ok(SetResult { id, created: false });
        }
        part.properties.push(Property {
            id: fresh.to_string(),
            name,
            value: params.value,
            kind,
            extra: Default::default(),
        });
        Ok(SetResult {
            id: fresh,
            created: true,
        })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The property's name.
    name: String,
    /// Remove only this configuration's value.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn delete(
    snapshot: &Snapshot,
    params: Delete,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_part(snapshot, &params.part, |part| {
        if let Some(id) = &params.configuration {
            let property = part
                .properties
                .iter()
                .find(|p| p.name == params.name)
                .map(|p| p.id.clone())
                .ok_or_else(|| rejected(format!("there is no property `{}`", params.name)))?;
            configuration_mut(part, id)?.properties.remove(&property);
            return Ok(Done {});
        }
        let before = part.properties.len();
        part.properties.retain(|p| p.name != params.name);
        if part.properties.len() == before {
            return Err(rejected(format!("there is no property `{}`", params.name)));
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Of {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
}

fn template(snapshot: &Snapshot, params: Of) -> Result<Map<String, Value>, CommandError> {
    let part = part(snapshot, &params.part)?;
    let parameters: Vec<Value> = part
        .parameters
        .iter()
        .map(|p| json!({"name": p.name, "expr": p.expr, "note": p.note}))
        .collect();
    let properties: Vec<Value> = part
        .properties
        .iter()
        .map(|p| json!({"name": p.name, "value": p.value, "type": p.kind}))
        .collect();
    let template = json!({
        "parameters": parameters,
        "material": part.material,
        "color": part.color,
        "properties": properties,
        "datums": part.datums,
    });
    let mut out = Map::new();
    out.insert("template".to_owned(), template);
    Ok(out)
}
