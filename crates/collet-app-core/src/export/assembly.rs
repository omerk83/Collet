//! `part.export` on an assembly: every visible component's bodies, where it sits.

use std::collections::HashMap;
use std::path::PathBuf;

use collet_commands::builtin::export::ExportedBody;
use collet_commands::{CommandError, Snapshot};
use collet_core::{ConfigId, DocId};
use collet_doc::Pose;
use collet_kernel_api::{Mesh, TessTol};

use super::{Visible, invalid_among, rejected, tessellate, visible_in, write_glb};
use crate::session::Session;
use crate::session::assembly::{ProblemKind, pruned_part};

/// The assembly's name and every body of every visible component, placed.
fn placed(
    session: &mut Session,
    assembly: &DocId,
    tolerance: &TessTol,
) -> Result<(String, Vec<(Visible, Mesh)>), CommandError> {
    let state = session
        .assembly_state(assembly)
        .map_err(|e| rejected(e.to_string()))?;
    if let Some(missing) = state
        .problems
        .iter()
        .find(|p| p.kind == ProblemKind::Missing)
    {
        return Err(rejected(missing.message.clone()));
    }
    let name = session
        .bus()
        .working()
        .project
        .assembly(assembly)
        .map_or_else(|| "assembly".to_owned(), |a| a.name.clone());
    type Key = (PathBuf, DocId, Option<ConfigId>);
    let mut built: HashMap<Key, Vec<(Visible, Mesh)>> = HashMap::new();
    let mut out = Vec::new();
    for instance in state.instances.iter().filter(|i| !i.hidden) {
        let key = (
            instance.file().to_owned(),
            instance.part.clone(),
            instance.configuration.clone(),
        );
        if !built.contains_key(&key) {
            let mut snapshot = Snapshot::new(pruned_part(&instance.project, &instance.part));
            if let Some(configuration) = &instance.configuration {
                snapshot
                    .active
                    .insert(instance.part.clone(), configuration.clone());
            }
            // Meshed at once: building the next part may release these bodies.
            let (part_id, _, bodies) = visible_in(session, &snapshot, Some(&instance.part))?;
            if let Some(bad) = invalid_among(session, &part_id, &bodies) {
                return Err(rejected(bad.sentence()));
            }
            let mut meshed = Vec::new();
            for body in bodies {
                let mesh = tessellate(session, &body, tolerance)?;
                meshed.push((body, mesh));
            }
            built.insert(key.clone(), meshed);
        }
        let path: Vec<&str> = instance.path.iter().map(|id| id.as_str()).collect();
        for (body, mesh) in built.get(&key).into_iter().flatten() {
            let copy = Visible {
                name: format!("{} {}", instance.name, body.name),
                kernel: body.kernel,
                feature: body.feature.clone(),
                key: format!("{}/{}", path.join("/"), body.key),
                material: body.material.clone(),
                colours: body.colours.clone(),
            };
            out.push((copy, moved(mesh, &instance.pose)));
        }
    }
    if out.is_empty() {
        return Err(rejected("the assembly has no visible body to export"));
    }
    Ok((name, out))
}

fn moved(mesh: &Mesh, pose: &Pose) -> Mesh {
    let mut out = mesh.clone();
    for p in &mut out.positions {
        *p = pose.point(*p);
    }
    for edge in &mut out.edges {
        for p in &mut edge.points {
            *p = pose.point(*p);
        }
    }
    out
}

pub(super) fn bodies(
    session: &mut Session,
    assembly: &DocId,
    tolerance: &TessTol,
) -> Result<(String, Vec<(String, Mesh)>), CommandError> {
    let (name, placed) = placed(session, assembly, tolerance)?;
    Ok((name, placed.into_iter().map(|(b, m)| (b.name, m)).collect()))
}

pub(super) fn glb(
    session: &mut Session,
    assembly: &DocId,
    tolerance: &TessTol,
) -> Result<(Vec<u8>, Vec<ExportedBody>), CommandError> {
    let (name, placed) = placed(session, assembly, tolerance)?;
    write_glb(&name, &placed)
}
