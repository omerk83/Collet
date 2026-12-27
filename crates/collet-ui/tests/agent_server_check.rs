//! Agent settings > Check the server (task 24-3): the models a local Ollama has are listed, one
//! that cannot call tools says so, and a click takes its name.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use collet_agent::keys::MemoryKeys;
use common::plate::until;
use common::{harness, project};
use egui_kittest::kittest::Queryable as _;

/// Answers `/api/tags` with two models and `/api/show` with what each can do.
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut data = Vec::new();
            let mut chunk = [0u8; 1024];
            let request = loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                data.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&data).into_owned();
                // The whole request: its headers, and for /api/show the model's name.
                if n == 0 || text.starts_with("GET") && text.contains("\r\n\r\n") {
                    break text;
                }
                if text.contains("\"}") {
                    break text;
                }
            };
            let body = if request.starts_with("GET /api/tags") {
                r#"{"models":[{"name":"small:1b"},{"name":"good:8b"}]}"#
            } else if request.contains("good:8b") {
                r#"{"capabilities":["completion","tools"]}"#
            } else {
                r#"{"capabilities":["completion"]}"#
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

#[test]
fn the_server_check_lists_models_and_a_click_takes_one() {
    let folder = project("server-check");
    let settings = folder.join("settings.json");
    let url = server();
    std::fs::write(
        &settings,
        serde_json::json!({"agent_provider": "ollama", "agent_ollama_host": url}).to_string(),
    )
    .unwrap();
    let mut harness = harness(Some(folder.clone()), false);
    let keys = || Arc::new(MemoryKeys::default());
    harness
        .state_mut()
        .agent_mut()
        .use_keys(&settings, keys(), keys());
    for label in ["Agent settings…", "Check the server"] {
        harness.run_ok();
        harness.run_ok();
        harness.get_by_label(label).click();
    }
    until(&mut harness, "the models", |app| {
        app.agent().checked_models().0 == 2
    });
    harness.run_ok();
    harness.get_by_label("small:1b (cannot call tools: the agent cannot use it)");
    harness.get_by_label("good:8b").click();
    harness.run_ok();
    harness.run_ok();
    assert_eq!(harness.state().agent().checked_models().1, "good:8b");
    let _ = std::fs::remove_dir_all(&folder);
}
