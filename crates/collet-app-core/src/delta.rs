//! What a feature adds to a part and what it takes away (WP1 of the tool-previews plan).
//!
//! A preview shows the part as it is after the feature being edited. To make visible what the
//! feature *did*, the preview also carries the volume it added and the volume it removed:
//! the bodies after the feature minus the bodies before it, and the other way round. Display
//! only; nothing here reaches the document.

use collet_core::{DocId, FeatureId};
use collet_kernel_api::{BodyId, BoolOp, KernelAdapter, Mesh, TessTol};
use collet_rebuild::{PartState, Status};

use crate::modeling::Modeler;

/// Volumes smaller than this (cubic millimetres) are noise from the boolean, not material.
const SLIVER: f64 = 1e-6;

/// The material one feature added and removed, as meshes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Delta {
    /// In the part after the feature, not before it.
    pub added: Vec<Mesh>,
    /// In the part before the feature, not after it.
    pub removed: Vec<Mesh>,
}

impl Delta {
    /// The volume added, in cubic millimetres.
    pub fn added_volume(&self) -> f64 {
        self.added.iter().map(|m| m.volume().abs()).sum()
    }

    /// The volume removed, in cubic millimetres.
    pub fn removed_volume(&self) -> f64 {
        self.removed.iter().map(|m| m.volume().abs()).sum()
    }

    /// The middle of the bounds of the material removed, or of what is added if nothing is
    /// removed. Where a handle on the feature is anchored.
    pub fn centre(&self) -> Option<[f64; 3]> {
        let bounds = |meshes: &[Mesh]| {
            let mut low = [f64::MAX; 3];
            let mut high = [f64::MIN; 3];
            for p in meshes.iter().flat_map(|m| &m.positions) {
                for i in 0..3 {
                    low[i] = low[i].min(p[i]);
                    high[i] = high[i].max(p[i]);
                }
            }
            (low[0] <= high[0]).then(|| [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0))
        };
        bounds(&self.removed).or_else(|| bounds(&self.added))
    }

    /// True if the feature changed no volume.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

impl Modeler {
    /// The material feature `feature` of `part` added and removed, as `states` has it. `None`
    /// if the feature is the first of its part (all of it is new, which the preview shows as
    /// it is), or did not build. Where the kernel cannot do a boolean, what needs one is left out.
    pub fn delta(
        &mut self,
        states: &[PartState],
        part: &DocId,
        feature: &FeatureId,
    ) -> Option<Delta> {
        let state = states.iter().find(|s| s.part == *part)?;
        let at = state.features.iter().position(|f| f.id == *feature)?;
        let (before, after) = (state.features.get(at.checked_sub(1)?)?, &state.features[at]);
        if matches!(after.status, Status::Error(_) | Status::Unknown) {
            return None;
        }
        let ids = |bodies: &[std::sync::Arc<collet_rebuild::Body>]| -> Vec<BodyId> {
            bodies.iter().map(|b| b.kernel).collect()
        };
        let (before, after) = (ids(&before.bodies), ids(&after.bodies));
        // A body both have is the same body: nothing changed there.
        let before_only: Vec<BodyId> = before
            .iter()
            .copied()
            .filter(|b| !after.contains(b))
            .collect();
        let after_only: Vec<BodyId> = after
            .iter()
            .copied()
            .filter(|b| !before.contains(b))
            .collect();
        let kernel = self.engine_mut().kernel_mut();
        Some(Delta {
            removed: take_away(kernel, &before_only, &after_only),
            added: take_away(kernel, &after_only, &before_only),
        })
    }
}

/// What of `targets` is not in `tools`, as meshes.
fn take_away(kernel: &mut dyn KernelAdapter, targets: &[BodyId], tools: &[BodyId]) -> Vec<Mesh> {
    let tolerance = TessTol::default();
    let mut meshes = Vec::new();
    for target in targets {
        if tools.is_empty() {
            meshes.extend(kernel.tessellate(*target, &tolerance).ok());
            continue;
        }
        let Ok(output) = kernel.boolean(BoolOp::Subtract, *target, tools) else {
            continue;
        };
        for result in output.bodies {
            if let Ok(mesh) = kernel.tessellate(result.id, &tolerance)
                && mesh.volume().abs() > SLIVER
            {
                meshes.push(mesh);
            }
            kernel.release(result.id);
        }
    }
    meshes
}
