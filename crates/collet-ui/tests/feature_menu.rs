//! The grouped feature buttons and the Insert menu: everything registered is reachable
//! from both, a flyout starts its tool and keeps it as the button's face (remembered
//! between runs), and the Features tab fits a 1100 point window in one row. Pictures of
//! the ribbon and its menus in both themes and both layouts go into the folder
//! `COLLET_PICTURES` names (skipped without it or without a graphics adapter).

mod common;

use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_ui::ribbon;
use collet_ui::settings::{Layout, Theme};
use collet_ui::{App, Options};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::{can_draw, harness, project};

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run();
    harness.run();
}

fn panel_type(harness: &Harness<'_, App>) -> String {
    let editing = harness.state().model().editing.as_ref().expect("a panel");
    editing.kind.type_name.clone()
}

fn value_of(harness: &Harness<'_, App>, key: &str) -> Value {
    let editing = harness.state().model().editing.as_ref().expect("a panel");
    editing.value(key).expect("an input").clone()
}

fn cancel(harness: &mut Harness<'_, App>) {
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.run();
    assert!(harness.state().model().editing.is_none(), "cancelled");
}

#[test]
fn every_feature_is_reachable_from_the_ribbon_and_the_insert_menu() {
    let folder = project("menu-reach");
    let session = Session::open(&folder).expect("opens");
    let kinds = session.kinds();
    let insert: Vec<String> = ribbon::insert_menu(&kinds)
        .into_iter()
        .flat_map(|(_, tools)| tools)
        .map(|tool| tool.type_name)
        .collect();
    for layout in Layout::ALL {
        let ribbon: Vec<String> = ribbon::tools(layout, &kinds)
            .into_iter()
            .map(|tool| tool.type_name)
            .collect();
        // Standard parts are placed from an assembly's Standard Part panel instead.
        let (standard, features): (Vec<_>, Vec<_>) = kinds
            .iter()
            .partition(|kind| kind.type_name.starts_with("script/std/"));
        for kind in standard {
            assert!(!ribbon.contains(&kind.type_name), "{}", kind.type_name);
            assert!(!insert.contains(&kind.type_name), "{}", kind.type_name);
        }
        for kind in features.into_iter().filter(|kind| !kind.params.is_empty()) {
            assert!(ribbon.contains(&kind.type_name), "{}", kind.type_name);
            assert!(insert.contains(&kind.type_name), "{}", kind.type_name);
        }
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_flyout_starts_its_tool_and_keeps_it_on_the_button() {
    let folder = project("menu-flyout");
    let file = folder.join("test-settings.json");
    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(file.clone()),
    };
    let build = || {
        Harness::builder()
            .with_size(egui::vec2(1100.0, 700.0))
            .build_eframe(|cc| App::new(cc, &options))
    };
    let mut harness = build();
    harness.run();
    // The first of the group is its face until one is chosen.
    harness.get_by_role_and_label(Role::Button, "Swept Cut");
    assert!(harness.query_by_label("Lofted Cut").is_none());

    click(&mut harness, "Swept Cut flyout");
    click(&mut harness, "Lofted Cut");
    assert_eq!(panel_type(&harness), "builtin/loft");
    assert_eq!(value_of(&harness, "operation"), json!("cut"));
    cancel(&mut harness);
    assert!(harness.query_by_label("Swept Cut").is_none());

    // The face starts the same tool again.
    click(&mut harness, "Lofted Cut");
    assert_eq!(value_of(&harness, "operation"), json!("cut"));
    cancel(&mut harness);

    click(&mut harness, "Pattern flyout");
    click(&mut harness, "Circular Pattern");
    assert_eq!(panel_type(&harness), "builtin/pattern");
    assert_eq!(value_of(&harness, "kind"), json!("circular"));
    cancel(&mut harness);
    drop(harness);

    // Remembered between runs, without disturbing the other settings.
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("written")).expect("json");
    assert_eq!(
        written["ribbon_last"]["Swept Cut"],
        json!("feature.builtin/loft.cut")
    );
    let mut harness = build();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Lofted Cut");
    harness.get_by_role_and_label(Role::Button, "Circular Pattern");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_insert_menu_starts_features() {
    let folder = project("menu-insert");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    click(&mut harness, "Insert");
    harness.get_by_label("Cut").click();
    harness.run();
    harness.run();
    harness.get_by_label("Lofted Cut").click();
    harness.run();
    harness.run();
    assert_eq!(panel_type(&harness), "builtin/loft");
    assert_eq!(value_of(&harness, "operation"), json!("cut"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_features_tab_is_one_row_at_1100_points() {
    let folder = project("menu-width");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let top = harness.get_by_label("Extruded Boss/Base").rect().top();
    for label in [
        "Draft",
        "Linear Pattern",
        "Reference Geometry",
        "Split",
        "Chamfer",
    ] {
        let rect = harness.get_by_label(label).rect();
        assert!(rect.center().y < top + 58.0, "{label} wrapped: {rect:?}");
        assert!(rect.right() <= 1100.0, "{label} is cut off: {rect:?}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

fn picture(harness: &mut Harness<'_, App>, out: &std::path::Path, name: &str) {
    harness.run();
    let image = harness.render().expect("renders");
    image.save(out.join(name)).expect("saves");
}

#[test]
fn pictures_of_the_menus() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !can_draw() {
        return;
    }
    std::fs::create_dir_all(&out).expect("folder");
    for (theme, word) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        for (layout, style) in [(Layout::SolidWorks, "sw"), (Layout::Onshape, "onshape")] {
            let folder = project(&format!("menu-pictures-{word}-{style}"));
            let mut harness = harness(Some(folder.clone()), true);
            harness.state_mut().settings_mut().theme = theme;
            harness.state_mut().settings_mut().layout = layout;
            harness.run();
            picture(&mut harness, &out, &format!("ribbon-{style}-{word}.png"));
            let flyout = if layout == Layout::SolidWorks {
                "Swept Cut flyout"
            } else {
                "Sweep and Loft flyout"
            };
            click(&mut harness, flyout);
            picture(&mut harness, &out, &format!("flyout-{style}-{word}.png"));
            harness.key_press(egui::Key::Escape);
            harness.run();
            click(&mut harness, "Insert");
            harness.get_by_label_contains("Pattern/Mirror").click();
            harness.run();
            picture(&mut harness, &out, &format!("insert-{style}-{word}.png"));
            drop(harness);
            let _ = std::fs::remove_dir_all(&folder);
        }
    }
}
