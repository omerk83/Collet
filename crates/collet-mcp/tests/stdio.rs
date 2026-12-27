//! The real `collet-mcp` binary, driven over its pipes the way an MCP client drives it.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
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
        let mut child = Command::new(env!("CARGO_BIN_EXE_collet-mcp"))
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

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").expect("writes");
        self.stdin.flush().expect("flushes");
    }

    /// Sends a request and returns its response. Every line on standard output must be a
    /// protocol message.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("reads");
            assert!(read > 0, "the server closed its output during `{method}`");
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("not a protocol message ({e}): {line}"));
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let response = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        let result = response["result"].clone();
        assert!(result.is_object(), "{response}");
        result
    }

    /// Closes the pipe, as a client does when it is done, and waits for the server to end.
    fn finish(mut self) -> std::process::ExitStatus {
        drop(self.stdin);
        self.child.wait().expect("ends")
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn initialize_list_call_and_the_project_has_the_feature() {
    let folder = temp("stdio");
    let path = folder.to_str().expect("utf-8 path");
    let mut client = Client::start(&[
        "--project",
        path,
        "--kernel",
        "mock",
        "--create",
        "--allow-edits",
    ]);

    let init = client.request(
        "initialize",
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "stdio-test", "version": "1"},
        }),
    );
    let result = &init["result"];
    assert_eq!(result["protocolVersion"], "2025-11-25", "{init}");
    assert_eq!(result["serverInfo"]["name"], "collet");
    assert!(result["capabilities"]["tools"].is_object(), "{init}");
    assert!(
        result["instructions"]
            .as_str()
            .is_some_and(|s| s.contains("model_tree")),
        "{init}"
    );
    client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let list = client.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for wanted in [
        "feature_create",
        "model_tree",
        "rebuild",
        "undo",
        "feature_schema",
    ] {
        assert!(names.contains(&wanted), "{names:?}");
    }
    let tree = tools
        .iter()
        .find(|t| t["name"] == "model_tree")
        .expect("model_tree");
    assert_eq!(tree["inputSchema"]["type"], "object");
    assert_eq!(tree["annotations"]["readOnlyHint"], true);

    let part = client.call("part_create", json!({"name": "Block"}));
    assert_eq!(part["isError"], false, "{part}");
    let part_id = part["structuredContent"]["result"]["id"]
        .as_str()
        .expect("part id")
        .to_owned();
    let sketch = client.call(
        "feature_create",
        json!({"part": part_id, "type": "builtin/sketch", "name": "Base",
               "definition": {"plane": {"datum": "XY"}, "entities": [
                   {"id": "e_c1", "circle": {"center": [0, 0], "radius": 5}}]}}),
    );
    assert_eq!(sketch["isError"], false, "{sketch}");
    // The text content carries the same JSON, for clients that only read text.
    let text: Value = serde_json::from_str(sketch["content"][0]["text"].as_str().expect("text"))
        .expect("json text");
    assert_eq!(text, sketch["structuredContent"]);
    let feature = sketch["structuredContent"]["result"]["id"]
        .as_str()
        .expect("feature id")
        .to_owned();
    assert_eq!(
        sketch["structuredContent"]["rebuild"]["parts"][0]["features"][0]["status"],
        "built"
    );

    // A failed call is a tool result marked as an error, not a protocol error.
    let bad = client.call(
        "feature_delete",
        json!({"part": part_id, "id": "f_nothere"}),
    );
    assert_eq!(bad["isError"], true, "{bad}");
    assert!(bad["structuredContent"]["error"].is_string());

    assert!(client.finish().success());

    // The change is on disk, and the clean session left no journal behind.
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", Value::Null)
        .expect("tree");
    assert!(tree.to_string().contains(&feature), "{tree}");
    session.discard().expect("discards");
    let journals = folder.join(".collet").join("journal");
    let left = std::fs::read_dir(&journals).map_or(0, |d| d.count());
    assert_eq!(left, 0, "journals left in {}", journals.display());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_folder_without_a_project_is_refused_without_create() {
    let folder = temp("missing");
    std::fs::create_dir_all(&folder).expect("folder");
    let output = Command::new(env!("CARGO_BIN_EXE_collet-mcp"))
        .args(["--project", folder.to_str().expect("utf-8")])
        .stdin(Stdio::null())
        .output()
        .expect("runs");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output.stdout.is_empty(),
        "nothing but protocol on standard output"
    );
    assert!(!output.stderr.is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}

/// Starts a server on `folder` and initializes it as `name`.
fn started(folder: &std::path::Path, name: &str) -> Client {
    let path = folder.to_str().expect("utf-8 path");
    let mut client = Client::start(&[
        "--project",
        path,
        "--kernel",
        "mock",
        "--create",
        "--allow-edits",
    ]);
    let init = client.request(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": name, "version": "1"}}),
    );
    assert!(init["result"].is_object(), "{init}");
    client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    client
}

