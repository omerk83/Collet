//! The plate request of the agent tests, run on both providers against a mock server (no
//! network, no model): Claude's Messages API as a stream of events, Ollama's chat API as lines
//! of JSON. The same recorded steps must give the same cards and the same one undo step. Also:
//! the optional Ollama key travels as a header and nowhere else, a server that is down or lacks
//! the model says so, and the settings dialog's choice is kept. A live run against a real
//! Ollama is at the end; it is skipped when none answers.

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use collet_agent::claude::Claude;
use collet_agent::keys::{ApiKey, KeyStore, MemoryKeys};
use collet_agent::ollama::{OllamaFactory, installed_models};
use collet_agent::provider::{Message, Provider, ProviderFactory, Reply, Request, Role, Step};
use collet_ui::App;
use collet_ui::agent::{Item, Status};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::plate::{plate_script, until};
use crate::common::{harness, history, project};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Api {
    Claude,
    Ollama,
}

/// What the mock server saw of one request.
#[derive(Clone, Debug)]
struct Seen {
    headers: String,
    body: Value,
}

/// A server on a free port that answers each request with the next step, in the form of `api`.
struct Mock {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Mock {
    fn start(api: Api, steps: Vec<Step>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let log = Arc::clone(&seen);
        let steps = Mutex::new(std::collections::VecDeque::from(steps));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let Some((headers, body)) = read_request(&stream) else {
                    continue;
                };
                let request = body.clone();
                log.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(Seen { headers, body });
                let next = steps
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop_front();
                let reply = next.map(|mut step| {
                    let messages = history_of(api, &request);
                    step(&Request {
                        system: "",
                        tools: &[],
                        messages: &messages,
                    })
                });
                respond(
                    stream,
                    api,
                    &reply.unwrap_or_else(|| Reply::say("(no more)")),
                );
            }
        });
        Mock { url, seen }
    }

    /// A server that answers every request with `status` and `body`.
    fn failing(status: u16, body: &str) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let body = body.to_owned();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = read_request(&stream);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{body}"
                );
            }
        });
        Mock {
            url,
            seen: Arc::default(),
        }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The headers (lower case) and the JSON body of a request.
fn read_request(mut stream: &TcpStream) -> Option<(String, Value)> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
        let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let headers = String::from_utf8_lossy(&data[..end]).to_lowercase();
        let length = headers
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(0);
        while data.len() < end + 4 + length {
            let n = stream.read(&mut chunk).ok()?;
            if n == 0 {
                return None;
            }
            data.extend_from_slice(&chunk[..n]);
        }
        let body = serde_json::from_slice(&data[end + 4..end + 4 + length]).ok()?;
        return Some((headers, body));
    }
}

/// The request's history in the Messages API's form, whichever API it came in.
fn history_of(api: Api, body: &Value) -> Vec<Message> {
    let list = body["messages"].as_array().cloned().unwrap_or_default();
    if api == Api::Claude {
        return list
            .iter()
            .map(|m| Message {
                role: if m["role"] == "user" {
                    Role::User
                } else {
                    Role::Assistant
                },
                content: m["content"].as_array().cloned().unwrap_or_default(),
            })
            .collect();
    }
    // Ollama: tool calls have no ids, so they get `m1`, `m2` … in order.
    let mut out: Vec<Message> = Vec::new();
    let (mut calls, mut results) = (0, 0);
    for m in list.iter().filter(|m| m["role"] != "system") {
        match m["role"].as_str() {
            Some("assistant") => {
                let mut content = vec![json!({"type": "text", "text": m["content"]})];
                for call in m["tool_calls"].as_array().into_iter().flatten() {
                    calls += 1;
                    content.push(json!({"type": "tool_use", "id": format!("m{calls}"),
                        "name": call["function"]["name"], "input": call["function"]["arguments"]}));
                }
                out.push(Message {
                    role: Role::Assistant,
                    content,
                });
            }
            Some("tool") => {
                results += 1;
                let block = json!({"type": "tool_result", "tool_use_id": format!("m{results}"),
                                   "content": m["content"]});
                match out.last_mut() {
                    Some(last) if last.role == Role::User => last.content.push(block),
                    _ => out.push(Message {
                        role: Role::User,
                        content: vec![block],
                    }),
                }
            }
            _ => out.push(Message::user(m["content"].as_str().unwrap_or_default())),
        }
    }
    out
}

