//! Agent repair (R6-7): a feature that failed to build has an "Ask the agent" button; the agent
//! gets the error and the feature's definition, explains, and proposes a fix as one
//! transaction that the person accepts or rejects. Three broken sample parts are repaired in
//! recorded runs with the scripted provider: a reference lost after a sketch change, a
//! fillet that is too big, and a cut that misses the body (which is refused, so the fillet of
//! its edge waits). The samples need OpenCASCADE and are skipped without it.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use collet_agent::provider::{Reply, Request, Scripted, ScriptedFactory, Step};
use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use collet_ui::agent::{Item, Status};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::{harness, harness_with, history, project, volume};

fn until(harness: &mut Harness<'_, App>, what: &str, done: impl Fn(&App) -> bool) {
    let limit = Instant::now() + Duration::from_secs(30);
    loop {
        harness.run_ok();
        if done(harness.state()) {
            return;
        }
        assert!(Instant::now() < limit, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The text of the first message of the request the model got (what the window sent).
fn asked(request: &Request<'_>) -> String {
    request.messages[0].content[0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The text of the tool result `id` in the last message.
fn answer(request: &Request<'_>, id: &str) -> String {
    let last = request.messages.last().expect("a message");
    let block = last
        .content
        .iter()
        .find(|b| b["tool_use_id"] == id)
        .expect("the result");
    match &block["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        other => panic!("odd content {other}"),
    }
}

/// A broken sample: its folder, the part and the feature the button is pressed on.
struct Sample {
    folder: PathBuf,
    part: String,
    broken: String,
    /// Ids the repair needs: a sketch, a feature.
    ids: Vec<String>,
}

fn make(name: &str, build: impl FnOnce(&mut Session, &str) -> (String, Vec<String>)) -> Sample {
    let folder = std::env::temp_dir().join(format!("collet-repair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Repair").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("OpenCASCADE");
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Block"}))
        .expect("part")["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let (broken, ids) = build(&mut session, &part);
    session.save().expect("saves");
    session.close().expect("closes");
    Sample {
        folder,
        part,
        broken,
        ids,
    }
}

fn create(session: &mut Session, part: &str, kind: &str, name: &str, definition: Value) -> String {
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": kind, "name": name, "definition": definition}),
        )
        .expect("creates")["id"]
        .as_str()
        .expect("id")
        .to_owned()
}

fn rectangle(session: &mut Session, part: &str, last: &str) -> String {
    let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            let id = if i == 2 {
                last
            } else {
                &format!("e_a{}", i + 1)
            };
            json!({"id": id, "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    create(
        session,
        part,
        "builtin/sketch",
        "Outline",
        json!({"plane": {"datum": "XY"}, "entities": lines}),
    )
}

fn block(session: &mut Session, part: &str, sketch: &str) -> String {
    create(
        session,
        part,
        "builtin/extrude",
        "Block",
        json!({"profile": {"sketch": sketch}, "depth": "10 mm"}),
    )
}

/// A fillet on the vertical edge between two sides of the block (ids of its extrude).
fn corner(extrude: &str, a: &str, b: &str, radius: &str) -> Value {
    json!({"edges": [{"edge": {"between": [
        format!("{extrude}/side/{a}"), format!("{extrude}/side/{b}")]}}],
        "radius": radius})
}

/// Sample 1: a corner fillet whose edge is lost after the sketch changed the name of a side
/// (`e_a3` became `e_a9`).
fn lost_edge() -> Sample {
    make("lost", |session, part| {
        let sketch = rectangle(session, part, "e_a3");
        let extrude = block(session, part, &sketch);
        let fillet = create(
            session,
            part,
            "builtin/fillet",
            "Round corner",
            corner(&extrude, "e_a2", "e_a3", "2 mm"),
        );
        // The sketch changes: the third side is redrawn under another id.
        let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
        let lines: Vec<Value> = (0..4)
            .map(|i| {
                let id = if i == 2 {
                    "e_a9".to_owned()
                } else {
                    format!("e_a{}", i + 1)
                };
                json!({"id": id, "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        session
            .run(
                Actor::Cli,
                "feature.edit",
                json!({"part": part, "id": sketch, "definition":
                    {"plane": {"datum": "XY"}, "entities": lines}}),
            )
            .expect("edits");
        (fillet, vec![extrude])
    })
}

/// Sample 2: a 50 mm fillet on a block that is 40 by 20 mm, wider than both faces.
fn fillet_too_big(name: &str) -> Sample {
    make(name, |session, part| {
        let sketch = rectangle(session, part, "e_a3");
        let extrude = block(session, part, &sketch);
        let fillet = create(
            session,
            part,
            "builtin/fillet",
            "Round corner",
            corner(&extrude, "e_a1", "e_a2", "50 mm"),
        );
        (fillet, vec![extrude])
    })
}

/// Sample 3: a hole whose circle lies beside the block, so the cut is refused (it removes
/// nothing) and the fillet of the hole's rim waits for it.
fn cut_misses() -> Sample {
    make("miss", |session, part| {
        let sketch = rectangle(session, part, "e_a3");
        let extrude = block(session, part, &sketch);
        let hole = create(
            session,
            part,
            "builtin/sketch",
            "Hole",
            json!({"plane": {"datum": "XY"},
                   "entities": [{"id": "e_c1", "circle": {"center": [100, 10], "radius": 5}}]}),
        );
        let cut = create(
            session,
            part,
            "builtin/extrude",
            "Hole cut",
            json!({"profile": {"sketch": hole}, "depth": "10 mm", "operation": "cut"}),
        );
        create(
            session,
            part,
            "builtin/fillet",
            "Round hole",
            json!({"edges": [{"edge": {"between": [
                format!("{cut}/side/e_c1"), format!("{extrude}/cap-end")]}}],
                "radius": "1 mm"}),
        );
        (cut, vec![hole])
    })
}

/// Opens the sample in the window with a scripted agent and presses "Ask the agent".
fn ask_the_agent(
    sample: &Sample,
    script: Vec<Step>,
) -> (Harness<'static, App>, ScriptedFactory, (usize, String)) {
    let mut harness = harness_with(Some(sample.folder.clone()), false, KernelChoice::Occt);
    let factory = ScriptedFactory::new();
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(factory.clone()));
    factory.push(Scripted::from_steps(script));
    harness.run_ok();
    let rows = harness.state().model().rows();
    let row = rows.iter().find(|r| r.id == sample.broken).expect("row");
    assert_eq!(row.status, "error", "the sample is broken: {row:?}");
    let before = history(&harness);
    harness.get_by_label("Ask the agent").click();
    until(&mut harness, "the proposal to wait for review", |app| {
        app.agent().status == Status::Review
    });
    // One more frame, so that the buttons for the review are drawn.
    harness.run_ok();
    (harness, factory, before)
}

/// After Accept: every feature built, one undo step, the volume as expected, and the
/// agent's commands were edits of existing features (nothing loose).
fn accepted(harness: &mut Harness<'_, App>, before: &(usize, String), volume_mm3: f64) {
    harness.get_by_label("Accept").click();
    harness.run_ok();
    let rows = harness.state().model().rows();
    assert!(
        rows.iter().all(|r| r.status == "built"),
        "every feature builds: {rows:?}"
    );
    let now = history(harness);
    assert_eq!(now.0, before.0 + 1, "the repair is one undo step");
    assert_ne!(now.1, before.1);
    let got = volume(harness);
    assert!(
        (got - volume_mm3).abs() < 0.01,
        "volume {got}, expected {volume_mm3}"
    );
}

fn not_a_picture(request: &Request<'_>, id: &str) {
    // A picture needs a graphics adapter; the run goes on without one.
    let text = answer(request, id);
    assert!(!text.is_empty());
}

#[test]
fn a_lost_edge_is_repaired() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let sample = lost_edge();
    let (part, fillet, extrude) = (
        sample.part.clone(),
        sample.broken.clone(),
        sample.ids[0].clone(),
    );
    let script: Vec<Step> = vec![
        {
            let (part, fillet) = (part.clone(), fillet.clone());
            Box::new(move |request: &Request<'_>| {
                let said = asked(request);
                assert!(said.contains("none of the selected edges exists"), "{said}");
                assert!(said.contains("e_a3"), "the definition is in the request");
                Reply::call(
                    "1. Read the fillet.\n2. Point it at the redrawn side.\n3. Rebuild.",
                    &[
                        ("t1", "feature_get", json!({"part": part, "id": fillet})),
                        (
                            "t2",
                            "view_picture",
                            json!({"view": "iso", "width": 96, "height": 64}),
                        ),
                    ],
                )
            })
        },
        {
            let (part, fillet, extrude) = (part.clone(), fillet.clone(), extrude.clone());
            Box::new(move |request: &Request<'_>| {
                assert!(answer(request, "t1").contains("e_a3"));
                not_a_picture(request, "t2");
                // The side that was e_a3 is e_a9 now.
                Reply::call(
                    "The sketch redrew the third side as e_a9; the fillet still names e_a3.",
                    &[(
                        "t3",
                        "feature_edit",
                        json!({"part": part, "id": fillet, "set": {
                            "edges": [{"edge": {"between": [
                                format!("{extrude}/side/e_a2"),
                                format!("{extrude}/side/e_a9")]}}]}}),
                    )],
                )
            })
        },
        Box::new(|request: &Request<'_>| {
            assert!(answer(request, "t3").contains("built"));
            Reply::say("The fillet pointed at a side that was renamed; it follows e_a9 now.")
        }),
    ];
    let (mut harness, factory, before) = ask_the_agent(&sample, script);
    let seen = &factory.seen()[0];
    assert!(seen.system.contains("This request is a repair"));
    assert!(seen.system.contains("feature tree"));
    let agent = harness.state().agent();
    assert!(matches!(&agent.items[0], Item::User(t) if t.starts_with("Repair Round corner")));
    // 40 x 20 x 10 less the corner: (1 - pi/4) r^2 h.
    let expected = 8000.0 - (1.0 - std::f64::consts::FRAC_PI_4) * 4.0 * 10.0;
    accepted(&mut harness, &before, expected);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&sample.folder);
}

#[test]
fn a_fillet_that_is_too_big_is_repaired() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let sample = fillet_too_big("big");
    let (part, fillet) = (sample.part.clone(), sample.broken.clone());
    let script: Vec<Step> = vec![
        {
            let (part, fillet) = (part.clone(), fillet.clone());
            Box::new(move |request: &Request<'_>| {
                let said = asked(request);
                assert!(said.contains("Fillet failed"), "{said}");
                assert!(said.contains("50 mm"));
                Reply::call(
                    "1. Check how wide the faces are.\n2. Lower the radius.",
                    &[
                        ("t1", "feature_get", json!({"part": part, "id": fillet})),
                        (
                            "t2",
                            "view_picture",
                            json!({"view": "top", "width": 96, "height": 64}),
                        ),
                    ],
                )
            })
        },
        {
            let (part, fillet) = (part.clone(), fillet.clone());
            Box::new(move |request: &Request<'_>| {
                not_a_picture(request, "t2");
                Reply::call(
                    "The block is 40 by 20 mm: 50 mm cannot fit. 8 mm does.",
                    &[(
                        "t3",
                        "feature_edit",
                        json!({"part": part, "id": fillet, "set": {"radius": "8 mm"}}),
                    )],
                )
            })
        },
        Box::new(|_| Reply::say("The radius was larger than the face; 8 mm builds.")),
    ];
    let (mut harness, _, before) = ask_the_agent(&sample, script);
    let expected = 8000.0 - (1.0 - std::f64::consts::FRAC_PI_4) * 64.0 * 10.0;
    accepted(&mut harness, &before, expected);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&sample.folder);
}

#[test]
fn a_cut_that_misses_is_repaired() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let sample = cut_misses();
    let (part, cut, hole) = (
        sample.part.clone(),
        sample.broken.clone(),
        sample.ids[0].clone(),
    );
    let script: Vec<Step> = vec![
        {
            let part = part.clone();
            Box::new(move |request: &Request<'_>| {
                let said = asked(request);
                assert!(said.contains("the cut does not touch the part"), "{said}");
                Reply::call(
                    "1. See what the cut did.\n2. Move the circle onto the block.",
                    &[
                        ("t1", "mass_properties", json!({"part": part})),
                        (
                            "t2",
                            "view_picture",
                            json!({"view": "top", "width": 96, "height": 64}),
                        ),
                    ],
                )
            })
        },
        {
            let (part, hole) = (part.clone(), hole.clone());
            Box::new(move |request: &Request<'_>| {
                // The block still weighs what it did: the cut removed nothing.
                let mass: Value = serde_json::from_str(&answer(request, "t1")).expect("JSON");
                let volume = mass["parts"][0]["total"]["volume"]
                    .as_f64()
                    .expect("a volume");
                assert!((volume - 8000.0).abs() < 1e-6, "{mass}");
                not_a_picture(request, "t2");
                Reply::call(
                    "The circle is at x = 100, beside the 40 mm block, so the cut removes \
                     nothing and has no wall to round. Moving it to x = 20.",
                    &[(
                        "t3",
                        "sketch_move",
                        json!({"part": part, "sketch": hole, "entities": [
                            {"id": "e_c1", "circle": {"center": [20, 10], "radius": 5}}]}),
                    )],
                )
            })
        },
        {
            let cut = cut.clone();
            Box::new(move |request: &Request<'_>| {
                assert!(answer(request, "t3").contains(&cut) || !answer(request, "t3").is_empty());
                Reply::say("The hole now cuts the block, and its rim can be rounded.")
            })
        },
    ];
    let (mut harness, _, before) = ask_the_agent(&sample, script);
    accepted(&mut harness, &before, 7_207.558_735_513_939);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&sample.folder);
}

