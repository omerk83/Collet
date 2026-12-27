//! Commands on the requirements of a part (ADR-0031).

use collet_core::{DocId, ReqId};
use collet_doc::{REQUIREMENT_KINDS, Requirement};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{edit_part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "requirement.add",
            "Add requirement",
            "Adds a named check to a part: `mass_below` (limit in grams; the part's materials \
             give the density unless `density` in g/cm3 is given), `volume_below` or `volume_above` (limit in cubic millimetres) \
             `body_count` (limit is how many bodies the part has), and for 3D printing: \
             `overhang_below` (mm2 needing support at 45 degrees), `wall_above` (thinnest \
             wall in mm, sampled), `footprint_below` (longest side on the bed, mm), \
             `height_below` (mm), `print_time_below` (minutes) and `filament_below` (grams). \
             The check runs at every rebuild and fails when the model no longer meets it. \
             Print time and filament come from the last `print.slice_estimate` of the \
             unchanged model, and fail until there is one. For sheet metal, in mm, from the flat \
             pattern: `bend_radius_above` (smallest inside radius), `flange_above` (shortest leg \
             next to a bend, to the outside sharp) and `relief_above` (no sharp inside corner of \
             the blank this close to a bend; a corner on the bend always fails).",
            add,
        ),
        Command::mutation(
            "requirement.edit",
            "Edit requirement",
            "Changes the name, limit or density of a requirement. Leave out what stays.",
            edit,
        ),
        Command::mutation(
            "requirement.delete",
            "Delete requirement",
            "Deletes a requirement of a part.",
            delete,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// What a person calls it.
    name: String,
    /// `mass_below`, `volume_below`, `volume_above`, `body_count`, `overhang_below`,
    /// `wall_above`, `footprint_below`, `height_below`, `print_time_below`,
    /// `filament_below`, `bend_radius_above`, `flange_above` or `relief_above`.
    kind: String,
    /// The limit, in the kind's unit: g, mm3, a count, mm2, mm or minutes.
    limit: f64,
    /// Density in g/cm3 for `mass_below`.
    #[serde(default)]
    density: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The requirement.
    #[schemars(with = "String")]
    id: ReqId,
    /// A new name.
    #[serde(default)]
    name: Option<String>,
    /// A new limit.
    #[serde(default)]
    limit: Option<f64>,
    /// A new density in g/cm3.
    #[serde(default)]
    density: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Target {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The requirement.
    #[schemars(with = "String")]
    id: ReqId,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The new requirement's id.
    #[schemars(with = "String")]
    id: ReqId,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn check(name: &str, kind: &str, limit: f64, density: Option<f64>) -> Result<(), CommandError> {
    if name.trim().is_empty() {
        return Err(rejected("a requirement needs a name".to_owned()));
    }
    if !REQUIREMENT_KINDS.contains(&kind) {
        return Err(rejected(format!(
            "`{kind}` is not a requirement kind; use {}",
            REQUIREMENT_KINDS.join(", ")
        )));
    }
    if !limit.is_finite() || limit < 0.0 {
        return Err(rejected(
            "the limit must be a number, zero or more".to_owned(),
        ));
    }
    if density.is_some_and(|d| !(d.is_finite() && d > 0.0)) {
        return Err(rejected("the density must be more than zero".to_owned()));
    }
    Ok(())
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    check(&params.name, &params.kind, params.limit, params.density)?;
    let id = ReqId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    let (next, ()) = edit_part(snapshot, &params.part, |part| {
        part.requirements.push(Requirement {
            id: id.clone(),
            name: params.name.clone(),
            kind: params.kind.clone(),
            limit: params.limit,
            density: params.density,
            extra: Default::default(),
        });
        Ok(())
    })?;
    Ok((next, Added { id }))
}

fn edit(
    snapshot: &Snapshot,
    params: Edit,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let (next, ()) = edit_part(snapshot, &params.part, |part| {
        let Some(item) = part.requirements.iter_mut().find(|r| r.id == params.id) else {
            return Err(rejected(format!("there is no requirement `{}`", params.id)));
        };
        let name = params.name.clone().unwrap_or_else(|| item.name.clone());
        let limit = params.limit.unwrap_or(item.limit);
        let density = params.density.or(item.density);
        check(&name, &item.kind, limit, density)?;
        item.name = name;
        item.limit = limit;
        item.density = density;
        Ok(())
    })?;
    Ok((next, Done {}))
}

fn delete(
    snapshot: &Snapshot,
    params: Target,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let (next, ()) = edit_part(snapshot, &params.part, |part| {
        let before = part.requirements.len();
        part.requirements.retain(|r| r.id != params.id);
        if part.requirements.len() == before {
            return Err(rejected(format!("there is no requirement `{}`", params.id)));
        }
        Ok(())
    })?;
    Ok((next, Done {}))
}
