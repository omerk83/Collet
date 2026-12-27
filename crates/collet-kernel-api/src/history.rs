//! Where the faces of a result came from. Kernel-neutral.
//!
//! This is the only information persistent naming uses. An adapter must report what the
//! kernel knows and say honestly how good it is ([`HistoryLevel`](crate::HistoryLevel)); it
//! must never guess by position.

use crate::profile::EntityTag;
use crate::topology::{EdgeId, FaceId, VertexId};

/// Which end of a sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapEnd {
    /// Where the sweep starts.
    Start,
    /// Where it ends.
    End,
}

/// One thing a result face came from. `operand` counts the operation's input bodies from 0
/// (for a boolean: 0 is the target, 1.. are the tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// A face of an input body (kept, trimmed, or one of its pieces).
    InputFace {
        /// Which input body.
        operand: u32,
        /// The face in that body.
        face: FaceId,
    },
    /// Swept from this profile segment.
    ProfileSegment {
        /// The segment's tag.
        tag: EntityTag,
    },
    /// The cap of a sweep.
    Cap {
        /// Which end.
        end: CapEnd,
    },
    /// Replaces an edge of an input body (fillet and chamfer faces).
    InputEdge {
        /// Which input body.
        operand: u32,
        /// The edge in that body.
        edge: EdgeId,
    },
    /// Replaces a vertex of an input body (corner patches of blends).
    InputVertex {
        /// Which input body.
        operand: u32,
        /// The vertex in that body.
        vertex: VertexId,
    },
    /// An offset of a face of an input body (shell, thicken).
    OffsetOf {
        /// Which input body.
        operand: u32,
        /// The face in that body.
        face: FaceId,
    },
}

/// What happened to the origin on the way to this face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Change {
    /// The same face, untouched.
    Kept,
    /// The same face with a changed boundary or position.
    Modified,
    /// One of several faces that came from one origin.
    Split,
    /// One face that came from several origins.
    Merged,
    /// A new face.
    Generated,
}

/// The history of one result face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceHistory {
    /// What it came from. Empty only when [`History::level`] is `None`.
    pub origins: Vec<Origin>,
    /// What happened.
    pub change: Change,
}

/// The history of one result body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    /// One entry per face of the result, indexed by [`FaceId`].
    pub faces: Vec<FaceHistory>,
    /// How the adapter knows.
    pub level: crate::caps::HistoryLevel,
}
