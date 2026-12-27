//! The Ollama provider: a model on this machine, through Ollama's own chat API (ADR-0011).
//!
//! One request is `POST /api/chat` with `stream: true`. The answer is one JSON object per
//! line: pieces of text, and the tool calls whole (Ollama gives arguments as an object, not as
//! pieces of JSON text). The history is kept as Anthropic content blocks like for every
//! provider ([`crate::provider`]); [`Ollama::body`] turns it into Ollama's messages and
//! [`read_stream`] turns the answer back into blocks, so the tool layer, the loop and the
//! window's Accept and Reject flow are the same as for Claude.
//!
//! Ollama has no ids for tool calls, so each call gets one here. The server's context window
//! defaults to a few thousand tokens, too small for the tool list, so every request asks for
//! [`CONTEXT`] tokens. A key is optional (a server behind a proxy that wants one); it is kept
//! in the keychain, goes into one header, and is taken out of every message that leaves this
//! module ([`redact`]).

use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::compact;
use crate::keys::{ApiKey, KeyStore, redact};
use crate::provider::{
    Message, Provider, ProviderError, ProviderFactory, Reply, Request, Role, Stop, Usage,
};

/// The server the panel starts with: Ollama's own default, by address (not `localhost`, which
/// Windows may try on IPv6 first).
pub const DEFAULT_HOST: &str = "http://127.0.0.1:11434";

/// The model the panel starts with.
pub const DEFAULT_MODEL: &str = "qwen3:8b";

/// The context window asked for, in tokens. The tool list alone is several thousand.
pub const CONTEXT: u32 = 32_768;

/// What the model reads in place of a PDF.
const NO_PDF: &str = "(A PDF was attached earlier; this model cannot read PDF files.)\n";

/// What it reads in place of a picture it cannot see.
const NO_PICTURE: &str = "(A picture was attached earlier; this model cannot see pictures.)";

/// Gives every tool call of this process its own id.
static NEXT_CALL: AtomicU64 = AtomicU64::new(1);

/// A model served by Ollama.
pub struct Ollama {
    key: Option<ApiKey>,
    model: String,
    chat: String,
    thinking: bool,
    short_tools: bool,
    deadline: Option<Instant>,
    request_limit: Duration,
    usage: Option<Usage>,
}

/// How long the server keeps the model, and what it has read of the conversation, after a
/// request. The default of five minutes is shorter than a person's pause.
const KEEP_ALIVE: &str = "30m";

/// The longest one request may take, answer included. A step on a small computer takes under
/// a minute, but the first one loads the model and reads the whole tool list, which has taken
/// more than five.
const REQUEST_LIMIT: Duration = Duration::from_secs(10 * 60);

impl std::fmt::Debug for Ollama {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ollama")
            .field("key", &self.key.as_ref().map(|_| "***"))
            .field("model", &self.model)
            .field("chat", &self.chat)
            .finish()
    }
}

/// `host` as the address of a server: a scheme, no trailing slash. Empty gives the default.
pub fn normalize_host(host: &str) -> String {
    let host = host.trim().trim_end_matches('/');
    if host.is_empty() {
        DEFAULT_HOST.to_owned()
    } else if host.contains("://") {
        host.to_owned()
    } else {
        format!("http://{host}")
    }
}

impl Ollama {
    /// `model` on the server at `host`, with `key` if the server wants one.
    pub fn new(host: &str, model: &str, key: Option<ApiKey>) -> Ollama {
        Ollama {
            key,
            model: model.to_owned(),
            chat: format!("{}/api/chat", normalize_host(host)),
            thinking: true,
            short_tools: false,
            deadline: None,
            request_limit: REQUEST_LIMIT,
            usage: None,
        }
    }

    /// With `false`, a model that thinks before it answers is told not to. That is many
    /// times faster on a small computer, and makes more mistakes.
    #[must_use]
    pub fn with_thinking(mut self, thinking: bool) -> Ollama {
        self.thinking = thinking;
        self
    }

    /// With `true`, the model is sent the short tool list of [`crate::compact`].
    #[must_use]
    pub fn with_short_tools(mut self, short: bool) -> Ollama {
        self.short_tools = short;
        self
    }

