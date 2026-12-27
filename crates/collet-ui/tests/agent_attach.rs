//! Files attached to a request (photo, sketch or drawing PDF), driven by a scripted provider:
//! the files go to the model as blocks before the words, stay in the conversation for the
//! answers to its questions, come back after a failed request, and a model that reads no
//! PDF says so when the file is chosen.

mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use collet_agent::provider::{
    Message, Provider, ProviderError, ProviderFactory, Reply, Scripted, ScriptedFactory, Step,
};
use collet_ui::App;
use collet_ui::agent::{Item, PICTURES_ONLY, Status};
use collet_ui::files::Folders;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::plate::until;
use crate::common::{harness, project};

/// Answers the file dialog with one path each time.
struct Picks(VecDeque<PathBuf>);

impl Folders for Picks {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.pop_front()
    }
}

fn file(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, bytes).expect("writes");
    path
}

fn window(name: &str, files: &[(&str, &[u8])]) -> (Harness<'static, App>, PathBuf) {
    let folder = project(name);
    let paths = files
        .iter()
        .map(|(name, bytes)| file(&folder, name, bytes))
        .collect();
    let mut harness = harness(Some(folder.clone()), false);
    harness.state_mut().set_folders(Box::new(Picks(paths)));
    (harness, folder)
}

type Seen = Arc<Mutex<Vec<Vec<Message>>>>;

/// A reply of `text` that keeps what the model was sent.
fn say(seen: &Seen, text: &'static str) -> Scripted {
    let seen = Arc::clone(seen);
    let step: Step = Box::new(move |request| {
        seen.lock().expect("lock").push(request.messages.to_vec());
        Reply::say(text)
    });
    Scripted::from_steps(vec![step])
}

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_ok();
}

fn types(message: &Message) -> Vec<&str> {
    message
        .content
        .iter()
        .filter_map(|b| b["type"].as_str())
        .collect()
}

#[test]
fn a_drawing_is_sent_and_stays_for_the_answers() {
    let (mut harness, folder) = window("agent-attach", &[("drawing.pdf", b"%PDF-1.7 x")]);
    let factory = ScriptedFactory::new();
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(factory.clone()));
    harness.run_ok();
    let seen = Seen::default();
    factory.push(say(&seen, "1. How thick is the plate?"));
    factory.push(say(&seen, "Thank you."));

    click(&mut harness, "Attach…");
    harness.get_by_label("drawing.pdf  ×");
    // A file alone is a request.
    click(&mut harness, "Send");
    until(&mut harness, "the question", |app| {
        app.agent().status == Status::Ready && app.agent().agent_text().contains("How thick")
    });
    let agent = harness.state().agent();
    assert!(agent.attachments.is_empty());
    assert!(matches!(&agent.items[0], Item::User(t) if t.ends_with("Attached: drawing.pdf")));

    harness.state_mut().agent_mut().draft = "5 mm".to_owned();
    harness.run_ok();
    click(&mut harness, "Send");
    until(&mut harness, "the answer", |app| {
        app.agent().agent_text().contains("Thank you")
    });

    let seen = seen.lock().expect("lock");
    assert_eq!(types(&seen[0][0]), ["document", "text"]);
    let words = seen[0][0].content[1]["text"].as_str().expect("text");
    assert!(words.contains("Attached files: drawing.pdf"), "{words}");
    // The second request still has the drawing, with the question and the answer after it.
    assert_eq!(seen[1].len(), 3);
    assert_eq!(types(&seen[1][0]), ["document", "text"]);
    assert_eq!(types(&seen[1][2]), ["text"]);
    let _ = std::fs::remove_dir_all(&folder);
}

struct Broken;

impl Provider for Broken {
    fn complete(
        &mut self,
        _request: &collet_agent::provider::Request<'_>,
        _on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        Err(ProviderError::Network("no line".into()))
    }
}

/// A factory whose models read pictures only and never answer.
struct Pictures;

impl ProviderFactory for Pictures {
    fn name(&self) -> String {
        "Pictures".to_owned()
    }

    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn reads_pdf(&self) -> bool {
        false
    }

    fn make(&self) -> Result<Box<dyn Provider>, String> {
        Ok(Box::new(Broken))
    }
}

#[test]
fn a_pdf_is_refused_for_pictures_only_and_files_come_back_after_a_failure() {
    let png: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
        0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3A, 0x7E, 0x9B, 0x55, 0, 0, 0, 10, b'I', b'D', b'A',
        b'T', 0x78, 0x9C, 0x63, 0x60, 0, 0, 0, 2, 0, 1, 0x48, 0xAF, 0xA4, 0x71, 0, 0, 0, 0, b'I',
        b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ];
    let (mut harness, folder) = window(
        "agent-attach-fail",
        &[("drawing.pdf", b"%PDF-1.7 x"), ("photo.png", png)],
    );
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(Pictures));
    harness.run_ok();

    click(&mut harness, "Attach…");
    assert!(harness.state().agent().attachments.is_empty());
    assert!(
        harness
            .state()
            .agent()
            .items
            .iter()
            .any(|i| matches!(i, Item::Note { text, error: true } if text.contains(PICTURES_ONLY)))
    );

    click(&mut harness, "Attach…");
    assert_eq!(harness.state().agent().attachments.len(), 1);
    click(&mut harness, "Send");
    until(&mut harness, "the failure", |app| {
        app.agent().status == Status::Ready && !app.agent().attachments.is_empty()
    });
    // Back at the input, where it can be sent again or taken off.
    click(&mut harness, "photo.png  ×");
    assert!(harness.state().agent().attachments.is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}
