//! What a check reads from the linked files: the tree of components and the part copies.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use collet_commands::{BusError, CommandError, Snapshot};
use collet_core::{ComponentId, ConfigId, DocId};
use collet_doc::{Assembly, Pose, Project};

use super::super::Session;
use super::super::assembly::{Instance, Loader, Source, pruned_part};
use super::{CheckedCopy, rejected};
use crate::modeling::{Kept, Modeler};

/// Which geometry a copy has: equal keys are built once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::session) struct Key {
    pub(in crate::session) file: PathBuf,
    pub(in crate::session) part: DocId,
    pub(in crate::session) configuration: Option<ConfigId>,
}

/// A part copy that is there and not suppressed.
pub(super) struct Leaf {
    pub(super) key: Key,
    pub(super) project: Arc<Project>,
    pub(super) copy: CheckedCopy,
    pub(super) pose: Pose,
    pub(super) hidden: bool,
}

/// The assembly that was asked about, its copies and what could not be read.
pub(in crate::session) struct Copies {
    pub(super) leaves: Vec<Leaf>,
    pub(super) skipped: Vec<String>,
}

/// A part, built: its snapshot and states. Kept for the next check.
pub(in crate::session) fn build(modeler: &mut Modeler, project: &Project, key: &Key) -> Kept {
    let mut snapshot = Snapshot::new(pruned_part(project, &key.part));
    if let Some(configuration) = &key.configuration {
        snapshot
            .active
            .insert(key.part.clone(), configuration.clone());
    }
    modeler.build_kept(snapshot)
}

pub(in crate::session) fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("the check was stopped".to_owned())
    } else {
        Ok(())
    }
}

/// One component of the tree a bill of materials is made from.
pub(super) struct Node {
    pub(super) id: ComponentId,
    /// The component's name without its `<n>`.
    pub(super) base: String,
    pub(super) key: Key,
    pub(super) project: Arc<Project>,
    /// The components of a sub-assembly; `None` for a part.
    pub(super) children: Option<Vec<Node>>,
}

/// The components as a tree, the name of every component path, and what could not be read.
pub(super) type Tree = (Vec<Node>, BTreeMap<Vec<ComponentId>, String>, Vec<String>);

fn base_name(name: &str) -> String {
    match name.strip_suffix('>').and_then(|n| n.rsplit_once('<')) {
        Some((base, number)) if number.parse::<u32>().is_ok() => base.to_owned(),
        _ => name.to_owned(),
    }
}

fn nodes(
    loader: &mut Loader,
    source: &Source,
    assembly: &Assembly,
    chain: &mut BTreeSet<(PathBuf, DocId)>,
    names: &mut BTreeMap<Vec<ComponentId>, String>,
    path: &[ComponentId],
    skipped: &mut Vec<String>,
) -> Vec<Node> {
    let mut out = Vec::new();
    for component in &assembly.components {
        if component.suppressed {
            continue;
        }
        let mut here = path.to_vec();
        here.push(component.id.clone());
        names.insert(here.clone(), component.name.clone());
        let inner = match loader.source(source, component) {
            Ok(inner) => inner,
            Err(why) => {
                skipped.push(format!("`{}` is missing: {why}", component.name));
                continue;
            }
        };
        let document = component.source.document.clone();
        let children = match inner.project.assembly(&document) {
            Some(sub) => {
                let mark = (inner.key.clone(), document.clone());
                if !chain.insert(mark.clone()) {
                    skipped.push(format!("`{}` contains itself", component.name));
                    continue;
                }
                let below = nodes(loader, &inner, sub, chain, names, &here, skipped);
                chain.remove(&mark);
                Some(below)
            }
            None => None,
        };
        out.push(Node {
            id: component.id.clone(),
            base: base_name(&component.name),
            key: Key {
                file: inner.key.clone(),
                part: document,
                configuration: component.configuration.clone(),
            },
            project: Arc::clone(&inner.project),
            children,
        });
    }
    out
}

impl Session {
    /// The assembly `wanted`, or the project's own.
    pub(super) fn checked_assembly(&self, wanted: Option<DocId>) -> Result<DocId, BusError> {
        let project = &self.bus.working().project;
        let found = match wanted {
            Some(id) => project.assembly(&id).map(|_| id),
            None => self.assembly_document().or_else(|| {
                let mut all = project.assemblies();
                match (all.next(), all.next()) {
                    (Some(only), None) => Some(only.id.clone()),
                    _ => None,
                }
            }),
        };
        found.ok_or_else(|| {
            BusError::Command(CommandError::Rejected(
                "name the `assembly`; there is none, or more than one".to_owned(),
            ))
        })
    }

    /// The components of assembly `id` as a tree, with the names of every component path.
    pub(super) fn component_tree(&self, id: &DocId) -> Result<Tree, BusError> {
        self.component_tree_in(&self.source_of(self.bus.working()), id)
    }

    /// The name of every component path of an assembly of `own`; empty if it cannot be read.
    pub(in crate::session) fn component_names_in(
        &self,
        own: &Source,
        id: &DocId,
    ) -> BTreeMap<Vec<ComponentId>, String> {
        self.component_tree_in(own, id)
            .map_or_else(|_| BTreeMap::new(), |(_, names, _)| names)
    }

    /// [`Session::component_tree`] of an assembly of `own`: the working copy or a linked file.
    pub(super) fn component_tree_in(&self, own: &Source, id: &DocId) -> Result<Tree, BusError> {
        let Some(assembly) = own.project.assembly(id) else {
            return Err(rejected(format!("there is no assembly `{id}`")));
        };
        let mut loader = self.loader_for(own);
        let mut chain = BTreeSet::from([(own.key.clone(), id.clone())]);
        let mut names = BTreeMap::new();
        let mut skipped = Vec::new();
        let tree = nodes(
            &mut loader,
            own,
            assembly,
            &mut chain,
            &mut names,
            &[],
            &mut skipped,
        );
        Ok((tree, names, skipped))
    }

    /// Every part copy of assembly `id`, where it stands.
    pub(super) fn part_copies(&self, id: &DocId) -> Result<Copies, BusError> {
        self.part_copies_in(&self.source_of(self.bus.working()), id)
    }

    /// [`Session::part_copies`] of an assembly of `own`: the working copy or a linked file.
    pub(in crate::session) fn part_copies_in(
        &self,
        own: &Source,
        id: &DocId,
    ) -> Result<Copies, BusError> {
        let (_, names, _) = self.component_tree_in(own, id)?;
        let state = self
            .assembly_state_in(own, id)
            .map_err(|e| rejected(e.to_string()))?;
        let leaves = state
            .instances
            .iter()
            .map(|i: &Instance| {
                let name = (1..=i.path.len())
                    .filter_map(|n| names.get(&i.path[..n]).map(String::as_str))
                    .collect::<Vec<_>>()
                    .join("/");
                Leaf {
                    key: Key {
                        file: i.file().to_owned(),
                        part: i.part.clone(),
                        configuration: i.configuration.clone(),
                    },
                    project: Arc::clone(&i.project),
                    copy: CheckedCopy {
                        component: i.path.clone(),
                        name,
                    },
                    pose: i.pose,
                    hidden: i.hidden,
                }
            })
            .collect();
        let skipped = state
            .problems
            .iter()
            .filter(|p| p.kind == super::super::assembly::ProblemKind::Missing)
            .map(|p| p.message.clone())
            .collect();
        Ok(Copies { leaves, skipped })
    }
}
