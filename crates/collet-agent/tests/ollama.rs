//! The Ollama provider's translation, without a server: the history becomes Ollama's
//! messages, the lines of an answer become the finished message.
//! The tests of pictures use a server on this machine.

use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::TcpListener;

use collet_agent::Tool;
use collet_agent::keys::ApiKey;
use collet_agent::ollama::{Ollama, normalize_host, read_stream};
use collet_agent::provider::{Message, Provider, ProviderError, Reply, Request, Role, Stop};
use serde_json::{Value, json};

fn lines(items: &[Value]) -> Cursor<Vec<u8>> {
    Cursor::new(
        items
            .iter()
            .map(|i| format!("{i}\n"))
            .collect::<String>()
            .into_bytes(),
    )
}

#[test]
fn text_and_a_tool_call_become_blocks() {
    let items = [
        json!({"message": {"role": "assistant", "content": "1. Make "}, "done": false}),
        json!({"message": {"role": "assistant", "content": "a part."}, "done": false}),
        json!({"message": {"role": "assistant", "content": "", "tool_calls": [
            {"function": {"name": "part_create", "arguments": {"name": "Plate"}}}]},
            "done": false}),
        json!({"message": {"role": "assistant", "content": ""}, "done": true,
               "done_reason": "stop"}),
    ];
    let mut pieces = Vec::new();
    let reply = read_stream(lines(&items), &mut |p| pieces.push(p.to_owned())).expect("reads");
    assert_eq!(pieces, ["1. Make ", "a part."]);
    assert_eq!(reply.text(), "1. Make a part.");
    // A tool call makes the stop a tool use, whatever Ollama's reason says.
    assert_eq!(reply.stop, Stop::ToolUse);
    let calls = reply.tool_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "part_create");
    assert_eq!(calls[0].arguments, json!({"name": "Plate"}));
    assert!(calls[0].id.starts_with("ollama_"));
}

#[test]
fn ids_are_unique_and_text_arguments_are_read() {
    let call = |args: Value| {
        json!({"message": {"role": "assistant", "content": "", "tool_calls": [
            {"function": {"name": "t", "arguments": args}}]}, "done": false})
    };
    let items = [
        call(json!("{\"a\": 1}")),
        call(json!("not json")),
        json!({"message": {"content": ""}, "done": true, "done_reason": "stop"}),
    ];
    let reply = read_stream(lines(&items), &mut |_| {}).expect("reads");
    let calls = reply.tool_calls();
    assert_eq!(calls[0].arguments, json!({"a": 1}));
    assert_eq!(calls[1].arguments, json!({}));
    assert_ne!(calls[0].id, calls[1].id);
}

#[test]
fn stops_and_errors() {
    let done =
        |reason: &str| json!({"message": {"content": "x"}, "done": true, "done_reason": reason});
    assert_eq!(
        read_stream(lines(&[done("length")]), &mut |_| {})
            .expect("reads")
            .stop,
        Stop::MaxTokens
    );
    assert_eq!(
        read_stream(lines(&[done("stop")]), &mut |_| {})
            .expect("reads")
            .stop,
        Stop::EndTurn
    );
    let early = lines(&[json!({"message": {"content": "x"}, "done": false})]);
    assert!(matches!(
        read_stream(early, &mut |_| {}),
        Err(ProviderError::Stream(_))
    ));
    let error = read_stream(lines(&[json!({"error": "out of memory"})]), &mut |_| {})
        .expect_err("an error line");
    assert!(error.to_string().contains("out of memory"), "{error}");
}

