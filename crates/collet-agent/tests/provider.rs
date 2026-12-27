//! The provider side of the agent: the Claude stream, the key's secrecy, and the run loop
//! on a scripted provider. No network.

use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use collet_agent::claude::{Claude, read_stream};
use collet_agent::keys::{ApiKey, KeyStore, MemoryKeys, redact};
use collet_agent::provider::{
    Message, Provider, ProviderError, Reply, Request, Scripted, Stop, ToolCall,
};
use collet_agent::run::{Event, Run, Setup};
use collet_agent::{AGENT_INSTRUCTIONS, ToolResult};
use serde_json::json;

const SECRET: &str = "sk-ant-api03-THE-SECRET-VALUE";

fn stream(events: &[serde_json::Value]) -> Cursor<Vec<u8>> {
    let text: String = events
        .iter()
        .map(|e| {
            format!(
                "event: {}\ndata: {e}\n\n",
                e["type"].as_str().unwrap_or("x")
            )
        })
        .collect();
    Cursor::new(text.into_bytes())
}

#[test]
fn a_stream_becomes_the_finished_message() {
    let events = [
        json!({"type": "message_start", "message": {}}),
        json!({"type": "content_block_start", "index": 0,
               "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 0,
               "delta": {"type": "thinking_delta", "thinking": "hmm"}}),
        json!({"type": "content_block_delta", "index": 0,
               "delta": {"type": "signature_delta", "signature": "sig"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1,
               "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 1,
               "delta": {"type": "text_delta", "text": "1. Sketch. "}}),
        json!({"type": "content_block_delta", "index": 1,
               "delta": {"type": "text_delta", "text": "2. Extrude."}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "content_block_start", "index": 2,
               "content_block": {"type": "tool_use", "id": "toolu_1", "name": "part_create", "input": {}}}),
        json!({"type": "content_block_delta", "index": 2,
               "delta": {"type": "input_json_delta", "partial_json": "{\"name\":"}}),
        json!({"type": "content_block_delta", "index": 2,
               "delta": {"type": "input_json_delta", "partial_json": "\"Plate\"}"}}),
        json!({"type": "content_block_stop", "index": 2}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
        json!({"type": "message_stop"}),
    ];
    let mut pieces = Vec::new();
    let reply = read_stream(stream(&events), &mut |p| pieces.push(p.to_owned())).expect("reads");
    assert_eq!(pieces, ["1. Sketch. ", "2. Extrude."]);
    assert_eq!(reply.stop, Stop::ToolUse);
    assert_eq!(reply.text(), "1. Sketch. 2. Extrude.");
    assert_eq!(
        reply.tool_calls(),
        [ToolCall {
            id: "toolu_1".into(),
            name: "part_create".into(),
            arguments: json!({"name": "Plate"}),
        }]
    );
    // The thinking block is kept as it came, signature included.
    assert_eq!(reply.content[0]["thinking"], "hmm");
    assert_eq!(reply.content[0]["signature"], "sig");
}

#[test]
fn a_stream_that_breaks_off_is_an_error() {
    let events = [json!({"type": "message_start", "message": {}})];
    let error = read_stream(stream(&events), &mut |_| {}).expect_err("no stop reason");
    assert!(matches!(error, ProviderError::Stream(_)), "{error:?}");
    let events = [json!({"type": "error", "error": {"message": "overloaded"}})];
    let error = read_stream(stream(&events), &mut |_| {}).expect_err("error event");
    assert!(error.to_string().contains("overloaded"), "{error}");
}

/// A unit test that the key never reaches a log line: not through `Debug`, not through
/// `Display`, not through the body of a request, and not through the errors that a failed
/// request produces.
#[test]
fn the_key_never_reaches_a_log_line() {
    let key = ApiKey::new(SECRET);
    assert!(!format!("{key:?}").contains("THE-SECRET"));
    assert!(!format!("{key}").contains("THE-SECRET"));
    assert_eq!(redact(&format!("bad key {SECRET}!"), &key), "bad key ***!");

    // A closed port: the request fails before anything is sent.
    let mut claude = Claude::at(
        key.clone(),
        "claude-opus-5-5",
        "http://127.0.0.1:9/v1/messages",
    );
    assert!(!format!("{claude:?}").contains("THE-SECRET"));
    let messages = [Message::user("hello")];
    let request = Request {
        system: AGENT_INSTRUCTIONS,
        tools: &[],
        messages: &messages,
    };
    assert!(!claude.body(&request).to_string().contains("THE-SECRET"));
    let error = claude
        .complete(&request, &mut |_| {})
        .expect_err("nobody listens");
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains("THE-SECRET"), "{text}");
    }

    // An error that echoes the key back is cleaned.
    let keys = MemoryKeys::default();
    keys.set(&key).expect("keeps");
    assert_eq!(keys.get().expect("reads"), Some(key));
    keys.delete().expect("forgets");
    assert_eq!(keys.get().expect("reads"), None);
}

