//! Base flange and edge flange in the window: the Sheet Metal tab, their panels, and the
//! volume after OK.

mod common;

use std::path::PathBuf;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::ribbon::{self, Tab};
use collet_ui::settings::Layout;
use collet_ui::view3d::PreviewStatus;
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use common::sketching::{empty, press, settle};
use common::{harness, harness_with, volume};

/// A part with one sketch of lines on the XY datum.
fn drawn(name: &str, points: &[[i32; 2]]) -> PathBuf {
    let folder = empty(name, &[]);
    let mut session = Session::open(&folder).expect("opens");
    let part = session
        .bus()
        .working()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    let lines: Vec<Value> = points
        .windows(2)
        .enumerate()
        .map(|(i, ends)| json!({"id": format!("e_l{i}"), "line": {"from": ends[0], "to": ends[1]}}))
        .collect();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

#[test]
fn sheet_metal_has_its_tab_and_its_tools() {
    let folder = drawn("sheet-tools", &[[0, 0], [40, 0], [40, 30]]);
    let session = Session::open(&folder).expect("opens");
    let kinds = session.kinds();
    for layout in [Layout::SolidWorks, Layout::Onshape] {
        let labels: Vec<String> = ribbon::tools(layout, &kinds)
            .into_iter()
            .map(|t| t.label)
            .collect();
        assert!(labels.contains(&"Base Flange/Tab".to_owned()), "{labels:?}");
        assert!(labels.contains(&"Edge Flange".to_owned()), "{labels:?}");
    }
    session.close().expect("closes");
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    assert!(
        harness.query_by_label("Edge Flange").is_none(),
        "not on the Features tab"
    );
    press(&mut harness, Role::Tab, Tab::SheetMetal.name());
    harness.get_by_label("Base Flange/Tab");
    harness.get_by_label("Edge Flange");
    harness.get_by_label("Hem");
    harness.get_by_label("Jog");
    harness.get_by_label("Sketched Bend");
    press(&mut harness, Role::Button, "Flatten");
    assert!(harness.state().flatten().open, "the Flat pattern window");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_open_sketch_becomes_a_bent_wall_from_the_panel() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: OpenCASCADE is not built in");
        return;
    }
    let folder = drawn("sheet-bent", &[[0, 0], [40, 0], [40, 30]]);
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    settle(&mut harness);
    press(&mut harness, Role::Tab, Tab::SheetMetal.name());
    press(&mut harness, Role::Button, "Base Flange/Tab");
    harness.get_by_label("OK").click();
    settle(&mut harness);
    assert!(
        harness.state().model().editing.is_none(),
        "the panel closed"
    );
    // 1 mm thick, radius 1, 20 deep: two straights of 38 and 28 and a quarter ring.
    let area = 38.0 + 28.0 + std::f64::consts::FRAC_PI_4 * (4.0 - 1.0);
    assert!(
        (volume(&harness) - 20.0 * area).abs() < 1e-3,
        "{}",
        volume(&harness)
    );
    // A second base flange is a tab: it takes the sheet's values, so none are asked for.
    press(&mut harness, Role::Button, "Base Flange/Tab");
    settle(&mut harness);
    for field in ["Thickness", "Bend radius", "K-factor", "Depth"] {
        assert!(harness.query_by_label(field).is_none(), "{field}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_failed_preview_names_the_line_not_its_id() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: OpenCASCADE is not built in");
        return;
    }
    // The second line is shorter than the bend needs.
    let folder = drawn("sheet-short", &[[0, 0], [40, 0], [40, 1]]);
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    settle(&mut harness);
    press(&mut harness, Role::Tab, Tab::SheetMetal.name());
    press(&mut harness, Role::Button, "Base Flange/Tab");
    settle(&mut harness);
    let status = harness.state().model().preview_status();
    let Some(PreviewStatus::Failed { message, .. }) = status else {
        panic!("the preview should fail: {status:?}");
    };
    assert!(
        message.contains("Line 2") && !message.contains("e_l1"),
        "{message}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// #695: the preview puts the new flange into the part, and it must not count as the base it
/// is a tab of.
#[test]
fn a_first_base_flange_keeps_the_sheets_fields_while_it_previews() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: OpenCASCADE is not built in");
        return;
    }
    let square = [[0, 0], [40, 0], [40, 30], [0, 30], [0, 0]];
    for (name, points, depth) in [
        ("sheet-first-plate", &square[..], false),
        ("sheet-first-wall", &square[..3], true),
    ] {
        let folder = drawn(name, points);
        let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
        settle(&mut harness);
        press(&mut harness, Role::Tab, Tab::SheetMetal.name());
        press(&mut harness, Role::Button, "Base Flange/Tab");
        settle(&mut harness);
        assert!(
            harness.state().model().preview_status().is_none(),
            "{name}: the preview built"
        );
        for field in ["Thickness", "Bend radius", "K-factor"] {
            harness.get_by_label(field);
        }
        assert_eq!(harness.query_by_label("Depth").is_some(), depth, "{name}");
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn weldments_have_the_member_and_the_weld_bead() {
    let folder = drawn("weld-tools", &[[0, 0], [40, 0], [40, 30]]);
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    press(&mut harness, Role::Tab, Tab::Weldments.name());
    harness.get_by_label("Structural Member");
    harness.get_by_label("Weld Bead");
    let _ = std::fs::remove_dir_all(&folder);
}
