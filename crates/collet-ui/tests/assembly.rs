//! The assembly window (17-3): a hinge built by mouse swings when dragged. Needs
//! OpenCASCADE and a graphics adapter.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use collet_app_core::{Actor, KernelChoice, Pose, Session};
use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::files::Folders;
use collet_ui::sketch;
use collet_ui::sketch::edit::{Edit, Editing};
use collet_ui::sketch::geometry::Geom;
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::DVec3;
use serde_json::{Value, json};

mod common;
use common::{can_draw, click, harness_with, history, notice, view_rect};

/// What the dialogs answer, in order.
#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

/// A part file holding one extrusion of `entities`.
fn part(file: &Path, entities: Value, depth: &str) {
    let mut session = Session::create(file, "Part").expect("creates");
    let mut run = |command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Part"}))["id"].clone();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": depth}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

/// A 20 mm pin and a 5 mm thick arm with a hole for it, and an empty assembly.
fn hinge(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-ui-hinge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let circle = json!({"id": "e_c1", "circle": {"center": [0, 0], "radius": 5}});
    part(&dir.join("pin.colletprt"), json!([circle]), "20 mm");
    let corners = [[-8, -8], [52, -8], [52, 8], [-8, 8]];
    let mut arm: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    arm.push(circle);
    part(&dir.join("arm.colletprt"), json!(arm), "5 mm");
    let session = Session::create(&dir.join("hinge.colletasm"), "Hinge").expect("creates");
    session.close().expect("closes");
    dir
}

fn settle(h: &mut Harness<'_, App>) {
    h.run();
    h.run();
}

fn on_screen(h: &Harness<'_, App>, point: [f64; 3]) -> egui::Pos2 {
    h.state()
        .view()
        .on_screen(view_rect(h), DVec3::from_array(point))
}

fn pick(h: &mut Harness<'_, App>, point: [f64; 3]) {
    let at = on_screen(h, point);
    h.hover_at(at);
    settle(h);
    click(h, at, egui::Modifiers::NONE);
    settle(h);
}

fn press(h: &mut Harness<'_, App>, label: &str) {
    // A panel's lower cards can be past the bottom of the window.
    h.get_by_label(label).scroll_to_me();
    settle(h);
    h.get_by_label(label).click();
    settle(h);
}

/// The pose of the component called `name`.
fn pose(h: &Harness<'_, App>, name: &str) -> Pose {
    let session = h.state().model().session.as_ref().expect("open");
    let project = &session.bus().committed().project;
    let assembly = project.assemblies().next().expect("an assembly");
    let found = assembly.components.iter().find(|c| c.name == name);
    found.unwrap_or_else(|| panic!("no component {name}")).pose
}

/// Presses the left button at `from`, moves in steps to `to` and releases.
fn drag(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    settle(h);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(button(from, true));
    h.run();
    for step in 1..=10 {
        let pos = from + (to - from) * (step as f32 / 10.0);
        h.event(egui::Event::PointerMoved(pos));
        h.run();
    }
    h.event(button(to, false));
    settle(h);
}

