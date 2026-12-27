//! The `collet-mcp` end of a window's endpoint. Plain blocking I/O from the standard library.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use serde_json::Value;

use super::endpoint::{Endpoint, endpoint};
use super::protocol::{self, Message};
use crate::{Tool, ToolResult};

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Stream = std::fs::File;

/// Why the window could not be reached or did not answer.
#[derive(Debug, thiserror::Error)]
pub enum LiveError {
    /// The window has ended the connection: it was closed (or crashed).
    #[error("the Collet window has closed")]
    Closed,
    /// The window answered something this build cannot read.
    #[error("the Collet window answered something unexpected: {0}")]
    Protocol(String),
}

/// A connection to the window that has a project open.
pub struct Client {
    reader: BufReader<Stream>,
    writer: Stream,
    endpoint: Endpoint,
}

impl Client {
    /// Connects to the window serving the project in `folder`. `None` if no window serves
    /// it (no window has it open, or it is not reachable by this user).
    pub fn connect(folder: &Path) -> Option<Client> {
        let endpoint = endpoint(folder);
        let stream = open(&endpoint)?;
        let writer = stream.try_clone().ok()?;
        Some(Client {
            reader: BufReader::new(stream),
            writer,
            endpoint,
        })
    }

    /// Where it is connected.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Sends one request and waits for its reply.
    pub fn request(&mut self, message: &Message) -> Result<Value, LiveError> {
        let mut line = message.to_json().to_string();
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .and_then(|()| self.writer.flush())
            .map_err(|_| LiveError::Closed)?;
        let mut reply = String::new();
        match self.reader.read_line(&mut reply) {
            Ok(0) | Err(_) => return Err(LiveError::Closed),
            Ok(_) => {}
        }
        let reply: Value =
            serde_json::from_str(&reply).map_err(|e| LiveError::Protocol(e.to_string()))?;
        if let Some(error) = reply.get("error").and_then(Value::as_str) {
            return Err(LiveError::Protocol(error.to_owned()));
        }
        Ok(reply)
    }

    /// Tells the window who the client is. Returns the project's name.
    pub fn hello(&mut self, client: &str) -> Result<String, LiveError> {
        let reply = self.request(&Message::Hello {
            client: client.to_owned(),
        })?;
        Ok(reply["project"].as_str().unwrap_or_default().to_owned())
    }

    /// The window's tools and the guide for the model.
    pub fn tools(&mut self) -> Result<(Vec<Tool>, String), LiveError> {
        let reply = self.request(&Message::List)?;
        let tools = protocol::read_tools(&reply)
            .ok_or_else(|| LiveError::Protocol(format!("not a list of tools: {reply}")))?;
        let instructions = reply["instructions"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        Ok((tools, instructions))
    }

    /// Runs a tool in the window.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<ToolResult, LiveError> {
        let reply = self.request(&Message::Call {
            tool: tool.to_owned(),
            arguments,
        })?;
        protocol::read_result(&reply)
            .ok_or_else(|| LiveError::Protocol(format!("not a tool result: {reply}")))
    }
}

#[cfg(unix)]
fn open(endpoint: &Endpoint) -> Option<Stream> {
    Stream::connect(&endpoint.path).ok()
}

#[cfg(windows)]
fn open(endpoint: &Endpoint) -> Option<Stream> {
    // Every instance of the pipe can be busy for a moment while the window makes the next
    // one (ERROR_PIPE_BUSY); try again for about a second.
    const PIPE_BUSY: i32 = 231;
    for _ in 0..50 {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&endpoint.path)
        {
            Ok(file) => return Some(file),
            Err(e) if e.raw_os_error() == Some(PIPE_BUSY) => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => return None,
        }
    }
    None
}
