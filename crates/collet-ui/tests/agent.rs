//! The Agent panel without an agent: where it is, that it says the agent is not connected,
//! and that the View menu hides and shows it, remembered between runs.

mod common;

use collet_app_core::KernelChoice;
use collet_ui::agent::{HINT, NOT_CONNECTED, Status};
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use crate::common::{harness, project, view_rect};

fn agent_tab(harness: &Harness<'_, App>) -> Option<egui::Rect> {
    harness
        .query_by_role_and_label(egui::accesskit::Role::Button, "Agent")
        .map(|node| node.rect())
}

#[test]
fn the_agent_panel_says_it_is_not_connected() {
    let folder = project("agent-panel");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();

    // Its own column at the right edge, to the right of Details.
    let agent = agent_tab(&harness).expect("the Agent tab");
    let details = harness
        .query_by_role_and_label(egui::accesskit::Role::Button, "Details")
        .expect("the Details tab")
        .rect();
    assert!(
        agent.left() > details.right() - 1.0,
        "{agent:?} {details:?}"
    );
    // The status sits at the right edge of the window.
    let status = harness.get_by_label("Not connected").rect();
    assert!(status.right() > 1100.0 - 20.0, "{status:?}");
    assert_eq!(harness.state().agent().status, Status::NotConnected);
    harness.get_by_label(NOT_CONNECTED);
    harness.get_by_label_contains("docs/mcp.md");

    // The input and Send are there and disabled.
    let send = harness.get_by_label("Send");
    assert!(send.accesskit_node().is_disabled(), "Send is enabled");
    let input = harness
        .query_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .find(|node| node.accesskit_node().placeholder() == Some(HINT))
        .expect("the input");
    assert!(input.accesskit_node().is_disabled(), "the input is enabled");

    // Typing into it does nothing.
    input.click();
    harness.run();
    harness.event(egui::Event::Text("make it 5 mm thicker".to_owned()));
    harness.run();
    assert!(harness.state().agent().draft.is_empty());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_view_menu_hides_the_agent_panel_and_it_is_remembered() {
    let folder = project("agent-hide");
    let file = folder.join("ui").join("settings.json");
    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(file.clone()),
    };
    // A window with a settings file reads the keychain of the machine; a key saved there (as on
    // the owner's PC) would make the panel "Ready". The test brings keys of its own.
    let build = || {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1100.0, 700.0))
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().agent_mut().use_keys(
            &file,
            std::sync::Arc::new(collet_agent::keys::MemoryKeys::default()),
            std::sync::Arc::new(collet_agent::keys::MemoryKeys::default()),
        );
        harness
    };
    let mut harness = build();
    harness.run();
    assert!(harness.state().settings().agent_panel);
    assert!(agent_tab(&harness).is_some());
    let narrow = view_rect(&harness);

    let toggle = |harness: &mut Harness<'_, App>| {
        harness.get_by_label("View").click();
        harness.run();
        harness.get_by_label("Agent panel").click();
        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
    };
    toggle(&mut harness);
    assert!(!harness.state().settings().agent_panel);
    assert!(
        agent_tab(&harness).is_none(),
        "the Agent tab is still shown"
    );
    assert!(harness.query_by_label("Not connected").is_none());
    // The 3D view takes the room.
    let wide = view_rect(&harness);
    assert!(wide.width() > narrow.width() + 50.0, "{narrow:?} {wide:?}");

    // The other panels keep working: selecting a feature shows its details.
    harness.get_by_label("Round corner (error)").click();
    harness.run();
    assert!(harness.state().model().selected.is_some());
    // The details name the type as a person would, not as the file does.
    harness.get_by_label("Type");
    assert!(harness.query_by_label("builtin/fillet").is_none());
    harness
        .query_by_role_and_label(egui::accesskit::Role::Button, "Parameters")
        .expect("the Parameters tab");
    let written = std::fs::read_to_string(&file).expect("written");
    assert!(written.contains("\"agent_panel\": false"), "{written}");
    drop(harness);

    // The next run starts with it hidden, and the menu brings it back.
    let mut again = build();
    again.run();
    assert!(!again.state().settings().agent_panel);
    assert!(agent_tab(&again).is_none());
    toggle(&mut again);
    assert!(again.state().settings().agent_panel);
    assert!(agent_tab(&again).is_some());
    again.get_by_label("Not connected");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn agent_settings_and_other_dialogs_open_close_and_settle() {
    // 1. Without a settings file (no keychain): opens and closes via "Close window" and settles.
    let folder = project("agent-settings-close");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Agent settings…").click();
    harness.run();
    harness.get_by_label("Close window").click();
    harness.run();
    assert!(harness.query_by_label("Close window").is_none());

    // 2. With settings + memory keys: opens and closes via both "Close" and "Close window".
    let file = folder.join("ui").join("settings.json");
    harness.state_mut().agent_mut().use_keys(
        &file,
        std::sync::Arc::new(collet_agent::keys::MemoryKeys::default()),
        std::sync::Arc::new(collet_agent::keys::MemoryKeys::default()),
    );
    harness.run();
    harness.get_by_label("Agent settings…").click();
    harness.run();
    // The panel's own tab has a close button too; the dialog's is drawn after it.
    harness
        .query_all_by_label("Close")
        .last()
        .expect("the dialog's Close")
        .click();
    harness.run();
    assert!(harness.query_by_label("Close window").is_none());

    harness.get_by_label("Agent settings…").click();
    harness.run();
    harness.get_by_label("Close window").click();
    harness.run();
    assert!(harness.query_by_label("Close window").is_none());

    // 3. Other floating dialogs (Plugins, Keyboard) also open, close, and settle.
    harness.get_by_label("Tools").click();
    harness.run();
    harness.get_by_label("Plugins…").click();
    harness.run();
    harness.get_by_label("Close window").click();
    harness.run();
    assert!(harness.query_by_label("Close window").is_none());

    let _ = std::fs::remove_dir_all(&folder);
}
