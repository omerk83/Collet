//! The middle of a mirrored component's geometry, which its copy is turned over about. The
//! commands are pure, so it is read from the built parts here and handed to them.

use std::collections::BTreeMap;

use collet_commands::Snapshot;
use collet_core::{ComponentId, DocId};
use collet_doc::{Center, PatternShape, Pose};
use serde_json::{Value, json};

use super::Session;
use super::assembly::{AssemblyState, pruned_part};

impl Session {
    /// The middle of component `seed` of `assembly`, in its own coordinates, rounded to a
    /// nanometre so that rebuilding does not change the document.
    fn middle(&mut self, state: &AssemblyState, seed: &ComponentId, at: &Pose) -> Option<Center> {
        let mut all: Option<([f64; 3], [f64; 3])> = None;
        for instance in state
            .instances
            .iter()
            .filter(|i| i.path.first() == Some(seed))
        {
            let mut snapshot = Snapshot::new(pruned_part(&instance.project, &instance.part));
            if let Some(configuration) = &instance.configuration {
                snapshot
                    .active
                    .insert(instance.part.clone(), configuration.clone());
            }
            let Some((low, high)) = self.modeler.part_bounds(&snapshot, &instance.part) else {
                continue;
            };
            // Where the part sits in the seed: the seed itself, or inside a sub-assembly.
            let inside = at.relative(&instance.pose);
            for corner in 0..8 {
                let p = inside.point([0, 1, 2].map(|k| {
                    if corner & (1 << k) == 0 {
                        low[k]
                    } else {
                        high[k]
                    }
                }));
                all = Some(all.map_or((p, p), |(a, b)| {
                    (
                        [0, 1, 2].map(|k| a[k].min(p[k])),
                        [0, 1, 2].map(|k| b[k].max(p[k])),
                    )
                }));
            }
        }
        let (low, high) = all?;
        Some(Center([0, 1, 2].map(|k| {
            // Adding zero turns -0 into 0.
            ((low[k] + high[k]) / 2.0 * 1e6).round() / 1e6 + 0.0
        })))
    }

    fn middles(
        &mut self,
        assembly: &DocId,
        seeds: &[ComponentId],
    ) -> BTreeMap<ComponentId, Center> {
        let Ok(state) = self.assembly_state(assembly) else {
            return BTreeMap::new();
        };
        let poses: Vec<(ComponentId, Pose)> = {
            let project = &self.bus.working().project;
            let Some(found) = project.assembly(assembly) else {
                return BTreeMap::new();
            };
            seeds
                .iter()
                .filter_map(|id| Some((id.clone(), found.component(id)?.pose)))
                .collect()
        };
        poses
            .into_iter()
            .filter_map(|(id, at)| {
                let middle = self.middle(&state, &id, &at)?;
                Some((id, middle))
            })
            .collect()
    }

    /// Fills `centers` into a `component.pattern` or `component.pattern_edit` of a mirror.
    /// Anything wrong with the parameters is left for the command to say.
    pub(super) fn mirror_params(&mut self, command: &str, mut params: Value) -> Value {
        if !["component.pattern", "component.pattern_edit"].contains(&command)
            || params.get("centers").is_some()
        {
            return params;
        }
        let Some(assembly) = params
            .get("assembly")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<DocId>().ok())
        else {
            return params;
        };
        let pattern = params
            .get("pattern")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .and_then(|id| {
                let found = self.bus.working().project.assembly(&assembly)?;
                found.pattern(&id).cloned()
            });
        let mirror = match params.get("shape") {
            Some(shape) => shape.get("kind").and_then(Value::as_str) == Some("mirror"),
            None => pattern
                .as_ref()
                .is_some_and(|p| matches!(p.shape, PatternShape::Mirror { .. })),
        };
        if !mirror {
            return params;
        }
        let seeds: Vec<ComponentId> = match pattern {
            Some(pattern) => pattern.seeds.clone(),
            None => params
                .get("components")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
        };
        let centers = self.middles(&assembly, &seeds);
        if let Some(object) = params.as_object_mut() {
            object.insert("centers".to_owned(), json!(centers));
        }
        params
    }

    /// The `component.pattern_edit` parameters of every mirror whose seeds have a new middle.
    pub(super) fn stale_mirrors(&mut self) -> Vec<Value> {
        let mirrors: Vec<_> = self
            .bus
            .committed()
            .project
            .assemblies()
            .flat_map(|a| {
                a.patterns
                    .iter()
                    .filter(|p| matches!(p.shape, PatternShape::Mirror { .. }))
                    .map(|p| (a.id.clone(), p.clone()))
            })
            .collect();
        let mut out = Vec::new();
        for (assembly, pattern) in mirrors {
            let centers = self.middles(&assembly, &pattern.seeds);
            // A seed that cannot be built keeps what it had.
            if centers.len() == pattern.seeds.len() && centers != pattern.centers {
                out.push(json!({"assembly": assembly, "pattern": pattern.id, "centers": centers}));
            }
        }
        out
    }
}
