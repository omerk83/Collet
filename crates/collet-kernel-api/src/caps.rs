//! What an adapter can do.
//!
//! The app reads this instead of trying things: ribbon buttons, agent tools and script calls
//! for an unsupported operation are disabled up front.

use std::collections::BTreeMap;

use crate::adapter::ExchangeFormat;

/// An operation of the adapter interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(missing_docs)] // The names are the documentation; see `KernelAdapter`.
pub enum Op {
    Extrude,
    Revolve,
    Sweep,
    Loft,
    Boolean,
    Fillet,
    Chamfer,
    FullRound,
    Shell,
    Draft,
    MoveFaces,
    DeleteFaces,
    Transform,
    Split,
    Thicken,
    Tessellate,
    MassProperties,
    Check,
    Import,
    Export,
    NativeSerialization,
    Project,
    Unfold,
}

impl Op {
    /// Every operation.
    pub const ALL: [Op; 23] = [
        Op::Extrude,
        Op::Revolve,
        Op::Sweep,
        Op::Loft,
        Op::Boolean,
        Op::Fillet,
        Op::Chamfer,
        Op::FullRound,
        Op::Shell,
        Op::Draft,
        Op::MoveFaces,
        Op::DeleteFaces,
        Op::Transform,
        Op::Split,
        Op::Thicken,
        Op::Tessellate,
        Op::MassProperties,
        Op::Check,
        Op::Import,
        Op::Export,
        Op::NativeSerialization,
        Op::Project,
        Op::Unfold,
    ];
}

/// How an adapter knows where result faces came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HistoryLevel {
    /// It does not: names for this operation's results cannot be trusted.
    None,
    /// Worked out afterwards by exact geometric coincidence. Usable, but marked unverified.
    Derived,
    /// Reported by the kernel's own bookkeeping.
    Exact,
}

/// Support for one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpSupport {
    /// How good the reported history is.
    pub history: HistoryLevel,
    /// Known limits, in words, for the user and the agent. Empty if none.
    pub limits: String,
}

impl OpSupport {
    /// Supported with exact history and no stated limits.
    pub fn exact() -> OpSupport {
        OpSupport {
            history: HistoryLevel::Exact,
            limits: String::new(),
        }
    }
}

/// Which profile geometry sweeps accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProfileSupport {
    /// Circular arcs and full circles.
    pub arcs: bool,
    /// Areas with holes.
    pub holes: bool,
    /// Ellipses and splines.
    pub curves: bool,
}

/// How an adapter may be used from several threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Threading {
    /// One thread at a time for the whole adapter.
    SingleThread,
    /// Different bodies may be worked on in parallel.
    PerBody,
    /// Any call from any thread.
    Reentrant,
}

/// Everything an adapter claims. Claiming less is always allowed; claiming something and
/// failing its conformance case is not.
#[derive(Debug, Clone, PartialEq)]
pub struct Capabilities {
    /// The supported operations. An operation that is not listed is unsupported.
    pub ops: BTreeMap<Op, OpSupport>,
    /// Profile geometry accepted by sweeps.
    pub profiles: ProfileSupport,
    /// Formats that can be read.
    pub import: Vec<ExchangeFormat>,
    /// Formats that can be written.
    pub export: Vec<ExchangeFormat>,
    /// True if planes, cylinders, cones, spheres and tori are kept as such (not approximated
    /// by splines), so that `Topology` reports their class and parameters.
    pub analytic_surfaces: bool,
    /// True if mass properties are exact for analytic bodies rather than integrated from a
    /// mesh.
    pub exact_mass_properties: bool,
    /// True if [`crate::KernelAdapter::transform`] takes a mirror as well as a rigid motion.
    pub mirror: bool,
    /// Threading model.
    pub threading: Threading,
}

impl Capabilities {
    /// True if `op` is supported.
    pub fn supports(&self, op: Op) -> bool {
        self.ops.contains_key(&op)
    }

    /// The history level claimed for `op`; `None` if unsupported.
    pub fn history(&self, op: Op) -> HistoryLevel {
        self.ops.get(&op).map_or(HistoryLevel::None, |s| s.history)
    }
}
