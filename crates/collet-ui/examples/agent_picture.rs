//! Draws the Agent panel into PNG files without a screen: a request waiting for review, and
//! the Tests tab after a run.
//!
//! ```text
//! cargo run -p collet-ui --example agent_picture -- <out folder>
//! ```
//!
//! Writes `agent-<theme>.png` (review) and `tests-<theme>.png` for light and dark. The agent
//! is a scripted one; nothing leaves the machine. Needs a graphics adapter; a software one
//! will do.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use collet_agent::host::ToolHost;
use collet_agent::provider::{Reply, Request, Scripted, ScriptedFactory, Step};
use collet_agent::{Tool, ToolResult};
use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::agent::{Pilots, Status};
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn answered(request: &Request<'_>, at: usize) -> String {
    let text = request.messages[at].content[0]["content"]
        .as_str()
        .unwrap_or("{}");
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    value["result"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn script() -> Vec<Step> {
    let corners = [[0, 0], [30, 0], [30, 20], [0, 20]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_p{}", i + 1),
                        "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    vec![
        Box::new(|_| {
            Reply::call(
                "1. Make a part, Plate.\n2. Sketch a 30 x 20 rectangle on XY.\n3. Extrude it 5 mm.\n4. Check the volume.",
                &[("t1", "part_create", json!({"name": "Plate"}))],
            )
        }),
        Box::new(move |r| {
            let part = answered(r, 2);
            Reply::call(
                "",
                &[(
                    "t2",
                    "feature_create",
                    json!({"part": part, "type": "builtin/sketch",
                "name": "Outline", "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
                )],
            )
        }),
        Box::new(|r| {
            let (part, sketch) = (answered(r, 2), answered(r, 4));
            Reply::call(
                "",
                &[(
                    "t3",
                    "feature_create",
                    json!({"part": part, "type": "builtin/extrude",
                "name": "Plate", "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
                )],
            )
        }),
        Box::new(|_| {
            Reply::say(
                "Built Plate as a sketch and an extrude: 30 x 20 x 5 mm, volume 3000 mm³ (checked in the rebuild status). Accept to keep it, or Undo a card to take back from there.",
            )
        }),
    ]
}

struct Fake;

impl ToolHost for Fake {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "ui_tree".into(),
            description: String::new(),
            input_schema: json!({"type": "object"}),
            mutating: false,
        }]
    }

    fn call(&mut self, _: &str, _: Value) -> ToolResult {
        ToolResult::ok(json!({}))
    }
}

struct FakePilots;

impl Pilots for FakePilots {
    fn launch(&self, _: &Path) -> Result<Box<dyn ToolHost>, String> {
        Ok(Box::new(Fake))
    }
}

fn wait(harness: &mut Harness<'_, App>, done: impl Fn(&App) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !done(harness.state()) && Instant::now() < limit {
        harness.run_ok();
        std::thread::sleep(Duration::from_millis(5));
    }
    harness.run_ok();
}

fn main() -> Result<(), String> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: agent_picture <out folder>")?,
    );
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let scratch = std::env::temp_dir().join(format!("collet-agent-picture-{}", std::process::id()));
    for theme in ["light", "dark"] {
        let folder = scratch.join(theme);
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Plate").map_err(|e| e.to_string())?;
        session
            .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
            .map_err(|e| e.to_string())?;
        session.save().map_err(|e| e.to_string())?;
        session.close().map_err(|e| e.to_string())?;
        let settings = scratch.join(format!("settings-{theme}.json"));
        std::fs::write(&settings, format!("{{\"theme\": \"{theme}\"}}"))
            .map_err(|e| e.to_string())?;
        let options = Options {
            project: Some(folder.clone()),
            kernel: Some(KernelChoice::Mock),
            settings: Some(settings),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.run_ok();
        let factory = ScriptedFactory::new();
        factory.push(Scripted::from_steps(script()));
        harness
            .state_mut()
            .agent_mut()
            .use_provider(Arc::new(factory));
        let scripts = Path::new("tests/pilot");
        harness
            .state_mut()
            .agent_mut()
            .use_pilot(scripts, Arc::new(FakePilots));
        harness.state_mut().agent_mut().draft =
            "Make a 30 x 20 x 5 mm plate, a sketch and an extrude.".to_owned();
        harness.run_ok();
        harness.get_by_label("Send").click();
        wait(&mut harness, |app| app.agent().status == Status::Review);
        let picture = harness.render()?;
        picture
            .save(out.join(format!("agent-{theme}.png")))
            .map_err(|e| e.to_string())?;
        harness.get_by_label("Accept").click();
        harness.run_ok();
        harness.get_by_label("Tests").click();
        harness.run_ok();
        // A test run: the first steps pass, one fails, the rest are blocked.
        let steps = harness
            .state()
            .agent()
            .tests
            .scripts
            .iter()
            .find(|s| s.name == "scenario-1")
            .map_or(0, |s| s.steps.len());
        let reports: Vec<(String, Value)> = (1..=steps)
            .map(|n| {
                let (result, seen) = match n {
                    1..=3 => ("pass", "as expected"),
                    4 => ("fail", "the dimension field did not open"),
                    _ => ("blocked", "step 4 failed"),
                };
                (
                    format!("r{n}"),
                    json!({"step": n, "result": result, "seen": seen}),
                )
            })
            .collect();
        let calls: Vec<(&str, &str, Value)> = reports
            .iter()
            .map(|(id, args)| (id.as_str(), "report_step", args.clone()))
            .collect();
        let factory = ScriptedFactory::new();
        factory.push(Scripted::new(vec![
            Reply::call("", &[("u", "ui_tree", json!({}))]),
            Reply::call("", &calls),
            Reply::say("Step 4 failed; the later steps could not run."),
        ]));
        harness
            .state_mut()
            .agent_mut()
            .use_provider(Arc::new(factory));
        harness.get_by_label("Run scenario-1").click();
        wait(&mut harness, |app| app.agent().tests.summary.is_some());
        let picture = harness.render()?;
        picture
            .save(out.join(format!("tests-{theme}.png")))
            .map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&folder);
    }
    Ok(())
}