fn setup(request: &str) -> Setup {
    Setup {
        system: "system".into(),
        tools: Vec::new(),
        history: Vec::new(),
        request: request.into(),
        attachments: Vec::new(),
        host: None,
        wake: Arc::new(|| {}),
        max_steps: collet_agent::run::MAX_STEPS,
    }
}

fn wait(run: &Run) -> Event {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if let Some(event) = run.poll() {
            return event;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the run said nothing for ten seconds");
}

#[test]
fn a_run_goes_between_the_model_and_the_window() {
    let provider = Scripted::new(vec![
        Reply::call(
            "1. Make a part.",
            &[("a", "part_create", json!({"name": "P"}))],
        ),
        Reply::say("Done."),
    ]);
    let run = Run::start(Box::new(provider), setup("make a part"));
    assert_eq!(wait(&run), Event::Text("1. Make a part.".into()));
    let Event::Call {
        id,
        tool,
        arguments,
    } = wait(&run)
    else {
        panic!("a call");
    };
    assert_eq!(
        (tool.as_str(), arguments),
        ("part_create", json!({"name": "P"}))
    );
    run.answer(&id, ToolResult::ok(json!({"id": "p_1"})));
    assert_eq!(wait(&run), Event::Text("Done.".into()));
    let Event::Done { history, stop } = wait(&run) else {
        panic!("done");
    };
    assert_eq!(stop, Stop::EndTurn);
    // User, assistant (call), user (result), assistant.
    assert_eq!(history.len(), 4);
    assert_eq!(history[2].content[0]["tool_use_id"], "a");
}

#[test]
fn stopping_ends_a_run_that_waits_for_the_window() {
    let provider = Scripted::new(vec![Reply::call("", &[("a", "model_tree", json!({}))])]);
    let run = Run::start(Box::new(provider), setup("look"));
    assert!(matches!(wait(&run), Event::Call { .. }));
    run.stop();
    let until = Instant::now() + Duration::from_secs(5);
    while !run.finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(run.finished());
    assert!(run.poll().is_none(), "a stopped run says nothing more");
}

#[test]
fn the_last_attached_file_is_marked_for_the_cache() {
    let file = |name: &str| json!({"type": "document", "title": name});
    let messages = [
        Message {
            role: collet_agent::provider::Role::User,
            content: vec![file("a"), file("b")],
        },
        Message::user("then"),
    ];
    let request = Request {
        system: "system",
        tools: &[],
        messages: &messages,
    };
    let claude = Claude::new(ApiKey::new(SECRET), "claude-opus-5-5");
    let body = claude.body(&request);
    assert!(body["messages"][0]["content"][0]["cache_control"].is_null());
    assert_eq!(
        body["messages"][0]["content"][1]["cache_control"]["type"],
        "ephemeral"
    );
}