#[test]
fn the_history_becomes_ollama_messages() {
    let tools = [Tool {
        name: "model_tree".into(),
        description: "The tree".into(),
        input_schema: json!({"type": "object", "properties": {}}),
        mutating: false,
    }];
    let messages = [
        Message::user("look"),
        Message {
            role: Role::Assistant,
            content: vec![
                json!({"type": "thinking", "thinking": "hmm", "signature": "s"}),
                json!({"type": "text", "text": "Looking."}),
                json!({"type": "tool_use", "id": "a", "name": "model_tree", "input": {}}),
            ],
        },
        Message {
            role: Role::User,
            content: vec![
                json!({"type": "tool_result", "tool_use_id": "a", "is_error": true,
                "content": [{"type": "text", "text": "no part"},
                            {"type": "image", "source": {"type": "base64",
                                "media_type": "image/png", "data": "QUJD"}}]}),
            ],
        },
    ];
    let ollama = Ollama::new("localhost:11434/", "qwen3:8b", None);
    let body = ollama.body(&Request {
        system: "SYS",
        tools: &tools,
        messages: &messages,
    });
    assert_eq!(body["model"], "qwen3:8b");
    assert_eq!(body["stream"], true);
    assert_eq!(body["options"]["num_ctx"], 32_768);
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["function"]["name"], "model_tree");
    assert_eq!(body["tools"][0]["function"]["parameters"]["type"], "object");
    let m = body["messages"].as_array().expect("messages");
    assert_eq!(m[0], json!({"role": "system", "content": "SYS"}));
    assert_eq!(m[1], json!({"role": "user", "content": "look"}));
    // Thinking stays out; the call has the name and the arguments.
    assert_eq!(m[2]["role"], "assistant");
    assert_eq!(m[2]["content"], "Looking.");
    assert_eq!(m[2]["tool_calls"][0]["function"]["name"], "model_tree");
    // The result names its tool and says it failed; the picture follows as the person's.
    assert_eq!(m[3]["role"], "tool");
    assert_eq!(m[3]["tool_name"], "model_tree");
    assert_eq!(m[3]["content"], "Error: no part");
    assert_eq!(m[4]["role"], "user");
    assert_eq!(m[4]["images"], json!(["QUJD"]));
    assert_eq!(m.len(), 5);
}

#[test]
fn addresses_are_made_whole() {
    assert_eq!(normalize_host(""), "http://127.0.0.1:11434");
    assert_eq!(normalize_host(" box:11434/ "), "http://box:11434");
    assert_eq!(
        normalize_host("https://ollama.example/"),
        "https://ollama.example"
    );
}

#[test]
fn the_key_never_prints() {
    let ollama = Ollama::new("", "m", Some(ApiKey::new("tok-SECRET")));
    assert!(!format!("{ollama:?}").contains("SECRET"));
    let body = ollama.body(&Request {
        system: "s",
        tools: &[],
        messages: &[Message::user("hi")],
    });
    assert!(!body.to_string().contains("SECRET"));
}

/// Answers each request with the next body and keeps the path it asked for.
fn server(bodies: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let host = format!("http://{}", listener.local_addr().expect("address"));
    let thread = std::thread::spawn(move || {
        bodies
            .into_iter()
            .map(|body| {
                let (socket, _) = listener.accept().expect("accepts");
                let mut reader = BufReader::new(socket);
                let (mut first, mut length) = (String::new(), 0);
                reader.read_line(&mut first).expect("reads");
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).expect("reads");
                    let lower = line.to_ascii_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().expect("a number");
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).expect("reads");
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let socket = reader.get_mut();
                socket.write_all(head.as_bytes()).expect("writes");
                socket.write_all(body.as_bytes()).expect("writes");
                format!("{first}{}", String::from_utf8_lossy(&sent))
            })
            .collect()
    });
    (host, thread)
}

fn picture_message() -> Message {
    Message {
        role: Role::User,
        content: vec![
            json!({"type": "image", "source": {"type": "base64", "media_type": "image/png",
                   "data": "AAAA"}}),
            json!({"type": "text", "text": "build this"}),
        ],
    }
}

fn ask(host: &str, messages: &[Message]) -> Result<Reply, ProviderError> {
    let request = Request {
        system: "system",
        tools: &[],
        messages,
    };
    Ollama::new(host, "m", None).complete(&request, &mut |_| {})
}

