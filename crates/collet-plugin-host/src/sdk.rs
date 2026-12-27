//! The plugin's side of the protocol, for plugins written in Rust.
//!
//! [`serve`] reads requests from the standard input until the host says `shutdown`, answers
//! `initialize` itself and hands `command/run` to the function. Through the [`Link`] the
//! function reads the model and proposes commands.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

/// The way back to the host while a command runs.
pub struct Link<'a> {
    lines: &'a mut dyn Iterator<Item = String>,
    next_id: u64,
}

impl Link<'_> {
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = format!("p{}", self.next_id);
        write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        for line in &mut *self.lines {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("id") == Some(&json!(id)) {
                return match message.get("error") {
                    Some(error) => Err(error.to_string()),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
            }
        }
        Err("the host closed the connection".to_owned())
    }

    /// The model, as [`crate::read_model`] made it.
    pub fn model(&mut self) -> Result<Value, String> {
        self.ask("model/read", json!({}))
    }

    /// Asks the host to run these commands as one undo step. Nothing runs until the call ends.
    pub fn propose(&mut self, label: &str, commands: Vec<(String, Value)>) -> Result<(), String> {
        let list: Vec<Value> = commands
            .into_iter()
            .map(|(command, params)| json!({"command": command, "params": params}))
            .collect();
        self.ask(
            "commands/propose",
            json!({"label": label, "commands": list}),
        )
        .map(|_| ())
    }
}

fn write(message: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

/// Runs the plugin until the host is done with it. `handler` gets a command name and its
/// parameters and returns the result, or an error text.
pub fn serve(
    name: &str,
    mut handler: impl FnMut(&str, &Value, &mut Link<'_>) -> Result<Value, String>,
) {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let outcome = match message.get("method").and_then(Value::as_str) {
            Some("shutdown") => return,
            Some("initialize") => Ok(json!({"name": name, "protocol": crate::PROTOCOL})),
            Some("command/run") => {
                let command = params.get("command").and_then(Value::as_str).unwrap_or("");
                let given = params.get("params").cloned().unwrap_or(Value::Null);
                let mut link = Link {
                    lines: &mut lines,
                    next_id: 0,
                };
                handler(command, &given, &mut link)
            }
            _ => Err("unknown method".to_owned()),
        };
        if let Some(id) = id {
            write(&match outcome {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err(text) => json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32000, "message": text}}),
            });
        }
    }
}
