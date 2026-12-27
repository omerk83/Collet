//! Commands on parts.

use std::sync::Arc;

use collet_core::{DocId, ParamId, PropId};
use collet_doc::{DatumLook, Document, Material, Parameter, Part, Property, check_path};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::body::colour;
use super::property::checked_kind;
use super::{edit_part, non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "part.create",
            "New part",
            "Adds an empty part to the project and returns its id. `path` is the part's folder \
             inside the project; leave it out to derive it from the name.",
            create,
        ),
        Command::mutation(
            "part.rename",
            "Rename part",
            "Changes a part's name.",
            rename,
        ),
        Command::mutation(
            "part.delete",
            "Delete part",
            "Removes a part from the project. Undo brings it back unchanged. Refused when it \
             is the project's only part.",
            delete,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// The part's name.
    name: String,
    /// Folder inside the project, such as `parts/bracket`.
    #[serde(default)]
    path: Option<String>,
    /// Settings to start from, as `part.template` gives them.
    #[serde(default)]
    template: Option<Template>,
}

/// What a new part can start with. Other keys (a whole part file has some) are ignored.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
struct Template {
    parameters: Vec<TemplateParameter>,
    material: Option<Material>,
    color: Option<String>,
    properties: Vec<TemplateProperty>,
    datums: std::collections::BTreeMap<String, DatumLook>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct TemplateParameter {
    name: String,
    expr: String,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct TemplateProperty {
    name: String,
    value: String,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

/// Gives the new `part` what `template` says, with ids of its own.
fn start_from(part: &mut Part, template: Template, ctx: &mut Ctx<'_>) -> Result<(), CommandError> {
    let id_error = |e: collet_core::IdError| rejected(e.to_string());
    for p in template.parameters {
        if !collet_core::expr::is_valid_name(&p.name) || collet_core::expr::is_reserved(&p.name) {
            return Err(rejected(format!("`{}` is not a parameter name", p.name)));
        }
        let mut parameter = Parameter::new(p.name, p.expr);
        parameter.id = ParamId::mint_from(ctx.ids).map_err(id_error)?;
        parameter.note = p.note;
        part.parameters.push(parameter);
    }
    if let Some(material) = template.material {
        if !(material.density.is_finite() && material.density > 0.0) {
            return Err(rejected("the density must be more than zero"));
        }
        if let Some(color) = &material.color {
            colour(color)?;
        }
        part.material = Some(material);
    }
    part.color = template.color.as_deref().map(colour).transpose()?;
    for p in template.properties {
        let kind = checked_kind(p.kind.as_deref(), &p.value)?;
        part.properties.push(Property {
            id: PropId::mint_from(ctx.ids).map_err(id_error)?.to_string(),
            name: non_empty(&p.name, "a property name")?,
            value: p.value,
            kind,
            extra: Default::default(),
        });
    }
    part.datums = template.datums;
    Ok(())
}

#[derive(Debug, Serialize, JsonSchema)]
struct Created {
    /// The new part's id.
    #[schemars(with = "String")]
    id: DocId,
    /// The part's folder.
    path: String,
}

/// `Motor Mount (v2)` gives `motor-mount-v2`.
pub(super) fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "part".to_owned()
    } else {
        slug.to_owned()
    }
}

fn create(
    snapshot: &Snapshot,
    params: Create,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Created), CommandError> {
    let name = non_empty(&params.name, "a part name")?;
    let taken = |path: &str| {
        snapshot
            .project
            .documents
            .iter()
            .any(|d| d.path().eq_ignore_ascii_case(path))
    };
    let path = match params.path {
        Some(path) => {
            check_path(&path).map_err(rejected)?;
            if taken(&path) {
                return Err(rejected(format!("the folder `{path}` is already used")));
            }
            path
        }
        None => {
            let base = format!("parts/{}", slug(&name));
            let mut path = base.clone();
            let mut n = 2;
            while taken(&path) {
                path = format!("{base}-{n}");
                n += 1;
            }
            check_path(&path).map_err(rejected)?;
            path
        }
    };
    let id = DocId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    if snapshot.project.documents.iter().any(|d| d.id() == &id) {
        return Err(rejected(format!("id `{id}` is already used")));
    }
    let mut part = Part::new(name, path.clone());
    part.id = id.clone();
    if let Some(template) = params.template {
        start_from(&mut part, template, ctx)?;
    }
    let mut next = snapshot.clone();
    next.project.documents.push(Document::Part(Arc::new(part)));
    Ok((next, Created { id, path }))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The new name.
    name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let name = non_empty(&params.name, "a part name")?;
    edit_part(snapshot, &params.part, |part| {
        part.name = name;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The part to remove.
    #[schemars(with = "String")]
    part: DocId,
}

fn delete(
    snapshot: &Snapshot,
    params: Delete,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if snapshot.project.part(&params.part).is_none() {
        return Err(rejected(format!("there is no part `{}`", params.part)));
    }
    if snapshot.project.parts().count() == 1 {
        return Err(rejected(
            "this is the project's only part; create another part before deleting it",
        ));
    }
    let mut next = snapshot.clone();
    next.project
        .documents
        .retain(|document| document.id() != &params.part);
    next.rollback.remove(&params.part);
    next.active.remove(&params.part);
    Ok((next, Done {}))
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slugs() {
        assert_eq!(slug("Motor Mount (v2)"), "motor-mount-v2");
        assert_eq!(slug("  --  "), "part");
        assert_eq!(slug("Ünïcode"), "n-code");
    }
}
