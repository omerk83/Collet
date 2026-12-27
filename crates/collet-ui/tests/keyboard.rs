//! The window used without a mouse: keys on buttons, menus and dialogs.

use eframe::egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use collet_ui::App;

mod common;

fn window(name: &str) -> Harness<'static, App> {
    let mut harness = common::harness(Some(common::project(name)), common::can_draw());
    settle(&mut harness);
    harness
}

fn settle(harness: &mut Harness<'_, App>) {
    for _ in 0..30 {
        harness.step();
    }
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press(key);
    harness.step();
    settle(harness);
}

fn menu_open(harness: &Harness<'_, App>) -> bool {
    harness.query_by_label_contains("Zoom to fit").is_some()
}

/// Escape closes a menu that the keyboard opened.
#[test]
fn escape_closes_a_menu() {
    let mut harness = window("kbd-menu");
    harness.get_by_label("View").focus();
    harness.step();
    press(&mut harness, Key::Enter);
    assert!(menu_open(&harness));
    press(&mut harness, Key::Escape);
    assert!(!menu_open(&harness));
}

/// Enter and Space press the focused button, even when Enter would repeat a command and
/// Space would open the view selector.
#[test]
fn enter_and_space_press_the_focused_button() {
    let mut harness = window("kbd-press");
    // A repeatable command, so that Enter has something to repeat.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    for key in [Key::Enter, Key::Space] {
        harness.get_by_label("View").focus();
        harness.step();
        press(&mut harness, key);
        assert!(menu_open(&harness), "{key:?} did not open the menu");
        press(&mut harness, Key::Escape);
    }
}

/// Escape cancels the New dialog, also while its name field has the keyboard.
#[test]
fn escape_cancels_the_new_dialog() {
    let mut harness = window("kbd-new");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::N);
    settle(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Cancel");
    press(&mut harness, Key::Escape);
    assert!(harness.query_by_label("Cancel").is_none());
}

fn focused(harness: &Harness<'_, App>) -> String {
    harness
        .query_by(|node| node.is_focused())
        .and_then(|node| node.accesskit_node().label())
        .unwrap_or_default()
}

/// F6 goes from panel to panel, and Shift+F6 goes back.
#[test]
fn f6_goes_to_the_next_panel() {
    let mut harness = window("kbd-panels");
    press(&mut harness, Key::F6);
    assert_eq!(focused(&harness), "Features pane");
    press(&mut harness, Key::F6);
    assert_eq!(focused(&harness), "3D view pane");
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F6);
    harness.step();
    settle(&mut harness);
    assert_eq!(focused(&harness), "Features pane");
}

/// A feature row that the keyboard reaches is selected, and Shift+F10 opens its menu, which
/// Escape closes.
#[test]
fn a_tree_row_works_from_the_keyboard() {
    let mut harness = window("kbd-tree");
    harness.get_by_role_and_label(Role::Button, "Block").focus();
    harness.step();
    settle(&mut harness);
    assert!(harness.query_by_label("Extrude").is_some(), "not selected");
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    harness.step();
    settle(&mut harness);
    let entry =
        |harness: &Harness<'_, App>| harness.query_all_by_label_contains("Suppress").count();
    let open = entry(&harness);
    press(&mut harness, Key::Escape);
    assert!(open > entry(&harness), "the menu did not open and close");
}

/// A menu entry chosen with the keyboard closes the menu (#624); one that opens a submenu
/// does not.
#[test]
fn choosing_a_menu_entry_by_keyboard_closes_the_menu() {
    let mut harness = window("kbd-choose");
    let entry = |harness: &mut Harness<'_, App>, label: &str| {
        harness
            .query_all_by_role(Role::Button)
            .find(|node| {
                let name = node.accesskit_node().label().unwrap_or_default();
                name == label || name.starts_with(&format!("{label} "))
            })
            .expect(label)
            .focus();
        harness.step();
        press(harness, Key::Enter);
    };
    entry(&mut harness, "View");
    entry(&mut harness, "Panels");
    assert!(menu_open(&harness), "the submenu closed the menu");
    assert!(
        harness.query_all_by_label("Versions").count() > 1,
        "no submenu"
    );
    press(&mut harness, Key::Escape);
    press(&mut harness, Key::Escape);
    entry(&mut harness, "View");
    entry(&mut harness, "Isometric");
    assert!(!menu_open(&harness), "the menu stayed open");
}