#[test]
fn a_held_project_is_refused_and_works_once_it_is_free() {
    let folder = temp("held");
    let mut client = started(&folder, "held-test");
    let first = client.call("part_create", json!({"name": "A"}));
    assert_eq!(first["isError"], false, "{first}");

    // Another program (as a window without an endpoint would) holds the project: refused,
    // and nothing is written.
    let lock = collet_app_core::ProjectLock::acquire(&folder).expect("free between calls");
    let refused = client.call("part_create", json!({"name": "B"}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(refused["structuredContent"]["code"], "busy", "{refused}");
    drop(lock);
    let again = client.call("part_create", json!({"name": "B"}));
    assert_eq!(again["isError"], false, "{again}");
    assert!(client.finish().success());

    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", Value::Null)
        .expect("tree");
    assert_eq!(tree["parts"].as_array().map(Vec::len), Some(2), "{tree}");
    session.discard().expect("discards");
    std::fs::remove_dir_all(&folder).expect("cleanup");
}

#[test]
fn two_servers_on_one_folder_take_turns_and_see_each_other() {
    let folder = temp("turns");
    let mut first = started(&folder, "first");
    let mut second = started(&folder, "second");
    let a = first.call("part_create", json!({"name": "A"}));
    assert_eq!(a["isError"], false, "{a}");
    // The second server's session was opened before A existed: it reads the files again
    // before its call, so A survives.
    let b = second.call("part_create", json!({"name": "B"}));
    assert_eq!(b["isError"], false, "{b}");
    let tree = first.call("model_tree", json!({}));
    let text = tree["structuredContent"].to_string();
    assert!(text.contains("\"A\"") && text.contains("\"B\""), "{text}");
    assert!(first.finish().success());
    assert!(second.finish().success());
    std::fs::remove_dir_all(&folder).expect("cleanup");
}

/// A `.colletprt` or `.colletasm` file is served as a folder is: the file is written after
/// each change, other programs may open it between calls, and their saves are seen.
#[test]
fn a_project_file_is_served_and_left_free_between_calls() {
    for extension in ["colletprt", "colletasm"] {
        let dir = temp(&format!("file-{extension}"));
        let file = dir.join(format!("one.{extension}"));
        let path = file.to_str().expect("utf-8 path");
        let mut client = Client::start(&[
            "--project",
            path,
            "--kernel",
            "mock",
            "--create",
            "--allow-edits",
        ]);
        client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "file-test", "version": "1"}}),
        );
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        let parts = |file: &std::path::Path| {
            let session = Session::open(file).expect("free between calls");
            let count = session.bus().committed().project.parts().count();
            session.close().expect("closes");
            count
        };

        let made = client.call("part_create", json!({"name": "A"}));
        assert_eq!(made["isError"], false, "{made}");
        // The server keeps its history from one call to the next.
        for (tool, arguments) in [
            ("part_create", json!({"name": "Extra"})),
            ("undo", json!({})),
            ("redo", json!({})),
            ("undo", json!({})),
        ] {
            let done = client.call(tool, arguments);
            assert_eq!(done["isError"], false, "{tool}: {done}");
        }
        assert_eq!(parts(&file), 1);

        // While another program holds it, nothing runs.
        let mut held = Session::open(&file).expect("opens");
        let refused = client.call("part_create", json!({"name": "B"}));
        assert_eq!(refused["structuredContent"]["code"], "busy", "{refused}");
        held.run(Actor::User, "part.create", json!({"name": "Theirs"}))
            .expect("runs");
        held.save().expect("saves");
        held.close().expect("closes");
        // Its save is kept by the next change.
        let made = client.call("part_create", json!({"name": "B"}));
        assert_eq!(made["isError"], false, "{made}");
        assert_eq!(parts(&file), 3);

        // Unsaved work of a session that stopped: nothing is changed over it.
        let mut crashed = Session::open(&file).expect("opens");
        crashed
            .run(Actor::User, "part.create", json!({"name": "Unsaved"}))
            .expect("runs");
        drop(crashed);
        let refused = client.call("part_create", json!({"name": "C"}));
        assert_eq!(
            refused["structuredContent"]["code"], "unsaved_work",
            "{refused}"
        );
        let read = client.call("model_tree", json!({}));
        assert_eq!(read["isError"], false, "{read}");
        assert!(client.finish().success());
        let mut session = Session::open(&file).expect("opens");
        assert!(session.recoverable().is_some(), "the work is still there");
        assert_eq!(session.bus().committed().project.parts().count(), 3);
        session.recover().expect("recovers");
        assert_eq!(session.bus().committed().project.parts().count(), 4);
        session.discard().expect("discards");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn without_allow_edits_a_project_with_no_window_is_only_read() {
    let folder = temp("read-only");
    let path = folder.to_str().expect("utf-8 path");
    assert!(started(&folder, "first").finish().success());
    let mut client = Client::start(&["--project", path, "--kernel", "mock"]);
    client.request(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "t", "version": "1"}}),
    );
    client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let tree = client.call("model_tree", json!({}));
    assert_eq!(tree["isError"], false, "{tree}");
    let part = client.call("part_create", json!({"name": "Block"}));
    assert_eq!(part["structuredContent"]["code"], "read_only", "{part}");
    assert!(client.finish().success());
    let _ = std::fs::remove_dir_all(&folder);
}