#[test]
fn a_hinge_built_by_mouse_swings_when_dragged() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("swing");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);

    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        let before = history(&h).0;
        press(&mut h, "Insert Component");
        assert_eq!(history(&h).0, before + 1, "one undo step: {}", notice(&h));
    }
    let beside = pose(&h, "arm<1>").position;
    assert!(beside[0] > 13.0, "placed clear of the pin: {beside:?}");

    // Concentric: the top edge of the pin and the top edge of the arm's hole.
    press(&mut h, "Mate");
    pick(&mut h, [-5.0, 0.0, 20.0]);
    pick(&mut h, [beside[0], 5.0, 5.0]);
    press(&mut h, "OK");
    let held = pose(&h, "arm<1>").position;
    assert!(
        held[0].abs() < 1e-6 && held[1].abs() < 1e-6,
        "{held:?}: {}",
        notice(&h)
    );
    // Distance: the top faces.
    pick(&mut h, [0.0, 0.0, 20.0]);
    pick(&mut h, [40.0, 0.0, held[2] + 5.0]);
    press(&mut h, "Distance");
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance value")
        .scroll_to_me();
    settle(&mut h);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance value")
        .click();
    settle(&mut h);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance value")
        .type_text("5 mm");
    settle(&mut h);
    press(&mut h, "OK");
    press(&mut h, "Cancel");
    let mated = pose(&h, "arm<1>");
    assert!(
        ((mated.position[2] + 5.0 - 20.0).abs() - 5.0).abs() < 1e-6,
        "{:?}: {}",
        mated.position,
        notice(&h)
    );
    assert!(h.query_by_label("1 degree of freedom").is_some());

    // Drag the far end of the arm sideways: it swings about the pin.
    let top = mated.position[2] + 5.0;
    let end = mated.point([40.0, 0.0, 5.0]);
    let to = [end[0] * 0.5, end[0] * 0.8, top];
    let (from, to) = (on_screen(&h, end), on_screen(&h, to));
    let before = history(&h).0;
    drag(&mut h, from, to);
    assert_eq!(history(&h).0, before + 1, "one undo step: {}", notice(&h));
    let swung = pose(&h, "arm<1>");
    let after = swung.point([40.0, 0.0, 5.0]);
    assert!(
        (after[1] - end[1]).abs() > 10.0,
        "it swung: {end:?} to {after:?}"
    );
    assert!(
        swung.position[0].abs() < 1e-6 && swung.position[1].abs() < 1e-6,
        "about the pin: {:?}",
        swung.position
    );
    assert!((swung.position[2] - mated.position[2]).abs() < 1e-6);
}

/// Presses the right button at `from`, moves in steps and releases.
fn turn(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    settle(h);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(button(from, true));
    h.run();
    for step in 1..=10 {
        let pos = from + (to - from) * (step as f32 / 10.0);
        h.event(egui::Event::PointerMoved(pos));
        h.run();
    }
    h.event(button(to, false));
    settle(h);
}

#[test]
fn components_turn_suppress_delete_and_open_from_the_tree() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("tree");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        press(&mut h, "Insert Component");
    }

    // The right button turns the free arm; the fixed pin neither turns nor moves.
    let before = history(&h).0;
    let placed = pose(&h, "arm<1>");
    let on = on_screen(&h, placed.point([30.0, 0.0, 5.0]));
    turn(&mut h, on, on + egui::vec2(60.0, 0.0));
    assert_eq!(history(&h).0, before + 1, "one undo step: {}", notice(&h));
    assert!(pose(&h, "arm<1>").rotation[0].abs() < 0.999);
    let on = on_screen(&h, [-2.0, 0.0, 20.0]);
    let steady = history(&h);
    turn(&mut h, on, on + egui::vec2(60.0, 0.0));
    assert_eq!(history(&h), steady);

    // Delete on the row picked in the tree, then undo.
    press(&mut h, "(-) arm<1>");
    h.key_press(egui::Key::Delete);
    settle(&mut h);
    assert!(h.query_by_label("(-) arm<1>").is_none(), "{}", notice(&h));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut h);
    assert!(h.query_by_label("(-) arm<1>").is_some(), "{}", notice(&h));

    // A component's file opens in a tab of its own.
    h.get_by_label("(-) arm<1>").click_secondary();
    settle(&mut h);
    press(&mut h, "Open Part");
    assert_eq!(h.state().tabs().len(), 2, "{}", notice(&h));
    assert!(
        h.query_by_label("(-) arm<1>").is_none(),
        "the part is shown"
    );
}

