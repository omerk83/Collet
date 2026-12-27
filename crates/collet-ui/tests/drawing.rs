//! The drawing window (20-3), driven as a person drives it: new drawing, the title block,
//! sheets, and Save As.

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
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

/// An empty folder, a part file in it with a named property, and a drawing of nothing yet.
fn files(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("collet-drawing-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes a folder");
    let part = dir.join("bracket.colletprt");
    let mut session = Session::create(&part, "Bracket").expect("creates");
    let id = session
        .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
        .expect("a part")["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "property.set",
            json!({"part": id, "name": "Description", "value": "Angle bracket"}),
        )
        .expect("a property");
    session.save().expect("saves");
    session.close().expect("closes");
    let drawing = dir.join("bracket.colletdrw");
    let mut session = Session::create(&drawing, "Bracket").expect("creates");
    session.save().expect("saves");
    session.close().expect("closes");
    (dir, drawing)
}

fn open(drawing: PathBuf, kernel: KernelChoice) -> (Harness<'static, App>, Script) {
    let script = Script::default();
    let mut h = common::harness_with(
        Some(drawing),
        std::env::var_os("COLLET_SHOTS").is_some(),
        kernel,
    );
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    (h, script)
}

fn press(h: &mut Harness<'_, App>, label: &str) {
    h.get_by_label(label).click();
    settle(h);
}

fn double_click(h: &mut Harness<'_, App>, label: &str) {
    let at = h.get_by_label(label).rect().center();
    // A step of the harness is about as long as the usual time between two clicks.
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    h.hover_at(at);
    settle(h);
    // One frame for each click: more of the harness's long steps would part them too far.
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(eframe::egui::Event::PointerButton {
                pos: at,
                button: eframe::egui::PointerButton::Primary,
                pressed,
                modifiers: eframe::egui::Modifiers::NONE,
            });
        }
        h.step();
    }
    settle(h);
}

/// Types `text` over what the box labelled `label` holds, and Enter.
fn fill(h: &mut Harness<'_, App>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    settle(h);
    h.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::A);
    h.get_by_label(label).type_text(text);
    h.run();
    h.key_press(eframe::egui::Key::Enter);
    settle(h);
}

fn drawing(h: &Harness<'_, App>) -> serde_json::Value {
    let model = h.state().model();
    let session = model.session.as_ref().expect("open");
    let snapshot = session.working_snapshot();
    let found = snapshot.project.drawings().next();
    let found = found.expect("a drawing");
    json!({
        "projection": found.projection,
        "model": found.model,
        "sheets": found.sheets.iter().map(|s| (**s).clone()).collect::<Vec<_>>(),
    })
}

/// The value of the drawing's property `name`.
fn property(h: &Harness<'_, App>, name: &str) -> String {
    let model = h.state().model();
    let session = model.session.as_ref().expect("open");
    let snapshot = session.working_snapshot();
    let found = snapshot.project.drawings().next().expect("a drawing");
    let value = found.properties.iter().find(|p| p.name == name);
    value.map(|p| p.value.clone()).unwrap_or_default()
}

fn field(h: &Harness<'_, App>, name: &str) -> String {
    let sheet = &drawing(h)["sheets"][0];
    let texts = sheet["sheet_format"]["texts"].as_array().expect("texts");
    let text = texts
        .iter()
        .find(|t| t["field"] == name)
        .expect("the field");
    text["text"].as_str().unwrap_or_default().to_owned()
}

/// Opens a tab of the toolbar.
fn tab(h: &mut Harness<'_, App>, name: &str) {
    h.get_by_role_and_label(Role::Tab, name).click();
    h.step();
    h.step();
}

