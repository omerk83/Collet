//! The result of a rebuild.

use std::sync::Arc;

use collet_core::{DocId, FeatureId};
use collet_doc::AnyName;
use collet_kernel_api::{BodyId, KernelInfo, Topology};
use collet_naming::{Entity, NameTable, Outcome};

use crate::api::Sketch;

/// The identity of a body: the feature that added it to the part and which of that
/// feature's bodies it is. It stays the same while later features modify the body.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyKey {
    /// The feature that added the body.
    pub feature: FeatureId,
    /// Which of the feature's bodies, counted in the order the feature added them.
    pub slot: u32,
}

/// One body at one point of the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    /// Its identity.
    pub key: BodyKey,
    /// The kernel's handle. Valid as long as the engine that made it holds this state.
    pub kernel: BodyId,
    /// The names of its faces, edges and vertices.
    pub names: NameTable,
    /// Its exact topology.
    pub topology: Topology,
}

/// What became of one reference in a feature's selections.
#[derive(Debug, Clone, PartialEq)]
pub struct Reference {
    /// The stored name.
    pub name: AnyName,
    /// The point stored with it, for showing where a lost reference used to be.
    pub hint: Option<[f64; 3]>,
    /// The outcome, with the body each entity belongs to.
    pub outcome: Outcome<(BodyKey, Entity)>,
}

/// How a feature fared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Built.
    Built,
    /// Failed; the message says why. The bodies are as they were before it.
    Error(String),
    /// Waits for something that is suppressed, failed or after the rollback bar.
    Waiting(String),
    /// Suppressed by the user.
    Suppressed,
    /// After the rollback bar.
    RolledBack,
    /// Its type is not installed (a script that is missing). Kept as it is and skipped.
    Unknown,
}

/// One feature after a rebuild.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureState {
    /// The feature.
    pub id: FeatureId,
    /// How it fared.
    pub status: Status,
    /// Notes that did not stop it.
    pub warnings: Vec<String>,
    /// What became of each reference in its selections.
    pub references: Vec<Reference>,
    /// The part's bodies after this feature.
    pub bodies: Vec<Arc<Body>>,
    /// The sketch it published, if it is a sketch.
    pub sketch: Option<Arc<Sketch>>,
    /// True if the result came from the cache.
    pub reused: bool,
}

/// One part after a rebuild.
#[derive(Debug, Clone, PartialEq)]
pub struct PartState {
    /// The part.
    pub part: DocId,
    /// The kernel that built it.
    pub kernel: KernelInfo,
    /// Its features in order.
    pub features: Vec<FeatureState>,
}

impl PartState {
    /// The part's bodies after the last feature.
    pub fn bodies(&self) -> &[Arc<Body>] {
        self.features.last().map_or(&[], |f| &f.bodies)
    }

    /// The state of feature `id`.
    pub fn feature(&self, id: &FeatureId) -> Option<&FeatureState> {
        self.features.iter().find(|f| &f.id == id)
    }

    /// True if no feature is in error and every feature's type is known to this build. A
    /// feature of an unknown type is skipped, so what was built is not what the document
    /// describes.
    pub fn is_clean(&self) -> bool {
        !self
            .features
            .iter()
            .any(|f| matches!(f.status, Status::Error(_) | Status::Unknown))
    }
}