    /// The JSON body of a request.
    pub fn body(&self, request: &Request<'_>) -> Value {
        let offered = if self.short_tools {
            compact::shorten(request.tools, request.messages)
        } else {
            request.tools.to_vec()
        };
        let tools: Vec<Value> = offered
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.input_schema}})
            })
            .collect();
        let mut body = json!({
            "model": self.model,
            "keep_alive": KEEP_ALIVE,
            "stream": true,
            "options": {"num_ctx": CONTEXT},
            "tools": tools,
            "messages": messages(request),
        });
        // Only ever said to switch it off: a model that cannot think refuses `true`.
        if !self.thinking {
            body["think"] = json!(false);
        }
        body
    }

    /// Whether the server says that the model can see pictures; `None` if it does not say.
    fn sees_pictures(&self) -> Option<bool> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let mut post = agent
            .post(self.chat.replace("/api/chat", "/api/show"))
            .header("content-type", "application/json");
        if let Some(key) = &self.key {
            post = post.header("authorization", format!("Bearer {}", key.expose()));
        }
        let mut response = post.send(json!({"model": self.model}).to_string()).ok()?;
        let mut text = String::new();
        response
            .body_mut()
            .as_reader()
            .take(4 << 20)
            .read_to_string(&mut text)
            .ok()?;
        can_see(&serde_json::from_str(&text).ok()?)
    }

    /// Gives up on a request after `limit` instead of five minutes.
    #[must_use]
    pub fn with_request_limit(mut self, limit: Duration) -> Ollama {
        self.request_limit = limit;
        self
    }

    /// The time the next request may take.
    fn time_left(&self) -> Duration {
        self.deadline.map_or(self.request_limit, |at| {
            at.saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(1), self.request_limit)
        })
    }

    fn clean(&self, text: &str) -> String {
        self.key
            .as_ref()
            .map_or_else(|| text.to_owned(), |key| redact(text, key))
    }

    fn clean_error(&self, error: ProviderError) -> ProviderError {
        match error {
            ProviderError::Network(m) => ProviderError::Network(self.clean(&m)),
            ProviderError::Api { status, message } => ProviderError::Api {
                status,
                message: self.clean(&message),
            },
            ProviderError::Stream(m) => ProviderError::Stream(self.clean(&m)),
            ProviderError::Input(m) => ProviderError::Input(self.clean(&m)),
        }
    }
}

/// The history as Ollama's messages: the system prompt, then each message. Tool results become
/// `tool` messages; the pictures in them follow as one message of the person, since a tool
/// message has no pictures.
fn messages(request: &Request<'_>) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": request.system})];
    // The name of the tool each call id asked for, for the `tool_name` of its result.
    let mut names: Vec<(String, String)> = Vec::new();
    for message in request.messages {
        match message.role {
            Role::Assistant => {
                let mut text = String::new();
                let mut calls = Vec::new();
                for block in &message.content {
                    match block["type"].as_str() {
                        Some("text") => text.push_str(block["text"].as_str().unwrap_or_default()),
                        Some("tool_use") => {
                            let name = block["name"].as_str().unwrap_or_default();
                            let id = block["id"].as_str().unwrap_or_default();
                            names.push((id.to_owned(), name.to_owned()));
                            calls.push(json!({"function": {
                                "name": name, "arguments": block["input"]}}));
                        }
                        // Thinking stays with the turn it was made in.
                        _ => {}
                    }
                }
                let mut m = json!({"role": "assistant", "content": text});
                if !calls.is_empty() {
                    m["tool_calls"] = Value::Array(calls);
                }
                out.push(m);
            }
            Role::User => {
                let mut text = String::new();
                let mut images: Vec<Value> = Vec::new();
                for block in &message.content {
                    match block["type"].as_str() {
                        Some("text") => text.push_str(block["text"].as_str().unwrap_or_default()),
                        Some("image") => images.push(block["source"]["data"].clone()),
                        Some("document") => text.push_str(NO_PDF),
                        Some("tool_result") => {
                            let id = block["tool_use_id"].as_str().unwrap_or_default();
                            let name = names
                                .iter()
                                .rev()
                                .find(|(i, _)| i == id)
                                .map_or("", |(_, n)| n.as_str());
                            let (mut content, found) = result_text(&block["content"]);
                            images.extend(found);
                            if block["is_error"] == true {
                                content = format!("Error: {content}");
                            }
                            out.push(json!({"role": "tool", "tool_name": name,
                                            "content": content}));
                        }
                        _ => {}
                    }
                }
                if !text.is_empty() || !images.is_empty() {
                    let mut m = json!({"role": "user", "content": text});
                    if !images.is_empty() {
                        if text.is_empty() {
                            m["content"] = json!("Pictures from the tool results above.");
                        }
                        m["images"] = Value::Array(images);
                    }
                    out.push(m);
                }
            }
        }
    }
    out
}

