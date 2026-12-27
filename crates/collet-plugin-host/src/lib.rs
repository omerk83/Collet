//! The plugin host (ADR-0010, architecture §13): plugins are separate programs that speak
//! JSON-RPC 2.0 over their standard input and output, one message per line.
//!
//! What the host does:
//!
//! - [`discover`] finds `plugin.json` manifests in folders ([`Manifest`]);
//! - [`Trusted`] remembers which plugins the person agreed to run (a plugin is a program with
//!   the rights of the person's account, so the window asks before the first run);
//! - [`run`] starts the plugin, calls one of its commands and stops it, with time limits; a
//!   plugin that crashes, hangs or talks nonsense comes back as a [`Failure`], never as a
//!   panic or a stuck window; [`Job`] does the same on a worker thread;
//! - the plugin may ask the host for the model (`model/read`, answered from the data the
//!   caller gives, see [`read_model`]) and may *propose* commands (`commands/propose`). The
//!   host does not run them: they come back in [`Outcome::proposals`] and the caller runs
//!   them through the command bus with the actor `Plugin`, as one undo step.
//!
//! The protocol is described in `plugins/README.md`; [`sdk`] is the plugin's side for Rust.

mod job;
mod manifest;
mod model;
mod runner;
pub mod sdk;

pub use job::Job;
pub use manifest::{Command, Discovered, Manifest, Plugin, Trusted, discover};
pub use model::read_model;
pub use runner::{Failure, Limits, Outcome, Proposal, run};

/// The protocol version the host speaks.
pub const PROTOCOL: u32 = 1;
