//! The built-in document commands.
//!
//! Every handler is a pure function of the snapshot and its parameters. Parameters name things
//! by id; nothing here reads a "current selection" or an "active part".

mod appearance;
mod assembly;
pub mod assembly_report;
mod body;
mod configuration;
mod design_table;
mod document;
pub mod drawing;
pub mod drawing_annotation;
pub mod drawing_dimension;
pub mod drawing_table;
pub mod drawing_view;
pub mod export;
mod external_reference;
mod feature;
pub mod flat;
mod import;
mod mate;
mod parameter;
mod part;
mod pattern;
mod plane;
pub mod print;
mod property;
mod query;
mod requirement;
mod sketch;
mod sketch_reference;
mod sketch_tools;
mod sketch_view;
mod standard;

use std::sync::Arc;

use collet_core::{DocId, FeatureId};
use collet_doc::{Assembly, Document, Feature, Part, is_relative_link};

use crate::registry::{Command, CommandError};
use crate::snapshot::Snapshot;
pub use assembly::{
    EXPORT as EXPORT_ASSEMBLY, ExportAssembly, INSERT as COMPONENT_INSERT, LINK as COMPONENT_LINK,
    PACK as PACK_AND_GO, PackAndGo, Packed, REPLACE as COMPONENT_REPLACE,
};
pub use document::{REPLACE as DOCUMENT_REPLACE, Replace, Replaced};
pub use import::{ExportStep, Exported, ImportStep, MAX_STEP_BYTES};
pub use standard::{FASTEN, Fasten, Fastened, INSERT_STANDARD, InsertStandard, InsertedStandard};

/// All built-in commands.
pub fn commands() -> Vec<Command> {
    let mut all = part::commands();
    all.extend(body::commands());
    all.extend(configuration::commands());
    all.extend(design_table::commands());
    all.extend(appearance::commands());
    all.extend(plane::commands());
    all.extend(requirement::commands());
    all.extend(property::commands());
    all.extend(parameter::commands());
    all.extend(feature::commands());
    all.extend(import::commands());
    all.extend(document::commands());
    all.extend(sketch::commands());
    all.extend(sketch_reference::commands());
    all.extend(external_reference::commands());
    all.extend(sketch_tools::commands());
    all.extend(sketch_view::commands());
    all.extend(export::commands());
    all.extend(flat::commands());
    all.extend(print::commands());
    all.extend(assembly::commands());
    all.extend(standard::commands());
    all.extend(mate::commands());
    all.extend(assembly_report::commands());
    all.extend(pattern::commands());
    all.extend(drawing::commands());
    all.extend(drawing_view::commands());
    all.extend(drawing_annotation::commands());
    all.extend(drawing_dimension::commands());
    all.extend(drawing_table::commands());
    all.extend(query::commands());
    all
}

fn rejected(message: impl Into<String>) -> CommandError {
    CommandError::Rejected(message.into())
}

fn no_part(id: &DocId) -> CommandError {
    CommandError::NotFound {
        what: "part",
        id: id.to_string(),
    }
}

fn no_feature(id: &FeatureId) -> CommandError {
    CommandError::NotFound {
        what: "feature",
        id: id.to_string(),
    }
}

/// The part `id` of `snapshot`.
fn part<'a>(snapshot: &'a Snapshot, id: &DocId) -> Result<&'a Arc<Part>, CommandError> {
    snapshot.project.part(id).ok_or_else(|| no_part(id))
}

/// A copy of `snapshot` in which `edit` has changed part `id`. Everything else is shared.
fn edit_part<R>(
    snapshot: &Snapshot,
    id: &DocId,
    edit: impl FnOnce(&mut Part) -> Result<R, CommandError>,
) -> Result<(Snapshot, R), CommandError> {
    let mut next = snapshot.clone();
    let slot = next
        .project
        .documents
        .iter_mut()
        .find_map(|d| match d {
            Document::Part(part) if &part.id == id => Some(part),
            _ => None,
        })
        .ok_or_else(|| no_part(id))?;
    let result = edit(Arc::make_mut(slot))?;
    Ok((next, result))
}

/// The assembly `id` of `snapshot`.
fn assembly<'a>(snapshot: &'a Snapshot, id: &DocId) -> Result<&'a Arc<Assembly>, CommandError> {
    snapshot
        .project
        .assembly(id)
        .ok_or_else(|| CommandError::NotFound {
            what: "assembly",
            id: id.to_string(),
        })
}

/// A copy of `snapshot` in which `edit` has changed assembly `id`. Everything else is shared.
fn edit_assembly<R>(
    snapshot: &Snapshot,
    id: &DocId,
    edit: impl FnOnce(&mut Assembly) -> Result<R, CommandError>,
) -> Result<(Snapshot, R), CommandError> {
    assembly(snapshot, id)?;
    let mut next = snapshot.clone();
    let mut edit = Some(edit);
    let mut out = None;
    for document in &mut next.project.documents {
        if let Document::Assembly(a) = document
            && &a.id == id
            && let Some(edit) = edit.take()
        {
            let a = Arc::make_mut(a);
            out = Some(edit(a)?);
            a.follow_patterns();
        }
    }
    let out = out.ok_or_else(|| rejected(format!("there is no assembly `{id}`")))?;
    Ok((next, out))
}

/// The feature `id` of `part`, in the order or detached.
fn feature_mut<'a>(part: &'a mut Part, id: &FeatureId) -> Result<&'a mut Feature, CommandError> {
    part.features
        .iter_mut()
        .chain(part.detached.iter_mut())
        .find(|f| &f.id == id)
        .map(Arc::make_mut)
        .ok_or_else(|| no_feature(id))
}

fn non_empty(name: &str, what: &str) -> Result<String, CommandError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(rejected(format!("{what} must have 1 to 200 characters")));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use collet_doc::is_relative_link;

    #[test]
    fn a_link_is_relative_on_every_system() {
        for good in ["a.colletprt", "../parts/a.colletprt", "sub/a b.colletasm"] {
            assert!(is_relative_link(good), "{good}");
        }
        for bad in [
            "",
            "/a.colletprt",
            "C:/a.colletprt",
            "c:a",
            "a\\b",
            "\\\\server\\a",
        ] {
            assert!(!is_relative_link(bad), "{bad}");
        }
    }
}
