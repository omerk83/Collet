//! The model behind the agent: what a provider is, and a scripted one for tests.
//!
//! A [`Provider`] takes the conversation so far and the tools and gives back the model's next
//! message, streaming its text as it arrives. The history is kept as Anthropic content blocks
//! (`text`, `tool_use`, `tool_result`, `thinking`) in the form the Messages API takes them,
//! because a model that thinks needs its own blocks passed back unchanged. [`crate::claude`]
//! is the real provider; [`Scripted`] plays a fixed list of replies, so the window's tests
//! never touch the network.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Tool;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The person, or the results of tool calls.
    User,
    /// The model.
    Assistant,
}

impl Role {
    /// The word the Messages API uses.
    pub fn name(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// One message of the history: a role and its content blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Who wrote it.
    pub role: Role,
    /// The blocks, as the Messages API has them.
    pub content: Vec<Value>,
}

impl Message {
    /// A message of the person: plain text.
    pub fn user(text: &str) -> Message {
        Message {
            role: Role::User,
            content: vec![json!({"type": "text", "text": text})],
        }
    }

    /// A message of the model: plain text.
    pub fn assistant(text: &str) -> Message {
        Message {
            role: Role::Assistant,
            content: vec![json!({"type": "text", "text": text})],
        }
    }
}

/// What a provider is asked.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The system prompt.
    pub system: &'a str,
    /// The tools the model may call.
    pub tools: &'a [Tool],
    /// The conversation so far; the last message is the person's or holds tool results.
    pub messages: &'a [Message],
}

/// Why the model stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// It has said what it wanted to say.
    EndTurn,
    /// It wants tools run and their results back.
    ToolUse,
    /// It ran out of room to write.
    MaxTokens,
    /// It declined.
    Refusal,
    /// Anything else the API names.
    Other(String),
}

/// One tool call the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// The call's id; the result must carry it.
    pub id: String,
    /// The tool's name.
    pub name: String,
    /// The arguments.
    pub arguments: Value,
}

/// The model's message.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// Its blocks, verbatim.
    pub content: Vec<Value>,
    /// Why it stopped.
    pub stop: Stop,
}

impl Reply {
    /// A reply of text only.
    pub fn say(text: &str) -> Reply {
        Reply {
            content: vec![json!({"type": "text", "text": text})],
            stop: Stop::EndTurn,
        }
    }

    /// A reply that says `text` and calls tools: `(id, name, arguments)`.
    pub fn call(text: &str, calls: &[(&str, &str, Value)]) -> Reply {
        let mut content = Vec::new();
        if !text.is_empty() {
            content.push(json!({"type": "text", "text": text}));
        }
        for (id, name, arguments) in calls {
            content.push(json!({"type": "tool_use", "id": id, "name": name, "input": arguments}));
        }
        Reply {
            content,
            stop: Stop::ToolUse,
        }
    }

    /// The text blocks, joined.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("")
    }

    /// The tool calls, in order.
    pub fn tool_calls(&self) -> Vec<ToolCall> {
        self.content
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| ToolCall {
                id: b["id"].as_str().unwrap_or_default().to_owned(),
                name: b["name"].as_str().unwrap_or_default().to_owned(),
                arguments: b["input"].clone(),
            })
            .collect()
    }
}

/// Why a provider could not answer. The text never holds the API key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// No connection, or the connection broke.
    #[error("cannot reach the model: {0}")]
    Network(String),
    /// The service answered with an error.
    #[error("the model service refused the request ({status}): {message}")]
    Api {
        /// The HTTP status.
        status: u16,
        /// What it said.
        message: String,
    },
    /// The answer did not make sense.
    #[error("the model's answer could not be read: {0}")]
    Stream(String),
    /// The request holds something this model cannot take.
    #[error("{0}")]
    Input(String),
}

/// A model that answers one request at a time.
pub trait Provider: Send {
    /// The model's next message for `request`. `on_text` gets every piece of text as it
    /// arrives, before this returns.
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError>;

    /// Gives up on a request that is still unanswered at `deadline`. A provider that cannot
    /// break off a request ignores this.
    fn set_deadline(&mut self, deadline: Instant) {
        let _ = deadline;
    }