/// Writes `reply` as the stream `api` sends, then closes the connection.
fn respond(mut stream: TcpStream, api: Api, reply: &Reply) {
    let mut out = String::new();
    match api {
        Api::Claude => {
            let mut push = |event: Value| out.push_str(&format!("data: {event}\n\n"));
            for (index, block) in reply.content.iter().enumerate() {
                if block["type"] == "text" {
                    push(json!({"type": "content_block_start", "index": index,
                                "content_block": {"type": "text", "text": ""}}));
                    push(json!({"type": "content_block_delta", "index": index,
                                "delta": {"type": "text_delta", "text": block["text"]}}));
                } else {
                    push(json!({"type": "content_block_start", "index": index,
                        "content_block": {"type": "tool_use", "id": block["id"],
                                          "name": block["name"], "input": {}}}));
                    push(json!({"type": "content_block_delta", "index": index,
                        "delta": {"type": "input_json_delta",
                                  "partial_json": block["input"].to_string()}}));
                }
                push(json!({"type": "content_block_stop", "index": index}));
            }
            let stop = if reply.tool_calls().is_empty() {
                "end_turn"
            } else {
                "tool_use"
            };
            push(json!({"type": "message_delta", "delta": {"stop_reason": stop}}));
        }
        Api::Ollama => {
            let mut push = |line: Value| out.push_str(&format!("{line}\n"));
            for block in &reply.content {
                if block["type"] == "text" {
                    push(
                        json!({"message": {"role": "assistant", "content": block["text"]},
                                "done": false}),
                    );
                } else {
                    push(json!({"message": {"role": "assistant", "content": "",
                        "tool_calls": [{"function": {"name": block["name"],
                                                     "arguments": block["input"]}}]},
                        "done": false}));
                }
            }
            push(json!({"message": {"role": "assistant", "content": ""},
                        "done": true, "done_reason": "stop"}));
        }
    }
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\nconnection: close\r\n\r\n{out}"
    );
}

/// Claude at the mock's address (the real factory has no other address).
struct ClaudeAt(String);

impl ProviderFactory for ClaudeAt {
    fn name(&self) -> String {
        "Claude · mock".into()
    }
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn make(&self) -> Result<Box<dyn Provider>, String> {
        Ok(Box::new(Claude::at(
            ApiKey::new("sk-ant-test"),
            "claude-mock",
            &format!("{}/v1/messages", self.0),
        )))
    }
}

fn factory(api: Api, mock: &Mock, keys: Arc<dyn KeyStore>) -> Arc<dyn ProviderFactory> {
    match api {
        Api::Claude => Arc::new(ClaudeAt(mock.url.clone())),
        Api::Ollama => Arc::new(OllamaFactory::new(keys, &mock.url, "mock-model")),
    }
}

fn ready(name: &str, api: Api, mock: &Mock) -> (Harness<'static, App>, std::path::PathBuf) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    harness.state_mut().agent_mut().use_provider(factory(
        api,
        mock,
        Arc::new(MemoryKeys::default()),
    ));
    harness.run_ok();
    (harness, folder)
}

fn ask(harness: &mut Harness<'_, App>, request: &str) {
    harness.state_mut().agent_mut().draft = request.to_owned();
    harness.run_ok();
    harness.get_by_label("Send").click();
    harness.run_ok();
}

fn review(harness: &mut Harness<'_, App>) {
    until(harness, "the change to wait for review", |app| {
        app.agent().status == Status::Review
    });
    // The status changes after the panel is drawn: one more frame shows its buttons.
    harness.run_ok();
}

fn on_both(name: &str, check: impl Fn(&str, Api)) {
    for (api, tag) in [(Api::Claude, "claude"), (Api::Ollama, "ollama")] {
        check(&format!("{name}-{tag}"), api);
    }
}

