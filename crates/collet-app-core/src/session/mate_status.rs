//! `assembly.mate_status`: what the mate solver says about an assembly of the working copy,
//! with names a person or an agent can read.

use collet_commands::builtin::assembly_report::{
    ComponentState, MateState, MateStatusParams, MateStatusResult,
};
use collet_commands::{BusError, CommandError};
use collet_core::{ComponentId, DocId, MateId};
use collet_mate::BodyState;
use serde_json::Value;

use super::Session;
use super::solve::MateOutcome;

fn rejected(message: impl Into<String>) -> BusError {
    BusError::Command(CommandError::Rejected(message.into()))
}

impl Session {
    /// The status of the mates of the working copy's assembly. The document is not changed.
    pub(super) fn mate_status(&mut self, params: Value) -> Result<Value, BusError> {
        let params: MateStatusParams = if params.is_null() {
            MateStatusParams::default()
        } else {
            serde_json::from_value(params)
                .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))?
        };
        let id = self.named_assembly(params.assembly)?;
        let status = self
            .mate_report(&id)
            .ok_or_else(|| rejected(format!("there is no assembly `{id}`")))?;
        serde_json::to_value(status).map_err(|e| rejected(e.to_string()))
    }

    /// The assembly meant: the one named, else the project's only one.
    fn named_assembly(&self, wanted: Option<DocId>) -> Result<DocId, BusError> {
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
        found.ok_or_else(|| rejected("name the `assembly`; there is none, or more than one"))
    }

    /// What the mates of assembly `id` do; `None` if there is no such assembly.
    pub fn mate_report(&mut self, id: &DocId) -> Option<MateStatusResult> {
        let assembly = self.bus.working().project.assembly(id)?.clone();
        let solved = self.assembly_solve(id)?;
        let mate_name = |wanted: &MateId| {
            assembly
                .mates
                .iter()
                .find(|m| &m.id == wanted)
                .map_or_else(|| wanted.to_string(), |m| m.name.clone())
        };
        let component_name = |wanted: &ComponentId| {
            assembly
                .component(wanted)
                .map_or_else(|| wanted.to_string(), |c| c.name.clone())
        };
        let mut ok = true;
        let mates = solved
            .mates
            .iter()
            .filter_map(|(mate_id, outcome)| {
                let mate = assembly.mates.iter().find(|m| &m.id == mate_id)?;
                let (status, with, why) = match outcome {
                    MateOutcome::Satisfied => ("satisfied", Vec::new(), None),
                    MateOutcome::Redundant => ("redundant", Vec::new(), None),
                    MateOutcome::Conflicting(with) => {
                        ok = false;
                        ("conflicting", with.iter().map(mate_name).collect(), None)
                    }
                    MateOutcome::Unsupported(why) => {
                        ok = false;
                        ("unsupported", Vec::new(), Some(why.clone()))
                    }
                    MateOutcome::Dangling(why) => {
                        ok = false;
                        ("dangling", Vec::new(), Some(why.clone()))
                    }
                    MateOutcome::Suspended => ("suspended", Vec::new(), None),
                };
                Some(MateState {
                    id: mate.id.to_string(),
                    name: mate.name.clone(),
                    kind: mate.kind.clone(),
                    status: status.to_owned(),
                    with,
                    why,
                })
            })
            .collect();
        let components = assembly
            .components
            .iter()
            .map(|c| ComponentState {
                id: c.id.to_string(),
                name: c.name.clone(),
                state: match solved.states.get(&c.id) {
                    _ if c.suppressed => "suppressed",
                    Some(BodyState::Fixed) => "fixed",
                    Some(BodyState::Full) => "fully_defined",
                    Some(BodyState::Under) => "under_defined",
                    Some(BodyState::Over) => "over_defined",
                    None => "missing",
                }
                .to_owned(),
            })
            .collect();
        Some(MateStatusResult {
            ok,
            degrees_of_freedom: solved.dof,
            mates,
            components,
            out_of_place: solved.poses.keys().map(component_name).collect(),
        })
    }
}
