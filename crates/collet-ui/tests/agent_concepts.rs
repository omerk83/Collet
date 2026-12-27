//! Design concepts from an idea (16-2), with a scripted model and with a fake Ollama server
//! on this machine: the questions, three concepts each on its own branch with the model left
//! alone, the compare window, and taking one.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use collet_agent::keys::MemoryKeys;
use collet_agent::ollama::OllamaFactory;
use collet_agent::provider::{ProviderFactory, Reply, Scripted, ScriptedFactory, Step};
use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::agent::{Item, Status};
use collet_ui::versions::VersionOp;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::plate::{plate_script, until};
use crate::common::{harness, history, names, project};

const QUESTIONS: &str = "1. How big is the phone?\n2. Printed or machined?";

fn ready(
    name: &str,
    provider: Arc<dyn ProviderFactory>,
) -> (Harness<'static, App>, std::path::PathBuf) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    harness.state_mut().agent_mut().use_provider(provider);
    harness.run_ok();
    (harness, folder)
}

/// The plate request, as a concept called `name`.
fn concept(name: &str) -> Scripted {
    let mut steps: Vec<Step> = plate_script();
    let said = format!("Concept: {name}");
    steps[0] =
        Box::new(move |_| Reply::call(&said, &[("t1", "part_create", json!({"name": "Plate"}))]));
    steps[3] = Box::new(|_| Reply::say("Quick to print, not stiff."));
    Scripted::from_steps(steps)
}

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_ok();
}

fn ask_for_concepts(harness: &mut Harness<'_, App>) {
    harness.state_mut().agent_mut().draft = "A phone stand".to_owned();
    harness.run_ok();
    click(harness, "Offer concepts");
    until(harness, "the questions", |app| {
        app.agent().status == Status::Ready && app.agent().agent_text().contains("Printed")
    });
}

fn noted(harness: &Harness<'_, App>, words: &str) -> bool {
    harness
        .state()
        .agent()
        .items
        .iter()
        .any(|i| matches!(i, Item::Note { text, .. } if text.contains(words)))
}

fn branches(harness: &Harness<'_, App>) -> Vec<String> {
    let session = harness.state().model().session.as_ref().expect("open");
    let mut names: Vec<_> = session
        .branches()
        .expect("reads")
        .into_iter()
        .map(|b| b.name)
        .collect();
    names.sort();
    names
}