/// The box around the drawn bodies of the copies of the component called `name`.
fn drawn(h: &Harness<'_, App>, name: &str) -> ([f32; 3], [f32; 3]) {
    let model = h.state().model();
    let session = model.session.as_ref().expect("open");
    let project = &session.bus().committed().project;
    let assembly = project.assemblies().next().expect("an assembly");
    let id = &assembly
        .components
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no component {name}"))
        .id;
    let points = model
        .view_bodies()
        .iter()
        .filter(|b| b.part.split('/').next() == Some(id.as_str()))
        .flat_map(|b| b.mesh.positions.iter());
    points.fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), p| {
        let p = p.map(|v| v as f32);
        (
            [0, 1, 2].map(|i| low[i].min(p[i])),
            [0, 1, 2].map(|i| high[i].max(p[i])),
        )
    })
}

#[test]
fn a_pattern_and_an_exploded_view_are_made_from_the_window() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("pattern");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    script.0.borrow_mut().push_back(dir.join("pin.colletprt"));
    press(&mut h, "Insert Component");

    h.get_by_label("(f) pin<1>").click_secondary();
    settle(&mut h);
    press(&mut h, "Linear Pattern…");
    press(&mut h, "OK");
    assert!(
        h.query_by_label("LinearPattern1").is_some(),
        "{}",
        notice(&h)
    );
    assert!((pose(&h, "pin<3>").position[0] - 100.0).abs() < 1e-6);

    // The pattern opens again from its row, and OK changes it.
    h.get_by_label("LinearPattern1").click_secondary();
    settle(&mut h);
    press(&mut h, "Edit Pattern");
    h.get_by_label("Spacing");
    press(&mut h, "Y");
    press(&mut h, "OK");
    let moved = pose(&h, "pin<3>").position;
    assert!(
        (moved[1] - 100.0).abs() < 1e-6 && moved[0].abs() < 1e-6,
        "{moved:?}: {}",
        notice(&h)
    );

    press(&mut h, "Exploded View");
    press(&mut h, "pin<2>");
    let before = drawn(&h, "pin<2>");
    press(&mut h, "Add step");
    let apart = drawn(&h, "pin<2>");
    assert!(
        (apart.0[2] - before.0[2] - 50.0).abs() < 1e-3,
        "{before:?} to {apart:?}: {}",
        notice(&h)
    );
    assert!(
        pose(&h, "pin<2>").position[2].abs() < 1e-9,
        "the component itself stays"
    );
    h.key_press(egui::Key::F);
    settle(&mut h);
    if let Ok(folder) = std::env::var("COLLET_SHOTS") {
        let shot = h.render().expect("renders");
        shot.save(Path::new(&folder).join("exploded.png"))
            .expect("saves");
    }
    press(&mut h, "Done");
    // The section view cuts the components of an assembly too.
    press(&mut h, "View");
    h.get_by_label_contains("Section View").click();
    settle(&mut h);
    press(&mut h, "Section on");
    if let Ok(folder) = std::env::var("COLLET_SHOTS") {
        let shot = h.render().expect("renders");
        shot.save(Path::new(&folder).join("section.png"))
            .expect("saves");
    }
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    assert!((drawn(&h, "pin<2>").0[2] - before.0[2]).abs() < 1e-3);

    // Save, then Pack and Go from the ribbon.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    settle(&mut h);
    let target = dir.join("packed");
    script.0.borrow_mut().push_back(target.clone());
    press(&mut h, "Pack and Go");
    assert!(target.join("hinge.colletasm").is_file(), "{}", notice(&h));
}

/// The highest point on screen of the bodies of the component called `name`.
fn top_of(h: &Harness<'_, App>, name: &str) -> f64 {
    let model = h.state().model();
    let session = model.session.as_ref().expect("open");
    let project = &session.bus().committed().project;
    let assembly = project.assemblies().next().expect("an assembly");
    let found = assembly.components.iter().find(|c| c.name == name);
    let id = found.expect("a component").id.as_str();
    let display = model.display.as_ref().expect("shown");
    display
        .bodies
        .iter()
        .filter(|b| b.part == id)
        .flat_map(|b| b.mesh.positions.iter().map(|p| p[2]))
        .fold(f64::MIN, f64::max)
}

