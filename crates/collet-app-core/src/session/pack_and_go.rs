//! Pack and Go: the saved assembly and everything it links, copied into one folder with the
//! links between the copies (task 18-3).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use collet_commands::builtin::{COMPONENT_LINK, PackAndGo, Packed};
use collet_commands::{Actor, CommandError};
use serde_json::{Value, json};

use super::Session;
use super::assembly::{Loader, relative, tidy};
use super::save::copy_folder;

fn rejected(message: impl Into<String>) -> CommandError {
    CommandError::Rejected(message.into())
}

/// One file or project folder to copy.
struct Item {
    from: PathBuf,
    /// Its name in the target folder.
    name: String,
    /// `(assembly, component, linked item)` for every link it holds.
    links: Vec<(String, String, PathBuf)>,
    /// `(drawing, the file it names, linked item)` for every model a drawing links.
    models: Vec<(String, String, PathBuf)>,
}

/// Every file that `root` leads to, each after those it links.
fn collect(root: &Path) -> Result<Vec<Item>, CommandError> {
    fn visit(
        loader: &mut Loader,
        path: &Path,
        seen: &mut BTreeSet<PathBuf>,
        out: &mut Vec<Item>,
    ) -> Result<(), CommandError> {
        let source = loader.open(path).map_err(rejected)?;
        if !seen.insert(source.key.clone()) {
            return Ok(());
        }
        let mut links = Vec::new();
        for assembly in source.project.assemblies() {
            for component in &assembly.components {
                let Some(file) = &component.source.file else {
                    continue;
                };
                let target = tidy(&source.dir.join(file));
                if !target.exists() {
                    return Err(rejected(format!(
                        "`{}` of `{}` is missing: `{}` is not there",
                        component.name,
                        assembly.name,
                        target.display()
                    )));
                }
                visit(loader, &target, seen, out)?;
                links.push((assembly.id.to_string(), component.id.to_string(), target));
            }
        }
        let mut models = Vec::new();
        for drawing in source.project.drawings() {
            let sources = drawing
                .model
                .iter()
                .chain(drawing.views.iter().map(|v| &v.source));
            for file in sources.filter_map(|s| s.file.as_ref()) {
                let target = tidy(&source.dir.join(file));
                if !target.exists() {
                    return Err(rejected(format!(
                        "the model of `{}` is missing: `{}` is not there",
                        drawing.name,
                        target.display()
                    )));
                }
                visit(loader, &target, seen, out)?;
                models.push((drawing.id.to_string(), file.clone(), target));
            }
        }
        out.push(Item {
            from: source.key.clone(),
            name: String::new(),
            links,
            models,
        });
        Ok(())
    }
    let mut out = Vec::new();
    visit(&mut Loader::default(), root, &mut BTreeSet::new(), &mut out)?;
    Ok(out)
}

