//! An assembly as a STEP file that keeps its tree: each part written once and placed where its
//! copies sit, sub-assemblies as assemblies. Hidden and suppressed components are left out, as
//! hidden bodies are from a part's export.

use std::collections::HashMap;
use std::path::PathBuf;

use collet_commands::{BusError, CommandError, Snapshot};
use collet_core::{ComponentId, ConfigId, DocId};
use collet_doc::Pose;
use collet_kernel_api::{ExportContent, ExportDefinition, ExportInstance};

use super::assembly::{AssemblyState, ProblemKind, pruned_part};
use super::solve::transform_of;
use super::{Session, SessionError};

fn rejected(message: impl Into<String>) -> SessionError {
    SessionError::Bus(BusError::Command(CommandError::Rejected(message.into())))
}

type PartKey = (PathBuf, DocId, Option<ConfigId>);

/// A component directly under one node of the tree: a part copy or a sub-assembly.
enum Child {
    Part(usize),
    Sub(usize),
}

struct Writer<'a> {
    state: &'a AssemblyState,
    children: HashMap<Vec<ComponentId>, Vec<Child>>,
    definitions: Vec<ExportDefinition>,
    /// Which product each built part is, by `state.instances[i]`.
    parts: Vec<Option<usize>>,
}

impl Writer<'_> {
    /// Lists the products below `path` and returns what the assembly at it holds. Equal
    /// sub-assemblies (same document, same placements) are one product.
    fn holds(&mut self, path: &[ComponentId], pose: &Pose) -> Vec<ExportInstance> {
        let children = self.children.remove(path).unwrap_or_default();
        let mut out = Vec::new();
        for child in children {
            match child {
                Child::Part(i) => {
                    let instance = &self.state.instances[i];
                    let Some(definition) = self.parts[i] else {
                        continue;
                    };
                    out.push(ExportInstance {
                        name: instance.name.clone(),
                        definition,
                        placement: transform_of(&pose.relative(&instance.pose)),
                    });
                }
                Child::Sub(i) => {
                    let sub = &self.state.subassemblies[i];
                    let held = self.holds(&sub.path, &sub.pose);
                    if held.is_empty() {
                        continue;
                    }
                    let product = ExportDefinition {
                        name: sub.assembly.clone(),
                        content: ExportContent::Assembly(held),
                    };
                    let definition = self
                        .definitions
                        .iter()
                        .position(|d| *d == product)
                        .unwrap_or_else(|| {
                            self.definitions.push(product);
                            self.definitions.len() - 1
                        });
                    out.push(ExportInstance {
                        name: sub.name.clone(),
                        definition,
                        placement: transform_of(&pose.relative(&sub.pose)),
                    });
                }
            }
        }
        out
    }
}

impl Session {
    /// `assembly` of the working copy as STEP bytes. Refused if a component is missing or a
    /// part does not build, rather than writing an assembly with a hole in it.
    pub fn assembly_step(&mut self, assembly: &DocId) -> Result<Vec<u8>, SessionError> {
        let state = self.assembly_state(assembly)?;
        if let Some(missing) = state
            .problems
            .iter()
            .find(|p| p.kind == ProblemKind::Missing)
        {
            return Err(rejected(missing.message.clone()));
        }
        let name = self
            .bus
            .working()
            .project
            .assembly(assembly)
            .map(|a| a.name.clone())
            .unwrap_or_default();

        let mut writer = Writer {
            state: &state,
            children: HashMap::new(),
            definitions: Vec::new(),
            parts: vec![None; state.instances.len()],
        };
        let parent = |path: &[ComponentId]| path[..path.len() - 1].to_vec();
        for (i, sub) in state.subassemblies.iter().enumerate() {
            if !sub.hidden {
                let at = writer.children.entry(parent(&sub.path)).or_default();
                at.push(Child::Sub(i));
            }
        }
        // The states keep the kernel bodies alive until the file is written.
        let mut states = Vec::new();
        let mut built: HashMap<PartKey, Option<usize>> = HashMap::new();
        for (i, instance) in state.instances.iter().enumerate() {
            if instance.hidden {
                continue;
            }
            let at = writer.children.entry(parent(&instance.path)).or_default();
            at.push(Child::Part(i));
            let key = (
                instance.file().to_owned(),
                instance.part.clone(),
                instance.configuration.clone(),
            );
            if let Some(known) = built.get(&key) {
                writer.parts[i] = *known;
                continue;
            }
            let mut snapshot = Snapshot::new(pruned_part(&instance.project, &instance.part));
            if let Some(configuration) = &instance.configuration {
                snapshot
                    .active
                    .insert(instance.part.clone(), configuration.clone());
            }
            let (part_state, bodies) = self
                .modeler
                .step_bodies(&snapshot, &instance.part)
                .map_err(rejected)?;
            states.push(part_state);
            let definition = (!bodies.is_empty()).then(|| {
                let part = instance.project.part(&instance.part);
                let mut name = part.map(|p| p.name.clone()).unwrap_or_default();
                let configuration = part
                    .zip(instance.configuration.as_ref())
                    .and_then(|(part, id)| part.configurations.iter().find(|c| &c.id == id));
                if let Some(configuration) = configuration {
                    name = format!("{name} ({})", configuration.name);
                }
                writer.definitions.push(ExportDefinition {
                    name,
                    content: ExportContent::Part(bodies),
                });
                writer.definitions.len() - 1
            });
            built.insert(key, definition);
            writer.parts[i] = definition;
        }
        let held = writer.holds(&[], &Pose::default());
        if held.is_empty() {
            return Err(rejected("the assembly has no visible bodies to export"));
        }
        writer.definitions.push(ExportDefinition {
            name,
            content: ExportContent::Assembly(held),
        });
        self.modeler
            .write_assembly_step(&writer.definitions)
            .map_err(rejected)
    }
}