fn right_click(h: &mut Harness<'_, App>, at: egui::Pos2) {
    h.hover_at(at);
    settle(h);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
    settle(h);
}

#[test]
fn a_mate_is_previewed_the_planes_can_be_mated_and_the_view_has_a_menu() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("preview");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        press(&mut h, "Insert Component");
    }
    let placed = pose(&h, "arm<1>");
    let face = placed.point([30.0, 0.0, 5.0]);

    // The arm's top face on the assembly's Top Plane: shown before OK, gone on Cancel.
    let before = history(&h);
    press(&mut h, "Mate");
    pick(&mut h, face);
    press(&mut h, "Top Plane");
    assert!(
        top_of(&h, "arm<1>").abs() < 1e-6,
        "previewed: {}",
        notice(&h)
    );
    assert_eq!(history(&h), before, "nothing is changed by looking");
    press(&mut h, "Cancel");
    assert!((top_of(&h, "arm<1>") - 5.0).abs() < 1e-6, "taken back");

    press(&mut h, "Mate");
    pick(&mut h, face);
    press(&mut h, "Top Plane");
    press(&mut h, "OK");
    press(&mut h, "Cancel");
    assert_eq!(history(&h).0, before.0 + 1, "one undo step: {}", notice(&h));
    assert!((pose(&h, "arm<1>").position[2] + 5.0).abs() < 1e-6);

    // A right click on the arm offers its commands; on nothing, the views.
    let on = on_screen(&h, pose(&h, "arm<1>").point([30.0, 0.0, 5.0]));
    right_click(&mut h, on);
    press(&mut h, "Fix");
    assert!(h.query_by_label("(f) arm<1>").is_some(), "{}", notice(&h));
    let empty = view_rect(&h).left_top() + egui::vec2(30.0, 30.0);
    right_click(&mut h, empty);
    assert!(h.query_by_label("Zoom to fit").is_some());
}

/// The centre of the circle the sketch open in the window references, in part coordinates.
fn referenced_circle(h: &mut Harness<'_, App>) -> (usize, [f64; 2]) {
    let model = h.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let found: Vec<_> = contents.shapes.iter().filter(|s| s.reference).collect();
    let Geom::Circle { center: centre, .. } = found[0].geom.clone() else {
        panic!("a circle: {found:?}");
    };
    (contents.shapes.len(), [centre.x, centre.y])
}