#[test]
fn the_plate_request_gives_the_same_cards_and_one_undo_step_on_both_providers() {
    on_both("prov-accept", |name, api| {
        let mock = Mock::start(api, plate_script());
        let (mut harness, folder) = ready(name, api, &mock);
        let (steps, digest) = history(&harness);
        ask(&mut harness, "Make a 30 x 20 x 5 plate");
        review(&mut harness);

        let agent = harness.state().agent();
        assert!(
            matches!(&agent.items[1], Item::Agent { plan: true, text } if text.contains("1. Make a part")),
            "{api:?}"
        );
        let labels: Vec<_> = agent.cards().iter().map(|c| c.tool.as_str()).collect();
        assert_eq!(labels, ["part_create", "feature_create", "feature_create"]);
        assert!(agent.cards().iter().all(|c| c.error.is_none() && c.changes));
        assert!(agent.agent_text().contains("3000"));
        assert_eq!(
            history(&harness),
            (steps, digest.clone()),
            "{api:?}: not yet"
        );

        // The model was offered the tool layer and told to build features.
        let first = &mock.seen()[0].body;
        let tools = match api {
            Api::Claude => first["tools"].as_array().expect("tools").len(),
            Api::Ollama => first["tools"].as_array().expect("tools").len(),
        };
        assert!(tools > 5, "{api:?}: {tools} tools");
        if api == Api::Ollama {
            assert_eq!(first["options"]["num_ctx"], 32_768);
            assert!(
                first["messages"][0]["content"]
                    .as_str()
                    .is_some_and(|s| s.contains("feature tree"))
            );
        }

        harness.get_by_label("Accept").click();
        harness.run_ok();
        let (after, changed) = history(&harness);
        assert_eq!(after, steps + 1, "{api:?}: one undo step");
        assert_ne!(changed, digest);
        let _ = std::fs::remove_dir_all(&folder);
    });
}

#[test]
fn reject_leaves_the_model_as_it_was_on_both_providers() {
    on_both("prov-reject", |name, api| {
        let mock = Mock::start(api, plate_script());
        let (mut harness, folder) = ready(name, api, &mock);
        let before = history(&harness);
        ask(&mut harness, "Make a 30 x 20 x 5 plate");
        review(&mut harness);
        harness.get_by_label("Reject").click();
        harness.run_ok();
        assert_eq!(history(&harness), before, "{api:?}");
        let _ = std::fs::remove_dir_all(&folder);
    });
}

#[test]
fn the_ollama_key_is_a_header_only_when_there_is_one() {
    for (key, expect) in [(Some("tok-123"), true), (None, false)] {
        let mock = Mock::start(Api::Ollama, vec![Box::new(|_| Reply::say("hi"))]);
        let keys = MemoryKeys::default();
        if let Some(key) = key {
            keys.set(&ApiKey::new(key)).expect("keeps");
        }
        let factory = OllamaFactory::new(Arc::new(keys), &mock.url, "m");
        let mut provider = factory.make().expect("makes");
        let messages = [Message::user("hello")];
        let reply = provider
            .complete(
                &Request {
                    system: "s",
                    tools: &[],
                    messages: &messages,
                },
                &mut |_| {},
            )
            .expect("answers");
        assert_eq!(reply.text(), "hi");
        let seen = &mock.seen()[0];
        assert_eq!(
            seen.headers.contains("authorization: bearer tok-123"),
            expect
        );
        // Never in the body, in either case.
        assert!(!seen.body.to_string().contains("tok-123"));
    }
}