#[test]
fn a_drawing_opens_with_its_sheet_and_title_block_and_is_edited_by_hand() {
    let (dir, file) = files("edit");
    let (mut h, script) = open(file.clone(), KernelChoice::Mock);
    assert!(h.query_by_label("Sheet properties").is_some());
    // In the tree and on the tabs.
    assert_eq!(h.query_all_by_label("Sheet1").count(), 2);

    // The part it is of, picked from a file: one undo step, and its properties show.
    script
        .0
        .borrow_mut()
        .push_back(dir.join("bracket.colletprt"));
    let before = common::history(&h).0;
    press(&mut h, "Model…");
    assert_eq!(common::history(&h).0, before + 1, "{}", common::notice(&h));
    assert_eq!(drawing(&h)["model"]["file"], "bracket.colletprt");
    assert!(h.query_by_label("Shows: Angle bracket").is_some());

    // A title block field, typed in the Details panel.
    let before = common::history(&h).0;
    fill(&mut h, "Drawn by", "OK");
    // The field is linked to a drawing property: that is set, and the link stays.
    assert_eq!(property(&h, "DrawnBy"), "OK");
    assert_eq!(field(&h, "drawn_by"), "$PRP:\"DrawnBy\"");
    assert_eq!(common::history(&h).0, before + 1);

    // The scale, written as SolidWorks writes it; nonsense is refused and says so.
    fill(&mut h, "Sheet scale", "1:2");
    assert_eq!(drawing(&h)["sheets"][0]["scale"], json!([1, 2]));
    let before = common::history(&h).0;
    fill(&mut h, "Sheet scale", "half");
    assert!(common::notice(&h).contains("not a scale"));
    assert_eq!(common::history(&h).0, before);

    // A second sheet, renamed, and both ways back.
    tab(&mut h, "Sheet");
    press(&mut h, "Add sheet");
    assert_eq!(drawing(&h)["sheets"].as_array().map(Vec::len), Some(2));
    h.query_all_by_label("Sheet2")
        .next()
        .expect("a tab")
        .click();
    settle(&mut h);
    fill(&mut h, "Name", "Details view");
    assert_eq!(drawing(&h)["sheets"][1]["name"], "Details view");
    h.state_mut()
        .model_mut()
        .pending
        .push(collet_ui::actions::Action::Undo);
    settle(&mut h);
    h.state_mut()
        .model_mut()
        .pending
        .push(collet_ui::actions::Action::Undo);
    settle(&mut h);
    // The sheet shown is gone: the first one is shown.
    assert_eq!(drawing(&h)["sheets"].as_array().map(Vec::len), Some(1));
    assert!(h.query_by_label("Sheet properties").is_some());

    // A field, typed into on the sheet itself; Escape leaves it as it was.
    let before = common::history(&h).0;
    double_click(&mut h, "Field drawn_date");
    fill(&mut h, "drawn_date", "2026-12-24");
    assert_eq!(property(&h, "DrawnDate"), "2026-12-24");
    assert_eq!(common::history(&h).0, before + 1);
    double_click(&mut h, "Field drawn_date");
    h.get_by_label("drawn_date").type_text("x");
    h.run();
    h.key_press(eframe::egui::Key::Escape);
    settle(&mut h);
    assert_eq!(property(&h, "DrawnDate"), "2026-12-24");
    assert!(h.query_by_label("drawn_date").is_none());
    // Typing into a field linked to the model takes the link's place, never adds to it.
    double_click(&mut h, "Field material");
    h.get_by_label("material").type_text("Brass");
    h.run();
    h.key_press(eframe::egui::Key::Enter);
    settle(&mut h);
    assert_eq!(field(&h, "material"), "Brass");

    // The tree's menu moves and deletes sheets.
    tab(&mut h, "Sheet");
    press(&mut h, "Add sheet");
    h.query_all_by_label("Sheet2")
        .next()
        .expect("a row")
        .click_secondary();
    settle(&mut h);
    press(&mut h, "Move up");
    assert_eq!(drawing(&h)["sheets"][0]["name"], "Sheet2");
    h.query_all_by_label("Sheet2")
        .next()
        .expect("a row")
        .click_secondary();
    settle(&mut h);
    press(&mut h, "Delete");
    assert_eq!(drawing(&h)["sheets"].as_array().map(Vec::len), Some(1));
    assert_eq!(drawing(&h)["sheets"][0]["name"], "Sheet1");

    // Save As keeps it a drawing, and its link to the part.
    let copy = dir.join("copy.colletdrw");
    script.0.borrow_mut().push_back(copy.clone());
    press(&mut h, "File");
    press(&mut h, "Save As…");
    assert!(copy.is_file(), "{}", common::notice(&h));
    assert!(h.query_by_label("Shows: Angle bracket").is_some());
    if std::env::var_os("COLLET_KEEP").is_some() {
        eprintln!("kept {}", copy.display());
    } else {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The weight is worked out off the window's thread and then stands in the title block.
#[test]
fn the_weight_of_the_part_is_filled_in() {
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, file) = files("weight");
    let part = dir.join("bracket.colletprt");
    let mut session = Session::open(&part).expect("opens");
    let id = session
        .working_snapshot()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": id, "type": "builtin/sketch", "name": "Outline",
                   "definition": {"plane": {"datum": "XY"}, "entities": [
                       {"id": "e_c", "circle": {"center": [0, 0], "radius": 10}}]}}),
        )
        .expect("a sketch")["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": id, "type": "builtin/extrude", "name": "Rod",
                   "definition": {"profile": {"sketch": sketch}, "depth": "100 mm"}}),
        )
        .expect("an extrusion");
    session.save().expect("saves");
    session.close().expect("closes");
    let (mut h, script) = open(file, KernelChoice::Occt);
    script.0.borrow_mut().push_back(part);
    h.get_by_label("Model…").click();
    let shown = |h: &Harness<'_, App>| {
        h.query_all_by_label_contains("Shows: ")
            .filter_map(|n| n.accesskit_node().value())
            .any(|l| l.ends_with(" g") || l.ends_with(" kg"))
    };
    h.step();
    h.step();
    let start = std::time::Instant::now();
    while !shown(&h) && start.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    assert!(shown(&h), "{:?}", h.state().model().problem);
    let _ = std::fs::remove_dir_all(dir);
}