/// The text of a tool result's `content`, and the base64 of the pictures in it.
fn result_text(content: &Value) -> (String, Vec<Value>) {
    match content {
        Value::String(text) => (text.clone(), Vec::new()),
        Value::Array(blocks) => {
            let mut text = String::new();
            let mut images = Vec::new();
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => text.push_str(block["text"].as_str().unwrap_or_default()),
                    Some("image") => images.push(block["source"]["data"].clone()),
                    _ => {}
                }
            }
            (text, images)
        }
        other => (other.to_string(), Vec::new()),
    }
}

impl Provider for Ollama {
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        // A model without sight ignores pictures without a word and would invent the sizes.
        let mut body = self.body(request);
        if request.messages.iter().any(has_picture) && self.sees_pictures() == Some(false) {
            if asked_with_picture(request.messages) {
                return Err(ProviderError::Input(format!(
                    "{} cannot see pictures. Choose a vision model in the agent's settings.",
                    self.model
                )));
            }
            drop_pictures(&mut body);
        }
        self.usage = None;
        let limit = self.time_left();
        let gave_up = || {
            ProviderError::Network(format!(
                "the model gave no full answer within {} seconds, so the request was given up. \
                 Check that Ollama is still working (`ollama ps`), or use a smaller model.",
                limit.as_secs()
            ))
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(limit))
            .build()
            .into();
        let mut post = agent
            .post(&self.chat)
            .header("content-type", "application/json");
        if let Some(key) = &self.key {
            post = post.header("authorization", format!("Bearer {}", key.expose()));
        }
        let sent = body.to_string();
        let sent_bytes = sent.len();
        // The limit runs from here, so the time taken is counted from here too.
        let mut response = post.send(sent).map_err(|e| {
            if matches!(e, ureq::Error::Timeout(_)) {
                return gave_up();
            }
            ProviderError::Network(self.clean(&format!(
                "{e}. Is Ollama running at {}?",
                self.chat.trim_end_matches("/api/chat")
            )))
        })?;
        let status = response.status().as_u16();
        let reader = response.body_mut().as_reader();
        if status != 200 {
            let mut text = String::new();
            let _ = reader.take(8192).read_to_string(&mut text);
            let mut message = error_message(&text);
            if status == 404 && message.contains("not found") {
                message = format!("{message} (install it with `ollama pull {}`)", self.model);
            }
            return Err(ProviderError::Api {
                status,
                message: self.clean(&message),
            });
        }
        let (reply, mut usage) =
            read_counted(BufReader::new(reader), on_text).map_err(|e| match e {
                ProviderError::Network(m) if m == TIMED_OUT => gave_up(),
                e => self.clean_error(e),
            })?;
        usage.sent_bytes = sent_bytes;
        self.usage = Some(usage);
        Ok(reply)
    }

    fn set_deadline(&mut self, deadline: Instant) {
        self.deadline = Some(deadline);
    }

    fn usage(&self) -> Option<Usage> {
        self.usage
    }
}

/// True if the person attached a picture to this message.
fn has_picture(message: &Message) -> bool {
    message.role == Role::User && message.content.iter().any(|b| b["type"] == "image")
}

/// True if the request being answered (the last message of the person that is not tool
/// results) has a picture attached.
fn asked_with_picture(messages: &[Message]) -> bool {
    messages
        .iter()
        .rev()
        .find(|m| m.role == Role::User && m.content.iter().all(|b| b["type"] != "tool_result"))
        .is_some_and(has_picture)
}

/// Takes the pictures out of a request body and says so where they were.
fn drop_pictures(body: &mut Value) {
    for message in body["messages"].as_array_mut().into_iter().flatten() {
        if let Some(object) = message.as_object_mut()
            && object.remove("images").is_some()
        {
            let text = object["content"].as_str().unwrap_or_default();
            let text = format!("{NO_PICTURE}\n{text}");
            object.insert("content".to_owned(), json!(text));
        }
    }
}

