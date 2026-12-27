//! Starting a plugin, calling one command and stopping it.

use collet_core::process::hide_console;
use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::manifest::Plugin;

/// How long the host waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// For the plugin to answer `initialize`.
    pub start: Duration,
    /// For the command to finish, from the moment it is sent.
    pub call: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            start: Duration::from_secs(10),
            call: Duration::from_secs(60),
        }
    }
}

/// Why a call did not give a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The program could not be started.
    Start(String),
    /// The process ended before it answered.
    Crashed(String),
    /// It did not answer in time and was stopped.
    TimedOut(String),
    /// It sent something that is not the protocol.
    Protocol(String),
    /// It answered with an error of its own.
    Refused(String),
    /// The person cancelled.
    Cancelled,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Start(m) => write!(f, "could not start: {m}"),
            Failure::Crashed(m) => write!(f, "stopped working: {m}"),
            Failure::TimedOut(m) => write!(f, "did not answer: {m}"),
            Failure::Protocol(m) => write!(f, "sent something that is not the protocol: {m}"),
            Failure::Refused(m) => write!(f, "reported an error: {m}"),
            Failure::Cancelled => write!(f, "cancelled"),
        }
    }
}

/// Commands a plugin asks to have run.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// What the undo step is called.
    pub label: String,
    /// Command names with parameters, in order.
    pub commands: Vec<(String, Value)>,
}

/// What a finished call gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The command's result.
    pub result: Value,
    /// What the plugin proposed while it ran. The host has not run any of it.
    pub proposals: Vec<Proposal>,
    /// What the plugin wrote to its error output (the last few kilobytes).
    pub log: String,
}

const LOG_LIMIT: usize = 8 * 1024;
const SLICE: Duration = Duration::from_millis(25);
/// How long a crash report waits for the rest of the error output.
const LOG_WAIT: Duration = Duration::from_secs(1);

enum Line {
    Text(String),
    End,
}

/// A running plugin process. Dropping it stops the process.
struct Running {
    child: Child,
    writer: Option<Sender<String>>,
    lines: Receiver<Line>,
    log: Arc<Mutex<String>>,
    /// Closes when the whole error output is in `log`.
    log_done: Receiver<()>,
    next_id: u64,
}

