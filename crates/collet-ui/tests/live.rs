//! Live MCP: an external chat drives the open window (round 3, R3-3).
//!
//! The window serves its project on a local endpoint; `collet-mcp` forwards to it. These
//! tests run the window under egui_kittest and talk to it from another thread, through the
//! real `collet-mcp` binary or through the endpoint's own client.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use collet_agent::live::Client;
use collet_app_core::{LockError, Session, SessionError};
use collet_ui::App;
use collet_ui::files::Folders;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::{harness, history, names, project, volume};

/// Steps the window until `work`, running on another thread, is done; returns its result.
fn while_window_runs<T: Send + 'static>(
    harness: &mut Harness<'_, App>,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    let start = Instant::now();
    loop {
        harness.step();
        if let Ok(value) = result.try_recv() {
            harness.run();
            return value;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "no answer from the window"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The `collet-mcp` built next to this test, if it was built (`cargo test --workspace`
/// builds it; `cargo test -p collet-ui` alone does not). Fails on one older than its
/// sources, which would otherwise show as a confusing failure of the test.
fn mcp_binary() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.parent()?;
    let path = dir.join(format!("collet-mcp{}", std::env::consts::EXE_SUFFIX));
    let built = path.metadata().ok()?.modified().ok()?;
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?;
    for name in ["collet-mcp", "collet-app-core"] {
        assert!(
            newest(&crates.join(name).join("src")) <= Some(built),
            "collet-mcp is older than {name}; run `cargo build -p collet-mcp`"
        );
    }
    Some(path)
}

/// When the newest file below `dir` changed.
fn newest(dir: &Path) -> Option<SystemTime> {
    let entries = std::fs::read_dir(dir).ok()?.flatten();
    entries
        .filter_map(|e| match e.path() {
            p if p.is_dir() => newest(&p),
            p => p.metadata().ok()?.modified().ok(),
        })
        .max()
}

/// An MCP client on the pipes of a `collet-mcp`.
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(binary: &Path, folder: &Path) -> Mcp {
        let mut child = Command::new(binary)
            .args(["--allow-edits", "--project"])
            .arg(folder)
            .args(["--kernel", "mock"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("starts");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let mut mcp = Mcp {
            child,
            stdin,
            stdout,
            next: 1,
        };
        let init = mcp.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "test-chat", "version": "1"}}),
        );
        assert!(init["result"].is_object(), "{init}");
        mcp.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        mcp
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").expect("writes");
        self.stdin.flush().expect("flushes");
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("reads");
            assert!(read > 0, "collet-mcp closed its output during `{method}`");
            let message: Value = serde_json::from_str(&line).expect("a protocol message");
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    /// A tool call: (is it an error, its structured content).
    fn call(&mut self, tool: &str, arguments: Value) -> (bool, Value) {
        let response = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = &response["result"];
        assert!(result.is_object(), "{response}");
        (
            result["isError"] == true,
            result["structuredContent"].clone(),
        )
    }

    fn finish(mut self) {
        drop(self.stdin);
        assert!(self.child.wait().expect("ends").success());
    }
}

/// The part's id and the outline sketch's id, as the window's tree has them.
fn ids(harness: &Harness<'_, App>) -> (String, String) {
    let rows = harness.state().model().rows();
    let outline = rows.iter().find(|r| r.name == "Outline").expect("outline");
    (outline.part.clone(), outline.id.clone())
}

