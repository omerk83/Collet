//! Persistent naming (architecture.md section 5).
//!
//! - [`NameTable`]: the names of every face, edge and vertex of one body state.
//! - [`compose`]: builds the table of an operation's result from the kernel's history and the
//!   tables of its inputs.
//! - [`resolve`] and [`evaluate`]: turn a stored name or a selection into entities of the
//!   current body, with one of five outcomes.
//!
//! The invariants N1 to N4 are stated in the architecture and tested here. The short version:
//! a name is built only from feature ids, roles, sketch entity ids and other names; the order
//! in which a kernel lists faces never matters; and resolution never returns something that
//! does not descend from the stored name.

mod compose;
mod import;
mod query;
mod resolve;
mod table;

pub use compose::{ComposeError, Context, compose};
pub use import::{ImportedNames, imported_names};
pub use query::{Entity, Env, Evaluation, QueryError, RefReport, evaluate};
pub use resolve::{Outcome, Presence, resolve_edge, resolve_face, resolve_vertex};
pub use table::{FaceEntry, NameTable, TableError};
