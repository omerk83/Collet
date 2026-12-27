//! The tool layer of an open window, served to other programs on the same machine.
//!
//! A Collet window that has a project open serves its [`ToolLayer`](crate::ToolLayer) on a
//! local endpoint, so that `collet-mcp` started by an AI chat drives the open window instead
//! of writing the project folder behind its back:
//!
//! - **Where**: a Unix socket on Linux and macOS, a named pipe on Windows, at a name made
//!   from the user and the project folder ([`endpoint`]). Nothing listens on a network port.
//!   The socket lives in a directory only the user can enter (`$XDG_RUNTIME_DIR`, or a
//!   `collet-<user>` directory with mode 700 in the temporary directory) and is itself mode
//!   600. The pipe refuses clients from other machines.
//! - **What**: one JSON object per line each way, one reply per request, on a connection
//!   that stays open while the client runs ([`protocol`]).
//! - **Who runs the calls**: the window, on its interface thread between frames, on its own
//!   session. [`Listener`] only carries requests to it and replies back.
//!
//! [`Client`] is the other end, used by `collet-mcp`.

mod client;
mod endpoint;
pub mod protocol;
mod server;

pub use client::{Client, LiveError};
pub use endpoint::{Endpoint, endpoint};
pub use server::{Event, Listener, Request};