fn project_file_text(folder: &Path) -> String {
    let mut all = String::new();
    let mut stack = vec![folder.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("reads").flatten() {
            let path = entry.path();
            if path
                .file_name()
                .is_some_and(|n| n == ".collet" || n == ".git")
            {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                all.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    all
}

#[test]
fn a_chat_drives_the_open_window_through_collet_mcp() {
    let Some(binary) = mcp_binary() else {
        eprintln!("skipped: collet-mcp is not built; run `cargo test --workspace`");
        return;
    };
    let folder = project("live-mcp");
    let mut harness = harness(Some(folder.clone()), false);
    harness.state_mut().settings_mut().ask_outside_edits = false;
    harness.run();
    assert!(
        harness.state().serving(),
        "{:?}",
        harness.state().model().notice
    );
    let (part, outline) = ids(&harness);
    let before = history(&harness);
    let files_before = project_file_text(&folder);

    // While the window has the project open, nobody else opens it as a writer.
    assert!(matches!(
        Session::open_exclusive(&folder),
        Err(SessionError::Lock(LockError::Busy(_)))
    ));

    // The chat adds a 15 mm extrude of the outline as a body of its own.
    let (mcp, (failed, created)) = {
        let folder = folder.clone();
        let part = part.clone();
        while_window_runs(&mut harness, move || {
            let mut mcp = Mcp::start(&binary, &folder);
            let tools = mcp.request("tools/list", json!({}));
            let listed = tools["result"]["tools"].to_string();
            assert!(listed.contains("feature_create"), "{tools}");
            let created = mcp.call(
                "feature_create",
                json!({"part": part, "type": "builtin/extrude", "name": "Chat boss",
                       "definition": {"profile": {"sketch": outline}, "depth": "15 mm",
                                      "operation": "new"}}),
            );
            (mcp, created)
        })
    };
    assert!(!failed, "{created}");
    assert_eq!(created["saved"], false, "the window saves, not the chat");

    // The tree, the view and the Agent panel follow at once.
    assert!(names(&harness).contains(&"Chat boss".to_owned()));
    let display = harness.state().model().display.as_ref().expect("built");
    let volumes: Vec<f64> = display.report["parts"][0]["bodies"]
        .as_array()
        .expect("bodies")
        .iter()
        .filter_map(|b| b["volume"].as_f64())
        .collect();
    assert!(
        volumes
            .iter()
            .any(|v| (v - 40.0 * 20.0 * 15.0).abs() < 1e-6),
        "{volumes:?}"
    );
    assert_eq!(display.bodies.len(), volumes.len());
    let agent = harness.state().agent();
    assert_eq!(agent.clients, vec!["test-chat".to_owned()]);
    assert_eq!(agent.header(), "Connected: test-chat");
    let call = agent.calls.last().expect("logged");
    assert_eq!(call.tool, "feature_create");
    assert_eq!(call.error, None);
    harness.get_by_label("Connected: test-chat");
    harness.get_by_label("feature_create");

    // One step of the window's history, labelled with the chat, and nothing saved.
    let session = harness.state().model().session.as_ref().expect("open");
    let label = &session.bus().undo_stack().last().expect("a step").label;
    assert!(label.contains("[mcp/test-chat]"), "{label}");
    assert_eq!(history(&harness).0, before.0 + 1);
    assert_eq!(project_file_text(&folder), files_before);

    // Ctrl+Z in the window takes it back.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert!(!names(&harness).contains(&"Chat boss".to_owned()));
    assert_eq!(history(&harness), before);
    assert_eq!(volume(&harness), 8000.0);

    // The window closes: the next call says so and runs nowhere; the one after works on
    // the folder, which is free again.
    drop(harness);
    let mut mcp = mcp;
    let (failed, closed) = mcp.call("model_tree", json!({}));
    assert!(failed, "{closed}");
    assert_eq!(closed["code"], "window_closed", "{closed}");
    let (failed, renamed) = mcp.call("part_rename", json!({"part": part, "name": "Plate"}));
    assert!(!failed, "{renamed}");
    assert_eq!(renamed["saved"], true);
    assert!(project_file_text(&folder).contains("Plate"));
    mcp.finish();
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn calls_are_refused_while_a_panel_is_open_and_after_stop() {
    let folder = project("live-refused");
    let mut harness = harness(Some(folder.clone()), false);
    harness.state_mut().settings_mut().ask_outside_edits = false;
    harness.run();
    let before = history(&harness);
    let client = {
        let folder = folder.clone();
        while_window_runs(&mut harness, move || {
            let mut client = Client::connect(&folder).expect("the window serves");
            client.hello("refusal-test").expect("hello");
            client
        })
    };
    let mut client = Some(client);
    let mut call = |harness: &mut Harness<'_, App>, tool: &'static str, arguments: Value| {
        let mut taken = client.take().expect("client");
        let (back, result) = while_window_runs(harness, move || {
            let result = taken.call(tool, arguments).expect("an answer");
            (taken, result)
        });
        client = Some(back);
        result
    };
    let (part, _) = ids(&harness);
    let rename = json!({"part": part, "name": "Renamed"});

    // A property panel is open: refused, nothing changes.
    let row = harness
        .state()
        .model()
        .rows()
        .into_iter()
        .find(|r| r.name == "Block")
        .expect("block");
    harness.state_mut().model_mut().start_edit(&row);
    harness.run();
    let refused = call(&mut harness, "part_rename", rename.clone());
    assert!(refused.is_error);
    assert_eq!(refused.value["code"], "refused");
    assert!(
        refused.value["error"]
            .as_str()
            .is_some_and(|e| e.contains("Edit Block")),
        "{}",
        refused.value
    );
    harness.state_mut().model_mut().finish(false);
    harness.run();
    assert_eq!(history(&harness), before);

    // Stop in the Agent panel: refused until Allow.
    harness.get_by_label("Stop").click();
    harness.run();
    assert!(harness.state().agent().stopped);
    let refused = call(&mut harness, "part_rename", rename.clone());
    assert!(refused.is_error, "{}", refused.value);
    assert_eq!(history(&harness), before);
    let log = &harness.state().agent().calls;
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|c| c.error.is_some()));
    harness.get_by_label("Allow").click();
    harness.run();
    let done = call(&mut harness, "part_rename", rename);
    assert!(!done.is_error, "{}", done.value);
    assert_eq!(history(&harness).0, before.0 + 1);
    drop(client);
    drop(harness);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_outside_edit_waits_for_the_persons_yes() {
    let folder = project("live-ask");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    assert!(
        harness.state().settings().ask_outside_edits,
        "on by default"
    );
    // A step of the person's own, for Ctrl+Z to have something to take back.
    harness.get_by_label("Insert").click();
    harness.run();
    harness.get_by_label("New part").click();
    harness.run();
    let before = history(&harness);
    let (part, _) = ids(&harness);
    let mut client = {
        let folder = folder.clone();
        while_window_runs(&mut harness, move || {
            let mut client = Client::connect(&folder).expect("the window serves");
            client.hello("ask-test").expect("hello");
            // Reading needs no yes.
            let read = client.call("model_tree", json!({})).expect("an answer");
            assert!(!read.is_error, "{}", read.value);
            client
        })
    };
    for (button, applied) in [("Don't apply", false), ("Apply", true)] {
        let (done, result) = mpsc::channel();
        let rename = json!({"part": part, "name": "Renamed"});
        std::thread::spawn(move || {
            let answer = client.call("part_rename", rename).expect("an answer");
            let _ = done.send((client, answer));
        });
        let start = Instant::now();
        while harness.query_by_label(button).is_none() {
            harness.step();
            assert!(start.elapsed() < Duration::from_secs(60), "never asked");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(result.try_recv().is_err(), "answered before the person did");
        assert_eq!(history(&harness), before);
        // Issue 419: keys do nothing to the model behind the question.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        harness.step();
        harness.step();
        assert_eq!(
            history(&harness),
            before,
            "Ctrl+Z acted behind the question"
        );
        harness.get_by_label(button).click();
        let start = Instant::now();
        let (back, answer) = loop {
            harness.step();
            if let Ok(got) = result.try_recv() {
                break got;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "no answer");
            std::thread::sleep(Duration::from_millis(2));
        };
        client = back;
        harness.run();
        assert_eq!(answer.is_error, !applied, "{}", answer.value);
        assert_eq!(history(&harness).0, before.0 + usize::from(applied));
        assert!(harness.query_by_label(button).is_none());
    }
    drop(client);
    drop(harness);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_chat_drives_a_window_on_a_part_file_and_never_writes_over_unsaved_work() {
    let Some(binary) = mcp_binary() else {
        eprintln!("skipped: collet-mcp is not built; run `cargo test --workspace`");
        return;
    };
    let dir = std::env::temp_dir().join(format!("collet-live-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("one.colletprt");
    Session::create(&file, "One")
        .expect("creates")
        .close()
        .expect("closes");
    let saved = std::fs::read(&file).expect("reads");
    let mut harness = harness(Some(file.clone()), false);
    harness.state_mut().settings_mut().ask_outside_edits = false;
    harness.run();
    let (mcp, (failed, made)) = {
        let file = file.clone();
        while_window_runs(&mut harness, move || {
            let mut mcp = Mcp::start(&binary, &file);
            let made = mcp.call("part_create", json!({"name": "Chat part"}));
            (mcp, made)
        })
    };
    assert!(!failed, "{made}");
    assert_eq!(made["saved"], false, "the window saves, not the chat");
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(session.is_dirty());
    assert_eq!(std::fs::read(&file).expect("reads"), saved);

    // The window stops with the change unsaved: the chat may look, not write.
    drop(harness);
    let mut mcp = mcp;
    let (_, closed) = mcp.call("model_tree", json!({}));
    assert_eq!(closed["code"], "window_closed", "{closed}");
    let (failed, refused) = mcp.call("part_create", json!({"name": "Over it"}));
    assert!(failed, "{refused}");
    assert_eq!(refused["code"], "unsaved_work", "{refused}");
    assert_eq!(std::fs::read(&file).expect("reads"), saved);
    mcp.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Answers Save As with one place.
struct Picks(PathBuf);

impl Folders for Picks {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

/// File, Save As.
fn save_as(harness: &mut Harness<'_, App>, to: &Path) {
    harness
        .state_mut()
        .set_folders(Box::new(Picks(to.to_owned())));
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label_contains("Save As…").click();
    harness.run();
    harness.run();
}

/// Issue 433.
#[test]
fn after_save_as_a_chat_is_told_and_the_old_file_is_left_alone() {
    let Some(binary) = mcp_binary() else {
        eprintln!("skipped: collet-mcp is not built; run `cargo test --workspace`");
        return;
    };
    let dir = std::env::temp_dir().join(format!("collet-live-saveas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let old = dir.join("a.colletprt");
    Session::create(&old, "A")
        .expect("creates")
        .close()
        .expect("closes");
    let mut harness = harness(Some(old.clone()), false);
    harness.run();
    let mcp = {
        let old = old.clone();
        while_window_runs(&mut harness, move || {
            let mut mcp = Mcp::start(&binary, &old);
            let (failed, tree) = mcp.call("model_tree", json!({}));
            assert!(!failed, "{tree}");
            mcp
        })
    };

    let new = dir.join("b.colletprt");
    save_as(&mut harness, &new);
    assert_eq!(harness.state().model().folder.as_ref(), Some(&new));
    let files = (
        std::fs::read(&old).expect("reads"),
        std::fs::read(&new).expect("reads"),
    );
    let before = history(&harness);
    let mcp = while_window_runs(&mut harness, move || {
        let mut mcp = mcp;
        for name in ["First", "Second"] {
            let (failed, refused) = mcp.call("part_create", json!({"name": name}));
            assert!(failed, "{refused}");
            let text = refused.to_string();
            assert!(text.contains("saved this document as"), "{text}");
            assert!(text.contains("b.colletprt"), "{text}");
        }
        mcp
    });
    assert_eq!(history(&harness), before);
    assert_eq!(std::fs::read(&old).expect("reads"), files.0);
    assert_eq!(std::fs::read(&new).expect("reads"), files.1);
    let clients = &harness.state().agent().clients;
    assert_eq!(clients, &["test-chat (still on a.colletprt)"]);

    // Closing the window is told as such.
    drop(harness);
    let mut mcp = mcp;
    let (_, closed) = mcp.call("model_tree", json!({}));
    assert_eq!(closed["code"], "window_closed", "{closed}");
    mcp.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_window_does_not_open_a_project_another_program_holds() {
    let folder = project("live-held");
    let held = Session::open_exclusive(&folder).expect("free");
    let harness = harness(Some(folder.clone()), false);
    let problem = harness.state().model().problem.clone().unwrap_or_default();
    assert!(problem.contains("open in another"), "{problem}");
    assert!(!harness.state().serving());
    drop(harness);
    held.discard().expect("discards");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// Pictures of the Agent panel after a chat's calls, in both themes, into the folder
/// `COLLET_PICTURES` names (for the pull request; skipped without it or without a graphics
/// adapter).
#[test]
fn pictures_of_the_agent_panel() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = project(&format!("live-picture-{theme}"));
        let settings = folder.join(".collet").join("ui.json");
        std::fs::write(&settings, json!({"theme": theme}).to_string()).expect("writes");
        let options = collet_ui::Options {
            project: Some(folder.clone()),
            kernel: Some(collet_app_core::KernelChoice::Mock),
            settings: Some(settings),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().settings_mut().ask_outside_edits = false;
        harness.run();
        let (part, outline) = ids(&harness);
        let client = {
            let folder = folder.clone();
            while_window_runs(&mut harness, move || {
                let mut client = Client::connect(&folder).expect("serves");
                client.hello("claude-ai").expect("hello");
                let _ = client.call("model_tree", json!({}));
                let _ = client.call("parameter_set", json!({"name": "height", "expr": "15 mm"}));
                let _ = client.call(
                    "feature_create",
                    json!({"part": part, "type": "builtin/extrude", "name": "Chat boss",
                           "definition": {"profile": {"sketch": outline}, "depth": "height",
                                          "operation": "new"}}),
                );
                let _ = client.call("feature_delete", json!({"part": part, "id": "f_nothere"}));
                client
            })
        };
        harness.run();
        let picture = harness.render().expect("draws");
        std::fs::create_dir_all(&out).expect("makes");
        picture
            .save(out.join(format!("agent-panel-{theme}.png")))
            .expect("saves");
        drop(client);
        drop(harness);
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}