#[test]
fn a_part_edited_in_the_assembly_follows_its_neighbour() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("context");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        press(&mut h, "Insert Component");
    }
    let assembly_tab = h.state().tabs()[0].id;
    let (pin, arm) = (pose(&h, "pin<1>"), pose(&h, "arm<1>"));

    h.get_by_label_contains("arm<1>").click_secondary();
    settle(&mut h);
    press(&mut h, "Edit in Context");
    assert!(
        h.query_by_label("Return to Assembly").is_some(),
        "{}",
        notice(&h)
    );
    let part = {
        let session = h.state().model().session.as_ref().expect("open");
        let project = &session.bus().committed().project;
        project.parts().next().expect("a part").id.to_string()
    };
    h.state_mut()
        .model_mut()
        .sketch_on(&part, json!({"datum": "XY"}));
    settle(&mut h);
    // The rim of the pin's top, 20 mm above where the pin sits.
    let top = pin.position[2] + 20.0 - arm.position[2];
    let rim = h
        .state()
        .model()
        .view_bodies()
        .iter()
        .enumerate()
        .filter(|(_, b)| b.part.starts_with("ctx:"))
        .find_map(|(body, shown)| {
            let edge = shown.edges.iter().enumerate().find(|(i, _)| {
                let mut points = shown
                    .mesh
                    .edges
                    .iter()
                    .filter(|line| line.edge.0 == *i as u32)
                    .flat_map(|line| &line.points)
                    .peekable();
                points.peek().is_some() && points.all(|p| (p[2] - top).abs() < 1e-3)
            })?;
            Some(Named {
                body,
                part: shown.part.clone(),
                kind: Kind::Edge,
                name: edge.1.name.clone(),
                reference: edge.1.reference.clone(),
            })
        })
        .unwrap_or_else(|| panic!("the pin is drawn around the arm: {}", notice(&h)));
    let model = h.state_mut().model_mut();
    let editor = model.sketch.editor.as_mut().expect("in a sketch");
    editor.editing = Some(Editing::new(Edit::Convert, &[]));
    model.click_on_model(&rim, Some("circle"), glam::DVec2::ZERO, &[], false);
    settle(&mut h);
    let (count, centre) = referenced_circle(&mut h);
    assert_eq!(count, 2, "the reference and its conversion: {}", notice(&h));
    let seen = arm.relative(&pin).position;
    assert!(
        (centre[0] - seen[0]).abs() < 1e-6 && (centre[1] - seen[1]).abs() < 1e-6,
        "{centre:?} against {seen:?}"
    );

    // The pin moves in the assembly; the reference moves when the part is looked at again.
    let part_tab = h.state().tabs()[1].id;
    press(&mut h, "Return to Assembly");
    let id = {
        let model = h.state().model();
        let session = model.session.as_ref().expect("open");
        let project = &session.bus().committed().project;
        let found = project.assemblies().next().expect("an assembly");
        let pin = found.components.iter().find(|c| c.name == "pin<1>");
        (found.id.clone(), pin.expect("the pin").id.clone())
    };
    let mut moved = pin;
    moved.position[0] += 7.0;
    let float = json!({"assembly": id.0, "components": [id.1], "fixed": false});
    let params = json!({"assembly": id.0, "poses": {id.1.as_str(): moved}});
    h.state_mut()
        .model_mut()
        .apply(Action::run("component.fix", float))
        .expect("floats");
    h.state_mut()
        .model_mut()
        .apply(Action::run("component.move", params))
        .expect("moves");
    settle(&mut h);
    assert_eq!(h.state().tabs()[0].id, assembly_tab);
    // The sketch is still open, so the change waits for it to be left.
    h.state_mut().activate(part_tab);
    settle(&mut h);
    let model = h.state_mut().model_mut();
    model.exit_sketch(true);
    h.state_mut().activate(assembly_tab);
    h.state_mut().activate(part_tab);
    settle(&mut h);
    assert!(
        notice(&h).contains("Updated 1 reference to"),
        "{}",
        notice(&h)
    );

    // The list of the sketch's references: locked ones stay, broken ones leave the list.
    let sketch_id = {
        let model = h.state().model();
        let session = model.session.as_ref().expect("open");
        let project = &session.bus().committed().project;
        let part = project.parts().next().expect("a part");
        let found = part
            .features
            .iter()
            .rev()
            .find(|f| f.feature_type.0.starts_with("builtin/sketch"));
        found.expect("the sketch").id.to_string()
    };
    h.state_mut().model_mut().edit_sketch(&part, &sketch_id);
    settle(&mut h);
    assert!(
        h.query_by_label("External References").is_some(),
        "{}",
        notice(&h)
    );
    press(&mut h, "Lock");
    assert!(
        h.query_by_label("1. Edge of pin<1> (locked)").is_some(),
        "{}",
        notice(&h)
    );
    press(&mut h, "Unlock");

    // Without its neighbour the reference is lost and keeps its shape.
    h.state_mut().activate(assembly_tab);
    let suppress = json!({"assembly": id.0, "components": [id.1], "suppressed": true});
    h.state_mut()
        .model_mut()
        .apply(Action::run("component.suppress", suppress))
        .expect("suppresses");
    h.state_mut().activate(part_tab);
    settle(&mut h);
    assert!(
        h.query_by_label("1 reference lost").is_some(),
        "{}",
        notice(&h)
    );
    let before = referenced_circle(&mut h);
    press(&mut h, "Break");
    assert!(
        h.query_by_label("External References").is_none(),
        "{}",
        notice(&h)
    );
    let model = h.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.shapes.len(), before.0, "{:?}", contents.shapes);

    // A new sketch on the pin's top face, with the pin back.
    h.state_mut().model_mut().exit_sketch(true);
    h.state_mut().activate(assembly_tab);
    let back = json!({"assembly": id.0, "components": [id.1], "suppressed": false});
    h.state_mut()
        .model_mut()
        .apply(Action::run("component.suppress", back))
        .expect("unsuppresses");
    h.state_mut().activate(part_tab);
    settle(&mut h);
    h.state_mut().model_mut().start_sketch();
    settle(&mut h);
    let face = {
        let bodies = h.state().model().view_bodies();
        let (body, shown) = bodies
            .iter()
            .enumerate()
            .find(|(_, b)| b.part.starts_with("ctx:"))
            .expect("the pin is there to pick from");
        let found = shown.faces.iter().find(|f| f.name.ends_with("/cap-end"));
        let found = found.expect("its top");
        Named {
            body,
            part: shown.part.clone(),
            kind: Kind::Face,
            name: found.name.clone(),
            reference: found.reference.clone(),
        }
    };
    h.state_mut().model_mut().pick_neighbour_face(&face);
    settle(&mut h);
    assert!(
        h.query_by_label("1. Sketch plane on a face of pin<1>")
            .is_some(),
        "{}",
        notice(&h)
    );
    let model = h.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let lies = contents.plane.expect("a plane");
    assert!((lies.origin.z - top).abs() < 1e-6, "{lies:?}");
    press(&mut h, "Lock");
    assert!(
        h.query_by_label("1. Sketch plane on a face of pin<1> (locked)")
            .is_some(),
        "{}",
        notice(&h)
    );
}

