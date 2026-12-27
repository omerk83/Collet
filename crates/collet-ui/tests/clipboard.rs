//! The clipboard and the agent's text box: text put on the clipboard is pasted into the
//! input, what the app copies reaches the clipboard output, Enter sends and Shift+Enter makes
//! a new line, and a refused key says so with a way to the settings.

mod common;

use std::sync::Arc;

use collet_agent::provider::ScriptedFactory;
use collet_ui::App;
use collet_ui::agent::{HINT, Item, KEY_REFUSED};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::{harness, project};

fn ready(name: &str) -> (Harness<'static, App>, std::path::PathBuf) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(ScriptedFactory::new()));
    harness.run_ok();
    (harness, folder)
}

fn focus_input(harness: &mut Harness<'_, App>) {
    use egui_kittest::kittest::NodeT as _;
    let input = harness
        .query_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .find(|node| node.accesskit_node().placeholder() == Some(HINT))
        .expect("the input");
    input.click();
    harness.run_ok();
}

#[test]
fn pasting_puts_the_clipboard_text_into_the_input() {
    let (mut harness, folder) = ready("clipboard-paste");
    focus_input(&mut harness);
    harness.event(egui::Event::Paste("sk-ant-test-key".to_owned()));
    harness.run_ok();
    assert_eq!(harness.state().agent().draft, "sk-ant-test-key");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn copy_in_the_menu_of_a_message_reaches_the_clipboard() {
    let (mut harness, folder) = ready("clipboard-copy");
    harness.state_mut().agent_mut().items.push(Item::Note {
        text: "The fillet failed: not valid".to_owned(),
        error: true,
    });
    harness.run_ok();
    harness
        .get_by_label("The fillet failed: not valid")
        .click_secondary();
    harness.run_ok();
    harness.get_by_label("Copy").click();
    // The text is on the platform output of the frame that handles the click.
    harness.step();
    let copied = harness.output().platform_output.commands.iter().any(|c| {
        matches!(c, egui::OutputCommand::CopyText(text) if text == "The fillet failed: not valid")
    });
    assert!(copied, "{:?}", harness.output().platform_output.commands);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn enter_sends_and_shift_enter_makes_a_new_line() {
    let (mut harness, folder) = ready("clipboard-enter");
    focus_input(&mut harness);
    harness.event(egui::Event::Text("first".to_owned()));
    harness.run_ok();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    harness.run_ok();
    harness.event(egui::Event::Text("second".to_owned()));
    harness.run_ok();
    assert_eq!(harness.state().agent().draft, "first\nsecond");
    assert!(harness.state().agent().items.is_empty());

    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    harness.run_ok();
    let agent = harness.state().agent();
    assert!(agent.draft.is_empty(), "{:?}", agent.draft);
    assert!(
        agent
            .items
            .iter()
            .any(|i| matches!(i, Item::User(text) if text == "first\nsecond"))
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_refused_key_has_a_button_to_the_settings() {
    let (mut harness, folder) = ready("clipboard-key");
    harness.state_mut().agent_mut().items.push(Item::KeyRefused);
    harness.run_ok();
    harness.get_by_label(KEY_REFUSED);
    assert!(harness.query_by_label("Anthropic API key").is_none());
    harness.get_by_label("Open Agent settings").click();
    harness.run_ok();
    // This window has no keychain, so the dialog says so; it is open.
    harness.get_by_label_contains("no keychain");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_eye_shows_and_hides_the_key_being_typed() {
    use collet_agent::keys::MemoryKeys;
    use egui_kittest::kittest::NodeT as _;
    let (mut harness, folder) = ready("clipboard-eye");
    let file = folder.join("ui").join("settings.json");
    harness.state_mut().agent_mut().use_keys(
        &file,
        Arc::new(MemoryKeys::default()),
        Arc::new(MemoryKeys::default()),
    );
    harness.run_ok();
    harness.get_by_label("Agent settings…").click();
    harness.run_ok();
    let shown = |harness: &Harness<'_, App>| {
        harness
            .get_by_label("Anthropic API key")
            .accesskit_node()
            .value()
            .unwrap_or_default()
            .to_owned()
    };
    harness.get_by_label("Anthropic API key").click();
    harness.run_ok();
    harness.event(egui::Event::Paste("sk-ant-secret".to_owned()));
    harness.run_ok();
    assert!(!shown(&harness).contains("secret"), "{}", shown(&harness));
    harness.get_by_label("Show").click();
    harness.run_ok();
    assert!(shown(&harness).contains("secret"), "{}", shown(&harness));
    harness.get_by_label("Hide").click();
    harness.run_ok();
    assert!(!shown(&harness).contains("secret"));
    let _ = std::fs::remove_dir_all(&folder);
}
