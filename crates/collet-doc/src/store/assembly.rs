//! Loading and saving an assembly's folder (ADR-0048).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collet_core::{ComponentId, DocId, MateId, PatternId, SheetId, ViewId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{FORMAT, FileKind, LoadError, SaveError, Step, invalid, read_with, text_of};
use crate::assembly::{Assembly, Component, ExplodeStep, Mate, Pattern};
use crate::files::Files;
use crate::model::{DocEntry, Object};

/// `<assembly>/assembly.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct AssemblyFile {
    format: u32,
    #[schemars(with = "String")]
    id: DocId,
    name: String,
    /// Component ids in tree order.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    components: Vec<ComponentId>,
    /// Mate ids in solve order.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    mates: Vec<MateId>,
    /// Pattern ids in tree order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    patterns: Vec<PatternId>,
    /// The exploded view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    explode: Vec<ExplodeStep>,
    #[serde(flatten)]
    extra: Object,
}

/// `<assembly>/components/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct ComponentFile {
    format: u32,
    #[serde(flatten)]
    component: Component,
}

/// `<assembly>/mates/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct MateFile {
    format: u32,
    #[serde(flatten)]
    mate: Mate,
}

/// `<assembly>/patterns/<id>.json`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct PatternFile {
    format: u32,
    #[serde(flatten)]
    pattern: Pattern,
}

/// Reads the item files of `folder` in the order `listed`. A file that is not listed (a merge
/// made with plain git) goes to the end with a warning; a listed one without a file is an
/// error.
#[allow(clippy::too_many_arguments)]
pub(super) fn load_items<I, T>(
    steps: &[Step],
    files: &dyn Files,
    kind: FileKind,
    folder: &str,
    listing: &str,
    listed: &[I],
    parse: fn(&str) -> Option<I>,
    read: impl Fn(T) -> (I, Arc<T::Item>),
    warnings: &mut Vec<String>,
) -> Result<Vec<Arc<T::Item>>, LoadError>
where
    I: Ord + Clone + std::fmt::Display,
    T: serde::de::DeserializeOwned + Wrapped,
{
    let names = files.list(folder).map_err(|source| LoadError::Io {
        path: folder.to_owned(),
        source,
    })?;
    let mut present: BTreeMap<I, String> = BTreeMap::new();
    for name in names {
        let path = format!("{folder}/{name}");
        match name.strip_suffix(".json").and_then(parse) {
            Some(id) => {
                present.insert(id, path);
            }
            None => warnings.push(format!(
                "`{path}` is not part of the document and was ignored"
            )),
        }
    }
    let mut ordered = Vec::with_capacity(present.len());
    for id in listed {
        let Some(path) = present.remove(id) else {
            return Err(invalid(
                listing,
                format!("`{id}` is listed twice or has no file in `{folder}`"),
            ));
        };
        ordered.push((id.clone(), path));
    }
    for (id, path) in present {
        warnings.push(format!(
            "`{path}` is not listed in `{listing}`; it was added at the end"
        ));
        ordered.push((id, path));
    }
    let mut items = Vec::with_capacity(ordered.len());
    for (id, path) in ordered {
        let file: T = read_with(steps, files, kind, &path, warnings)?;
        let (inside, item) = read(file);
        if inside != id {
            return Err(invalid(
                &path,
                format!("the id inside is `{inside}`, which does not match the file name"),
            ));
        }
        items.push(item);
    }
    Ok(items)
}

/// A file type that holds one item.
pub(super) trait Wrapped {
    type Item;
}

impl Wrapped for ComponentFile {
    type Item = Component;
}

impl Wrapped for MateFile {
    type Item = Mate;
}

impl Wrapped for PatternFile {
    type Item = Pattern;
}