#[test]
fn a_hinge_mate_takes_its_four_picks_from_the_view() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("mechanical");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        press(&mut h, "Insert Component");
    }
    let beside = pose(&h, "arm<1>").position;

    press(&mut h, "Mate");
    press(&mut h, "Mechanical mates");
    press(&mut h, "Hinge");
    // The two round edges, then the two faces that touch.
    pick(&mut h, [-5.0, 0.0, 20.0]);
    pick(&mut h, [beside[0], 5.0, 5.0]);
    pick(&mut h, [0.0, 0.0, 20.0]);
    assert!(h.query_by_label("Now pick: Other touching face").is_some());
    pick(&mut h, [beside[0] + 40.0, 0.0, 5.0]);
    let before = history(&h).0;
    press(&mut h, "OK");
    assert_eq!(history(&h).0, before + 1, "one undo step: {}", notice(&h));
    press(&mut h, "Cancel");
    let held = pose(&h, "arm<1>").position;
    assert!(
        held[0].abs() < 1e-6 && held[1].abs() < 1e-6 && (held[2] - 15.0).abs() < 1e-6,
        "{held:?}: {}",
        notice(&h)
    );
    assert!(h.query_by_label("1 degree of freedom").is_some());
}

#[test]
fn a_gear_mate_reads_its_ratio_from_the_picks() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("gear");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        press(&mut h, "Insert Component");
    }
    let beside = pose(&h, "arm<1>").position;

    press(&mut h, "Mate");
    press(&mut h, "Mechanical mates");
    press(&mut h, "Gear");
    pick(&mut h, [-5.0, 0.0, 20.0]);
    pick(&mut h, [beside[0], 5.0, 5.0]);
    // Below the fold in a window this small.
    h.get_by_label("Reverse").scroll_to_me();
    settle(&mut h);
    press(&mut h, "Reverse");
    h.get_by_label("OK").scroll_to_me();
    settle(&mut h);
    let before = history(&h).0;
    press(&mut h, "OK");
    assert_eq!(history(&h).0, before + 1, "one undo step: {}", notice(&h));
    let session = h.state().model().session.as_ref().expect("open");
    let project = &session.bus().committed().project;
    let mate = &project.assemblies().next().expect("an assembly").mates[0];
    assert_eq!(mate.kind, "gear");
    // Both radii are 5 mm.
    assert_eq!(mate.value.as_deref(), Some("1"));
    assert_eq!(mate.alignment, "anti_aligned");
}

