//! The Claude provider: the Messages API over HTTPS, streamed (ADR-0011).
//!
//! One request is `POST /v1/messages` with `stream: true`. The answer is a stream of server
//! sent events that this module folds back into the content blocks of the finished message
//! (text, `tool_use` with its arguments, `thinking` with its signature), which the history
//! keeps verbatim. The key goes into one header and nowhere else; every message that leaves
//! this module has the key taken out of it ([`redact`]).

use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::keys::{ApiKey, KeyStore, redact};
use crate::provider::{Message, Provider, ProviderError, ProviderFactory, Reply, Request, Stop};

/// The model the panel starts with.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The address of the Messages API.
pub const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";

/// The version header the API asks for.
const VERSION: &str = "2023-06-01";

/// The most the model may write in one message.
const MAX_TOKENS: u32 = 16_000;

/// Claude through the Messages API.
pub struct Claude {
    key: ApiKey,
    model: String,
    endpoint: String,
}

impl std::fmt::Debug for Claude {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Claude")
            .field("key", &self.key)
            .field("model", &self.model)
            .field("endpoint", &self.endpoint)
            .finish()
    }
}

impl Claude {
    /// Claude `model`, with `key`, at the real endpoint.
    pub fn new(key: ApiKey, model: &str) -> Claude {
        Claude::at(key, model, ENDPOINT)
    }

    /// As [`Claude::new`] at another address (a test that must not reach the network).
    pub fn at(key: ApiKey, model: &str, endpoint: &str) -> Claude {
        Claude {
            key,
            model: model.to_owned(),
            endpoint: endpoint.to_owned(),
        }
    }

    /// The JSON body of a request. The tools and the system prompt come first and do not
    /// change between the steps of a turn, so the service can cache them.
    pub fn body(&self, request: &Request<'_>) -> Value {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema}))
            .collect();
        let mut messages: Vec<Value> = request
            .messages
            .iter()
            .map(|m: &Message| json!({"role": m.role.name(), "content": m.content}))
            .collect();
        cache_attachments(&mut messages);
        json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            "stream": true,
            "system": [{"type": "text", "text": request.system,
                        "cache_control": {"type": "ephemeral"}}],
            "tools": tools,
            "messages": messages,
        })
    }

    fn clean(&self, text: &str) -> String {
        redact(text, &self.key)
    }
}

impl Provider for Claude {
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .build()
            .into();
        let body = self.body(request).to_string();
        let mut response = agent
            .post(&self.endpoint)
            .header("x-api-key", self.key.expose())
            .header("anthropic-version", VERSION)
            .header("content-type", "application/json")
            .send(body)
            .map_err(|e| ProviderError::Network(self.clean(&e.to_string())))?;
        let status = response.status().as_u16();
        let reader = response.body_mut().as_reader();
        if status != 200 {
            let mut text = String::new();
            let _ = reader.take(8192).read_to_string(&mut text);
            return Err(ProviderError::Api {
                status,
                message: self.clean(&error_message(&text)),
            });
        }
        read_stream(BufReader::new(reader), on_text).map_err(|e| match e {
            ProviderError::Network(m) => ProviderError::Network(self.clean(&m)),
            ProviderError::Api { status, message } => ProviderError::Api {
                status,
                message: self.clean(&message),
            },
            ProviderError::Stream(m) => ProviderError::Stream(self.clean(&m)),
            ProviderError::Input(m) => ProviderError::Input(self.clean(&m)),
        })
    }
}

/// Marks the last attached file for the service's cache: a drawing is sent again with every
/// step of a request and with the answers to the model's questions.
fn cache_attachments(messages: &mut [Value]) {
    let last = messages
        .iter_mut()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_array_mut())
        .flatten()
        .filter(|b| crate::attach::is_attachment(b))
        .last();
    if let Some(block) = last {
        block["cache_control"] = json!({"type": "ephemeral"});
    }
}

/// The message of an error body (`{"error": {"message": ...}}`), or the body.
fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.trim().chars().take(300).collect())
}