#[test]
fn an_idea_becomes_three_concepts_to_compare_and_one_to_take() {
    let factory = ScriptedFactory::new();
    let (mut harness, folder) = ready("concepts", Arc::new(factory.clone()));
    factory.push(Scripted::new(vec![Reply::say(QUESTIONS)]));
    for name in ["Wedge", "Cradle", "Arm"] {
        factory.push(concept(name));
    }
    let before = history(&harness);
    let shown = names(&harness);

    ask_for_concepts(&mut harness);
    assert!(
        factory.seen()[0].tools.is_empty(),
        "the questions step has no tools"
    );
    assert_eq!(history(&harness), before);

    harness.state_mut().agent_mut().draft = "An ordinary phone, printed".to_owned();
    harness.run_ok();
    // Attach stays clear of the concept buttons (#372).
    let attach = harness.get_by_label("Attach…").rect();
    for other in ["Build concepts", "Cancel concepts"] {
        assert!(
            !attach.intersects(harness.get_by_label(other).rect()),
            "{other}"
        );
    }
    click(&mut harness, "Build concepts");
    until(&mut harness, "the three concepts", |app| {
        app.agent().status == Status::Ready && app.agent().concepts.list.len() == 3
    });

    let agent = harness.state().agent();
    let built: Vec<_> = agent
        .concepts
        .list
        .iter()
        .map(|c| (c.name.as_str(), c.branch.as_str()))
        .collect();
    assert_eq!(
        built,
        [
            ("Wedge", "concept-1"),
            ("Cradle", "concept-2"),
            ("Arm", "concept-3")
        ]
    );
    assert_eq!(
        agent.concepts.list[0].description,
        "Quick to print, not stiff."
    );
    assert_eq!(agent.concepts.list[0].measures.features, 2);
    assert!(agent.concepts.open);
    assert_eq!(history(&harness), before, "the model was left alone");
    assert_eq!(names(&harness), shown);
    assert_eq!(branches(&harness).len(), 4);

    // A concept whose branch is deleted leaves the window (#388).
    let gone = harness.state().agent().concepts.list[0].branch.clone();
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Version(VersionOp::DeleteBranch(gone)))
        .expect("deletes");
    harness.run_ok();
    harness.run_ok();
    assert!(harness.query_by_label("Use Wedge").is_none());
    assert_eq!(harness.state().agent().concepts.list.len(), 2);

    // The window takes a frame to size itself before its buttons are there.
    harness.run_ok();
    harness.run_ok();
    click(&mut harness, "Use Cradle");
    assert!(noted(&harness, "now \"Cradle\""));
    let (steps, digest) = history(&harness);
    assert_eq!(steps, before.0 + 1, "taking a concept is one undo step");
    assert_ne!(digest, before.1);
    assert!(names(&harness).contains(&"Outline".to_owned()));
    let session = harness.state().model().session.as_ref().expect("open");
    assert_eq!(session.working_snapshot().project.parts().count(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn cancel_and_stop_leave_the_model_alone() {
    let factory = ScriptedFactory::new();
    let (mut harness, folder) = ready("concepts-stop", Arc::new(factory.clone()));
    factory.push(Scripted::new(vec![Reply::say(QUESTIONS)]));
    let before = history(&harness);
    ask_for_concepts(&mut harness);
    click(&mut harness, "Cancel concepts");
    assert!(noted(&harness, "Stopped"));
    assert_eq!(history(&harness), before);
    harness.get_by_label("Send");

    // Stopped while the second concept is being built: the first stays.
    factory.push(Scripted::new(vec![Reply::say(QUESTIONS)]));
    factory.push(concept("Wedge"));
    let (gate, shut) = channel();
    factory.push(concept("Cradle").gated(shut));
    ask_for_concepts(&mut harness);
    click(&mut harness, "Build concepts");
    until(&mut harness, "the second concept", |app| {
        app.agent().concepts.list.len() == 1 && app.agent().status == Status::Working
    });
    click(&mut harness, "Stop agent");
    drop(gate);
    assert_eq!(harness.state().agent().status, Status::Ready);
    assert_eq!(harness.state().agent().concepts.list.len(), 1);
    assert_eq!(history(&harness), before);
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(session.bus().open_label().is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

/// A server that answers each chat request in turn with one of `messages`, and gives back
/// the bodies it was sent.
fn ollama(messages: Vec<Value>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let address = format!("127.0.0.1:{}", listener.local_addr().expect("bound").port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&seen);
    std::thread::spawn(move || {
        for message in messages {
            let (stream, _) = listener.accept().expect("a client");
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("a header");
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().expect("a number");
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).expect("a body");
            keep.lock()
                .expect("locks")
                .push(serde_json::from_slice(&body).expect("JSON"));
            let answer = format!(
                "{}\n",
                json!({"message": message, "done": true, "done_reason": "stop"})
            );
            write!(
                reader.get_mut(),
                "HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .expect("answers");
        }
    });
    (address, seen)
}

#[test]
fn the_flow_works_over_the_ollama_protocol() {
    let say = |text: &str| json!({"role": "assistant", "content": text});
    let mut messages = vec![say(QUESTIONS)];
    for name in ["One", "Two", "Three"] {
        messages.push(
            json!({"role": "assistant", "content": format!("Concept: {name}"),
            "tool_calls": [{"function": {"name": "part_create", "arguments": {"name": name}}}]}),
        );
        messages.push(say("Simple."));
    }
    let (address, seen) = ollama(messages);
    let factory = OllamaFactory::new(Arc::new(MemoryKeys::default()), &address, "qwen");
    let (mut harness, folder) = ready("concepts-ollama", Arc::new(factory));
    let before = history(&harness);

    ask_for_concepts(&mut harness);
    click(&mut harness, "Build concepts");
    until(&mut harness, "the three concepts", |app| {
        app.agent().status == Status::Ready && app.agent().concepts.list.len() == 3
    });

    assert_eq!(history(&harness), before);
    let names: Vec<_> = harness
        .state()
        .agent()
        .concepts
        .list
        .iter()
        .map(|c| c.name.clone())
        .collect();
    assert_eq!(names, ["One", "Two", "Three"]);
    let seen = seen.lock().expect("locks");
    assert_eq!(seen.len(), 7);
    // Each concept starts over and is told about the earlier ones.
    let third = seen[5]["messages"].as_array().expect("messages");
    assert_eq!(third.len(), 2);
    let request = third[1]["content"].as_str().expect("words");
    assert!(
        request.contains("concept 3 of 3") && request.contains("- Two: Simple."),
        "{request}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}
