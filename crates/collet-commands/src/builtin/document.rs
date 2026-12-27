//! Replacing the whole document: restore a version, switch a branch, finish a merge.
//!
//! The version history (ADR-0021) holds whole projects. Putting one of them back is a change of
//! the document like any other, so it goes through the registry: one command, one undo step,
//! one journal line. The application session reads the files from the history and hands them
//! in as text, the same way it hands `part.import_step` the text of a STEP file; the command
//! itself is a function of the snapshot and its parameters.

use std::collections::{BTreeMap, BTreeSet};

use collet_core::Unit;
use collet_core::units::Dim;
use collet_doc::{MemFiles, convert_units, load};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::rejected;
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command's name.
pub const REPLACE: &str = "document.replace";

/// The command that chooses the document's units.
pub const SET_UNITS: &str = "project.set_units";

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            REPLACE,
            "Replace document",
            "Replaces the whole project (parameters, parts, features, sketches, imported files) \
         by the project stored in `files`: a map from file name to text, as the project is \
         saved. The application uses it to restore a version, switch to another branch and \
         finish a merge; it reads the files from the history, so ask for those operations \
         there rather than building `files` by hand. Rollback bars are kept for parts and \
         features that still exist. One undo step.",
            replace,
        ),
        Command::mutation(
            SET_UNITS,
            "Document units",
            "Sets the units of the document: `length` is `mm`, `cm`, `m`, `um`, `in` or `ft`, \
         and `angle` (optional) `deg` or `rad`. A plain number in a field is read in these \
         units. Nothing changes size: what was typed in the old units is rewritten to say \
         so (`40` becomes `40 mm`). Refused if a part has a custom feature.",
            set_units,
        ),
    ]
}

/// Parameters of `project.set_units`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetUnits {
    /// The unit of length, such as `mm` or `in`.
    pub length: String,
    /// The unit of angle, `deg` or `rad`. Left as it is when absent.
    #[serde(default)]
    pub angle: Option<String>,
}

/// Result of `project.set_units`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct UnitsSet {
    /// The unit of length now.
    pub length: String,
    /// The unit of angle now.
    pub angle: String,
}

fn unit_of(symbol: &str, dim: Dim) -> Result<Unit, CommandError> {
    Unit::from_symbol(symbol)
        .filter(|u| u.dim() == dim)
        .ok_or_else(|| {
            rejected(format!(
                "`{symbol}` is not a unit of {}",
                if dim == Dim::ANGLE { "angle" } else { "length" }
            ))
        })
}

fn set_units(
    snapshot: &Snapshot,
    params: SetUnits,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, UnitsSet), CommandError> {
    let mut units = snapshot.project.units;
    units.length = unit_of(&params.length, Dim::LENGTH)?;
    if let Some(angle) = &params.angle {
        units.angle = unit_of(angle, Dim::ANGLE)?;
    }
    let mut next = snapshot.clone();
    next.project = convert_units(&snapshot.project, units).map_err(rejected)?;
    Ok((
        next,
        UnitsSet {
            length: units.length.symbol().to_owned(),
            angle: units.angle.symbol().to_owned(),
        },
    ))
}

/// Parameters of `document.replace`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Replace {
    /// The files of the new project, by name (`collet.project.json`, ...).
    pub files: BTreeMap<String, String>,
}

/// Result of `document.replace`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Replaced {
    /// Parts in the new project.
    pub parts: usize,
    /// Things that loaded but need attention (migrated files, detached features).
    pub warnings: Vec<String>,
}

fn replace(
    snapshot: &Snapshot,
    params: Replace,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Replaced), CommandError> {
    let files = MemFiles {
        files: params.files,
    };
    let loaded =
        load(&files).map_err(|e| rejected(format!("the project cannot be loaded: {e}")))?;
    let mut next = Snapshot::new(loaded.project);
    // A rollback bar stays where it was if the part and the feature it sits in front of are
    // still there.
    let still_there: BTreeSet<_> = next
        .project
        .parts()
        .flat_map(|part| {
            part.features
                .iter()
                .map(|f| (part.id.clone(), f.id.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    for (part, feature) in &snapshot.rollback {
        if still_there.contains(&(part.clone(), feature.clone())) {
            next.rollback.insert(part.clone(), feature.clone());
        }
    }
    for (part, id) in &snapshot.active {
        if next
            .project
            .part(part)
            .and_then(|p| p.configuration(id))
            .is_some()
        {
            next.active.insert(part.clone(), id.clone());
        }
    }
    let parts = next.project.parts().count();
    Ok((
        next,
        Replaced {
            parts,
            warnings: loaded.warnings,
        },
    ))
}
