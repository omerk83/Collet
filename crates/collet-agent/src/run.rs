//! One request of the agent: the loop between the model and the tools.
//!
//! A [`Run`] is a thread that asks the provider for a message, hands the model's tool calls
//! to the window one by one, puts the results into the history and asks again, until the
//! model has nothing more to call. The window's session lives on the interface thread, so
//! the thread does not touch it: it sends an [`Event::Call`] and waits for [`Run::answer`].
//! Tools of a [`ToolHost`] (the pilot) are the one exception, they run on the thread itself.
//! [`Run::stop`] ends the run at the next step, and dropping a run stops it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

use crate::host::ToolHost;
use crate::provider::{Message, Provider, ProviderError, Request, Role, Stop};
use crate::{Tool, ToolResult};

/// The most steps (messages from the model) one request may take.
pub const MAX_STEPS: usize = 40;

/// What a run tells the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A piece of the model's text.
    Text(String),
    /// The model calls a tool of the window; answer with [`Run::answer`].
    Call {
        /// The call's id.
        id: String,
        /// The tool.
        tool: String,
        /// The arguments.
        arguments: Value,
    },
    /// The model called a tool of the host, and this is what came back.
    HostCall {
        /// The tool.
        tool: String,
        /// What it answered.
        result: ToolResult,
    },
    /// The model is done. `history` is the conversation including this request.
    Done {
        /// The whole conversation.
        history: Vec<Message>,
        /// Why the model stopped.
        stop: Stop,
    },
    /// The model used up the steps of [`Setup::max_steps`] and still wanted to go on.
    /// Every call it made has been answered; nothing more will come.
    OutOfSteps,
    /// The run broke off; nothing more will come.
    Failed(String),
}

/// What a run needs to start.
pub struct Setup {
    /// The system prompt.
    pub system: String,
    /// The tools of the window the model may call.
    pub tools: Vec<Tool>,
    /// The conversation before this request.
    pub history: Vec<Message>,
    /// The person's request.
    pub request: String,
    /// The blocks of the files attached to it ([`crate::attach::Attachment::block`]).
    pub attachments: Vec<Value>,
    /// Tools the run answers itself, if any.
    pub host: Option<Box<dyn ToolHost>>,
    /// Called after every event, so that the window wakes up.
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// The most messages from the model, usually [`MAX_STEPS`].
    pub max_steps: usize,
}

/// A request in progress.
pub struct Run {
    events: Receiver<Event>,
    answers: Sender<(String, ToolResult)>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Run {
    /// Starts the thread.
    pub fn start(mut provider: Box<dyn Provider>, setup: Setup) -> Run {
        let (events_tx, events) = channel();
        let (answers, answers_rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("collet-agent".to_owned())
            .spawn(move || {
                let wake = Arc::clone(&setup.wake);
                let send = move |event: Event| {
                    let sent = events_tx.send(event).is_ok();
                    wake();
                    sent
                };
                let outcome = turn(provider.as_mut(), setup, &flag, &send, &answers_rx);
                if let Err(message) = outcome
                    && !flag.load(Ordering::Relaxed)
                {
                    send(Event::Failed(message));
                }
            })
            .ok();
        Run {
            events,
            answers,
            stop,
            handle,
        }
    }

    /// The next event, if one is waiting.
    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// The window's answer to an [`Event::Call`].
    pub fn answer(&self, id: &str, result: ToolResult) {
        let _ = self.answers.send((id.to_owned(), result));
    }

    /// Ends the run at its next step. Events that are already waiting stay readable.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// True once the thread has ended.
    pub fn finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The loop itself.
fn turn(
    provider: &mut dyn Provider,
    mut setup: Setup,
    stop: &AtomicBool,
    send: &dyn Fn(Event) -> bool,
    answers: &Receiver<(String, ToolResult)>,
) -> Result<(), String> {
    let mut history = std::mem::take(&mut setup.history);
    let mut request = Message::user(&setup.request);
    // Files before the words about them, as the service recommends.
    request
        .content
        .splice(0..0, std::mem::take(&mut setup.attachments));
    history.push(request);
    let mut host = setup.host.take();
    let mut tools = setup.tools.clone();
    if let Some(host) = &host {
        tools.extend(host.tools());
    }
    for _ in 0..setup.max_steps {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let request = Request {
            system: &setup.system,
            tools: &tools,
            messages: &history,
        };
        let reply = provider
            .complete(&request, &mut |piece| {
                send(Event::Text(piece.to_owned()));
            })
            .map_err(|e: ProviderError| e.to_string())?;
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        history.push(Message {
            role: Role::Assistant,
            content: reply.content.clone(),
        });
        let calls = reply.tool_calls();
        if reply.stop != Stop::ToolUse || calls.is_empty() {
            send(Event::Done {
                history,
                stop: reply.stop,
            });
            return Ok(());
        }
        let mut results = Vec::new();
        for call in calls {
            let hosted = host
                .as_ref()
                .is_some_and(|h| h.tools().iter().any(|t| t.name == call.name));
            let result = if hosted {
                let result = host
                    .as_mut()
                    .map(|h| h.call(&call.name, call.arguments.clone()))
                    .unwrap_or_else(|| ToolResult::error("no_host", "no host"));
                send(Event::HostCall {
                    tool: call.name.clone(),
                    result: result.clone(),
                });
                result
            } else {
                send(Event::Call {
                    id: call.id.clone(),
                    tool: call.name.clone(),
                    arguments: call.arguments.clone(),
                });
                wait_for(&call.id, stop, answers)?
            };
            results.push(tool_result(&call.id, &result));
        }
        history.push(Message {
            role: Role::User,
            content: results,
        });
    }
    send(Event::OutOfSteps);
    Ok(())
}

/// The `tool_result` block for a call. Pictures follow the text as image blocks.
fn tool_result(id: &str, result: &ToolResult) -> Value {
    let content = if result.images.is_empty() {
        json!(result.value.to_string())
    } else {
        let mut blocks = vec![json!({"type": "text", "text": result.value.to_string()})];
        for image in &result.images {
            blocks.push(json!({
                "type": "image",
                "source": {"type": "base64", "media_type": image.media_type, "data": image.base64()},
            }));
        }
        Value::Array(blocks)
    };
    json!({
        "type": "tool_result",
        "tool_use_id": id,
        "content": content,
        "is_error": result.is_error,
    })
}

/// Waits for the window's answer to call `id`; `Ok` with an error result if stopped.
fn wait_for(
    id: &str,
    stop: &AtomicBool,
    answers: &Receiver<(String, ToolResult)>,
) -> Result<ToolResult, String> {
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".to_owned());
        }
        match answers.recv_timeout(Duration::from_millis(50)) {
            Ok((answered, result)) if answered == id => return Ok(result),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the window closed".to_owned()),
        }
    }
}
