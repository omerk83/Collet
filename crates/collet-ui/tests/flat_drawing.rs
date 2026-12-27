//! A flat pattern view and its bend table, placed by mouse on a drawing. Needs OpenCASCADE;
//! skipped without it.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use collet_ui::files::Folders;
use common::sketching::settle;
use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session.run(Actor::Cli, command, params).expect(command)
}

/// An L bracket (a flat 20 long, 2 thick; a flange 15 above a bend of radius 3; 30 wide) and
/// an empty drawing of nothing yet.
fn files(dir: &Path) {
    let file = dir.join("l.colletprt");
    let mut session = Session::create(&file, "L").expect("creates");
    let part = run(&mut session, "part.create", json!({"name": "L"}))["id"].clone();
    let line = |i: u32, from: [f64; 2], to: [f64; 2]| json!({"id": format!("e_b{i}"), "line": {"from": from, "to": to}});
    let arc = |i: u32, from: [f64; 2], to: [f64; 2]| {
        json!({"id": format!("e_b{i}"),
               "arc": {"center": [20.0, 5.0], "from": from, "to": to}})
    };
    let entities = [
        arc(1, [20.0, 0.0], [25.0, 5.0]),
        line(2, [25.0, 5.0], [25.0, 20.0]),
        line(3, [25.0, 20.0], [23.0, 20.0]),
        line(4, [23.0, 20.0], [23.0, 5.0]),
        arc(5, [20.0, 2.0], [23.0, 5.0]),
        line(6, [20.0, 2.0], [0.0, 2.0]),
        line(7, [0.0, 2.0], [0.0, 0.0]),
        line(8, [0.0, 0.0], [20.0, 0.0]),
    ];
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": 30, "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    let mut session = Session::create(&dir.join("l.colletdrw"), "L").expect("creates");
    session.save().expect("saves");
    session.close().expect("closes");
}

#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

fn click_at(h: &mut Harness<'_, App>, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    settle(h);
}

fn drawing(h: &Harness<'_, App>) -> (Vec<Value>, Vec<Value>) {
    let session = h.state().model().session.as_ref().expect("open");
    let snapshot = session.working_snapshot();
    let found = snapshot.project.drawings().next().expect("a drawing");
    let json = |v| serde_json::to_value(v).expect("json");
    (
        found.views.iter().map(|v| json(&**v)).collect(),
        found
            .tables
            .iter()
            .map(|t| serde_json::to_value(&**t).expect("json"))
            .collect(),
    )
}

/// Steps until `done`, the views and tables being made off the window.
fn until(h: &mut Harness<'_, App>, what: &str, done: impl Fn(&Harness<'_, App>) -> bool) {
    let start = std::time::Instant::now();
    while !done(h) {
        assert!(
            start.elapsed().as_secs() < 30,
            "{what}: {}",
            common::notice(h)
        );
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn a_flat_pattern_and_its_bend_table_are_placed_by_mouse() {
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-ui-flat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes a folder");
    files(&dir);
    let mut h = common::harness_with(
        Some(dir.join("l.colletdrw")),
        std::env::var_os("COLLET_SHOTS").is_some(),
        KernelChoice::Occt,
    );
    let script = Script::default();
    script.0.borrow_mut().push_back(dir.join("l.colletprt"));
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    h.get_by_label("Model…").click();
    h.step();
    h.step();

    h.get_by_label("Flat Pattern").click();
    settle(&mut h);
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-150.0, -90.0));
    let (views, _) = drawing(&h);
    assert_eq!(views.len(), 1, "{}", common::notice(&h));
    assert_eq!(views[0]["view"]["kind"], "flat_pattern");

    // An extruded bracket has no base flange: the view says so until a K-factor is given.
    h.get_by_label("View Drawing View1").click();
    settle(&mut h);
    h.get_by_label("K-factor (empty: the base flange's)")
        .focus();
    settle(&mut h);
    h.get_by_label("K-factor (empty: the base flange's)")
        .type_text("0.44");
    h.run();
    h.key_press(eframe::egui::Key::Enter);
    settle(&mut h);
    assert_eq!(drawing(&h).0[0]["view"]["k_factor"], 0.44);
    // The blank is 42.1 by 30: wider than the box of a view with no lines.
    until(&mut h, "the flat pattern", |h| {
        let rect = h.get_by_label("View Drawing View1").rect();
        (rect.width() / rect.height() - 1.4).abs() < 0.15
    });

    // The overall length, clicked as on any view: an end, the other end, where it goes.
    let rect = h.get_by_label("View Drawing View1").rect();
    h.get_by_role_and_label(Role::Tab, "Annotation").click();
    h.step();
    h.get_by_label("Smart Dimension").click();
    settle(&mut h);
    let edge = |x: f32| eframe::egui::pos2(x, rect.center().y + 8.0);
    click_at(&mut h, edge(rect.left() + 4.0));
    click_at(&mut h, edge(rect.right() - 4.0));
    click_at(&mut h, rect.center_top() + vec2(0.0, -30.0));
    h.key_press(eframe::egui::Key::Escape);
    settle(&mut h);
    let held = {
        let session = h.state().model().session.as_ref().expect("open");
        let snapshot = session.working_snapshot();
        let found = snapshot.project.drawings().next().expect("a drawing");
        found.dimensions.len()
    };
    assert_eq!(held, 1, "{}", common::notice(&h));

    h.get_by_role_and_label(Role::Tab, "Tables").click();
    h.step();
    h.get_by_label("Bend Table").click();
    settle(&mut h);
    click_at(&mut h, block.left_top() + vec2(-60.0, -200.0));
    assert_eq!(drawing(&h).1[0]["kind"], "bend", "{}", common::notice(&h));
    until(&mut h, "the bend table", |h| {
        h.query_by_label("Bend table").is_some()
    });
    if std::env::var_os("COLLET_SHOTS").is_some() {
        h.step();
        h.render()
            .expect("renders")
            .save(dir.join("flat.png"))
            .expect("saves");
        eprintln!("kept {}", dir.display());
    } else {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// #673: a button that does not fit moves to the next row whole.
#[test]
fn a_narrow_window_keeps_the_toolbar_buttons_whole() {
    let dir = std::env::temp_dir().join(format!("collet-ui-narrow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes a folder");
    let file = dir.join("d.colletdrw");
    let mut session = Session::create(&file, "D").expect("creates");
    session.save().expect("saves");
    session.close().expect("closes");
    let mut h = common::harness_with(Some(file), false, KernelChoice::Mock);
    for width in [900.0, 1000.0, 1100.0, 1284.0, 1366.0] {
        h.set_size(vec2(width, 700.0));
        settle(&mut h);
        for (tab, labels) in [
            (
                "View Layout",
                &["Flat Pattern", "Model View", "Break View"][..],
            ),
            ("Annotation", &["More Dimensions", "Weld Symbol"][..]),
        ] {
            h.get_by_role_and_label(Role::Tab, tab).click();
            settle(&mut h);
            for label in labels {
                let rect = h.get_by_label(label).rect();
                assert!(
                    rect.width() < 100.0 && rect.right() <= width,
                    "{width}: {label} is at {rect:?}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