    /// What the last request cost, where the provider measures it.
    fn usage(&self) -> Option<Usage> {
        None
    }
}

/// The size of one request and its answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Bytes of the request sent.
    pub sent_bytes: usize,
    /// Tokens of the prompt that the server worked through.
    pub prompt_tokens: u64,
    /// Tokens of the answer, thinking included.
    pub answer_tokens: u64,
}

/// Makes the provider of a turn, so that a changed key or model applies to the next request.
pub trait ProviderFactory: Send + Sync {
    /// Who answers, for the panel's header (`Claude · claude-opus-5-5`).
    fn name(&self) -> String;
    /// `Err` with a sentence for the person if no provider can be made yet (no key).
    fn ready(&self) -> Result<(), String>;
    /// False if this provider's models take pictures only, no PDF files.
    fn reads_pdf(&self) -> bool {
        true
    }
    /// A provider for one turn.
    fn make(&self) -> Result<Box<dyn Provider>, String>;
}

/// One step of a script: a fixed reply, or one made from the request (to use the ids that
/// earlier tool calls gave back).
pub type Step = Box<dyn FnMut(&Request<'_>) -> Reply + Send>;

/// Plays a list of replies, one per request, then says it is finished.
pub struct Scripted {
    replies: VecDeque<Step>,
    gate: Option<Receiver<()>>,
    seen: Arc<Mutex<Vec<Seen>>>,
    first: bool,
}

/// What a scripted provider was asked, for tests.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    /// The system prompt.
    pub system: String,
    /// The names of the tools offered.
    pub tools: Vec<String>,
    /// How many messages the history had.
    pub messages: usize,
}

impl Scripted {
    /// A provider that plays `replies`.
    pub fn new(replies: Vec<Reply>) -> Scripted {
        let steps = replies
            .into_iter()
            .map(|reply| Box::new(move |_: &Request<'_>| reply.clone()) as Step)
            .collect();
        Scripted::from_steps(steps)
    }

    /// A provider that plays `steps`, each made from the request it answers.
    pub fn from_steps(steps: Vec<Step>) -> Scripted {
        Scripted {
            replies: steps.into(),
            gate: None,
            seen: Arc::default(),
            first: true,
        }
    }

    /// Waits for a message on `gate` before every reply but the first, so that a test can
    /// look at the window between two steps of a turn.
    pub fn gated(mut self, gate: Receiver<()>) -> Scripted {
        self.gate = Some(gate);
        self
    }

    fn share(mut self, seen: Arc<Mutex<Vec<Seen>>>) -> Scripted {
        self.seen = seen;
        self
    }
}

impl Provider for Scripted {
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Seen {
                system: request.system.to_owned(),
                tools: request.tools.iter().map(|t| t.name.clone()).collect(),
                messages: request.messages.len(),
            });
        if !std::mem::take(&mut self.first)
            && let Some(gate) = &self.gate
        {
            gate.recv_timeout(Duration::from_secs(20))
                .map_err(|_| ProviderError::Network("the script's gate stayed shut".into()))?;
        }
        let reply = match self.replies.pop_front() {
            Some(mut step) => step(request),
            None => Reply::say("(The script has no more replies.)"),
        };
        let text = reply.text();
        if !text.is_empty() {
            on_text(&text);
        }
        Ok(reply)
    }
}

/// A factory of scripted providers: the first request of the panel gets the first script,
/// the second request the second, and so on.
#[derive(Clone, Default)]
pub struct ScriptedFactory {
    scripts: Arc<Mutex<VecDeque<Scripted>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl ScriptedFactory {
    /// A factory with no scripts yet.
    pub fn new() -> ScriptedFactory {
        ScriptedFactory::default()
    }

    /// Adds the script of the next request.
    pub fn push(&self, script: Scripted) {
        let script = script.share(Arc::clone(&self.seen));
        self.scripts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(script);
    }

    /// Every request the providers of this factory were asked, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl ProviderFactory for ScriptedFactory {
    fn name(&self) -> String {
        "Scripted".to_owned()
    }

    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn make(&self) -> Result<Box<dyn Provider>, String> {
        let script = self
            .scripts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or_else(|| Scripted::new(Vec::new()).share(Arc::clone(&self.seen)));
        Ok(Box::new(script))
    }
}