#[test]
fn a_standard_part_and_a_fastener_are_placed_from_the_ribbon() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("fasten");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    script.0.borrow_mut().push_back(dir.join("arm.colletprt"));
    press(&mut h, "Insert Component");

    // The arm's 10 mm hole takes an M8, picked by its rim on the top face.
    let before = history(&h);
    press(&mut h, "Smart Fasteners");
    let rim = pose(&h, "arm<1>").point([0.0, -5.0, 5.0]);
    pick(&mut h, rim);
    press(&mut h, "OK");
    let screw = pose(&h, "ISO4762-M8x20<1>");
    assert!(
        screw.position[2] > 4.999 && screw.position[2] < 5.001,
        "seated on the top: {screw:?} {}",
        notice(&h)
    );
    assert_eq!(history(&h).0, before.0 + 1, "one undo step: {}", notice(&h));
    // Drawn at once, not only after a reopen.
    let (low, high) = drawn(&h, "ISO4762-M8x20<1>");
    assert!(low[2] < -14.0 && high[2] > 12.0, "{low:?} {high:?}");

    press(&mut h, "Standard Part");
    press(&mut h, "Hex nut (ISO 4032)");
    press(&mut h, "OK");
    let (low, high) = drawn(&h, "ISO4032-M6<1>");
    assert!(high[2] - low[2] > 5.0, "{low:?} {high:?}");
    assert!(dir.join("standard-parts/ISO4032-M6.colletprt").is_file());
}

#[test]
fn a_refused_mate_keeps_its_picks_and_typing_keeps_the_box() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("refused");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    for file in ["pin.colletprt", "arm.colletprt"] {
        script.0.borrow_mut().push_back(dir.join(file));
        press(&mut h, "Insert Component");
    }
    let beside = pose(&h, "arm<1>").position;

    press(&mut h, "Mate");
    pick(&mut h, [-5.0, 0.0, 20.0]);
    pick(&mut h, [beside[0], 5.0, 5.0]);
    press(&mut h, "Distance");
    assert!(h.query_by_label("Type the distance.").is_some());
    let value = |h: &mut Harness<'_, App>| {
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance value")
            .scroll_to_me();
        settle(h);
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance value")
            .click();
        settle(h);
    };
    value(&mut h);
    // Key by key: a word is no distance, and the line that says so must not stop the typing.
    for key in ["a", "b", "c"] {
        h.event(egui::Event::Text(key.to_owned()));
        settle(&mut h);
    }
    let typed = h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance value");
    assert_eq!(typed.value().as_deref(), Some("abc"));
    let before = history(&h).0;
    press(&mut h, "OK");
    assert_eq!(history(&h).0, before, "refused");
    assert!(
        h.query_by_label_contains("First:").is_some()
            || h.query_by_label_contains("Circular edge of pin<1>")
                .is_some(),
        "the picks stay"
    );
}

