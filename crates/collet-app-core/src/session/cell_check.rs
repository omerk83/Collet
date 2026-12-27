//! A value for a configuration that cannot be built is refused, as SolidWorks refuses it, not
//! found when the configuration is activated (#330). Building needs the kernel, so this is the
//! session's job and not the command's.

use std::collections::BTreeSet;

use collet_commands::Snapshot;
use collet_core::{ConfigId, DocId, FeatureId};
use collet_rebuild::Status;
use serde_json::Value;

use super::Session;

impl Session {
    /// What running mutation `command` would break in a configuration it changes: the first
    /// feature that builds there now and would not. `None` also for a command that would be
    /// refused anyway.
    pub fn configuration_problem(&mut self, command: &str, params: Value) -> Option<String> {
        let after = self.preview_command(command, params)?;
        let before = self.bus.committed().clone();
        let mut changed = Vec::new();
        for part in after.project.parts() {
            let old = before.project.part(&part.id);
            for configuration in &part.configurations {
                if old.and_then(|o| o.configuration(&configuration.id)) != Some(configuration) {
                    changed.push((
                        part.id.clone(),
                        configuration.id.clone(),
                        configuration.name.clone(),
                    ));
                }
            }
        }
        for (part, id, name) in changed {
            let was: BTreeSet<FeatureId> = self
                .failures(&before, &part, &id)
                .into_iter()
                .map(|(feature, _)| feature)
                .collect();
            let new = self
                .failures(&after, &part, &id)
                .into_iter()
                .find(|(feature, _)| !was.contains(feature));
            if let Some((feature, message)) = new {
                let feature = after
                    .project
                    .part(&part)
                    .and_then(|p| p.feature(&feature))
                    .map_or_else(|| feature.to_string(), |f| f.name.clone());
                return Some(format!("In configuration {name}, {feature}: {message}"));
            }
        }
        None
    }

    /// The features of `part` that fail when `configuration` is the active one.
    fn failures(
        &mut self,
        document: &Snapshot,
        part: &DocId,
        configuration: &ConfigId,
    ) -> Vec<(FeatureId, String)> {
        let mut document = document.clone();
        let exists = document
            .project
            .part(part)
            .is_some_and(|p| p.configuration(configuration).is_some());
        if exists {
            document.active.insert(part.clone(), configuration.clone());
        } else {
            document.active.remove(part);
        }
        self.modeler
            .rebuild(&document)
            .into_iter()
            .filter(|state| &state.part == part)
            .flat_map(|state| state.features)
            .filter_map(|feature| match feature.status {
                Status::Error(message) => Some((feature.id, message)),
                _ => None,
            })
            .collect()
    }
}
