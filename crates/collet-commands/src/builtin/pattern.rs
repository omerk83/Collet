//! Commands for patterns and mirrors of components (task 18-3).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collet_core::{ComponentId, DocId, PatternId};
use collet_doc::{Assembly, Center, Component, Object, Pattern, PatternCopy, PatternShape};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::assembly::{instance_name, remove_components};
use super::{edit_assembly, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "component.pattern",
            "Pattern or mirror components",
            "Copies components in a linear pattern, a circular pattern or across a mirror \
             plane. The copies follow the components they copy and cannot be moved on their \
             own. A mirrored copy is the same part turned over, not an opposite-hand part.",
            create,
        ),
        Command::mutation(
            "component.pattern_edit",
            "Edit component pattern",
            "Changes a pattern's shape or the places it skips. A copy that stays keeps its id \
             and its mates.",
            edit,
        ),
        Command::mutation(
            "component.pattern_delete",
            "Delete component pattern",
            "Removes a pattern, its copies and their mates. The components it copied stay.",
            delete,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The components to copy.
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// Where the copies go.
    shape: PatternShape,
    /// Places to leave empty.
    #[serde(default)]
    skipped: Vec<[u32; 2]>,
    /// For a mirror, the middle of each component's geometry in its own coordinates; the
    /// application fills it in.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, Center>")]
    centers: BTreeMap<ComponentId, Center>,
    /// The label; `LinearPattern1` and so on if left out.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Made {
    /// The pattern.
    #[schemars(with = "String")]
    id: PatternId,
    /// Its name.
    name: String,
    /// The copies it has, in tree order.
    #[schemars(with = "Vec<String>")]
    copies: Vec<ComponentId>,
}

/// The centres of seeds only, all finite.
fn checked(
    mut centers: BTreeMap<ComponentId, Center>,
    seeds: &[ComponentId],
) -> Result<BTreeMap<ComponentId, Center>, CommandError> {
    centers.retain(|id, _| seeds.contains(id));
    if centers.values().any(|c| !c.0.iter().all(|v| v.is_finite())) {
        return Err(rejected("a centre must hold finite numbers"));
    }
    Ok(centers)
}

fn default_name(assembly: &Assembly, shape: &PatternShape) -> String {
    let base = match shape {
        PatternShape::Linear { .. } => "LinearPattern",
        PatternShape::Circular { .. } => "CircularPattern",
        PatternShape::Mirror { .. } => "MirrorComponents",
    };
    let mut n = 1;
    loop {
        let name = format!("{base}{n}");
        if assembly.patterns.iter().all(|p| p.name != name) {
            return name;
        }
        n += 1;
    }
}

/// Makes the copies of `pattern` in `assembly` the ones it asks for, keeping those it has.
fn regenerate(
    assembly: &mut Assembly,
    pattern: &Pattern,
    ctx: &mut Ctx<'_>,
) -> Result<Vec<ComponentId>, CommandError> {
    let mut have: BTreeMap<(ComponentId, [u32; 2]), ComponentId> = assembly
        .components
        .iter()
        .filter_map(|c| {
            let copy = c.pattern.as_ref()?;
            (copy.pattern == pattern.id).then(|| ((copy.seed.clone(), copy.index), c.id.clone()))
        })
        .collect();
    let mut copies = Vec::new();
    for seed in &pattern.seeds {
        let Some(found) = assembly.component(seed) else {
            return Err(CommandError::NotFound {
                what: "component",
                id: seed.to_string(),
            });
        };
        let found = Component::clone(found);
        let base = found
            .name
            .rsplit_once('<')
            .map_or(found.name.as_str(), |(base, _)| base)
            .to_owned();
        for index in pattern.shape.indices() {
            if pattern.skipped.contains(&index) {
                continue;
            }
            if let Some(id) = have.remove(&(seed.clone(), index)) {
                copies.push(id);
                continue;
            }
            let id = ComponentId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
            if assembly.component(&id).is_some() {
                return Err(rejected(format!("id `{id}` is already used")));
            }
            let mut copy = found.clone();
            copy.id = id.clone();
            copy.name = instance_name(assembly, &base, None);
            copy.hidden = false;
            copy.suppressed = false;
            copy.extra = Object::new();
            copy.pattern = Some(PatternCopy {
                pattern: pattern.id.clone(),
                seed: seed.clone(),
                index,
            });
            assembly.components.push(Arc::new(copy));
            copies.push(id);
        }
    }
    // What is left over is no longer asked for.
    let gone: BTreeSet<ComponentId> = have.into_values().collect();
    assembly.components.retain(|c| !gone.contains(&c.id));
    assembly.mates.retain(|m| {
        !m.elements()
            .any(|side| side.component.first().is_some_and(|id| gone.contains(id)))
    });
    Ok(copies)
}