/// File > Make Drawing from Part: a new drawing next to it, of that part.
#[test]
fn a_drawing_is_made_from_the_part_that_is_open() {
    let (dir, _) = files("from-part");
    let part = dir.join("bracket.colletprt");
    let script = Script::default();
    let mut h = common::harness_with(Some(part), false, KernelChoice::Mock);
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    press(&mut h, "File");
    press(&mut h, "Make Drawing from Part…");
    // The name and the folder are the part's; a drawing of that name is already there.
    fill(&mut h, "Name", "bracket sheet");
    assert!(dir.join("bracket sheet.colletdrw").is_file());
    assert_eq!(drawing(&h)["model"]["file"], "bracket.colletprt");
    assert!(h.query_by_label("Shows: Angle bracket").is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Report 24: a drawing reads its model from disk, so a part with changes not saved drew
/// as it was last saved, and said nothing. It now says so, and saves from there.
#[test]
fn a_drawing_of_an_unsaved_part_says_so_and_saves_it() {
    let (dir, _) = files("from-unsaved");
    let part = dir.join("bracket.colletprt");
    let before = std::fs::read(&part).expect("saved");
    let script = Script::default();
    let mut h = common::harness_with(Some(part.clone()), false, KernelChoice::Mock);
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    let session = h.state_mut().model_mut().session.as_mut().expect("open");
    let id = session
        .working_snapshot()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    session
        .run(
            Actor::User,
            "feature.create",
            json!({"part": id, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": [
                       {"id": "e_c", "circle": {"center": [0, 0], "radius": 10}}]}}),
        )
        .expect("a sketch");
    settle(&mut h);
    press(&mut h, "File");
    press(&mut h, "Make Drawing from Part…");
    fill(&mut h, "Name", "bracket sheet");
    assert_eq!(
        std::fs::read(&part).expect("there"),
        before,
        "not saved yet"
    );
    let save = h
        .query_all_by_label_contains("and update")
        .next()
        .expect("the bar");
    save.click();
    settle(&mut h);
    assert_ne!(std::fs::read(&part).expect("there"), before, "saved");
    assert!(h.query_all_by_label_contains("and update").next().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

fn views(h: &Harness<'_, App>) -> Vec<serde_json::Value> {
    let model = h.state().model();
    let session = model.session.as_ref().expect("open");
    let snapshot = session.working_snapshot();
    let found = snapshot.project.drawings().next().expect("a drawing");
    found
        .views
        .iter()
        .map(|v| serde_json::to_value(&**v).expect("json"))
        .collect()
}

/// Steps until the view's outline is wider than it is high by `shape` (its lines are in).
fn wait_for(h: &mut Harness<'_, App>, label: &str, shape: f32) -> eframe::egui::Rect {
    let start = std::time::Instant::now();
    loop {
        h.step();
        let rect = h.query_by_label(label).map(|n| n.rect());
        if let Some(rect) = rect
            && (rect.width() / rect.height() - shape).abs() < 0.4
        {
            return rect;
        }
        assert!(
            start.elapsed().as_secs() < 30,
            "{label}: {rect:?} {:?}",
            h.state().model().problem
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A 40 × 20 × 10 block and a drawing of it, open.
fn block_drawing(name: &str) -> (PathBuf, Harness<'static, App>, Script) {
    let (dir, file) = files(name);
    let part = dir.join("bracket.colletprt");
    let mut session = Session::open(&part).expect("opens");
    let id = session
        .working_snapshot()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": id, "type": "builtin/sketch", "name": "Outline",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        )
        .expect("a sketch")["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": id, "type": "builtin/extrude", "name": "Block",
                   "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
        )
        .expect("an extrusion");
    session.save().expect("saves");
    session.close().expect("closes");
    let (mut h, script) = open(file, KernelChoice::Occt);
    script.0.borrow_mut().push_back(part);
    h.get_by_label("Model…").click();
    // The weight is worked out on a thread: the window keeps repainting until it is in.
    h.step();
    h.step();
    (dir, h, script)
}

/// Where a place on the sheet is on screen, from the outline of the view at `at`.
fn click_at(h: &mut Harness<'_, App>, pos: eframe::egui::Pos2) {
    h.hover_at(pos);
    h.step();
    for pressed in [true, false] {
        h.event(eframe::egui::Event::PointerButton {
            pos,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: eframe::egui::Modifiers::NONE,
        });
        h.step();
    }
}

fn drag(h: &mut Harness<'_, App>, from: eframe::egui::Pos2, by: eframe::egui::Vec2) {
    use eframe::egui::{Event, Modifiers, PointerButton};
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.hover_at(from);
    h.step();
    h.event(button(from, true));
    h.step();
    for i in 1..=4 {
        h.hover_at(from + by * (i as f32 / 4.0));
        h.step();
    }
    h.event(button(from + by, false));
    h.step();
    h.step();
}

/// Three views made by mouse, moved, added to and deleted.
#[test]
fn views_are_placed_moved_and_deleted_by_mouse() {
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("views");
    h.get_by_label("Standard 3 View").click();
    h.step();
    h.step();
    // The front view goes low and left of the middle of the sheet, by the title block.
    let block = h.get_by_label("Field drawn_by").rect();
    let middle = block.left_top() + eframe::egui::vec2(-90.0, -30.0);
    let before = common::history(&h).0;
    click_at(&mut h, middle);
    assert_eq!(common::history(&h).0, before + 1, "one undo step");
    assert_eq!(views(&h).len(), 3);
    let front = wait_for(&mut h, "View Drawing View1", 3.0);
    let top = wait_for(&mut h, "View Drawing View2", 1.9);
    assert!(
        top.center().y < front.center().y,
        "third angle: top above front"
    );

    // Dragging the front view takes the others along, one undo step.
    let was = views(&h);
    let before = common::history(&h).0;
    drag(&mut h, front.center(), eframe::egui::vec2(30.0, 0.0));
    let now = views(&h);
    assert_eq!(common::history(&h).0, before + 1);
    let moved = now[0]["position"][0].as_f64().expect("a number")
        - was[0]["position"][0].as_f64().expect("a number");
    assert!(moved > 1.0);
    let top_moved = now[1]["position"][0].as_f64().expect("a number")
        - was[1]["position"][0].as_f64().expect("a number");
    assert!((moved - top_moved).abs() < 1e-9);
    // The right view stays at the front view's height when dragged down.
    let right = wait_for(&mut h, "View Drawing View3", 2.0);
    drag(&mut h, right.center(), eframe::egui::vec2(0.0, 40.0));
    assert_eq!(views(&h)[2]["position"][1], views(&h)[0]["position"][1]);

    // A view picked is deleted with the key, and Undo brings it back.
    let right = wait_for(&mut h, "View Drawing View3", 2.0);
    click_at(&mut h, right.center());
    h.step();
    assert!(h.query_by_label("View properties").is_some());
    h.key_press(eframe::egui::Key::Delete);
    h.step();
    h.step();
    assert_eq!(views(&h).len(), 2);
    h.state_mut()
        .model_mut()
        .pending
        .push(collet_ui::actions::Action::Undo);
    h.step();
    h.step();
    assert_eq!(views(&h).len(), 3);
    if std::env::var_os("COLLET_KEEP").is_some() {
        h.state_mut()
            .model_mut()
            .pending
            .push(collet_ui::actions::Action::Save);
        h.step();
        h.step();
        eprintln!("kept {}", dir.display());
    } else {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Projected and auxiliary views, and a view's properties.
#[test]
fn views_are_derived_and_their_properties_set() {
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("derived");
    h.get_by_label("Model View").click();
    h.step();
    h.step();
    h.get_by_label("Front").click();
    h.step();
    h.step();
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + eframe::egui::vec2(-90.0, -80.0));
    h.step();
    assert_eq!(views(&h).len(), 1);
    let front = wait_for(&mut h, "View Drawing View1", 3.0);

    // Folded out to the right from the view's own menu: choosing the entry places nothing.
    h.get_by_label("View Drawing View1").click_secondary();
    h.step();
    h.step();
    h.get_by_label("Projected view").click();
    h.step();
    h.step();
    assert_eq!(views(&h).len(), 1);
    click_at(&mut h, front.center() + eframe::egui::vec2(150.0, 3.0));
    h.step();
    let made = views(&h);
    assert_eq!(made.len(), 2);
    assert_eq!(made[1]["view"]["direction"], "right");
    assert_eq!(made[1]["position"][1], made[0]["position"][1]);

    // Square at the lower edge of the front view.
    click_at(&mut h, front.center());
    h.step();
    h.get_by_label("Auxiliary View").click();
    h.step();
    let lower = eframe::egui::pos2(front.center().x, front.bottom() - 4.0);
    click_at(&mut h, lower);
    click_at(&mut h, front.center() + eframe::egui::vec2(0.0, 90.0));
    h.step();
    let made = views(&h);
    assert_eq!(made.len(), 3, "{}", common::notice(&h));
    assert_eq!(made[2]["view"]["kind"], "auxiliary");
    wait_for(&mut h, "View Drawing View3", 2.0);

    // Esc leaves a placing without making anything.
    h.get_by_label("Standard 3 View").click();
    h.step();
    h.key_press(eframe::egui::Key::Escape);
    h.step();
    click_at(&mut h, block.left_top() + eframe::egui::vec2(-40.0, -100.0));
    h.step();
    assert_eq!(views(&h).len(), 3);

    // Hidden edges, a scale of its own, and back to the sheet's.
    click_at(&mut h, front.center());
    h.step();
    let before = common::history(&h).0;
    fill_stepping(&mut h, "View scale (empty: the sheet's)", "2:1");
    assert_eq!(views(&h)[0]["scale"], json!([2, 1]));
    fill_stepping(&mut h, "View scale (empty: the sheet's)", "");
    assert!(views(&h)[0]["scale"].is_null());
    h.get_by_label("Centre marks").click();
    h.step();
    h.step();
    assert_eq!(views(&h)[0]["display"]["centre_marks"], false);
    assert_eq!(common::history(&h).0, before + 3);

    // The auxiliary view of a level edge only moves up and down.
    let was = views(&h)[2]["position"].clone();
    let aux = wait_for(&mut h, "View Drawing View3", 2.0);
    drag(&mut h, aux.center(), eframe::egui::vec2(60.0, -20.0));
    let now = views(&h)[2]["position"].clone();
    let at = |v: &serde_json::Value, i: usize| v[i].as_f64().expect("a number");
    assert!((at(&now, 0) - at(&was, 0)).abs() < 1e-9, "{was} {now}");
    assert!(at(&now, 1) > at(&was, 1));

    // Deleting the front view takes what was derived from it, after asking.
    click_at(&mut h, front.center());
    h.step();
    h.get_by_label("Delete view").click();
    h.step();
    h.step();
    h.step();
    assert_eq!(views(&h).len(), 3);
    h.get_by_label("Cancel").click();
    h.step();
    h.step();
    assert_eq!(views(&h).len(), 3);
    h.get_by_label("Delete view").click();
    h.step();
    h.step();
    h.step();
    h.get_by_label("Delete").click();
    h.step();
    h.step();
    assert!(views(&h).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// [`fill`] while a thread keeps the window repainting.
fn fill_stepping(h: &mut Harness<'_, App>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(eframe::egui::Modifiers::COMMAND, eframe::egui::Key::A);
    h.step();
    if text.is_empty() {
        h.key_press(eframe::egui::Key::Backspace);
    } else {
        h.get_by_label(label).type_text(text);
    }
    h.step();
    h.key_press(eframe::egui::Key::Enter);
    h.step();
    h.step();
}

/// The model file gone or renamed: the drawing still opens and says what is wrong; a long
/// title is kept and a scale that does not fit the sheet is taken as asked.
#[test]
fn a_drawing_whose_model_is_gone_says_so() {
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, script) = block_drawing("gone");
    h.get_by_label("Standard 3 View").click();
    h.step();
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + eframe::egui::vec2(-90.0, -30.0));
    wait_for(&mut h, "View Drawing View1", 3.0);

    fill_stepping(&mut h, "Sheet scale", "100:1");
    assert_eq!(drawing(&h)["sheets"][0]["scale"], json!([100, 1]));
    let long = "A VERY LONG TITLE ".repeat(20);
    fill_stepping(&mut h, "Title", &long);
    assert_eq!(field(&h, "title"), long);
    h.state_mut()
        .model_mut()
        .pending
        .push(collet_ui::actions::Action::Save);
    h.step();
    h.step();
    drop(h);
    drop(script);

    std::fs::rename(dir.join("bracket.colletprt"), dir.join("renamed.colletprt")).expect("renames");
    let (mut h, _script) = open(dir.join("bracket.colletdrw"), KernelChoice::Occt);
    for _ in 0..5 {
        h.step();
    }
    assert_eq!(views(&h).len(), 3);
    assert!(h.query_by_label_contains("bracket.colletprt").is_some());
    h.get_by_label("View Drawing View1").click();
    h.step();
    h.step();
    assert!(h.query_by_label("View properties").is_some());
    assert!(h.query_by_label_contains("bracket.colletprt").is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Export PDF and DXF from the ribbon: made off the window's thread, said in the status bar.
#[test]
fn a_drawing_is_exported_by_mouse() {
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, script) = block_drawing("export");
    h.get_by_role_and_label(Role::Tab, "Sheet").click();
    h.step();
    for (label, name) in [("Export PDF…", "out.pdf"), ("Export DXF…", "out.dxf")] {
        let file = dir.join(name);
        script.0.borrow_mut().push_back(file.clone());
        h.get_by_label(label).click();
        let start = std::time::Instant::now();
        while !(file.is_file() && common::notice(&h).starts_with("Exported")) {
            h.step();
            assert!(start.elapsed().as_secs() < 30, "{}", common::notice(&h));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The projection angle is a sheet's, and a sheet is deleted from its tab.
#[test]
fn a_sheets_projection_and_its_tab_menu() {
    let (dir, file) = files("sheets");
    let (mut h, _script) = open(file, KernelChoice::Mock);
    press(&mut h, "+");
    let role = eframe::egui::accesskit::Role::ComboBox;
    // Far down the panel in a small window.
    h.get_by_role_and_label(role, "Projection").scroll_to_me();
    settle(&mut h);
    h.get_by_role_and_label(role, "Projection").click();
    settle(&mut h);
    press(&mut h, "First angle");
    let sheets = drawing(&h)["sheets"].clone();
    assert_eq!(sheets[1]["projection"], "first_angle", "{sheets}");
    assert!(sheets[0].get("projection").is_none());
    assert_eq!(drawing(&h)["projection"], "third_angle");

    // The second sheet's tab, which is the second thing of that name.
    let tab = h
        .query_all_by_label("Sheet2")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    tab.expect("a tab").click_secondary();
    settle(&mut h);
    press(&mut h, "Delete sheet");
    assert_eq!(drawing(&h)["sheets"].as_array().map(Vec::len), Some(1));
    let _ = std::fs::remove_dir_all(dir);
}

/// Make Drawing of an assembly, in a file with two, draws the one shown.
#[test]
fn a_drawing_is_made_from_the_assembly_that_is_open() {
    let (dir, _) = files("from-assembly");
    let file = dir.join("pair.colletasm");
    let mut session = Session::create(&file, "Pair").expect("creates");
    let second = session
        .run(Actor::Cli, "assembly.create", json!({"name": "Second"}))
        .expect("another")["id"]
        .clone();
    session.save().expect("saves");
    session.close().expect("closes");
    let script = Script::default();
    let mut h = common::harness_with(Some(file), false, KernelChoice::Mock);
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    press(&mut h, "File");
    press(&mut h, "Make Drawing from Assembly…");
    fill(&mut h, "Name", "pair sheet");
    let model = drawing(&h)["model"].clone();
    assert_eq!(model["file"], "pair.colletasm", "{model}");
    assert_ne!(model["document"], second);
    let _ = std::fs::remove_dir_all(dir);
}

/// The view tools: a section, a detail, a break, a crop and a broken-out section, each drawn
/// with the mouse.
#[test]
fn views_are_cut_detailed_broken_and_cropped_by_mouse() {
    use eframe::egui::vec2;
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("tools");
    h.get_by_label("Model View").click();
    h.step();
    h.step();
    h.get_by_label("Front").click();
    h.step();
    h.step();
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-90.0, -110.0));
    h.step();
    let front = wait_for(&mut h, "View Drawing View1", 3.0);
    let at = |x: f32, y: f32| front.center() + vec2(front.width() * x, front.height() * y);
    let tool = |h: &mut Harness<'_, App>, label: &str| {
        h.get_by_label(label).click();
        h.step();
        h.step();
    };

    // A level cutting line a little off level is snapped; the section goes below.
    tool(&mut h, "Section View");
    click_at(&mut h, at(-0.4, 0.0));
    click_at(&mut h, at(0.4, 0.02));
    click_at(&mut h, at(0.1, 2.5));
    h.step();
    let made = views(&h);
    assert_eq!(made.len(), 2, "{}", common::notice(&h));
    let kind = &made[1]["view"];
    assert_eq!(kind["kind"], "section");
    assert_eq!(kind["line"][0][1], kind["line"][1][1]);
    assert_eq!(
        kind["flip"], true,
        "below is the other side of a level line"
    );
    assert_eq!(made[1]["position"][0], made[0]["position"][0]);
    wait_for(&mut h, "View Drawing View2", 1.9);

    tool(&mut h, "Detail View");
    click_at(&mut h, at(-0.3, 0.0));
    click_at(&mut h, at(-0.15, 0.0));
    click_at(&mut h, front.center() + vec2(200.0, -20.0));
    h.step();
    let made = views(&h);
    assert_eq!(made.len(), 3, "{}", common::notice(&h));
    assert_eq!(made[2]["view"]["kind"], "detail");
    let radius = made[2]["view"]["radius"].as_f64().expect("a radius");
    assert!((radius - 6.0).abs() < 1.0, "{radius}");

    tool(&mut h, "Break View");
    tool(&mut h, "Vertical break lines");
    click_at(&mut h, at(0.05, 0.0));
    click_at(&mut h, at(0.4, 0.0));
    h.step();
    let breaks = views(&h)[0]["breaks"].clone();
    assert_eq!(breaks[0]["runs"], "vertical", "{breaks}");
    let span = breaks[0]["to"].as_f64().expect("to") - breaks[0]["from"].as_f64().expect("from");
    assert!(span > 12.0 && span < 20.0, "{span}");

    // The front view is narrower now.
    let start = std::time::Instant::now();
    let front = loop {
        h.step();
        let rect = h.get_by_label("View Drawing View1").rect();
        if rect.width() < front.width() - 2.0 {
            break rect;
        }
        assert!(start.elapsed().as_secs() < 30, "{rect:?}");
    };
    let at = |x: f32, y: f32| front.center() + vec2(front.width() * x, front.height() * y);
    tool(&mut h, "Broken-out Section");
    for (x, y) in [
        (-0.35, -0.2),
        (-0.1, -0.2),
        (-0.1, 0.2),
        (-0.35, 0.2),
        (-0.35, -0.2),
    ] {
        click_at(&mut h, at(x, y));
    }
    h.step();
    h.step();
    h.get_by_label("OK").click();
    h.step();
    h.step();
    let pockets = views(&h)[0]["broken_out"].clone();
    assert_eq!(pockets[0]["depth"], 5.0, "{pockets} {}", common::notice(&h));

    tool(&mut h, "Crop View");
    click_at(&mut h, at(0.0, 0.0));
    click_at(&mut h, at(0.3, 0.0));
    h.step();
    assert_eq!(views(&h)[0]["crop"]["shape"], "circle");

    // And taken off again.
    click_at(&mut h, front.center());
    h.step();
    h.step();
    for label in ["Remove crop", "Remove breaks", "Close broken-out sections"] {
        h.get_by_label(label).click();
        h.step();
        h.step();
        h.step();
    }
    let front = &views(&h)[0];
    assert!(
        front.get("crop").is_none_or(serde_json::Value::is_null),
        "{front}"
    );
    assert!(front.get("breaks").is_none(), "{front}");
    assert!(front.get("broken_out").is_none(), "{front}");
    let _ = std::fs::remove_dir_all(dir);
}

fn dimensions(h: &Harness<'_, App>) -> Vec<serde_json::Value> {
    let model = h.state().model();
    let session = model.session.as_ref().expect("open");
    let snapshot = session.working_snapshot();
    let found = snapshot.project.drawings().next().expect("a drawing");
    found
        .dimensions
        .iter()
        .map(|d| serde_json::to_value(&**d).expect("json"))
        .collect()
}

/// Smart Dimension: an edge, two edges and two corners, then a dimension moved, edited and
/// deleted.
#[test]
fn dimensions_are_placed_by_clicking() {
    use eframe::egui::vec2;
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("dims");
    h.get_by_label("Model View").click();
    h.step();
    h.step();
    h.get_by_label("Front").click();
    h.step();
    h.step();
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-90.0, -110.0));
    h.step();
    let front = wait_for(&mut h, "View Drawing View1", 3.0).shrink(4.0);
    h.get_by_role_and_label(Role::Tab, "Annotation").click();
    h.step();
    h.get_by_label("Smart Dimension").click();
    h.step();
    h.step();
    let before = common::history(&h).0;

    // The bottom edge, then below it.
    click_at(&mut h, front.center_bottom() + vec2(5.0, 0.0));
    click_at(&mut h, front.center_bottom() + vec2(0.0, 30.0));
    h.step();
    h.step();
    let made = dimensions(&h);
    assert_eq!(made.len(), 1, "{}", common::notice(&h));
    assert_eq!(made[0]["kind"], "length");
    assert!(h.query_by_label("Dimension 40").is_some());

    // The two upright edges, then above.
    click_at(&mut h, front.left_center());
    click_at(&mut h, front.right_center());
    click_at(&mut h, front.center_top() + vec2(0.0, -30.0));
    h.step();
    h.step();
    assert_eq!(dimensions(&h)[1]["kind"], "distance");

    // Two corners, the text to the left of them: the height.
    click_at(&mut h, front.left_top());
    click_at(&mut h, front.left_bottom());
    click_at(&mut h, front.left_center() + vec2(-40.0, 0.0));
    h.step();
    h.step();
    let made = dimensions(&h);
    assert_eq!(made[2]["kind"], "vertical", "{made:?}");
    assert!(h.query_by_label("Dimension 10").is_some());
    assert_eq!(common::history(&h).0, before + 3);

    // Esc leaves the tool; a dimension is then dragged.
    h.key_press(eframe::egui::Key::Escape);
    h.step();
    h.step();
    let was = dimensions(&h)[2]["position"].clone();
    let label = h.get_by_label("Dimension 10").rect().center();
    drag(&mut h, label, vec2(-25.0, 0.0));
    let now = dimensions(&h)[2]["position"].clone();
    assert!(now[0].as_f64() < was[0].as_f64(), "{was} {now}");

    // Its properties, then the key that deletes it.
    let label = h.get_by_label("Dimension 10").rect().center();
    click_at(&mut h, label);
    h.step();
    h.step();
    assert!(
        h.query_all_by_label("Dimension properties")
            .next()
            .is_some()
    );
    fill_stepping(&mut h, "Suffix", " TYP");
    h.step();
    assert!(h.query_by_label("Dimension 10 TYP").is_some());
    h.key_press(eframe::egui::Key::Delete);
    h.step();
    h.step();
    assert_eq!(dimensions(&h).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// A half section put on the other side from the one clicked still makes a view.
#[test]
fn a_half_section_goes_on_the_side_its_leg_was_drawn_to() {
    use eframe::egui::vec2;
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("half");
    h.get_by_label("Model View").click();
    h.step();
    h.step();
    h.get_by_label("Front").click();
    h.step();
    h.step();
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-90.0, -110.0));
    h.step();
    let front = wait_for(&mut h, "View Drawing View1", 3.0);
    let at = |x: f32, y: f32| front.center() + vec2(front.width() * x, front.height() * y);
    h.get_by_label("Half Section").click();
    h.step();
    h.step();
    // A level leg, turning down, then the view asked for above.
    click_at(&mut h, at(-0.4, 0.0));
    click_at(&mut h, at(0.0, 0.0));
    click_at(&mut h, at(0.0, 0.8));
    click_at(&mut h, at(0.0, -2.5));
    h.step();
    let made = views(&h);
    assert_eq!(made.len(), 2, "{}", common::notice(&h));
    assert_eq!(made[1]["view"]["flip"], true);
    assert!(made[1]["position"][1].as_f64() < made[0]["position"][1].as_f64());
    wait_for(&mut h, "View Drawing View2", 1.9);
    let failed = h.state().model().problem.clone();
    assert!(failed.is_none(), "{failed:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Steps until `label` is on the sheet: it is read on a thread of its own.
fn shown(h: &mut Harness<'_, App>, label: &str) -> eframe::egui::Rect {
    let start = std::time::Instant::now();
    loop {
        h.step();
        if let Some(found) = h.query_by_label(label) {
            return found.rect();
        }
        assert!(
            start.elapsed().as_secs() < 30,
            "{label}: {:?}",
            h.state().model().problem
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A parts list, auto balloon and a balloon by hand on a drawing of an assembly, then moved and
/// deleted by mouse.
#[test]
fn a_parts_list_and_balloons_are_placed_by_mouse() {
    use eframe::egui::{Key, vec2};
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, h, _) = block_drawing("tables");
    drop(h);
    // Two of the block, side by side.
    let asm = dir.join("pair.colletasm");
    let mut session = Session::create(&asm, "Pair").expect("creates");
    let id = session
        .assembly_document()
        .expect("an assembly")
        .to_string();
    for x in [0, 60] {
        session
            .run(
                Actor::Cli,
                "component.insert",
                json!({"assembly": id, "path": "bracket.colletprt",
                       "pose": {"position": [x, 0, 0], "rotation": [1, 0, 0, 0]}}),
            )
            .expect("inserted");
    }
    session.save().expect("saves");
    session.close().expect("closes");
    let file = dir.join("pair.colletdrw");
    let mut session = Session::create(&file, "Pair drawing").expect("creates");
    session.save().expect("saves");
    session.close().expect("closes");
    let (mut h, script) = open(file, KernelChoice::Occt);
    script.0.borrow_mut().push_back(asm);
    let step = |h: &mut Harness<'_, App>, label: &str| {
        h.get_by_label(label).click();
        h.step();
        h.step();
    };
    step(&mut h, "Model…");
    step(&mut h, "Model View");
    step(&mut h, "Top");
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-60.0, -90.0));
    h.step();
    let view = wait_for(&mut h, "View Drawing View1", 4.2);
    let count = |h: &Harness<'_, App>, what: &str| {
        let session = h.state().model().session.as_ref().expect("open");
        let snapshot = session.working_snapshot();
        let found = snapshot.project.drawings().next().expect("a drawing");
        match what {
            "tables" => found.tables.len(),
            _ => found.balloons.len(),
        }
    };

    click_at(&mut h, view.center());
    h.step();
    tab(&mut h, "Tables");
    step(&mut h, "Parts List");
    click_at(&mut h, view.center() + vec2(0.0, -150.0));
    h.step();
    assert_eq!(count(&h, "tables"), 1, "{}", common::notice(&h));
    shown(&mut h, "Parts list");

    click_at(&mut h, view.center());
    h.step();
    tab(&mut h, "Annotation");
    step(&mut h, "Auto Balloon");
    let balloon = shown(&mut h, "Balloon 1");
    assert_eq!(count(&h, "balloons"), 1, "{}", common::notice(&h));

    // Dragged, and then deleted with the key.
    drag(&mut h, balloon.center(), vec2(30.0, -20.0));
    for _ in 0..200 {
        h.step();
        let now = h.query_by_label("Balloon 1").map(|n| n.rect().center());
        if now.is_some_and(|c| (c - balloon.center()).length() > 25.0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let moved = h.get_by_label("Balloon 1").rect().center();
    assert!(
        (moved - balloon.center() - vec2(30.0, -20.0)).length() < 3.0,
        "{moved} from {}",
        balloon.center()
    );
    click_at(&mut h, moved);
    h.step();
    assert!(h.query_all_by_label("Balloon properties").next().is_some());
    h.key_press(Key::Delete);
    h.step();
    h.step();
    assert_eq!(count(&h, "balloons"), 0);

    // By hand: what it points at, then where it goes.
    tab(&mut h, "Annotation");
    step(&mut h, "Balloon");
    click_at(&mut h, view.left_center() + vec2(1.0, 0.0));
    click_at(&mut h, view.center() + vec2(0.0, 90.0));
    h.step();
    assert_eq!(count(&h, "balloons"), 1, "{}", common::notice(&h));
    shown(&mut h, "Balloon 1");
    h.key_press(Key::Escape);
    h.step();

    // Exploded is a tick on the view's properties.
    click_at(&mut h, view.center());
    h.step();
    step(&mut h, "Exploded");
    let session = h.state().model().session.as_ref().expect("open");
    let snapshot = session.working_snapshot();
    let found = snapshot.project.drawings().next().expect("a drawing");
    assert!(found.views.iter().all(|v| v.exploded));
    let _ = std::fs::remove_dir_all(dir);
}

/// Model Items puts the sketch's and the feature's own dimensions on the view picked.
#[test]
fn model_items_are_added_to_the_view_picked() {
    use eframe::egui::vec2;
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("items");
    let step = |h: &mut Harness<'_, App>, label: &str| {
        h.get_by_label(label).click();
        h.step();
        h.step();
    };
    step(&mut h, "Model View");
    step(&mut h, "Front");
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-90.0, -110.0));
    h.step();
    let front = wait_for(&mut h, "View Drawing View1", 3.0);
    click_at(&mut h, front.center());
    h.step();
    tab(&mut h, "Annotation");
    step(&mut h, "Model Items");
    let start = std::time::Instant::now();
    while dimensions(&h).is_empty() {
        h.step();
        assert!(
            start.elapsed().as_secs() < 30,
            "{:?} {}",
            h.state().model().problem,
            common::notice(&h)
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Asked again, there is nothing left.
    tab(&mut h, "Annotation");
    step(&mut h, "Model Items");
    while !common::notice(&h).contains("no model dimension left") {
        h.step();
        assert!(start.elapsed().as_secs() < 60, "{}", common::notice(&h));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A note on the sheet, a datum on an edge and the revision table: added by mouse, edited in
/// the properties, dragged and deleted.
#[test]
fn annotations_are_added_edited_and_deleted_by_mouse() {
    use eframe::egui::{Key, vec2};
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, mut h, _script) = block_drawing("notes");
    let step = |h: &mut Harness<'_, App>, label: &str| {
        h.get_by_label(label).click();
        h.step();
        h.step();
    };
    let notes = |h: &Harness<'_, App>| {
        let session = h.state().model().session.as_ref().expect("open");
        let snapshot = session.working_snapshot();
        let found = snapshot.project.drawings().next().expect("a drawing");
        json!(found.annotations)
    };
    step(&mut h, "Model View");
    step(&mut h, "Front");
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-90.0, -110.0));
    h.step();
    let front = wait_for(&mut h, "View Drawing View1", 3.0);

    // A note in an empty place, then typed over.
    tab(&mut h, "Annotation");
    step(&mut h, "Note");
    click_at(&mut h, front.center() + vec2(-60.0, -120.0));
    shown(&mut h, "Annotation note");
    h.step();
    assert!(h.query_all_by_label("Note properties").next().is_some());
    // The new note has the typing, with its word selected.
    h.step();
    h.event(eframe::egui::Event::Text("DEBURR ALL EDGES".to_owned()));
    h.step();
    click_at(&mut h, front.center() + vec2(120.0, -120.0));
    h.step();
    assert_eq!(notes(&h)[0]["text"], json!(["DEBURR ALL EDGES"]));

    // A datum points at an edge and takes the first letter.
    tab(&mut h, "Annotation");
    step(&mut h, "Datum");
    click_at(&mut h, front.center_bottom() + vec2(0.0, -1.0));
    click_at(&mut h, front.center_bottom() + vec2(0.0, 40.0));
    shown(&mut h, "Annotation datum");
    let made = notes(&h);
    assert_eq!(made[1]["text"], json!(["A"]), "{}", common::notice(&h));
    assert!(made[1]["anchor"].is_object());

    // The revision table starts with revision A and takes another.
    tab(&mut h, "Tables");
    step(&mut h, "Revision Table");
    shown(&mut h, "Annotation revisions");
    h.step();
    step(&mut h, "Add revision");
    assert_eq!(notes(&h)[2]["revisions"][1]["rev"], "B");
    // Far down the panel in a small window.
    h.get_by_label("Remove revision 2").scroll_to_me();
    // The scroll is animated.
    for _ in 0..40 {
        h.step();
    }
    step(&mut h, "Remove revision 2");
    assert_eq!(notes(&h)[2]["revisions"].as_array().map(Vec::len), Some(1));
    // Space brings no view selector over a drawing.
    h.key_press(Key::Space);
    h.step();
    h.step();
    assert!(h.query_by_label("Isometric").is_none());

    // Dragged by its text, and deleted with the key.
    let before = notes(&h)[0]["position"].clone();
    let note = shown(&mut h, "Annotation note");
    drag(&mut h, note.center(), vec2(30.0, 20.0));
    h.step();
    assert_ne!(notes(&h)[0]["position"], before);
    let note = shown(&mut h, "Annotation note");
    click_at(&mut h, note.center());
    h.step();
    h.key_press(Key::Delete);
    h.step();
    h.step();
    assert_eq!(notes(&h).as_array().map(Vec::len), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}

/// Smart Dimension on a hole seen end on reads a diameter, though its two edges lie on one
/// another.
#[test]
fn a_hole_is_dimensioned_as_a_diameter() {
    use eframe::egui::vec2;
    if std::env::var_os("OCCT_ROOT").is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let (dir, file) = files("hole");
    let part = dir.join("bracket.colletprt");
    let mut session = Session::open(&part).expect("opens");
    let id = session
        .working_snapshot()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    let corners = [[0, 0], [40, 0], [40, 40], [0, 40]];
    let mut drawn: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    drawn.push(json!({"id": "e_c1", "circle": {"center": [20, 20], "radius": 8}}));
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": id, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": drawn}}),
        )
        .expect("a sketch")["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": id, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
        )
        .expect("an extrusion");
    session.save().expect("saves");
    session.close().expect("closes");
    let (mut h, script) = open(file, KernelChoice::Occt);
    script.0.borrow_mut().push_back(part);
    let step = |h: &mut Harness<'_, App>, label: &str| {
        h.get_by_label(label).click();
        h.step();
        h.step();
    };
    step(&mut h, "Model…");
    step(&mut h, "Model View");
    step(&mut h, "Top");
    let block = h.get_by_label("Field drawn_by").rect();
    click_at(&mut h, block.left_top() + vec2(-90.0, -130.0));
    h.step();
    let top = wait_for(&mut h, "View Drawing View1", 1.0);
    tab(&mut h, "Annotation");
    step(&mut h, "Smart Dimension");
    // The hole is 16 across on a plate of 40.
    let rim = top.center() + vec2(top.width() * 0.2, 0.0);
    click_at(&mut h, rim);
    click_at(&mut h, rim + vec2(80.0, -80.0));
    h.step();
    assert_eq!(
        dimensions(&h)[0]["kind"],
        "diameter",
        "{}",
        common::notice(&h)
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The format of the first sheet, as the document holds it.
fn format_of(h: &Harness<'_, App>) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let sheet = &drawing(h)["sheets"][0];
    let list = |key: &str| sheet["sheet_format"][key].as_array().cloned();
    (list("texts").expect("texts"), list("lines").expect("lines"))
}

fn clicked(h: &mut Harness<'_, App>, at: eframe::egui::Pos2) {
    click_at(h, at);
    settle(h);
}

fn shot(h: &mut Harness<'_, App>, name: &str) {
    if let Ok(folder) = std::env::var("COLLET_SHOTS") {
        let image = h.render().expect("renders");
        image
            .save(format!("{folder}/{name}.png"))
            .expect("writes the picture");
    }
}

/// Edit Sheet Format by hand: a note and a line added, moved and deleted, the format saved,
/// chosen again, and the general tolerances changed.
#[test]
fn a_sheet_format_is_edited_saved_and_chosen_again() {
    let (dir, file) = files("format");
    let config = dir.join("config");
    let (mut h, script) = open(file, KernelChoice::Mock);
    h.state_mut().keep_presets_in(config.clone());
    settle(&mut h);

    // General tolerances, as the title block states them.
    fill(&mut h, "X (mm)", "0.3");
    assert!(h.query_by_label("Shows: X \u{b1}0.3").is_some());

    press(&mut h, "Edit sheet format");
    let (texts, lines) = format_of(&h);
    let before = common::history(&h).0;

    // A note, put down on an empty part of the sheet and typed.
    let title = h.get_by_label("Text UNLESS OTHERWISE SPECIFIED:").rect();
    let spot = title.center() - eframe::egui::vec2(0.0, 220.0);
    press(&mut h, "Add note");
    clicked(&mut h, spot);
    assert_eq!(format_of(&h).0.len(), texts.len() + 1);
    fill(&mut h, "Text", "ACME Ltd");
    let added = |h: &Harness<'_, App>| format_of(h).0.last().cloned().expect("a note");
    assert_eq!(added(&h)["text"], "ACME Ltd");
    assert_eq!(common::history(&h).0, before + 2);

    // Dragged, it moves by one undo step.
    let at = added(&h)["at"].clone();
    let note = h.get_by_label("Text ACME Ltd").rect().center();
    drag(&mut h, note, eframe::egui::vec2(60.0, 30.0));
    settle(&mut h);
    let moved = added(&h)["at"].clone();
    assert!(moved[0].as_f64() > at[0].as_f64(), "{at} {moved}");
    assert!(moved[1].as_f64() < at[1].as_f64(), "{at} {moved}");
    assert_eq!(common::history(&h).0, before + 3);

    // A line, drawn nearly level, is level.
    press(&mut h, "Add line");
    clicked(&mut h, spot - eframe::egui::vec2(0.0, 40.0));
    clicked(&mut h, spot - eframe::egui::vec2(-120.0, 41.0));
    let line = format_of(&h).1.last().cloned().expect("a line");
    assert_eq!(format_of(&h).1.len(), lines.len() + 1);
    assert_eq!(line["from"][1], line["to"][1], "{line}");
    // It is picked: Delete removes it.
    h.key_press(eframe::egui::Key::Delete);
    settle(&mut h);
    assert_eq!(format_of(&h).1.len(), lines.len());

    shot(&mut h, "format-edit");
    // A picture from a file, moved, made wider by its corner and by number.
    let logo = dir.join("logo.png");
    image::RgbaImage::from_fn(80, 40, |x, _| image::Rgba([(x * 3) as u8, 60, 200, 255]))
        .save(&logo)
        .expect("a picture");
    script.0.borrow_mut().push_back(logo);
    let before = common::history(&h).0;
    press(&mut h, "Add picture…");
    let picture = |h: &Harness<'_, App>| {
        let sheet = &drawing(h)["sheets"][0]["sheet_format"];
        sheet["pictures"][0].clone()
    };
    assert_eq!(picture(&h)["width"], json!(40.0), "{}", common::notice(&h));
    assert_eq!(picture(&h)["height"], json!(20.0));
    assert_eq!(common::history(&h).0, before + 1);
    let at = picture(&h)["at"].clone();
    let middle = h.get_by_label("Picture 1").rect().center();
    drag(&mut h, middle, eframe::egui::vec2(-50.0, 0.0));
    settle(&mut h);
    assert!(picture(&h)["at"][0].as_f64() < at[0].as_f64());
    let corner = h.get_by_label("Resize picture").rect().center();
    drag(&mut h, corner, eframe::egui::vec2(40.0, -20.0));
    settle(&mut h);
    let (width, height) = (
        picture(&h)["width"].as_f64(),
        picture(&h)["height"].as_f64(),
    );
    let (width, height) = (width.expect("wide"), height.expect("high"));
    assert!(
        width > 45.0 && (width - 2.0 * height).abs() < 1e-9,
        "{width} {height}"
    );
    fill(&mut h, "Width (mm)", "30");
    assert_eq!(picture(&h)["height"], json!(15.0));
    // A file that is no picture is refused.
    let other = dir.join("notes.png");
    std::fs::write(&other, "not a picture").expect("writes");
    script.0.borrow_mut().push_back(other);
    let before = common::history(&h).0;
    press(&mut h, "Add picture…");
    assert!(
        common::notice(&h).contains("PNG or JPEG"),
        "{}",
        common::notice(&h)
    );
    assert_eq!(common::history(&h).0, before);
    shot(&mut h, "picture-edit");

    // Saved under a name, and the sheet says so.
    let note = h.get_by_label("Text ACME Ltd").rect().center();
    clicked(&mut h, note + eframe::egui::vec2(0.0, -60.0));
    fill(&mut h, "Save format as", "Shop A");
    press(&mut h, "Save format");
    assert!(
        config.join("sheet-formats/Shop A.colletfmt").exists(),
        "{}",
        common::notice(&h)
    );
    assert_eq!(drawing(&h)["sheets"][0]["sheet_format"]["name"], "Shop A");
    press(&mut h, "Use for new drawings");
    h.query_all_by_label("Exit sheet format")
        .next()
        .expect("a button")
        .click();
    settle(&mut h);
    assert!(h.query_by_label("Sheet properties").is_some());

    shot(&mut h, "format-sheet");
    press(&mut h, "Tools");
    press(&mut h, "Options…");
    press(&mut h, "Drawings");
    shot(&mut h, "format-options");
    // A drawing made now starts with the saved format.
    let model = h.state_mut().model_mut();
    let session = model.session.as_mut().expect("open");
    let made = session
        .run(Actor::User, "drawing.create", json!({"name": "Second"}))
        .expect("a drawing");
    let got = session
        .run(Actor::User, "drawing.get", json!({"drawing": made["id"]}))
        .expect("reads");
    assert_eq!(got["sheets"][0]["sheet_format"]["name"], "Shop A");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A row just clicked has the keyboard, so Shift+F10 opens its menu.
#[test]
fn shift_f10_opens_the_menu_of_a_clicked_sheet_row() {
    let (dir, file) = files("shift-f10");
    let (mut h, _script) = open(file, KernelChoice::Mock);
    // The row is the first of the two "Sheet1": the other is the tab under the sheet.
    h.query_all_by_label("Sheet1")
        .next()
        .expect("a row")
        .click();
    settle(&mut h);
    h.key_press_modifiers(eframe::egui::Modifiers::SHIFT, eframe::egui::Key::F10);
    settle(&mut h);
    assert!(h.query_by_label("Move up").is_some());
    let _ = std::fs::remove_dir_all(dir);
}