#[test]
fn a_server_that_is_down_or_lacks_the_model_says_so() {
    // Nobody listens on a port that was just free.
    let port = TcpListener::bind("127.0.0.1:0")
        .expect("binds")
        .local_addr()
        .expect("address")
        .port();
    let down = OllamaFactory::new(
        Arc::new(MemoryKeys::default()),
        &format!("127.0.0.1:{port}"),
        "m",
    );
    let messages = [Message::user("hello")];
    let request = Request {
        system: "s",
        tools: &[],
        messages: &messages,
    };
    let error = down
        .make()
        .expect("makes")
        .complete(&request, &mut |_| {})
        .expect_err("down");
    assert!(error.to_string().contains("Is Ollama running"), "{error}");

    let mock = Mock::failing(404, r#"{"error":"model 'nope' not found"}"#);
    let missing = OllamaFactory::new(Arc::new(MemoryKeys::default()), &mock.url, "nope");
    let error = missing
        .make()
        .expect("makes")
        .complete(&request, &mut |_| {})
        .expect_err("missing");
    let text = error.to_string();
    assert!(text.contains("ollama pull nope"), "{text}");

    // No model name: not ready, with a sentence for the person.
    let none = OllamaFactory::new(Arc::new(MemoryKeys::default()), "", "  ");
    assert!(none.ready().expect_err("no model").contains("model"));
}

#[test]
fn the_settings_dialog_chooses_ollama_and_keeps_the_choice() {
    let folder = project("prov-settings");
    let file = folder.join("settings-test.json");
    let (claude, ollama) = (
        Arc::new(MemoryKeys::default()),
        Arc::new(MemoryKeys::default()),
    );
    let mut harness = harness(Some(folder.clone()), false);
    harness
        .state_mut()
        .agent_mut()
        .use_keys(&file, claude.clone(), ollama.clone());
    harness.run_ok();
    // Claude is the default and needs its key.
    assert_eq!(
        harness.state().agent().provider_name().as_deref(),
        Some("Claude · claude-opus-5-5")
    );
    assert_ne!(harness.state().agent().status, Status::Ready);

    harness.get_by_label("Agent settings…").click();
    harness.run_ok();
    harness.get_by_label("Local model (Ollama)").click();
    harness.run_ok();
    // The dialog's Save is the last of the Saves (the toolbar has one too).
    harness
        .get_all_by_label("Save")
        .last()
        .expect("a Save button")
        .scroll_to_me();
    harness.run_ok();
    harness
        .get_all_by_label("Save")
        .last()
        .expect("a Save button")
        .click();
    harness.run_ok();
    // Ollama needs no key: the panel is ready, with the default model.
    assert_eq!(
        harness.state().agent().provider_name().as_deref(),
        Some("Ollama · qwen3:8b")
    );
    assert_eq!(harness.state().agent().status, Status::Ready);
    let text = std::fs::read_to_string(&file).expect("settings file");
    let settings: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(settings["agent_provider"], "ollama");
    assert_eq!(settings["agent_ollama_host"], "http://127.0.0.1:11434");
    assert!(claude.get().expect("reads").is_none());
    assert!(ollama.get().expect("reads").is_none());

    // A new window reads the choice back.
    let mut again = common::harness(Some(folder.clone()), false);
    again
        .state_mut()
        .agent_mut()
        .use_keys(&file, claude, ollama);
    again.run_ok();
    assert_eq!(
        again.state().agent().provider_name().as_deref(),
        Some("Ollama · qwen3:8b")
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// A real Ollama, if one answers at `OLLAMA_HOST` (or the default address) and has a model:
/// asks it for one sentence. Skipped, never failed, when none is reachable.
#[test]
fn a_live_ollama_answers_when_one_is_reachable() {
    let host = std::env::var("OLLAMA_HOST").unwrap_or_default();
    let Ok(models) = installed_models(&host, None) else {
        eprintln!("skipped: no Ollama answers at {host:?}");
        return;
    };
    let wanted = std::env::var("COLLET_OLLAMA_MODEL").ok();
    let Some(model) = wanted.or_else(|| models.first().cloned()) else {
        eprintln!("skipped: Ollama has no model installed");
        return;
    };
    let mut provider = OllamaFactory::new(Arc::new(MemoryKeys::default()), &host, &model)
        .make()
        .expect("makes");
    let messages = [Message::user("Say the word ready and nothing else.")];
    let mut streamed = String::new();
    let reply = provider
        .complete(
            &Request {
                system: "You answer in one word.",
                tools: &[],
                messages: &messages,
            },
            &mut |piece| streamed.push_str(piece),
        )
        .expect("a live answer");
    assert_eq!(reply.text(), streamed);
    assert!(
        !reply.text().trim().is_empty(),
        "model {model} said nothing"
    );
}
