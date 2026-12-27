//! The real `collet-pilot` binary, driven over its pipes as an agent drives it: draws a
//! rectangle by clicking, dimensions it, extrudes it, and checks the volume (R4-9).
//!
//! Needs a graphics adapter; skipped without one unless `COLLET_REQUIRE_GPU` is set.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use collet_app_core::{Actor, Session};
use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn start(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_collet-pilot"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("starts");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
            next: 1,
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{message}").expect("writes");
        self.stdin.flush().expect("flushes");
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("reads");
            assert!(read > 0, "the pilot closed its output during `{method}`");
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("not a protocol message ({e}): {line}"));
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    /// A tool call; panics with the pilot's message if it failed.
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let response = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = &response["result"];
        assert!(result.is_object(), "{response}");
        assert_ne!(result["isError"], json!(true), "{tool} failed: {response}");
        result["structuredContent"].clone()
    }

    fn click(&mut self, label: &str) {
        self.call("ui_click", json!({"label": label}));
    }

    fn click_sketch(&mut self, x: f64, y: f64) {
        let at = self.call("ui_sketch_point", json!({"x": x, "y": y}));
        self.call("ui_hover", json!({"x": at["x"], "y": at["y"]}));
        self.call("ui_click", json!({"x": at["x"], "y": at["y"]}));
    }

    /// Replaces the contents of the focused field and presses Enter.
    fn enter_value(&mut self, text: &str) {
        self.call("ui_key", json!({"key": "A", "modifiers": ["command"]}));
        self.call("ui_type", json!({"text": text}));
        self.call("ui_key", json!({"key": "Enter"}));
    }
}

fn can_draw() -> bool {
    let found = std::process::Command::new(env!("CARGO_BIN_EXE_collet-pilot"))
        .arg("--probe")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !found {
        assert!(
            std::env::var_os("COLLET_REQUIRE_GPU").is_none(),
            "COLLET_REQUIRE_GPU is set, but there is no graphics adapter"
        );
        eprintln!("skipped: no graphics adapter on this machine");
    }
    found
}

