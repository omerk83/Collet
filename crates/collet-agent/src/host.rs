//! Tools that do not run on the window's session: the test pilot.
//!
//! A run can have a [`ToolHost`] besides the window. The Tests tab uses one to give the model
//! the pilot's tools (`ui_click`, `ui_screenshot`, ...): [`Pilot`] starts `collet-pilot` on
//! a copy of the project and talks to it as an MCP client over its standard input and output
//! (JSON-RPC, one message per line). The pilot's own window is headless and its own; nothing
//! it does touches the project the person has open.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

use crate::{Tool, ToolResult};

/// Tools that a run answers by itself, on its own thread.
pub trait ToolHost: Send {
    /// The tools this host offers.
    fn tools(&self) -> Vec<Tool>;
    /// Runs one of them.
    fn call(&mut self, name: &str, arguments: Value) -> ToolResult;
}

/// An MCP server on the other end of a pair of streams.
pub struct McpClient<R, W> {
    reader: R,
    writer: W,
    next: u64,
}

impl<R: BufRead, W: Write> McpClient<R, W> {
    /// Starts the conversation: `initialize`, then `initialized`.
    pub fn connect(reader: R, writer: W) -> Result<Self, String> {
        let mut client = McpClient {
            reader,
            writer,
            next: 1,
        };
        client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "collet-agent", "version": "0"}}),
        )?;
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(client)
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.writer, "{message}")
            .and_then(|()| self.writer.flush())
            .map_err(|e| format!("the pilot is not listening: {e}"))
    }

    /// Sends a request and waits for its answer.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let mut line = String::new();
            let n = self
                .reader
                .read_line(&mut line)
                .map_err(|e| format!("the pilot stopped: {e}"))?;
            if n == 0 {
                return Err("the pilot ended".to_owned());
            }
            let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if message["id"] != json!(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(error["message"]
                    .as_str()
                    .unwrap_or("the pilot refused")
                    .to_owned());
            }
            return Ok(message["result"].clone());
        }
    }

    /// The server's tools.
    pub fn list(&mut self) -> Result<Vec<Tool>, String> {
        let result = self.request("tools/list", json!({}))?;
        Ok(result["tools"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|t| Tool {
                name: t["name"].as_str().unwrap_or_default().to_owned(),
                description: t["description"].as_str().unwrap_or_default().to_owned(),
                input_schema: t["inputSchema"].clone(),
                mutating: false,
            })
            .collect())
    }

    /// Calls a tool; the text of its answer is the result.
    pub fn call(&mut self, name: &str, arguments: Value) -> ToolResult {
        match self.request("tools/call", json!({"name": name, "arguments": arguments})) {
            Ok(result) => {
                let text = result["content"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"text": text}));
                ToolResult {
                    value,
                    is_error: result["isError"].as_bool().unwrap_or(false),
                    images: Vec::new(),
                }
            }
            Err(message) => ToolResult::error("pilot_failed", message),
        }
    }
}

/// `collet-pilot` as a child process, on a copy of the project.
pub struct Pilot {
    child: Child,
    client: McpClient<BufReader<ChildStdout>, ChildStdin>,
    tools: Vec<Tool>,
}

impl Pilot {
    /// Starts `exe` on `project` (a folder nobody else has open), with `kernel` if given
    /// and screenshots in `shots`.
    pub fn spawn(
        exe: &Path,
        project: &Path,
        kernel: Option<&str>,
        shots: &Path,
    ) -> Result<Pilot, String> {
        let mut command = Command::new(exe);
        command.arg("--project").arg(project);
        if let Some(kernel) = kernel {
            command.args(["--kernel", kernel]);
        }
        command
            .arg("--shots")
            .arg(shots)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = collet_core::process::hide_console(&mut command)
            .spawn()
            .map_err(|e| format!("{} could not be started: {e}", exe.display()))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("the pilot has no standard input or output".to_owned());
        };
        let connected = McpClient::connect(BufReader::new(stdout), stdin).and_then(|mut client| {
            let tools = client.list()?;
            Ok((client, tools))
        });
        match connected {
            Ok((client, tools)) => Ok(Pilot {
                child,
                client,
                tools,
            }),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(e)
            }
        }
    }
}

impl ToolHost for Pilot {
    fn tools(&self) -> Vec<Tool> {
        self.tools.clone()
    }

    fn call(&mut self, name: &str, arguments: Value) -> ToolResult {
        self.client.call(name, arguments)
    }
}

impl Drop for Pilot {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