/// What `/api/show` says about sight: its `capabilities` list, if it has one.
pub fn can_see(shown: &Value) -> Option<bool> {
    let list = shown["capabilities"].as_array()?;
    Some(list.iter().any(|c| c == "vision"))
}

/// The message of an error body (`{"error": "..."}`), or the body.
fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.trim().chars().take(300).collect())
}

/// Folds the lines of an answer into the finished message.
pub fn read_stream(
    reader: impl BufRead,
    on_text: &mut dyn FnMut(&str),
) -> Result<Reply, ProviderError> {
    read_counted(reader, on_text).map(|(reply, _)| reply)
}

/// What [`read_counted`] says when the request's time ran out in the middle of the answer.
const TIMED_OUT: &str = "timeout";

/// True if reading stopped because of the request's time limit. It is the client's own error
/// that says so: measuring the time again here can come out a little short of the limit.
fn timed_out(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::TimedOut
        || error
            .get_ref()
            .and_then(|e| e.downcast_ref::<ureq::Error>())
            .is_some_and(|e| matches!(e, ureq::Error::Timeout(_)))
}

/// [`read_stream`], with the token counts of the last line.
fn read_counted(
    reader: impl BufRead,
    on_text: &mut dyn FnMut(&str),
) -> Result<(Reply, Usage), ProviderError> {
    let mut usage = Usage::default();
    let mut text = String::new();
    let mut calls: Vec<Value> = Vec::new();
    let mut done_reason = None;
    for line in reader.lines() {
        let line = line.map_err(|e| {
            ProviderError::Network(if timed_out(&e) {
                TIMED_OUT.to_owned()
            } else {
                e.to_string()
            })
        })?;
        if line.trim().is_empty() {
            continue;
        }
        let chunk: Value = serde_json::from_str(&line)
            .map_err(|e| ProviderError::Stream(format!("a line is not JSON: {e}")))?;
        if let Some(error) = chunk["error"].as_str() {
            return Err(ProviderError::Api {
                status: 0,
                message: error.to_owned(),
            });
        }
        if let Some(piece) = chunk["message"]["content"].as_str()
            && !piece.is_empty()
        {
            text.push_str(piece);
            on_text(piece);
        }
        for call in chunk["message"]["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
        {
            calls.push(tool_use(call));
        }
        if chunk["done"] == true {
            usage.prompt_tokens = chunk["prompt_eval_count"].as_u64().unwrap_or(0);
            usage.answer_tokens = chunk["eval_count"].as_u64().unwrap_or(0);
            done_reason = Some(chunk["done_reason"].as_str().unwrap_or("stop").to_owned());
            break;
        }
    }
    let reason =
        done_reason.ok_or_else(|| ProviderError::Stream("the stream ended early".into()))?;
    let mut content = Vec::new();
    if !text.is_empty() {
        content.push(json!({"type": "text", "text": text}));
    }
    let stop = if !calls.is_empty() {
        Stop::ToolUse
    } else {
        match reason.as_str() {
            "stop" => Stop::EndTurn,
            "length" => Stop::MaxTokens,
            other => Stop::Other(other.to_owned()),
        }
    };
    content.extend(calls);
    Ok((Reply { content, stop }, usage))
}

/// A `tool_use` block for one of Ollama's tool calls.
fn tool_use(call: &Value) -> Value {
    let function = &call["function"];
    let arguments = match &function["arguments"] {
        Value::Object(map) => Value::Object(map.clone()),
        // Some models send the arguments as text.
        Value::String(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| Value::Object(Map::new())),
        _ => Value::Object(Map::new()),
    };
    json!({
        "type": "tool_use",
        "id": format!("ollama_{}", NEXT_CALL.fetch_add(1, Ordering::Relaxed)),
        "name": function["name"].as_str().unwrap_or_default(),
        "input": arguments,
    })
}

/// The names of the models installed on the server at `host` (`GET /api/tags`), for the
/// settings and for the live test. `Err` says why not.
pub fn installed_models(host: &str, key: Option<&ApiKey>) -> Result<Vec<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let mut get = agent.get(format!("{}/api/tags", normalize_host(host)));
    if let Some(key) = key {
        get = get.header("authorization", format!("Bearer {}", key.expose()));
    }
    let clean = |text: &str| key.map_or_else(|| text.to_owned(), |k| redact(text, k));
    let mut response = get.call().map_err(|e| clean(&e.to_string()))?;
    if response.status().as_u16() != 200 {
        return Err(format!("the server answered {}", response.status()));
    }
    let mut text = String::new();
    response
        .body_mut()
        .as_reader()
        .take(1 << 20)
        .read_to_string(&mut text)
        .map_err(|e| clean(&e.to_string()))?;
    let body: Value = serde_json::from_str(&text).map_err(|e| clean(&e.to_string()))?;
    Ok(body["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_owned))
        .collect())
}

/// One model on a server, as the settings list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerModel {
    /// The name to enter as the model.
    pub name: String,
    /// Whether it can call tools, which the agent needs; `None` if the server does not say.
    pub tools: Option<bool>,
}