#[test]
fn a_part_follows_the_assemblys_layout() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("layout");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    script.0.borrow_mut().push_back(dir.join("pin.colletprt"));
    press(&mut h, "Insert Component");
    let assembly_tab = h.state().tabs()[0].id;

    // A layout is made, and a circle drawn in it.
    press(&mut h, "Layout");
    assert!(
        h.query_by_label("Return to Assembly").is_some(),
        "{}",
        notice(&h)
    );
    assert!(dir.join("hinge layout.colletprt").is_file());
    let layout_tab = h.state().tabs()[1].id;
    let part = |h: &Harness<'_, App>| {
        let session = h.state().model().session.as_ref().expect("open");
        let project = &session.bus().committed().project;
        project.parts().next().expect("a part").id.to_string()
    };
    let layout = part(&h);
    let model = h.state_mut().model_mut();
    model.sketch_on(&layout, json!({"datum": "XY"}));
    let drawn = json!([{"id": "e_o1", "circle": {"center": [30.0, 4.0], "radius": 3.0}}]);
    model
        .sketch_command("sketch.add", json!({ "entities": drawn }))
        .expect("draws");
    model.exit_sketch(true);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    settle(&mut h);

    // The pin references the circle from its own sketch.
    h.state_mut().activate(assembly_tab);
    settle(&mut h);
    h.get_by_label_contains("pin<1>").click_secondary();
    settle(&mut h);
    press(&mut h, "Edit in Context");
    let pin = part(&h);
    // The layout is drawn around the part before any sketch is open.
    assert_eq!(h.state().model().layout_lines().len(), 1, "{}", notice(&h));
    h.state_mut()
        .model_mut()
        .sketch_on(&pin, json!({"datum": "XY"}));
    settle(&mut h);
    let circle = {
        let bodies = h.state().model().view_bodies();
        let found = bodies.iter().enumerate().find_map(|(body, shown)| {
            let edge = shown
                .edges
                .iter()
                .find(|e| e.reference["sketch"].is_string())?;
            Some(Named {
                body,
                part: shown.part.clone(),
                kind: Kind::Edge,
                name: edge.name.clone(),
                reference: edge.reference.clone(),
            })
        });
        found.unwrap_or_else(|| panic!("the layout is drawn: {}", notice(&h)))
    };
    h.state_mut().model_mut().click_on_model(
        &circle,
        Some("circle"),
        glam::DVec2::ZERO,
        &[],
        false,
    );
    settle(&mut h);
    let (_, centre) = referenced_circle(&mut h);
    assert!((centre[0] - 30.0).abs() < 1e-6, "{centre:?} {}", notice(&h));
    h.state_mut().model_mut().exit_sketch(true);
    let pin_tab = h.state().tabs()[2].id;

    // The layout changes; the pin follows.
    h.state_mut().activate(layout_tab);
    settle(&mut h);
    let model = h.state_mut().model_mut();
    let sketch = {
        let session = model.session.as_ref().expect("open");
        let project = &session.bus().committed().project;
        let part = project.parts().next().expect("a part");
        part.features[0].id.to_string()
    };
    model.edit_sketch(&layout, &sketch);
    let moved = json!([{"id": "e_o1", "circle": {"center": [45.0, 4.0], "radius": 3.0}}]);
    model
        .sketch_command("sketch.move", json!({ "entities": moved }))
        .expect("moves");
    model.exit_sketch(true);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    settle(&mut h);
    h.state_mut().activate(pin_tab);
    settle(&mut h);
    assert!(
        notice(&h).contains("Updated 1 reference to"),
        "{}",
        notice(&h)
    );
}

#[test]
fn a_components_configuration_is_picked_from_its_menu() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = hinge("configuration");
    let mut session = Session::open(&dir.join("pin.colletprt")).expect("opens");
    let pin = session
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .to_string();
    session
        .run(
            Actor::Cli,
            "configuration.create",
            json!({"part": pin, "name": "Long"}),
        )
        .expect("a configuration");
    session.save().expect("saves");
    session.close().expect("closes");
    let mut h = harness_with(Some(dir.join("hinge.colletasm")), true, KernelChoice::Occt);
    let script = Script::default();
    h.state_mut().set_folders(Box::new(script.clone()));
    settle(&mut h);
    script.0.borrow_mut().push_back(dir.join("pin.colletprt"));
    press(&mut h, "Insert Component");

    h.get_by_label("(f) pin<1> (Default)").click_secondary();
    settle(&mut h);
    h.get_by_label_contains("Configuration").click();
    settle(&mut h);
    press(&mut h, "Long");
    assert!(
        h.query_by_label("(f) pin<1> (Long)").is_some(),
        "{}",
        notice(&h)
    );
}