pub(super) fn load(
    steps: &[Step],
    files: &dyn Files,
    entry: DocEntry,
    warnings: &mut Vec<String>,
) -> Result<Assembly, LoadError> {
    let path = format!("{}/assembly.json", entry.path);
    let file: AssemblyFile = read_with(steps, files, FileKind::Assembly, &path, warnings)?;
    if file.id != entry.id {
        return Err(invalid(
            &path,
            format!(
                "the id is `{}`, but project.json lists this folder as `{}`",
                file.id, entry.id
            ),
        ));
    }
    let components = load_items::<ComponentId, ComponentFile>(
        steps,
        files,
        FileKind::Component,
        &format!("{}/components", entry.path),
        &path,
        &file.components,
        |s| ComponentId::parse(s).ok(),
        |f| (f.component.id.clone(), Arc::new(f.component)),
        warnings,
    )?;
    let mates = load_items::<MateId, MateFile>(
        steps,
        files,
        FileKind::Mate,
        &format!("{}/mates", entry.path),
        &path,
        &file.mates,
        |s| MateId::parse(s).ok(),
        |f| (f.mate.id.clone(), Arc::new(f.mate)),
        warnings,
    )?;
    // An assembly without patterns has no folder for them.
    let patterns = load_items::<PatternId, PatternFile>(
        steps,
        files,
        FileKind::Pattern,
        &format!("{}/patterns", entry.path),
        &path,
        &file.patterns,
        |s| PatternId::parse(s).ok(),
        |f| (f.pattern.id.clone(), Arc::new(f.pattern)),
        warnings,
    )?;
    Ok(Assembly {
        id: file.id,
        name: file.name,
        path: entry.path,
        components,
        mates,
        patterns,
        explode: file.explode,
        extra: file.extra,
        manifest_extra: entry.extra,
    })
}

/// The folders whose item files a save keeps in step: `(folder, the file names to keep)`.
pub(super) type Folders = Vec<(String, BTreeSet<String>)>;

/// Adds the files of `assembly` to `texts`.
pub(super) fn save(
    assembly: &Assembly,
    texts: &mut BTreeMap<String, String>,
    folders: &mut Folders,
) -> Result<(), SaveError> {
    let twice = |what: &str, id: &dyn std::fmt::Display| {
        SaveError::Invalid(format!(
            "{what} `{id}` appears twice in assembly `{}`",
            assembly.name
        ))
    };
    let folder = format!("{}/components", assembly.path);
    let mut names = BTreeSet::new();
    for component in &assembly.components {
        let name = format!("{}.json", component.id);
        let file = ComponentFile {
            format: FORMAT,
            component: Component::clone(component),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("component", &component.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/mates", assembly.path);
    let mut names = BTreeSet::new();
    for mate in &assembly.mates {
        let name = format!("{}.json", mate.id);
        let file = MateFile {
            format: FORMAT,
            mate: Mate::clone(mate),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("mate", &mate.id));
        }
    }
    folders.push((folder, names));
    let folder = format!("{}/patterns", assembly.path);
    let mut names = BTreeSet::new();
    for pattern in &assembly.patterns {
        let name = format!("{}.json", pattern.id);
        let file = PatternFile {
            format: FORMAT,
            pattern: Pattern::clone(pattern),
        };
        texts.insert(format!("{folder}/{name}"), text_of(&file)?);
        if !names.insert(name) {
            return Err(twice("pattern", &pattern.id));
        }
    }
    folders.push((folder, names));
    let file = AssemblyFile {
        format: FORMAT,
        id: assembly.id.clone(),
        name: assembly.name.clone(),
        components: assembly.components.iter().map(|c| c.id.clone()).collect(),
        mates: assembly.mates.iter().map(|m| m.id.clone()).collect(),
        patterns: assembly.patterns.iter().map(|p| p.id.clone()).collect(),
        explode: assembly.explode.clone(),
        extra: assembly.extra.clone(),
    };
    texts.insert(format!("{}/assembly.json", assembly.path), text_of(&file)?);
    Ok(())
}

/// Whether `name` is an item file of an assembly or drawing folder (so a save may remove it).
pub(super) fn is_item_file(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|s| {
        ComponentId::parse(s).is_ok()
            || MateId::parse(s).is_ok()
            || PatternId::parse(s).is_ok()
            || SheetId::parse(s).is_ok()
            || ViewId::parse(s).is_ok()
    })
}