/// [`installed_models`], each with whether it can call tools (`POST /api/show`).
pub fn server_models(host: &str, key: Option<&ApiKey>) -> Result<Vec<ServerModel>, String> {
    let names = installed_models(host, key)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let url = format!("{}/api/show", normalize_host(host));
    let tools = |name: &str| -> Option<bool> {
        let mut post = agent.post(&url).header("content-type", "application/json");
        if let Some(key) = key {
            post = post.header("authorization", format!("Bearer {}", key.expose()));
        }
        let mut response = post.send(json!({ "model": name }).to_string()).ok()?;
        let mut text = String::new();
        response
            .body_mut()
            .as_reader()
            .take(1 << 22)
            .read_to_string(&mut text)
            .ok()?;
        let shown: Value = serde_json::from_str(&text).ok()?;
        let list = shown["capabilities"].as_array()?;
        Some(list.iter().any(|c| c == "tools"))
    };
    Ok(names
        .into_iter()
        .map(|name| ServerModel {
            tools: tools(&name),
            name,
        })
        .collect())
}

/// Makes [`Ollama`] providers with the optional key of a [`KeyStore`].
pub struct OllamaFactory {
    keys: Arc<dyn KeyStore>,
    host: String,
    model: String,
    thinking: bool,
    short_tools: bool,
}

impl OllamaFactory {
    /// `model` at `host`, with the key of `keys` (if it holds one) read when a turn starts.
    pub fn new(keys: Arc<dyn KeyStore>, host: &str, model: &str) -> OllamaFactory {
        OllamaFactory {
            keys,
            host: normalize_host(host),
            model: model.trim().to_owned(),
            thinking: false,
            short_tools: true,
        }
    }

    /// See [`Ollama::with_short_tools`]; on unless switched off.
    #[must_use]
    pub fn with_short_tools(mut self, short: bool) -> OllamaFactory {
        self.short_tools = short;
        self
    }

    /// See [`Ollama::with_thinking`]; off unless switched on.
    #[must_use]
    pub fn with_thinking(mut self, thinking: bool) -> OllamaFactory {
        self.thinking = thinking;
        self
    }
}

impl ProviderFactory for OllamaFactory {
    fn name(&self) -> String {
        format!("Ollama · {}", self.model)
    }

    fn reads_pdf(&self) -> bool {
        false
    }

    fn ready(&self) -> Result<(), String> {
        if self.model.is_empty() {
            Err("Enter the name of an Ollama model in the agent's settings.".to_owned())
        } else {
            Ok(())
        }
    }

    fn make(&self) -> Result<Box<dyn Provider>, String> {
        self.ready()?;
        Ok(Box::new(
            Ollama::new(
                &self.host,
                &self.model,
                // The key is optional, so a keychain that cannot be read counts as no key
                // (#278). A server that needs one says so.
                self.keys.get().ok().flatten(),
            )
            .with_thinking(self.thinking)
            .with_short_tools(self.short_tools),
        ))
    }
}

#[cfg(test)]
mod factory_tests {
    use super::*;
    use crate::keys::ApiKey;

    struct NoKeychain;

    impl KeyStore for NoKeychain {
        fn get(&self) -> Result<Option<ApiKey>, String> {
            Err("the keychain is not available".to_owned())
        }
        fn set(&self, _: &ApiKey) -> Result<(), String> {
            Err("the keychain is not available".to_owned())
        }
        fn delete(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_local_model_works_without_a_keychain() {
        let factory = OllamaFactory::new(Arc::new(NoKeychain), "localhost:11434", "qwen");
        assert!(factory.make().is_ok());
    }
}
