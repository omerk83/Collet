//! The agent in the window, driven by a scripted provider (no network): a request that makes
//! a part, a sketch and an extrude shows a plan and command cards, and Accept leaves one undo
//! step, Reject leaves the model unchanged, Stop rolls back, a card's Undo takes back the
//! changes from it on. The Tests tab runs a script through a fake pilot.

mod common;

use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use collet_agent::host::ToolHost;
use collet_agent::provider::{Reply, Scripted, ScriptedFactory};
use collet_agent::{Tool, ToolResult};
use collet_ui::App;
use collet_ui::agent::{Budget, Item, Pilots, Status, Tab, Verdict};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::plate::{plate_script, until};
use crate::common::{harness, history, project};

fn ready(name: &str) -> (Harness<'static, App>, ScriptedFactory, std::path::PathBuf) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    let factory = ScriptedFactory::new();
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(factory.clone()));
    harness.run_ok();
    (harness, factory, folder)
}

fn ask(harness: &mut Harness<'_, App>, request: &str) {
    harness.state_mut().agent_mut().draft = request.to_owned();
    harness.run_ok();
    harness.get_by_label("Send").click();
    harness.run_ok();
}

fn names_of(harness: &Harness<'_, App>) -> Vec<String> {
    crate::common::names(harness)
}