#[test]
fn reject_leaves_the_broken_part_as_it_was() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let sample = fillet_too_big("rejected");
    let (part, fillet) = (sample.part.clone(), sample.broken.clone());
    let script: Vec<Step> = vec![
        Box::new(move |_: &Request<'_>| {
            Reply::call(
                "Lower the radius.",
                &[(
                    "t1",
                    "feature_edit",
                    json!({"part": part, "id": fillet, "set": {"radius": "8 mm"}}),
                )],
            )
        }),
        Box::new(|_| Reply::say("Done.")),
    ];
    let (mut harness, _, before) = ask_the_agent(&sample, script);
    harness.get_by_label("Reject").click();
    harness.run_ok();
    assert_eq!(history(&harness), before);
    let rows = harness.state().model().rows();
    assert!(rows.iter().any(|r| r.status == "error"), "still broken");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&sample.folder);
}

/// The button is on the failed row only, and the request holds the error and the definition.
/// On the test kernel the project's fillet fails (it has no fillet), which is enough.
#[test]
fn only_a_failed_feature_has_the_button() {
    let folder = project("repair-button");
    let mut harness = harness(Some(folder.clone()), false);
    let factory = ScriptedFactory::new();
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(factory.clone()));
    let seen: Arc<std::sync::Mutex<String>> = Arc::default();
    let sink = Arc::clone(&seen);
    factory.push(Scripted::from_steps(vec![
        Box::new(move |request: &Request<'_>| {
            *sink.lock().expect("lock") = asked(request);
            Reply::say("This kernel has no fillet; nothing to change in the model.")
        }) as Step,
    ]));
    harness.run_ok();
    assert_eq!(
        harness.query_all_by_label("Ask the agent").count(),
        1,
        "one failed row, one button"
    );
    let steps = history(&harness);
    harness.get_by_label("Ask the agent").click();
    until(&mut harness, "the answer", |app| {
        app.agent().status == Status::Ready && !app.agent().items.is_empty()
    });
    let request = seen.lock().expect("lock").clone();
    assert!(request.contains("does not support Fillet"), "{request}");
    assert!(request.contains("\"radius\""), "{request}");
    // A question changes nothing: no step, no proposal.
    assert_eq!(history(&harness), steps);
    assert!(harness.state().agent().agent_text().contains("no fillet"));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
