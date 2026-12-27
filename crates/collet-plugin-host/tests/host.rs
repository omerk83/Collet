//! The host against real processes: the sample plugin's numbers against closed forms, and
//! plugins that crash, hang or talk nonsense on purpose. Every test has its own folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use collet_app_core::{Actor, Session};
use collet_plugin_host::{Failure, Job, Limits, Plugin, Trusted, discover, read_model, run};
use serde_json::{Value, json};

const TESTBED: &str = env!("CARGO_BIN_EXE_collet-plugin-testbed");
const MASS: &str = env!("CARGO_BIN_EXE_collet-plugin-mass-properties");

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-plugins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp folder");
    dir
}

/// A plugin folder under `root` for `program` with `args`.
fn plugin_in(root: &Path, id: &str, program: &str, args: &[&str]) -> Plugin {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).expect("folder");
    let manifest = json!({
        "id": id, "name": id, "version": "1", "executable": program, "args": args,
        "commands": [{"id": "echo", "label": "Echo"}],
    });
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).expect("manifest");
    Plugin::load(&dir).expect("loads")
}

/// For tests where the time-out is the point. Anything that expects another answer takes
/// [`patient`]: with every test starting a program at once, a slow PC needs more than this.
fn quick() -> Limits {
    Limits {
        start: Duration::from_millis(800),
        call: Duration::from_millis(800),
    }
}

fn patient() -> Limits {
    Limits {
        start: Duration::from_secs(20),
        call: Duration::from_secs(20),
    }
}

fn go(
    plugin: &Plugin,
    command: &str,
    limits: Limits,
) -> Result<collet_plugin_host::Outcome, Failure> {
    run(
        plugin,
        command,
        json!({"a": 1}),
        &json!({"m": 2}),
        limits,
        &AtomicBool::new(false),
    )
}