#[test]
fn a_request_is_a_plan_cards_and_one_step_to_accept() {
    let (mut harness, factory, folder) = ready("agent-accept");
    assert_eq!(harness.state().agent().status, Status::Ready);
    factory.push(Scripted::from_steps(plate_script()));
    let (steps, digest) = history(&harness);

    ask(&mut harness, "Make a 30 x 20 x 5 plate");
    until(&mut harness, "the change to wait for review", |app| {
        app.agent().status == Status::Review
    });

    // A plan, then one card per command, in order; nothing committed yet.
    let agent = harness.state().agent();
    assert!(matches!(&agent.items[0], Item::User(t) if t.contains("30 x 20")));
    assert!(
        matches!(&agent.items[1], Item::Agent { plan: true, text } if text.contains("1. Make a part"))
    );
    let labels: Vec<_> = agent.cards().iter().map(|c| c.tool.as_str()).collect();
    assert_eq!(labels, ["part_create", "feature_create", "feature_create"]);
    assert!(agent.cards().iter().all(|c| c.error.is_none() && c.changes));
    assert!(agent.agent_text().contains("3000"));
    assert_eq!(
        history(&harness),
        (steps, digest.clone()),
        "nothing committed before Accept"
    );
    // The proposal is on screen, in the tree and the build.
    let report = &harness
        .state()
        .model()
        .display
        .as_ref()
        .expect("built")
        .report;
    assert!(
        report.to_string().contains("Plate"),
        "the new part is shown"
    );
    harness.get_by_label("Accept");
    harness.get_by_label("Reject");

    // The model offered the agent commands, not undo or save, and was told about features.
    let seen = &factory.seen()[0];
    assert!(seen.system.contains("feature tree"), "{}", seen.system);
    assert!(seen.tools.iter().any(|t| t == "feature_create"));
    assert!(
        !seen
            .tools
            .iter()
            .any(|t| ["undo", "redo", "save"].contains(&t.as_str()))
    );

    harness.get_by_label("Accept").click();
    harness.run_ok();
    let (after_steps, after_digest) = history(&harness);
    assert_eq!(after_steps, steps + 1, "the whole request is one undo step");
    assert_ne!(after_digest, digest);
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(
        session
            .bus()
            .undo_stack()
            .last()
            .expect("a step")
            .label
            .starts_with("Agent:")
    );
    assert!(session.bus().open_label().is_none());
    assert_eq!(harness.state().agent().status, Status::Ready);
    assert!(names_of(&harness).contains(&"Outline".to_owned()));

    // Undo takes the whole request back.
    harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open")
        .undo()
        .expect("undoes");
    assert_eq!(history(&harness), (steps, digest));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn reject_leaves_the_model_as_it_was() {
    let (mut harness, factory, folder) = ready("agent-reject");
    factory.push(Scripted::from_steps(plate_script()));
    let before = history(&harness);
    let names = names_of(&harness);
    ask(&mut harness, "Make a plate");
    until(&mut harness, "review", |app| {
        app.agent().status == Status::Review
    });
    assert_ne!(names_of(&harness), names, "the proposal shows in the tree");

    harness.get_by_label("Reject").click();
    harness.run_ok();
    assert_eq!(history(&harness), before);
    assert_eq!(names_of(&harness), names);
    assert_eq!(harness.state().agent().status, Status::Ready);
    assert!(harness.state().model().agent_open.is_none());
    // The ribbon works again: the model is not held open.
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(session.bus().open_label().is_none());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn stop_in_the_middle_rolls_back() {
    let (mut harness, factory, folder) = ready("agent-stop");
    let (gate, shut): (Sender<()>, _) = channel();
    factory.push(Scripted::from_steps(plate_script()).gated(shut));
    let before = history(&harness);
    ask(&mut harness, "Make a plate");
    until(&mut harness, "the first card", |app| {
        !app.agent().cards().is_empty()
    });
    assert_eq!(harness.state().agent().status, Status::Working);
    assert_ne!(history(&harness).1, "", "the session answers");
    harness.get_by_label("Stop agent").click();
    harness.run_ok();
    drop(gate);
    assert_eq!(history(&harness), before);
    let agent = harness.state().agent();
    assert_eq!(agent.status, Status::Ready);
    assert!(
        agent
            .items
            .iter()
            .any(|i| matches!(i, Item::Note { text, .. } if text.starts_with("Stopped")))
    );
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(session.bus().open_label().is_none());
    assert_eq!(session.bus().working(), session.bus().committed());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_cards_undo_takes_back_the_changes_from_it() {
    let (mut harness, factory, folder) = ready("agent-card-undo");
    factory.push(Scripted::from_steps(plate_script()));
    let steps = history(&harness).0;
    ask(&mut harness, "Make a plate");
    until(&mut harness, "review", |app| {
        app.agent().status == Status::Review
    });
    assert!(names_of(&harness).contains(&"Plate".to_owned()));

    // Undo on the extrude (the last card).
    let undo = harness
        .query_all_by_label("Undo")
        .last()
        .expect("an Undo button");
    undo.click();
    harness.run_ok();
    assert_eq!(harness.state().agent().cards().len(), 2);
    let names = names_of(&harness);
    assert!(names.contains(&"Outline".to_owned()), "{names:?}");
    // The extrude is gone; its sketch (made before it) is still there with the same id.
    assert_eq!(
        names.iter().filter(|n| *n == "Plate").count(),
        0,
        "{names:?}"
    );

    harness.get_by_label("Accept").click();
    harness.run_ok();
    assert_eq!(history(&harness).0, steps + 1);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_failing_command_is_a_card_with_its_error() {
    let (mut harness, factory, folder) = ready("agent-error");
    factory.push(Scripted::new(vec![
        Reply::call(
            "1. Try something that fails.",
            &[(
                "t1",
                "feature_create",
                json!({"part": "p_nope", "type": "builtin/extrude", "name": "X", "definition": {}}),
            )],
        ),
        Reply::say("That did not work."),
    ]));
    let before = history(&harness);
    ask(&mut harness, "Do the impossible");
    until(&mut harness, "the run to end", |app| {
        app.agent().status == Status::Ready
    });
    let agent = harness.state().agent();
    let card = agent.cards()[0].clone();
    assert!(card.error.is_some(), "{card:?}");
    assert!(!card.changes);
    // Nothing changed, so there is nothing to accept.
    assert_eq!(history(&harness), before);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_panel_does_not_send_without_an_agent() {
    let folder = project("agent-none");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run_ok();
    assert_eq!(harness.state().agent().status, Status::NotConnected);
    harness.state_mut().agent_mut().draft = "hello".to_owned();
    harness.run_ok();
    assert!(!harness.state().agent().can_send());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// A pilot that answers `ui_tree` and nothing else.
struct FakeHost;

impl ToolHost for FakeHost {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "ui_tree".into(),
            description: "The screen.".into(),
            input_schema: json!({"type": "object"}),
            mutating: false,
        }]
    }

    fn call(&mut self, _name: &str, _arguments: Value) -> ToolResult {
        ToolResult::ok(json!({"nodes": []}))
    }
}

struct FakePilots;

impl Pilots for FakePilots {
    fn launch(&self, project: &Path) -> Result<Box<dyn ToolHost>, String> {
        assert!(project.join("project.json").exists() || project.is_dir());
        Ok(Box::new(FakeHost))
    }
}

#[test]
fn the_tests_tab_runs_a_script_through_the_pilot() {
    let (mut harness, factory, folder) = ready("agent-tests");
    let scripts = folder.with_file_name(format!("scripts-{}", std::process::id()));
    std::fs::create_dir_all(&scripts).expect("folder");
    std::fs::write(
        scripts.join("two-steps.md"),
        "# Two steps\n\n**Setup.** none\n\n**Steps**\n\n1. Look at the screen. *Expect:* a window.\n2. Click Save. *Expect:* saved.\n\n**Result.** Pass if both held.\n",
    )
    .expect("script");
    std::fs::write(scripts.join("README.md"), "# Pilot scripts\n").expect("readme");
    harness
        .state_mut()
        .agent_mut()
        .use_pilot(&scripts, Arc::new(FakePilots));
    factory.push(Scripted::new(vec![
        Reply::call("", &[("a", "ui_tree", json!({}))]),
        Reply::call(
            "",
            &[
                (
                    "b",
                    "report_step",
                    json!({"step": 1, "result": "pass", "seen": "a window"}),
                ),
                (
                    "c",
                    "report_step",
                    json!({"step": 2, "result": "fail", "seen": "no Save button"}),
                ),
            ],
        ),
        Reply::say("One step failed."),
    ]));
    harness.run_ok();
    harness.get_by_label("Tests").click();
    harness.run_ok();
    assert_eq!(harness.state().agent().tab, Tab::Tests);
    assert_eq!(
        harness.state().agent().tests.scripts.len(),
        1,
        "README is not a script"
    );
    harness.get_by_label("Run two-steps").click();
    until(&mut harness, "the test to end", |app| {
        !app.agent().tests.busy() && app.agent().tests.summary.is_some()
    });
    harness.run_ok();
    let tests = &harness.state().agent().tests;
    assert_eq!(tests.results.len(), 2);
    assert_eq!(tests.results[0].verdict, Verdict::Pass);
    assert_eq!(tests.results[1].verdict, Verdict::Fail);
    assert_eq!(tests.log, ["ui_tree"]);
    assert_eq!(tests.passed(), (1, 2));
    harness.get_by_label("FAIL (1 of 2 steps)");
    harness.get_by_label_contains("no Save button");
    // The project on screen was not touched.
    assert!(
        harness
            .state()
            .model()
            .session
            .as_ref()
            .expect("open")
            .bus()
            .open_label()
            .is_none()
    );
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&scripts);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_unattended_run_ends_on_a_branch_and_leaves_the_model_alone() {
    let (mut harness, factory, folder) = ready("agent-unattended");
    harness.get_by_label("Send");
    assert!(
        harness.query_by_label("Run unattended").is_none(),
        "off by default"
    );
    harness
        .state_mut()
        .agent_mut()
        .allow_unattended(Budget::default());
    factory.push(Scripted::from_steps(plate_script()));
    let before = history(&harness);
    let shown = names_of(&harness);

    harness.state_mut().agent_mut().draft = "Make a plate".to_owned();
    harness.run_ok();
    harness.get_by_label("Run unattended").click();
    harness.run_ok();
    until(&mut harness, "the run to end", |app| {
        app.agent().status == Status::Ready
    });

    assert_eq!(
        history(&harness),
        before,
        "no undo step, the document as it was"
    );
    assert_eq!(names_of(&harness), shown);
    let session = harness.state().model().session.as_ref().expect("open");
    let branches = session.branches().expect("reads");
    assert!(branches.iter().any(|b| b.name == "agent-1" && !b.current));
    assert!(factory.seen()[0].system.contains("unattended"));

    // The branch holds what was made: switching to it shows it.
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    session.switch_branch("agent-1").expect("switches");
    harness.state_mut().model_mut().session = None;
    let mut session = collet_app_core::Session::open(&folder).expect("opens");
    assert_eq!(session.branches().expect("reads").len(), 2);
    session.switch_branch("agent-1").expect("switches");
    let parts = session.working_snapshot().project.parts().count();
    assert_eq!(parts, 2, "the run's part is on the branch");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_step_budget_stops_an_unattended_run_and_keeps_its_work() {
    let (mut harness, factory, folder) = ready("agent-budget");
    harness.state_mut().agent_mut().allow_unattended(Budget {
        steps: 2,
        minutes: 60,
    });
    factory.push(Scripted::from_steps(plate_script()));

    harness.state_mut().agent_mut().draft = "Make a plate".to_owned();
    harness.run_ok();
    harness.get_by_label("Run unattended").click();
    harness.run_ok();
    until(&mut harness, "the budget to be spent", |app| {
        app.agent().status == Status::Ready
    });

    assert_eq!(factory.seen().len(), 2, "no third message was asked for");
    let agent = harness.state().agent();
    assert!(agent.items.iter().any(|i| matches!(
        i,
        Item::Note { text, .. } if text.contains("step budget") && text.contains("agent-1")
    )));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_unattended_run_is_checked_and_sent_back_until_it_passes() {
    let (mut harness, factory, folder) = ready("agent-engineer");
    harness
        .state_mut()
        .agent_mut()
        .allow_unattended(Budget::default());
    let mut steps = plate_script();
    // A requirement the plate misses; the model says it is done, is sent back to it, and
    // gives up.
    steps.truncate(3);
    steps.push(Box::new(|request| {
        let part = request.messages[2].content[0]["content"]
            .as_str()
            .map(|t| serde_json::from_str::<Value>(t).expect("JSON"))
            .expect("the first result")["result"]["id"]
            .clone();
        Reply::call(
            "",
            &[(
                "t4",
                "requirement_add",
                json!({"part": part, "name": "Small", "kind": "volume_below", "limit": 10.0}),
            )],
        )
    }));
    steps.push(Box::new(|_| Reply::say("Done.")));
    factory.push(Scripted::from_steps(steps));
    let sent = Arc::new(Mutex::new(String::new()));
    let keep = Arc::clone(&sent);
    factory.push(Scripted::from_steps(vec![Box::new(move |request| {
        *keep.lock().expect("locks") = format!("{:?}", request.messages.last());
        Reply::say("It cannot be met.")
    })]));

    harness.state_mut().agent_mut().draft = "Make a plate".to_owned();
    harness.run_ok();
    harness.get_by_label("Run unattended").click();
    harness.run_ok();
    until(&mut harness, "the run to end", |app| {
        app.agent().status == Status::Ready
    });

    let sent = sent.lock().expect("locks").clone();
    assert!(
        sent.contains("not done yet") && sent.contains("Small"),
        "{sent}"
    );
    let agent = harness.state().agent();
    assert!(agent.items.iter().any(|i| matches!(
        i,
        Item::Note { text, .. } if text.contains("Still failing") && text.contains("agent-1")
    )));
    let _ = std::fs::remove_dir_all(&folder);
}

/// Starts an unattended run that has made its part and waits for the model's next words.
fn running(name: &str) -> (Harness<'static, App>, Sender<()>, std::path::PathBuf) {
    let (mut harness, factory, folder) = ready(name);
    harness
        .state_mut()
        .agent_mut()
        .allow_unattended(Budget::default());
    let (go, gate) = channel();
    factory.push(Scripted::from_steps(plate_script()).gated(gate));
    harness.state_mut().agent_mut().draft = "Make a plate".to_owned();
    harness.run_ok();
    harness.get_by_label("Run unattended").click();
    harness.run_ok();
    until(&mut harness, "the part to be made", |app| {
        !app.agent().cards().is_empty()
    });
    (harness, go, folder)
}

fn close_window(harness: &mut Harness<'_, App>) {
    harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    harness.run_ok();
}

#[test]
fn closing_the_window_during_an_unattended_run_asks_first() {
    let (mut harness, _go, folder) = running("agent-close");
    close_window(&mut harness);
    harness.get_by_label("Keep on a branch");
    harness.get_by_label("Discard the run");
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert!(harness.state().agent().unattended_running(), "it goes on");

    close_window(&mut harness);
    harness.get_by_label("Keep on a branch").click();
    harness.run_ok();
    assert!(!harness.state().agent().unattended_running());
    drop(harness);
    let session = collet_app_core::Session::open(&folder).expect("opens");
    let branches = session.branches().expect("reads");
    assert!(branches.iter().any(|b| b.name == "agent-1"), "{branches:?}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn editing_during_an_unattended_run_says_to_stop_it() {
    let (mut harness, _go, folder) = running("agent-edit");
    let model = harness.state_mut().model_mut();
    let row = model
        .rows()
        .into_iter()
        .find(|r| r.editable)
        .expect("a feature");
    model.start_edit(&row);
    let notice = crate::common::notice(&harness);
    assert_eq!(notice, "The agent is running: stop it to edit.");
    assert!(harness.state().model().editing.is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

/// Issue 438: in a small window the panel's controls wrap instead of covering each other.
#[test]
fn the_panel_controls_do_not_overlap_in_a_small_window() {
    let (mut harness, _, folder) = ready("agent-small");
    harness
        .state_mut()
        .agent_mut()
        .allow_unattended(Budget::default());
    harness.set_size(egui::vec2(800.0, 600.0));
    harness.state_mut().agent_mut().draft = "Make a plate".to_owned();
    harness.run_ok();
    harness.run_ok();
    let labels = [
        "Chat",
        "Tests",
        "Agent settings…",
        "Attach…",
        "Send",
        "Run unattended",
    ];
    let rects: Vec<_> = labels
        .iter()
        .map(|label| (label, harness.get_by_label(label).rect()))
        .collect();
    let floor = harness.get_by_label("Units: mm").rect().top();
    for (i, (a, ra)) in rects.iter().enumerate() {
        assert!(ra.right() <= 800.5 && ra.bottom() <= floor, "{a}: {ra:?}");
        for (b, rb) in &rects[i + 1..] {
            assert!(
                !ra.shrink(0.5).intersects(*rb),
                "{a} {ra:?} covers {b} {rb:?}"
            );
        }
    }
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_assembly_made_from_a_part_window_is_shown_after_accept() {
    let (mut harness, factory, folder) = ready("agent-assembly");
    factory.push(Scripted::new(vec![
        Reply::call("", &[("1", "part_create", json!({"name": "Pin"}))]),
        Reply::call("", &[("2", "assembly_create", json!({"name": "Rig"}))]),
        Reply::call(
            "",
            &[(
                "3",
                "component_insert",
                json!({"assembly": "Rig", "document": "Pin"}),
            )],
        ),
        Reply::say("Built the rig."),
    ]));
    ask(&mut harness, "Make an assembly of a pin");
    until(&mut harness, "the change to wait for review", |app| {
        app.agent().status == Status::Review
    });
    harness.get_by_label("Accept").click();
    harness.run_ok();
    harness.run_ok();

    let shown = |harness: &Harness<'_, App>| {
        let session = harness.state().model().session.as_ref().expect("open");
        session.assembly_document().is_some()
    };
    assert!(shown(&harness), "the new assembly is on screen");
    harness.get_by_label("Back to Parts").click();
    harness.run_ok();
    harness.run_ok();
    assert!(!shown(&harness));
    harness.get_by_label("Rig").click();
    harness.run_ok();
    harness.run_ok();
    assert!(shown(&harness), "the tree's entry opens it again");
    let _ = std::fs::remove_dir_all(&folder);
}