#[test]
fn a_model_without_sight_is_not_sent_a_new_picture() {
    let (host, asked) = server(vec![r#"{"capabilities": ["completion", "tools"]}"#]);
    let error = ask(&host, &[picture_message()]).expect_err("refused");
    assert!(error.to_string().contains("cannot see pictures"), "{error}");
    assert!(asked.join().expect("served")[0].starts_with("POST /api/show"));
}

#[test]
fn a_model_without_sight_reads_a_note_for_an_earlier_picture() {
    let done = r#"{"message": {"content": "ok"}, "done": true}"#;
    let (host, asked) = server(vec![r#"{"capabilities": ["completion"]}"#, done]);
    let messages = [
        picture_message(),
        Message::assistant("done"),
        Message::user("make it wider"),
    ];
    assert_eq!(ask(&host, &messages).expect("answers").text(), "ok");
    let chat = &asked.join().expect("served")[1];
    assert!(chat.contains("cannot see pictures"), "{chat}");
    assert!(!chat.contains("\"images\""), "{chat}");
}

#[test]
fn a_pdf_of_an_earlier_request_is_a_note() {
    let messages = [Message {
        role: Role::User,
        content: vec![json!({"type": "document", "source": {"data": "AAAA"}})],
    }];
    let request = Request {
        system: "system",
        tools: &[],
        messages: &messages,
    };
    let body = Ollama::new("", "m", None).body(&request);
    let text = body["messages"][1]["content"].as_str().expect("text");
    assert!(text.contains("cannot read PDF"), "{text}");
}

/// The short list is what a factory's model is sent; it is much smaller and keeps the tools
/// that build a part.
#[test]
fn the_short_tool_list_is_under_half_the_full_one() {
    let session = collet_app_core::Modeler::new(collet_app_core::KernelChoice::Mock).expect("mock");
    let layer = collet_agent::ToolLayer::from_parts(&collet_app_core::registry(), session.kinds());
    let tools = layer.agent_tools();
    let messages = [Message::user("Make a 20 mm cube with named parameters")];
    let request = Request {
        system: "system",
        tools: &tools,
        messages: &messages,
    };
    let full = Ollama::new("", "m", None).body(&request)["tools"].to_string();
    let short = Ollama::new("", "m", None)
        .with_short_tools(true)
        .body(&request)["tools"]
        .to_string();
    println!("tool list: {} bytes, short {}", full.len(), short.len());
    assert!(
        short.len() * 2 < full.len(),
        "{} {}",
        full.len(),
        short.len()
    );
    for name in [
        "part_create",
        "parameter_set",
        "add_block",
        "feature_schema",
    ] {
        assert!(short.contains(&format!("\"name\":\"{name}\"")), "{name}");
    }
    // A plain cube is for the shape tools.
    assert!(!short.contains("\"name\":\"feature_create\""));
    assert!(!short.contains("configuration_"));
}

#[test]
fn a_server_that_says_nothing_is_given_up() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let host = format!("http://{}", listener.local_addr().expect("address"));
    let mut model = collet_agent::ollama::Ollama::new(&host, "silent", None)
        .with_request_limit(std::time::Duration::from_secs(1));
    let messages = [collet_agent::provider::Message::user("A cube")];
    let request = collet_agent::provider::Request {
        system: "",
        tools: &[],
        messages: &messages,
    };
    let error = collet_agent::provider::Provider::complete(&mut model, &request, &mut |_| {})
        .expect_err("gives up");
    assert!(error.to_string().contains("within 1 seconds"), "{error}");
    drop(listener);
}

#[test]
fn a_server_that_answers_forever_is_given_up() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let host = format!("http://{}", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        use std::io::{Read as _, Write as _};
        let (mut stream, _) = listener.accept().expect("accepts");
        let _ = stream.read(&mut [0; 4096]);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        while stream
            .write_all(b"{\"message\": {\"content\": \"a\"}, \"done\": false}\n")
            .is_ok()
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
    let mut model = collet_agent::ollama::Ollama::new(&host, "endless", None)
        .with_request_limit(std::time::Duration::from_secs(1));
    let messages = [collet_agent::provider::Message::user("A cube")];
    let request = collet_agent::provider::Request {
        system: "",
        tools: &[],
        messages: &messages,
    };
    let error = collet_agent::provider::Provider::complete(&mut model, &request, &mut |_| {})
        .expect_err("gives up");
    assert!(error.to_string().contains("within 1 seconds"), "{error}");
}

#[test]
fn a_chunked_answer_that_stalls_is_given_up() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
    let host = format!("http://{}", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        use std::io::{Read as _, Write as _};
        let (mut stream, _) = listener.accept().expect("accepts");
        let _ = stream.read(&mut [0; 4096]);
        let line = "{\"message\": {\"content\": \"a\"}, \"done\": false}\n";
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{line}\r\n",
            line.len()
        );
        std::thread::sleep(std::time::Duration::from_secs(30));
    });
    let mut model = collet_agent::ollama::Ollama::new(&host, "stalls", None)
        .with_request_limit(std::time::Duration::from_secs(1));
    let messages = [collet_agent::provider::Message::user("A cube")];
    let request = collet_agent::provider::Request {
        system: "",
        tools: &[],
        messages: &messages,
    };
    let began = std::time::Instant::now();
    let error = collet_agent::provider::Provider::complete(&mut model, &request, &mut |_| {})
        .expect_err("gives up");
    assert!(began.elapsed().as_secs() < 10);
    assert!(error.to_string().contains("within 1 seconds"), "{error}");
}