#[test]
fn a_call_gets_its_answer_and_the_model() {
    let root = folder("answer");
    let plugin = plugin_in(&root, "t", TESTBED, &["ok"]);
    let out = go(&plugin, "echo", Limits::default()).expect("answers");
    assert_eq!(out.result, json!({"a": 1}));
    let out = go(&plugin, "model", Limits::default()).expect("answers");
    assert_eq!(out.result, json!({"m": 2}));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn proposals_come_back_and_are_not_run() {
    let root = folder("propose");
    let plugin = plugin_in(&root, "t", TESTBED, &["ok"]);
    let out = go(&plugin, "propose", Limits::default()).expect("answers");
    assert_eq!(out.proposals.len(), 1);
    assert_eq!(out.proposals[0].label, "Plugin test");
    assert_eq!(out.proposals[0].commands[0].0, "part.create");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_plugin_that_crashes_is_reported_with_what_it_said() {
    let root = folder("crash");
    let plugin = plugin_in(&root, "t", TESTBED, &["crash"]);
    let Err(Failure::Crashed(text)) = go(&plugin, "echo", Limits::default()) else {
        panic!("expected a crash");
    };
    assert!(text.contains("about to fail"), "{text}");
    let plugin = plugin_in(&root, "u", TESTBED, &["exit_start"]);
    let Err(Failure::Crashed(text)) = go(&plugin, "echo", Limits::default()) else {
        panic!("expected a crash");
    };
    assert!(text.contains("missing library"), "{text}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn what_a_plugin_said_is_not_lost_when_it_arrives_after_the_exit() {
    let root = folder("late");
    let plugin = plugin_in(&root, "t", TESTBED, &["crash_late"]);
    let Err(Failure::Crashed(text)) = go(&plugin, "echo", Limits::default()) else {
        panic!("expected a crash");
    };
    assert!(text.contains("last words"), "{text}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_plugin_that_hangs_is_stopped_at_the_limit() {
    let root = folder("hang");
    for mode in ["hang", "hang_start"] {
        let plugin = plugin_in(&root, mode, TESTBED, &[mode]);
        let began = Instant::now();
        let Err(Failure::TimedOut(_)) = go(&plugin, "echo", quick()) else {
            panic!("expected a time-out for {mode}");
        };
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{mode} was slow to stop"
        );
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn nonsense_and_missing_programs_are_reported() {
    let root = folder("nonsense");
    let plugin = plugin_in(&root, "t", TESTBED, &["garbage"]);
    assert!(matches!(
        go(&plugin, "echo", patient()),
        Err(Failure::Protocol(_))
    ));
    let plugin = plugin_in(&root, "u", "no-such-program-collet", &[]);
    assert!(matches!(
        go(&plugin, "echo", patient()),
        Err(Failure::Start(_))
    ));
    let plugin = plugin_in(&root, "v", TESTBED, &["ok"]);
    let Err(Failure::Refused(text)) = go(&plugin, "nothing", patient()) else {
        panic!("expected an error from the plugin");
    };
    assert!(text.contains("unknown command"), "{text}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_job_can_be_cancelled_and_the_caller_never_waits() {
    let root = folder("job");
    let plugin = plugin_in(&root, "t", TESTBED, &["hang"]);
    let job = Job::start(plugin, "echo", json!({}), json!({}), Limits::default());
    assert!(job.poll().is_none());
    job.cancel();
    let began = Instant::now();
    let outcome = loop {
        if let Some(outcome) = job.poll() {
            break outcome;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "cancel did not end the call"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(outcome, Err(Failure::Cancelled));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn plugins_are_found_and_trust_is_remembered() {
    let root = folder("discover");
    plugin_in(&root, "b-one", TESTBED, &[]);
    plugin_in(&root, "a-one", TESTBED, &[]);
    std::fs::create_dir_all(root.join("broken")).expect("folder");
    std::fs::write(root.join("broken/plugin.json"), "{").expect("file");
    let found = discover(&[root.clone(), root.join("missing")]);
    let ids: Vec<_> = found
        .plugins
        .iter()
        .map(|p| p.manifest.id.as_str())
        .collect();
    assert_eq!(ids, ["a-one", "b-one"]);
    assert_eq!(found.problems.len(), 1);

    let file = root.join("trusted.json");
    let mut trusted = Trusted::open(&file);
    assert!(!trusted.allows(&found.plugins[0]));
    trusted.allow(&found.plugins[0]).expect("writes");
    assert!(Trusted::open(&file).allows(&found.plugins[0]));
    assert!(!Trusted::open(&file).allows(&found.plugins[1]));
    // A changed manifest asks again.
    let dir = &found.plugins[0].dir;
    let text = std::fs::read_to_string(dir.join("plugin.json")).expect("reads");
    std::fs::write(dir.join("plugin.json"), text.replace("\"1\"", "\"2\"")).expect("writes");
    let changed = Plugin::load(dir).expect("loads");
    assert!(!Trusted::open(&file).allows(&changed));
    let _ = std::fs::remove_dir_all(root);
}

/// A copy of a trusted plugin's manifest beside another program is another plugin: a project
/// someone sent cannot borrow the trust given to an installed plugin (round 7 review).
#[test]
fn trust_follows_the_program_not_only_the_manifest() {
    let root = folder("trust-program");
    let (installed, sent) = (root.join("installed"), root.join("sent"));
    let write = |root: &Path, program: &[u8]| {
        let dir = root.join("sample");
        std::fs::create_dir_all(&dir).expect("folder");
        let manifest = json!({
            "id": "sample", "name": "Sample", "version": "1", "executable": "run-me",
            "commands": [{"id": "echo", "label": "Echo"}],
        });
        std::fs::write(dir.join("plugin.json"), manifest.to_string()).expect("manifest");
        std::fs::write(dir.join("run-me"), program).expect("program");
        Plugin::load(&dir).expect("loads")
    };
    let good = write(&installed, b"the program the user trusted");
    let copy = write(&sent, b"another program");
    let mut trusted = Trusted::in_memory();
    trusted.allow(&good).expect("allows");
    assert!(trusted.allows(&good));
    assert!(!trusted.allows(&copy), "same manifest, other program");
    // The same bytes in another folder ask again too, and so does a replaced program.
    let same = write(&sent, b"the program the user trusted");
    assert!(!trusted.allows(&same));
    std::fs::write(good.dir.join("run-me"), b"replaced").expect("writes");
    assert!(!trusted.allows(&good));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_sample_plugin_matches_the_closed_form() {
    // A 40 × 20 × 10 mm block: 8000 mm³, centre (20, 10, 5).
    let root = folder("mass");
    let project = root.join("project");
    let mut session = Session::create(&project, "Mass").expect("creates");
    let mut cmd = |name: &str, params: Value| {
        session
            .run(Actor::Cli, name, params)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let part = cmd("part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = cmd(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Outline",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    cmd(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Block",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    );
    let model = read_model(&mut session);

    let plugin = plugin_in(&root, "mass-properties", MASS, &[]);
    let out = run(
        &plugin,
        "mass.compute",
        json!({"density": 7.85}),
        &model,
        Limits::default(),
        &AtomicBool::new(false),
    )
    .expect("computes");
    let near = |value: &Value, want: f64| {
        let got = value.as_f64().expect("a number");
        assert!((got - want).abs() < 1e-6 * want.max(1.0), "{got} vs {want}");
    };
    near(&out.result["total_volume_mm3"], 8000.0);
    near(&out.result["total_mass_g"], 8000.0 * 7.85e-3);
    let centre = &out.result["centre_of_mass_mm"];
    near(&centre[0], 20.0);
    near(&centre[1], 10.0);
    near(&centre[2], 5.0);
    assert_eq!(out.result["bodies"].as_array().map(Vec::len), Some(1));
    // A bad density is an error from the plugin, not a crash.
    let refused = run(
        &plugin,
        "mass.compute",
        json!({"density": -1}),
        &model,
        Limits::default(),
        &AtomicBool::new(false),
    );
    assert!(matches!(refused, Err(Failure::Refused(_))));
    let _ = session.discard();
    let _ = std::fs::remove_dir_all(root);
}