/// Folds a stream of server sent events into the finished message.
pub fn read_stream(
    reader: impl BufRead,
    on_text: &mut dyn FnMut(&str),
) -> Result<Reply, ProviderError> {
    let mut blocks: Vec<Value> = Vec::new();
    // The arguments of a tool call arrive as pieces of JSON text.
    let mut partial: Vec<String> = Vec::new();
    let mut stop = None;
    for line in reader.lines() {
        let line = line.map_err(|e| ProviderError::Network(e.to_string()))?;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let event: Value = serde_json::from_str(data.trim())
            .map_err(|e| ProviderError::Stream(format!("an event is not JSON: {e}")))?;
        let index = event["index"].as_u64().map_or(0, |i| i as usize);
        match event["type"].as_str() {
            Some("content_block_start") => {
                let mut block = event["content_block"].clone();
                if block["type"] == "tool_use" {
                    block["input"] = json!({});
                }
                while blocks.len() <= index {
                    blocks.push(Value::Null);
                    partial.push(String::new());
                }
                blocks[index] = block;
            }
            Some("content_block_delta") => {
                let Some(block) = blocks.get_mut(index) else {
                    continue;
                };
                let delta = &event["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        let piece = delta["text"].as_str().unwrap_or_default();
                        let old = block["text"].as_str().unwrap_or_default();
                        block["text"] = json!(format!("{old}{piece}"));
                        on_text(piece);
                    }
                    Some("input_json_delta") => {
                        partial[index].push_str(delta["partial_json"].as_str().unwrap_or_default());
                    }
                    Some("thinking_delta") => {
                        let old = block["thinking"].as_str().unwrap_or_default();
                        let piece = delta["thinking"].as_str().unwrap_or_default();
                        block["thinking"] = json!(format!("{old}{piece}"));
                    }
                    Some("signature_delta") => {
                        block["signature"] = delta["signature"].clone();
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                if let Some(block) = blocks.get_mut(index)
                    && block["type"] == "tool_use"
                    && !partial[index].trim().is_empty()
                {
                    block["input"] = serde_json::from_str(&partial[index]).map_err(|e| {
                        ProviderError::Stream(format!("tool arguments are not JSON: {e}"))
                    })?;
                }
            }
            Some("message_delta") => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    stop = Some(match reason {
                        "end_turn" | "stop_sequence" => Stop::EndTurn,
                        "tool_use" => Stop::ToolUse,
                        "max_tokens" => Stop::MaxTokens,
                        "refusal" => Stop::Refusal,
                        other => Stop::Other(other.to_owned()),
                    });
                }
            }
            Some("error") => {
                return Err(ProviderError::Api {
                    status: 0,
                    message: event["error"]["message"]
                        .as_str()
                        .unwrap_or("the stream broke off")
                        .to_owned(),
                });
            }
            _ => {}
        }
    }
    let stop = stop.ok_or_else(|| ProviderError::Stream("the stream ended early".into()))?;
    Ok(Reply {
        content: blocks.into_iter().filter(|b| !b.is_null()).collect(),
        stop,
    })
}

/// Makes [`Claude`] providers with the key from a [`KeyStore`].
pub struct ClaudeFactory {
    keys: Arc<dyn KeyStore>,
    model: String,
}

impl ClaudeFactory {
    /// Claude `model`, with the key of `keys` read when a turn starts.
    pub fn new(keys: Arc<dyn KeyStore>, model: &str) -> ClaudeFactory {
        ClaudeFactory {
            keys,
            model: model.to_owned(),
        }
    }
}

impl ProviderFactory for ClaudeFactory {
    fn name(&self) -> String {
        format!("Claude · {}", self.model)
    }

    fn ready(&self) -> Result<(), String> {
        match self.keys.get()? {
            Some(_) => Ok(()),
            None => Err("Enter your Anthropic API key in the agent's settings.".to_owned()),
        }
    }

    fn make(&self) -> Result<Box<dyn Provider>, String> {
        let key = self
            .keys
            .get()?
            .ok_or("Enter your Anthropic API key in the agent's settings.")?;
        Ok(Box::new(Claude::new(key, &self.model)))
    }
}
