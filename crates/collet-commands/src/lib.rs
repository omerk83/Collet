//! The single way to change a document.
//!
//! - [`Registry`]: every command with its schemas, description and handler. The ribbon, the
//!   command palette, the agent's tools, MCP, the CLI and plugins are all generated from it.
//! - [`Bus`]: runs commands inside transactions, keeps undo and redo, writes the journal.
//! - [`Snapshot`]: the immutable state handlers work on.
//!
//! Rules (architecture.md section 4):
//! - A handler gets a snapshot and parameters and returns a new snapshot and a result. It has
//!   no other way to change anything, and it never sees UI state.
//! - Undo restores the earlier snapshot. There are no inverse operations.
//! - **U1**: apply then undo gives a byte-identical canonical document.
//! - **U2**: replaying the journal on the same start gives the same document. Handlers are
//!   therefore deterministic: new ids come from [`Ctx::ids`], never from a random source.

pub mod builtin;
pub mod bus;
mod frozen;
pub mod journal;
mod order;
pub mod registry;
pub mod snapshot;

pub use bus::{Actor, Bus, BusError, Committed, Recorded, UndoEntry};
pub use journal::{
    Entry, FileSink, Journal, JournalError, MemorySink, ReplayError, Sink, read, replay,
};
pub use registry::{
    AnyFeature, Command, CommandError, Ctx, FeatureCatalog, Kind, Output, Registry,
};
pub use snapshot::Snapshot;
