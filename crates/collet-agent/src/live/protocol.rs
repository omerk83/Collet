//! The messages between `collet-mcp` and a window: one JSON object per line.
//!
//! ```text
//! -> {"op": "hello", "client": "claude-ai"}                  <- {"ok": true, "project": "Bracket"}
//! -> {"op": "list"}                                          <- {"tools": [...], "instructions": "..."}
//! -> {"op": "call", "tool": "model_tree", "arguments": {}}   <- {"value": {...}, "is_error": false}
//! anything the window cannot read                            <- {"error": "..."}
//! ```
//!
//! A tool in a `list` reply is `{"name", "description", "input_schema", "mutating"}`.

use serde_json::{Value, json};

use crate::{Tool, ToolResult};

/// A request, as the window reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Says who the client is (the MCP client's name, such as `claude-ai`).
    Hello {
        /// The client's name.
        client: String,
    },
    /// Asks for the tools and the guide.
    List,
    /// Runs a tool.
    Call {
        /// The tool's name.
        tool: String,
        /// Its arguments.
        arguments: Value,
    },
    /// Not a request this protocol knows; the reason.
    Bad(String),
}

impl Message {
    /// Reads a request.
    pub fn parse(value: &Value) -> Message {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        match value["op"].as_str() {
            Some("hello") => Message::Hello {
                client: text("client").unwrap_or_default(),
            },
            Some("list") => Message::List,
            Some("call") => match text("tool") {
                Some(tool) => Message::Call {
                    tool,
                    arguments: value["arguments"].clone(),
                },
                None => Message::Bad("a call needs a `tool`".into()),
            },
            Some(op) => Message::Bad(format!("unknown op `{op}`")),
            None => Message::Bad("a request needs an `op`".into()),
        }
    }

    /// The request as it goes on the line.
    pub fn to_json(&self) -> Value {
        match self {
            Message::Hello { client } => json!({"op": "hello", "client": client}),
            Message::List => json!({"op": "list"}),
            Message::Call { tool, arguments } => {
                json!({"op": "call", "tool": tool, "arguments": arguments})
            }
            Message::Bad(reason) => json!({"op": "bad", "reason": reason}),
        }
    }
}

/// The reply to `hello`.
pub fn hello_reply(project: &str) -> Value {
    json!({"ok": true, "project": project})
}

/// The reply to `list`.
pub fn list_reply(tools: &[Tool], instructions: &str) -> Value {
    let tools: Vec<Value> = tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.input_schema,
                "mutating": tool.mutating,
            })
        })
        .collect();
    json!({"tools": tools, "instructions": instructions})
}

/// The reply to `call`.
pub fn call_reply(result: &ToolResult) -> Value {
    let images: Vec<Value> = result
        .images
        .iter()
        .map(|i| json!({"media_type": i.media_type, "data": i.base64()}))
        .collect();
    json!({"value": result.value, "is_error": result.is_error, "images": images})
}

/// A call the window would not run, with the reason; the document is unchanged.
pub fn refused(message: &str) -> ToolResult {
    ToolResult::error("refused", message)
}

/// The reply to a request the window cannot read.
pub fn error_reply(message: &str) -> Value {
    json!({"error": message})
}

/// The tools of a `list` reply.
pub fn read_tools(reply: &Value) -> Option<Vec<Tool>> {
    reply["tools"]
        .as_array()?
        .iter()
        .map(|tool| {
            Some(Tool {
                name: tool["name"].as_str()?.to_owned(),
                description: tool["description"].as_str()?.to_owned(),
                input_schema: tool["input_schema"].clone(),
                mutating: tool["mutating"].as_bool()?,
            })
        })
        .collect()
}

/// The result of a `call` reply.
pub fn read_result(reply: &Value) -> Option<ToolResult> {
    Some(ToolResult {
        value: reply.get("value")?.clone(),
        is_error: reply["is_error"].as_bool()?,
        images: reply["images"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|i| {
                crate::Image::from_base64(i["media_type"].as_str()?, i["data"].as_str()?)
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_line() {
        let call = Message::Call {
            tool: "feature_create".into(),
            arguments: json!({"part": "p_1"}),
        };
        for message in [
            call,
            Message::List,
            Message::Hello {
                client: "claude-ai".into(),
            },
        ] {
            assert_eq!(Message::parse(&message.to_json()), message);
        }
        assert!(matches!(
            Message::parse(&json!({"op": "drop"})),
            Message::Bad(_)
        ));
        let tool = Tool {
            name: "undo".into(),
            description: "Takes back".into(),
            input_schema: json!({"type": "object"}),
            mutating: true,
        };
        let tools = read_tools(&list_reply(std::slice::from_ref(&tool), "guide"));
        assert_eq!(tools, Some(vec![tool]));
        let result = refused("busy");
        assert_eq!(read_result(&call_reply(&result)), Some(result));
    }
}