#[test]
fn an_agent_draws_dimensions_and_extrudes_through_the_window() {
    if !can_draw() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("collet-pilot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Pilot").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
        .expect("a part");
    session.save().expect("saves");
    session.close().expect("closes");
    let shots = folder.join("shots");

    let mut client = Client::start(&[
        "--project",
        folder.to_str().expect("utf-8"),
        "--kernel",
        "mock",
        "--shots",
        shots.to_str().expect("utf-8"),
    ]);
    client.request(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "pilot-test", "version": "0"}}),
    );
    let listed = client.request("tools/list", json!({}));
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for wanted in [
        "ui_tree",
        "ui_click",
        "ui_screenshot",
        "mass_properties",
        "model_tree",
    ] {
        assert!(names.contains(&wanted), "{wanted} in {names:?}");
    }
    assert!(
        !names.contains(&"feature_create"),
        "mutating tools are not offered"
    );

    let tree = client.call("ui_tree", json!({"filter": "Top Plane"}));
    assert!(tree["count"].as_u64().unwrap_or(0) >= 1, "{tree}");

    // A sketch on the Top Plane, a rectangle, two dimensions.
    client.click("Top Plane");
    client.click("Sketch");
    client.call("ui_click", json!({"label": "Sketch", "role": "Button"}));
    client.click("Corner Rectangle");
    client.click_sketch(0.3, -0.2);
    client.click_sketch(26.0, 12.0);
    client.call("ui_key", json!({"key": "Escape"}));
    client.click("Smart Dimension");
    client.click_sketch(13.0, 0.0);
    client.click_sketch(13.0, -6.0);
    client.enter_value("30");
    client.click_sketch(30.0, 7.0);
    client.click_sketch(38.0, 7.0);
    client.enter_value("15");
    client.click("Exit Sketch");

    // Extrude 7 mm.
    client.click("Features");
    client.click("Extruded Boss/Base");
    client.click("Depth");
    client.call("ui_key", json!({"key": "A", "modifiers": ["command"]}));
    client.call("ui_key", json!({"key": "Backspace"}));
    client.call("ui_type", json!({"text": "7 mm"}));
    client.click("OK");

    let mass = client.call("mass_properties", json!({}));
    let volume = mass.to_string();
    let found = find_number(&mass, "volume").unwrap_or_else(|| panic!("a volume in {volume}"));
    let expected = 30.0 * 15.0 * 7.0;
    assert!(
        (found - expected).abs() < 1e-6 * expected,
        "{found} in {volume}"
    );

    let shot = client.call("ui_screenshot", json!({"name": "extruded"}));
    let path = shot["path"].as_str().expect("a path");
    assert!(
        std::fs::metadata(path).expect("the file").len() > 1000,
        "{shot}"
    );

    drop(client.stdin);
    assert!(client.child.wait().expect("ends").success());
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_scripted_agent_turn_creates_a_feature_and_accepts_it() {
    if !can_draw() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("collet-pilot-agent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "AgentPilot").expect("creates");
    session.save().expect("saves");
    session.close().expect("closes");
    let shots = folder.join("shots");

    let corners = [[0, 0], [30, 0], [30, 20], [0, 20]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_p{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let script_path = folder.join("agent-script.json");
    let script = json!({
        "turns": [[
            {
                "text": "1. Make a part, Plate.\n2. Sketch 30 x 20.\n3. Extrude it 5 mm.",
                "calls": [
                    {"id": "t1", "name": "part_create", "arguments": {"name": "Plate"}}
                ]
            },
            {
                "calls": [
                    {
                        "id": "t2",
                        "name": "feature_create",
                        "arguments": {
                            "part": "$t1.id",
                            "type": "builtin/sketch",
                            "name": "Outline",
                            "definition": {"plane": {"datum": "XY"}, "entities": lines}
                        }
                    }
                ]
            },
            {
                "calls": [
                    {
                        "id": "t3",
                        "name": "feature_create",
                        "arguments": {
                            "part": "$t1.id",
                            "type": "builtin/extrude",
                            "name": "Plate",
                            "definition": {"profile": {"sketch": "$t2.id"}, "depth": "5 mm"}
                        }
                    }
                ]
            },
            {
                "text": "Built Plate: 30 x 20 x 5 mm, 3000 mm³."
            }
        ]]
    });
    std::fs::write(&script_path, script.to_string()).expect("writes script");

    let mut client = Client::start(&[
        "--project",
        folder.to_str().expect("utf-8"),
        "--kernel",
        "mock",
        "--shots",
        shots.to_str().expect("utf-8"),
        "--agent-script",
        script_path.to_str().expect("utf-8"),
    ]);
    client.request(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "pilot-test", "version": "0"}}),
    );

    // Send a prompt in the Agent panel and wait for Review the change.
    client.click("Describe a change to the model…");
    client.call("ui_type", json!({"text": "Make a 30 x 20 x 5 plate"}));
    client.click("Send");
    let mut ready = false;
    for _ in 0..40 {
        client.call("ui_wait", json!({"frames": 5}));
        let accept = client.call("ui_tree", json!({"filter": "Accept"}));
        if accept["count"].as_u64().unwrap_or(0) >= 1 {
            ready = true;
            break;
        }
    }
    assert!(ready, "timed out waiting for Accept button");

    // The proposed features appear in the Features tree before Accept.
    let outline = client.call("ui_tree", json!({"filter": "Outline"}));
    assert!(outline["count"].as_u64().unwrap_or(0) >= 1, "{outline}");

    // Accept commits the whole turn as one undo step.
    client.click("Accept");
    let mass = client.call("mass_properties", json!({}));
    let volume = find_number(&mass, "volume").unwrap_or_else(|| panic!("no volume in {mass}"));
    assert!(
        (volume - 3000.0).abs() < 1e-6 * 3000.0,
        "got {volume} in {mass}"
    );

    // Undo takes the entire turn back in one step.
    client.call("ui_key", json!({"key": "Z", "modifiers": ["ctrl"]}));
    let tree = client.call("model_tree", json!({}));
    assert_eq!(
        tree["parts"].as_array().map(Vec::len),
        Some(0),
        "undo should revert the whole agent turn: {tree}"
    );

    drop(client.stdin);
    assert!(client.child.wait().expect("ends").success());
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn floating_dialogs_open_close_and_settle() {
    if !can_draw() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("collet-pilot-dialogs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Dialogs").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
        .expect("a part");
    session.save().expect("saves");
    session.close().expect("closes");
    let shots = folder.join("shots");

    let mut client = Client::start(&[
        "--project",
        folder.to_str().expect("utf-8"),
        "--kernel",
        "mock",
        "--shots",
        shots.to_str().expect("utf-8"),
    ]);
    client.request(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "pilot-test", "version": "0"}}),
    );

    // Open Agent settings and close it via its Close window button.
    client.click("Agent settings…");
    let open = client.call("ui_tree", json!({"filter": "Search options"}));
    assert_eq!(open["count"].as_u64(), Some(1), "{open}");
    client.click("Close window");
    let closed = client.call("ui_tree", json!({"filter": "Close window"}));
    assert_eq!(closed["count"].as_u64(), Some(0), "{closed}");

    // Also verify another floating egui::Window dialog (Tools > Plugins…).
    client.click("Tools");
    client.click("Plugins…");
    let plugins = client.call("ui_tree", json!({"filter": "Close window"}));
    assert_eq!(plugins["count"].as_u64(), Some(1), "{plugins}");
    client.click("Close window");
    let plugins_closed = client.call("ui_tree", json!({"filter": "Close window"}));
    assert_eq!(
        plugins_closed["count"].as_u64(),
        Some(0),
        "{plugins_closed}"
    );

    drop(client.stdin);
    assert!(client.child.wait().expect("ends").success());
    std::fs::remove_dir_all(&folder).ok();
}

/// The first number stored under `key`, anywhere in `value`.
fn find_number(value: &Value, key: &str) -> Option<f64> {
    match value {
        Value::Object(map) => map
            .get(key)
            .and_then(Value::as_f64)
            .or_else(|| map.values().find_map(|v| find_number(v, key))),
        Value::Array(items) => items.iter().find_map(|v| find_number(v, key)),
        _ => None,
    }
}