fn create(
    snapshot: &Snapshot,
    params: Create,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Made), CommandError> {
    params.shape.check().map_err(rejected)?;
    let id = PatternId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    edit_assembly(snapshot, &params.assembly, |a| {
        let mut seeds: Vec<ComponentId> = Vec::new();
        for seed in params.components {
            let Some(found) = a.component(&seed) else {
                return Err(CommandError::NotFound {
                    what: "component",
                    id: seed.to_string(),
                });
            };
            if found.pattern.is_some() {
                return Err(rejected(format!(
                    "`{}` is a pattern copy; pattern the component it copies",
                    found.name
                )));
            }
            if !seeds.contains(&seed) {
                seeds.push(seed);
            }
        }
        if seeds.is_empty() {
            return Err(rejected("name at least one component"));
        }
        if a.pattern(&id).is_some() {
            return Err(rejected(format!("id `{id}` is already used")));
        }
        let name = match params.name {
            Some(name) => super::non_empty(&name, "a pattern name")?,
            None => default_name(a, &params.shape),
        };
        let mut skipped = params.skipped;
        skipped.sort_unstable();
        skipped.dedup();
        let centers = checked(params.centers, &seeds)?;
        let pattern = Pattern {
            centers,
            id: id.clone(),
            name: name.clone(),
            shape: params.shape,
            seeds,
            skipped,
            extra: Object::new(),
        };
        let copies = regenerate(a, &pattern, ctx)?;
        a.patterns.push(Arc::new(pattern));
        Ok(Made { id, name, copies })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The pattern.
    #[schemars(with = "String")]
    pattern: PatternId,
    /// The new shape; unchanged if left out.
    #[serde(default)]
    shape: Option<PatternShape>,
    /// The places to leave empty; unchanged if left out.
    #[serde(default)]
    skipped: Option<Vec<[u32; 2]>>,
    /// The middles of a mirror's seeds, as in `component.pattern`; unchanged if left out.
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, Center>>")]
    centers: Option<BTreeMap<ComponentId, Center>>,
}

fn position(assembly: &Assembly, id: &PatternId) -> Result<usize, CommandError> {
    assembly
        .patterns
        .iter()
        .position(|p| &p.id == id)
        .ok_or_else(|| CommandError::NotFound {
            what: "pattern",
            id: id.to_string(),
        })
}

fn edit(
    snapshot: &Snapshot,
    params: Edit,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Made), CommandError> {
    edit_assembly(snapshot, &params.assembly, |a| {
        let at = position(a, &params.pattern)?;
        let mut pattern = Pattern::clone(&a.patterns[at]);
        if let Some(shape) = params.shape {
            shape.check().map_err(rejected)?;
            pattern.shape = shape;
        }
        if let Some(mut skipped) = params.skipped {
            skipped.sort_unstable();
            skipped.dedup();
            pattern.skipped = skipped;
        }
        if let Some(centers) = params.centers {
            pattern.centers = checked(centers, &pattern.seeds)?;
        }
        let copies = regenerate(a, &pattern, ctx)?;
        let made = Made {
            id: pattern.id.clone(),
            name: pattern.name.clone(),
            copies,
        };
        a.patterns[at] = Arc::new(pattern);
        Ok(made)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The pattern.
    #[schemars(with = "String")]
    pattern: PatternId,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Deleted {}

fn delete(
    snapshot: &Snapshot,
    params: Delete,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Deleted), CommandError> {
    edit_assembly(snapshot, &params.assembly, |a| {
        let at = position(a, &params.pattern)?;
        a.patterns.remove(at);
        let copies: Vec<ComponentId> = a
            .components
            .iter()
            .filter(|c| {
                c.pattern
                    .as_ref()
                    .is_some_and(|p| p.pattern == params.pattern)
            })
            .map(|c| c.id.clone())
            .collect();
        remove_components(a, &copies.iter().collect());
        Ok(Deleted {})
    })
}