/// Gives every item a name of its own. The last item, the assembly asked about, is named
/// first and so keeps its name.
fn name_items(items: &mut [Item]) {
    let mut taken = BTreeSet::new();
    for item in items.iter_mut().rev() {
        let original = item.from.file_name().map_or_else(
            || "project".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let (stem, extension) = match original.rsplit_once('.') {
            Some((stem, extension)) if item.from.is_file() => (stem, format!(".{extension}")),
            _ => (original.as_str(), String::new()),
        };
        let mut name = original.clone();
        let mut n = 2;
        // Names that differ only in case are one file on Windows.
        while !taken.insert(name.to_lowercase()) {
            name = format!("{stem}-{n}{extension}");
            n += 1;
        }
        item.name = name;
    }
}

/// Copies the items into `folder` and points their links at each other.
fn fill(folder: &Path, items: &[Item]) -> Result<(), CommandError> {
    let io = |what: &Path, e: std::io::Error| rejected(format!("`{}`: {e}", what.display()));
    std::fs::create_dir_all(folder).map_err(|e| io(folder, e))?;
    let names: BTreeMap<&Path, &str> = items
        .iter()
        .map(|i| (i.from.as_path(), i.name.as_str()))
        .collect();
    for item in items {
        let to = folder.join(&item.name);
        let is_folder = item.from.is_dir();
        if is_folder {
            copy_folder(&item.from, &to, true, None).map_err(|e| rejected(e.to_string()))?;
        } else {
            std::fs::copy(&item.from, &to).map_err(|e| io(&to, e))?;
        }
        if item.links.is_empty() && item.models.is_empty() {
            continue;
        }
        // Links are relative to the folder of a file, and to a project folder itself.
        let dir = if is_folder { &to } else { folder };
        let mut per_assembly: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for (assembly, component, target) in &item.links {
            let name = names
                .get(target.as_path())
                .ok_or_else(|| rejected("a linked file was not copied"))?;
            let file = relative(dir, &folder.join(name))
                .ok_or_else(|| rejected("the copies cannot be linked"))?;
            per_assembly
                .entry(assembly)
                .or_default()
                .push(json!({"component": component, "file": file}));
        }
        // Dependencies come first, so saving records what the copies look like now.
        let mut session = Session::open(&to).map_err(|e| rejected(e.to_string()))?;
        for (assembly, links) in per_assembly {
            session
                .run(
                    Actor::User,
                    COMPONENT_LINK,
                    json!({"assembly": assembly, "links": links}),
                )
                .map_err(|e| rejected(e.to_string()))?;
        }
        for (drawing, old, target) in &item.models {
            let name = names
                .get(target.as_path())
                .ok_or_else(|| rejected("a linked file was not copied"))?;
            let file = relative(dir, &folder.join(name))
                .ok_or_else(|| rejected("the copies cannot be linked"))?;
            session
                .run(
                    Actor::User,
                    collet_commands::builtin::drawing::LINK,
                    json!({"drawing": drawing, "files": [{"from": old, "to": file}]}),
                )
                .map_err(|e| rejected(e.to_string()))?;
        }
        session.save().map_err(|e| rejected(e.to_string()))?;
        session.close().map_err(|e| rejected(e.to_string()))?;
    }
    Ok(())
}

impl Session {
    pub(super) fn pack_and_go(&mut self, params: Value) -> Result<Value, CommandError> {
        let params: PackAndGo = serde_json::from_value(params)
            .map_err(|e| CommandError::InvalidParams(e.to_string()))?;
        if self.assembly_document().is_none() {
            return Err(rejected("Pack and Go is for an assembly"));
        }
        if self.is_dirty() {
            return Err(rejected("save the assembly first"));
        }
        let folder = tidy(
            &std::path::absolute(self.folder().join(&params.folder))
                .map_err(|e| rejected(e.to_string()))?,
        );
        let existed = folder.exists();
        if existed
            && std::fs::read_dir(&folder)
                .map_err(|e| rejected(format!("`{}`: {e}", folder.display())))?
                .next()
                .is_some()
        {
            return Err(rejected(format!("`{}` is not empty", folder.display())));
        }
        let root = std::path::absolute(self.path()).map_err(|e| rejected(e.to_string()))?;
        let mut items = collect(&tidy(&root))?;
        if items.iter().any(|i| folder.starts_with(&i.from)) {
            return Err(rejected(
                "choose a folder outside the projects being packed",
            ));
        }
        name_items(&mut items);
        if let Err(error) = fill(&folder, &items) {
            // The folder was empty or new, so all of it is ours.
            let _ = std::fs::remove_dir_all(&folder);
            if existed {
                let _ = std::fs::create_dir(&folder);
            }
            return Err(error);
        }
        let files = items.iter().rev().map(|i| i.name.clone()).collect();
        serde_json::to_value(Packed {
            folder: folder.display().to_string(),
            files,
        })
        .map_err(|e| rejected(e.to_string()))
    }
}