/// Enter repeats a feature that was started by clicking its button (#625).
#[test]
fn enter_repeats_a_clicked_tool() {
    let mut harness = window("kbd-repeat");
    harness
        .get_by_role_and_label(Role::Button, "Chamfer")
        .click();
    harness.step();
    settle(&mut harness);
    assert!(harness.state().model().editing.is_some());
    // The first Escape stops picking edges, the second cancels.
    press(&mut harness, Key::Escape);
    press(&mut harness, Key::Escape);
    assert!(harness.state().model().editing.is_none());
    press(&mut harness, Key::Enter);
    assert!(harness.state().model().editing.is_some(), "not repeated");
}

/// F2 and Delete act on the row that the keyboard is on (#640).
#[test]
fn f2_and_delete_act_on_the_focused_row() {
    let mut harness = window("kbd-rename");
    let row = |harness: &Harness<'_, App>| {
        harness.get_by_role_and_label(Role::Button, "Block").focus();
    };
    row(&harness);
    settle(&mut harness);
    press(&mut harness, Key::F2);
    harness.get_by_role_and_label(Role::TextInput, "New name");
    press(&mut harness, Key::Escape);
    row(&harness);
    settle(&mut harness);
    press(&mut harness, Key::Delete);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Block")
            .is_none(),
        "not deleted"
    );
}

/// A feature panel opened from the keyboard takes it: the next Tab is inside the panel.
#[test]
fn a_panel_opened_by_keyboard_takes_the_keyboard() {
    let mut harness = window("kbd-panel");
    harness.get_by_role_and_label(Role::Button, "Hole").focus();
    harness.step();
    press(&mut harness, Key::Enter);
    assert!(harness.state().model().editing.is_some());
    assert_eq!(focused(&harness), "Features pane");
    press(&mut harness, Key::Tab);
    assert_eq!(focused(&harness), "Cancel");
}

/// Faint text reaches 4.5 to 1 against the panels, in both themes.
#[test]
fn faint_text_can_be_read() {
    use eframe::egui::{Color32, Theme};
    let harness = window("kbd-contrast");
    let luminance = |colour: Color32| {
        let channel = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(colour.r()) + 0.7152 * channel(colour.g()) + 0.0722 * channel(colour.b())
    };
    for theme in [Theme::Dark, Theme::Light] {
        let visuals = harness.ctx.style_of(theme).visuals.clone();
        let (a, b) = (
            luminance(visuals.weak_text_color()) + 0.05,
            luminance(visuals.panel_fill) + 0.05,
        );
        let ratio = a.max(b) / a.min(b);
        assert!(ratio >= 4.5, "{theme:?}: {ratio}");
    }
}

/// Enter in the New dialog confirms it and does nothing else (#649).
#[test]
fn enter_in_a_dialog_does_not_repeat_a_command() {
    let mut harness = window("kbd-dialog-enter");
    harness
        .get_by_role_and_label(Role::Button, "Chamfer")
        .click();
    settle(&mut harness);
    press(&mut harness, Key::Escape);
    press(&mut harness, Key::Escape);
    assert!(harness.state().model().editing.is_none());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::N);
    settle(&mut harness);
    let name = harness.get_by_role_and_label(Role::TextInput, "Name");
    name.type_text("plate");
    settle(&mut harness);
    press(&mut harness, Key::Enter);
    assert!(harness.state().model().editing.is_none(), "repeated");
}