impl Running {
    fn start(plugin: &Plugin) -> Result<Running, Failure> {
        let program = plugin.program();
        let mut child = hide_console(&mut Command::new(&program))
            .args(&plugin.manifest.args)
            .current_dir(&plugin.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Failure::Start(format!("{}: {e}", program.display())))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
            let _ = child.kill();
            return Err(Failure::Start("no pipes".into()));
        };
        // Writing happens on its own thread: a plugin that does not read must not block the
        // host.
        let (writer, to_write) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for text in to_write {
                if stdin.write_all(text.as_bytes()).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        });
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(text) => {
                        if send.send(Line::Text(text)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = send.send(Line::End);
        });
        let log = Arc::new(Mutex::new(String::new()));
        let sink = Arc::clone(&log);
        let (done, log_done) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            // Dropped when this thread ends; nothing is ever sent.
            let _done = done;
            let mut text = String::new();
            let mut reader = BufReader::new(stderr);
            let mut buffer = [0u8; 1024];
            while let Ok(n) = reader.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                if text.len() > LOG_LIMIT {
                    let mut cut = text.len() - LOG_LIMIT;
                    while !text.is_char_boundary(cut) {
                        cut += 1;
                    }
                    text.drain(..cut);
                }
                *sink.lock().unwrap_or_else(PoisonError::into_inner) = text.clone();
            }
        });
        Ok(Running {
            child,
            writer: Some(writer),
            lines,
            log,
            log_done,
            next_id: 1,
        })
    }

    fn log(&self) -> String {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .trim()
            .to_owned()
    }

    fn send(&mut self, message: &Value) -> Result<(), Failure> {
        let mut text = message.to_string();
        text.push('\n');
        match &self.writer {
            Some(writer) if writer.send(text).is_ok() => Ok(()),
            _ => Err(self.crashed()),
        }
    }

    /// The failure for a process that has gone: its exit status and what it said.
    fn crashed(&mut self) -> Failure {
        // The end of the output can come a moment before the status.
        let deadline = Instant::now() + Duration::from_millis(500);
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break Some(status.to_string()),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(SLICE / 5),
                _ => break None,
            }
        };
        let mut text = status.unwrap_or_else(|| "its output closed".to_owned());
        // The process can be gone before what it said has been read here. Waiting is bounded:
        // a process the plugin started may keep the error output open.
        let _ = self.log_done.recv_timeout(LOG_WAIT);
        let log = self.log();
        if !log.is_empty() {
            text.push_str(&format!("; it said: {log}"));
        }
        Failure::Crashed(text)
    }

    /// The next message, waiting until `deadline`.
    fn receive(
        &mut self,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<Option<Value>, Failure> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Failure::Cancelled);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            match self.lines.recv_timeout(SLICE.min(deadline - now)) {
                Ok(Line::Text(text)) => {
                    if text.trim().is_empty() {
                        continue;
                    }
                    let shown: String = text.chars().take(120).collect();
                    return match serde_json::from_str::<Value>(&text) {
                        Ok(value) if value.is_object() => Ok(Some(value)),
                        _ => Err(Failure::Protocol(format!("`{shown}`"))),
                    };
                }
                Ok(Line::End) | Err(RecvTimeoutError::Disconnected) => return Err(self.crashed()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Calls `method` and waits for its answer, serving what the plugin asks meanwhile.
    fn call(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
        model: &Value,
        proposals: &mut Vec<Proposal>,
        cancel: &AtomicBool,
    ) -> Result<Value, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + timeout;
        loop {
            let Some(message) = self.receive(deadline, cancel)? else {
                return Err(Failure::TimedOut(format!(
                    "`{method}` took longer than {} s",
                    timeout.as_secs_f32()
                )));
            };
            if let Some(asked) = message.get("method").and_then(Value::as_str) {
                let reply_to = message.get("id").cloned();
                let outcome = serve(asked, message.get("params"), model, proposals);
                if let Some(request) = reply_to {
                    let answer = match outcome {
                        Ok(result) => json!({"jsonrpc": "2.0", "id": request, "result": result}),
                        Err((code, text)) => json!({"jsonrpc": "2.0", "id": request,
                            "error": {"code": code, "message": text}}),
                    };
                    self.send(&answer)?;
                }
                continue;
            }
            if message.get("id") != Some(&json!(id)) {
                return Err(Failure::Protocol(format!(
                    "an answer to a call that was not made: {message}"
                )));
            }
            if let Some(error) = message.get("error") {
                let text = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or_else(|| error.to_string(), str::to_owned);
                return Err(Failure::Refused(text));
            }
            return message
                .get("result")
                .cloned()
                .ok_or_else(|| Failure::Protocol("an answer without `result`".into()));
        }
    }

    fn stop(&mut self) {
        // Politely first: closing its input and saying so lets a plugin clean up.
        if let Some(writer) = self.writer.take() {
            let _ = writer.send(json!({"jsonrpc": "2.0", "method": "shutdown"}).to_string() + "\n");
        }
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(SLICE / 5);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What the host answers when a plugin asks.
fn serve(
    method: &str,
    params: Option<&Value>,
    model: &Value,
    proposals: &mut Vec<Proposal>,
) -> Result<Value, (i64, String)> {
    match method {
        "model/read" => Ok(model.clone()),
        "commands/propose" => {
            let bad = |text: &str| (-32602, text.to_owned());
            let params = params.ok_or_else(|| bad("`commands/propose` needs parameters"))?;
            let label = params
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("Plugin change")
                .to_owned();
            let list = params
                .get("commands")
                .and_then(Value::as_array)
                .filter(|l| !l.is_empty())
                .ok_or_else(|| bad("`commands` must be a list with at least one command"))?;
            let mut commands = Vec::new();
            for item in list {
                let name = item
                    .get("command")
                    .and_then(Value::as_str)
                    .ok_or_else(|| bad("each command needs a `command` name"))?;
                let given = item.get("params").cloned().unwrap_or_else(|| json!({}));
                commands.push((name.to_owned(), given));
            }
            let accepted = commands.len();
            proposals.push(Proposal { label, commands });
            Ok(json!({"accepted": accepted}))
        }
        // A note for the log; nothing to answer.
        "log" => Ok(Value::Null),
        other => Err((-32601, format!("the host has no method `{other}`"))),
    }
}

/// Starts `plugin`, runs its command `command` with `params`, and stops it. `model` is what
/// the plugin gets when it asks for the model (see [`crate::read_model`]). `cancel` ends the
/// call early. The process is gone when this returns, whatever happened.
pub fn run(
    plugin: &Plugin,
    command: &str,
    params: Value,
    model: &Value,
    limits: Limits,
    cancel: &AtomicBool,
) -> Result<Outcome, Failure> {
    let mut process = Running::start(plugin)?;
    let mut proposals = Vec::new();
    process.call(
        "initialize",
        json!({"protocol": crate::PROTOCOL, "host": "collet"}),
        limits.start,
        model,
        &mut proposals,
        cancel,
    )?;
    let result = process.call(
        "command/run",
        json!({"command": command, "params": params}),
        limits.call,
        model,
        &mut proposals,
        cancel,
    )?;
    let log = process.log();
    Ok(Outcome {
        result,
        proposals,
        log,
    })
}
