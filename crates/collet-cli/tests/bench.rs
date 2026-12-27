//! The agent benchmark (`bench/agent`): the task files, the recorded replays and the stored
//! score. The replays need OpenCASCADE for their geometry: a build without it skips them
//! with a note, unless `COLLET_REQUIRE_KERNELS` names `occt`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use collet_agent::provider::Scripted;
use collet_app_core::KernelChoice;
use collet_cli::bench::{self, FULL, Replay, SCORE_FILE, Task};
use serde_json::Value;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tasks() -> Vec<Task> {
    bench::load(&root().join("bench/agent")).expect("the task files load")
}

fn have_occt() -> bool {
    if KernelChoice::Occt.available() {
        return true;
    }
    let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
    assert!(
        !required.split(',').any(|k| k.trim() == "occt"),
        "COLLET_REQUIRE_KERNELS names `occt`, but this build does not have it"
    );
    eprintln!("skipped: this build has no `occt` kernel (see docs/building.md)");
    false
}

fn task(id: &str) -> Task {
    tasks()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no task `{id}`"))
}

#[test]
fn there_are_seventy_tasks_each_with_a_prompt_and_a_replay() {
    let tasks = tasks();
    assert_eq!(tasks.len(), 70);
    let mut ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    ids.dedup();
    assert_eq!(ids.len(), 70, "ids are unique");
    for task in &tasks {
        assert!(task.prompt.contains("named parameters"), "{}", task.id);
    }
}

/// The loop and the replay on the test kernel, which every build has: every call of the
/// replay is made and none fails.
#[test]
fn a_replay_runs_through_the_tools() {
    let task = task("block");
    let mut replay = Replay::of(&task);
    let score = bench::run_task(&task, &mut replay, KernelChoice::Mock);
    assert_eq!((score.calls, score.failed), (8, 0), "{score:?}");
}

#[test]
fn a_model_that_makes_nothing_scores_nothing() {
    let task = task("block");
    let mut silent = Scripted::new(vec![]);
    let score = bench::run_task(&task, &mut silent, KernelChoice::default());
    assert_eq!(score.points, 0, "{score:?}");
}

#[test]
fn the_replays_score_at_least_what_is_stored() {
    if !have_occt() {
        return;
    }
    let tasks = tasks();
    let scores = bench::run(&tasks, None, KernelChoice::Occt, |task| {
        Ok(Box::new(Replay::of(task)))
    });
    let stored = std::fs::read_to_string(root().join(SCORE_FILE)).expect("the stored score");
    let now = serde_json::to_string(&bench::stored(&scores)).expect("json");
    let falls = bench::falls(&stored, &now).expect("both read");
    assert!(
        falls.is_empty(),
        "the replays score lower than {SCORE_FILE}:\n  {}\n{:#}",
        falls.join("\n  "),
        bench::report(&scores)
    );
    assert!(scores.len() == tasks.len());
}

/// Replaces the names of parameters by their numbers inside a tool call's arguments.
fn hard_code(value: &mut Value) {
    match value {
        Value::String(text) => match text.as_str() {
            "length" => *text = "40 mm".into(),
            "width" => *text = "20 mm".into(),
            "height" => *text = "10 mm".into(),
            _ => {}
        },
        Value::Array(items) => items.iter_mut().for_each(hard_code),
        Value::Object(map) => map.values_mut().for_each(hard_code),
        _ => {}
    }
}

/// What the score is for: the same shape with its numbers typed in keeps the shape points but
/// loses the editability points, because changing the named parameter then does nothing.
#[test]
fn hard_coded_numbers_lose_the_editability_points() {
    if !have_occt() {
        return;
    }
    let mut json: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("bench/agent/block.json")).expect("file"),
    )
    .expect("json");
    for step in json["replay"].as_array_mut().expect("steps") {
        for call in step["calls"].as_array_mut().expect("calls") {
            if call["tool"] == "feature_create" {
                hard_code(&mut call["args"]);
            }
        }
    }
    let task = Task::parse("block-hard", &json).expect("parses");
    let score = bench::run_task(&task, &mut Replay::of(&task), KernelChoice::Occt);
    assert_eq!(score.points, FULL - 300, "{score:?}");
    assert!(
        score.notes.iter().any(|n| n.contains("after `height`")),
        "{score:?}"
    );
}

/// A design spec scores the requirements too: a designer that builds the right shape but never
/// records the requirements loses 200 points.
#[test]
fn a_designer_that_skips_the_requirements_loses_points() {
    if !have_occt() {
        return;
    }
    let mut json: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("bench/agent/design-light-plate.json")).expect("file"),
    )
    .expect("json");
    for step in json["replay"].as_array_mut().expect("steps") {
        step["calls"]
            .as_array_mut()
            .expect("calls")
            .retain(|call| call["tool"] != "requirement_add");
    }
    // A step with no calls would end the replay.
    json["replay"]
        .as_array_mut()
        .expect("steps")
        .retain(|step| !step["calls"].as_array().expect("calls").is_empty());
    let task = Task::parse("design-skipped", &json).expect("parses");
    let score = bench::run_task(&task, &mut Replay::of(&task), KernelChoice::Occt);
    assert_eq!(score.points, FULL - 200, "{score:?}");
    assert!(
        score
            .notes
            .iter()
            .any(|n| n.contains("requirements recorded")),
        "{score:?}"
    );
}

/// Project parameters (no `part` on `parameter_set`) count as named parameters: a person
/// edits them the same way. A live designer run lost 500 points to this before.
#[test]
fn project_parameters_count_as_named_parameters() {
    if !have_occt() {
        return;
    }
    let mut json: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("bench/agent/block.json")).expect("file"),
    )
    .expect("json");
    for step in json["replay"].as_array_mut().expect("steps") {
        for call in step["calls"].as_array_mut().expect("calls") {
            if call["tool"] == "parameter_set" {
                call["args"].as_object_mut().expect("args").remove("part");
            }
        }
    }
    let task = Task::parse("block-project", &json).expect("parses");
    let score = bench::run_task(&task, &mut Replay::of(&task), KernelChoice::Occt);
    assert_eq!(score.points, FULL, "{score:?}");
}

/// A STEP task needs the rebuild to be the import: a plate with its holes in the wrong places
/// has the right volume but loses the volume points.
#[test]
fn a_step_rebuild_in_the_wrong_place_loses_the_volume_points() {
    if !have_occt() {
        return;
    }
    let mut bench = tasks();
    bench.retain(|t| t.id == "step-two-hole-plate");
    let right = bench::run_task(&bench[0], &mut Replay::of(&bench[0]), KernelChoice::Occt);
    assert_eq!(right.points, FULL, "{right:?}");

    let file = root().join("bench/agent/step-two-hole-plate.json");
    let text = std::fs::read_to_string(&file).expect("file");
    let json: Value = serde_json::from_str(&text.replace("width / 2", "width / 3")).expect("json");
    // The same folder as the stored task, so that the STEP file is found.
    let moved = bench[0].with_replay_of(&Task::parse("moved", &json).expect("parses"));
    let score = bench::run_task(&moved, &mut Replay::of(&moved), KernelChoice::Occt);
    assert_eq!(score.points, FULL - 300, "{score:?}");
    assert!(
        score.notes.iter().any(|n| n.starts_with("not the import")),
        "{score:?}"
    );
}

/// A stand-in for Ollama that answers one chat request with words and no tool call, and hands
/// back the request.
fn fake_ollama() -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let host = format!("http://{}", listener.local_addr().expect("address"));
    listener.set_nonblocking(true).expect("polls");
    let thread = std::thread::spawn(move || {
        // Never wait for ever: a request that does not come fails the test with a reason.
        let patience = std::time::Duration::from_secs(120);
        let asked = std::time::Instant::now();
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        asked.elapsed() < patience,
                        "no request reached the stand-in"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(e) => panic!("cannot accept: {e}"),
            }
        };
        // On Windows an accepted socket is as non-blocking as its listener.
        socket.set_nonblocking(false).expect("blocks");
        socket.set_read_timeout(Some(patience)).expect("times out");
        socket.set_write_timeout(Some(patience)).expect("times out");
        let mut reader = BufReader::new(socket.try_clone().expect("clones"));
        let mut first = String::new();
        reader.read_line(&mut first).expect("reads");
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("reads");
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().expect("a length");
            }
        }
        let mut sent = vec![0; length];
        reader.read_exact(&mut sent).expect("reads");
        let body = r#"{"message": {"content": "no"}, "done": true}"#;
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        socket.write_all(head.as_bytes()).expect("writes");
        socket.write_all(body.as_bytes()).expect("writes");
        format!("{first}{}", String::from_utf8_lossy(&sent))
    });
    (host, thread)
}

#[test]
fn a_live_run_asks_the_local_model_at_the_host_given() {
    let (host, asked) = fake_ollama();
    let folder = root().join("bench/agent");
    let folder = folder.to_str().expect("a path");
    let args = [
        "bench",
        folder,
        "--live",
        "--only",
        "chamfered-cube",
        "--host",
        &host,
        "--model",
        "local:1b",
        "--kernel",
        "mock",
    ];
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let outcome = collet_cli::run(&args);
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let request = asked.join().expect("served");
    assert!(request.starts_with("POST /api/chat"), "{request}");
    assert!(request.contains("\"local:1b\""), "{request}");
}

#[test]
fn the_model_flags_are_checked() {
    let run = |more: &[&str]| {
        let folder = root().join("bench/agent");
        let mut args = vec!["bench".to_owned(), folder.display().to_string()];
        args.extend(more.iter().map(|a| (*a).to_owned()));
        collet_cli::run(&args)
    };
    assert_eq!(run(&["--host", "x"]).code, 2);
    assert_eq!(run(&["--live", "--provider", "other"]).code, 2);
    assert_eq!(
        run(&["--live", "--provider", "claude", "--host", "x"]).code,
        2
    );
}

/// An engineer task (16-3): the reference first builds a block that is too heavy and says it
/// is done, is sent back by the checks, and makes it lighter.
#[test]
fn a_design_task_is_sent_back_until_its_requirement_passes() {
    if !have_occt() {
        return;
    }
    let mut json: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("bench/agent/block.json")).expect("reads"),
    )
    .expect("JSON");
    json["requirements"] = serde_json::json!(1);
    // Built as the block task builds it, with a volume limit the 10 mm height misses.
    json["expect"]["volume"] = serde_json::json!(6400);
    json["parameters"][2]["value"] = serde_json::json!(8);
    let steps = json["replay"].as_array_mut().expect("steps");
    steps.push(
        serde_json::json!({"say": "Now the requirement.", "calls": [{"tool": "requirement_add",
        "args": {"part": "$part.id", "name": "Small", "kind": "volume_below", "limit": 7000}}]}),
    );
    steps.push(serde_json::json!({"say": "Done.", "calls": []}));
    steps.push(
        serde_json::json!({"say": "Lower it.", "calls": [{"tool": "parameter_set",
        "args": {"part": "$part.id", "name": "height", "expr": "8 mm"}}]}),
    );
    let task = Task::parse("engineer", &json).expect("parses");
    let mut replay = Replay::of(&task);
    let score = bench::run_task(&task, &mut replay, KernelChoice::Occt);
    assert_eq!(score.points, FULL, "{score:?}");
}

#[test]
fn a_local_model_is_told_not_to_think_unless_asked() {
    let (host, asked) = fake_ollama();
    let folder = root().join("bench/agent").display().to_string();
    let report = std::env::temp_dir().join(format!("collet-report-{}.json", std::process::id()));
    let kept = report.display().to_string();
    let args = [
        "bench",
        &folder,
        "--live",
        "--only",
        "chamfered-cube",
        "--host",
        &host,
        "--time-limit",
        "60",
        "--report",
        &kept,
        "--kernel",
        "mock",
    ];
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let outcome = collet_cli::run(&args);
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let request = asked.join().expect("served");
    assert!(request.contains("\"think\":false"), "{request}");
    // `cube` in the name of another task is not asked for, and the report is on disk.
    let saved = std::fs::read_to_string(&report).expect("written");
    assert!(saved.contains("chamfered-cube"), "{saved}");
    let _ = std::fs::remove_file(&report);
}

/// A model that never answers is given up at the time limit, and what exists is scored.
#[test]
fn a_task_ends_at_its_time_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
    let host = format!("http://{}", listener.local_addr().expect("address"));
    let factory = collet_agent::ollama::OllamaFactory::new(
        std::sync::Arc::new(collet_agent::keys::MemoryKeys::default()),
        &host,
        "silent",
    );
    let mut lines = Vec::new();
    let watch = bench::Watch {
        limit: Some(std::time::Duration::from_secs(1)),
        log: &mut |line| lines.push(line.to_owned()),
        partial: &mut |_| {},
    };
    let mut provider = collet_agent::provider::ProviderFactory::make(&factory).expect("makes");
    let score = bench::watch_task(&task("block"), provider.as_mut(), KernelChoice::Mock, watch);
    assert!(
        score.notes.iter().any(|n| n.contains("time limit")),
        "{score:?}"
    );
    assert!(lines.iter().any(|l| l.contains("asking")), "{lines:?}");
    drop(listener);
}

#[test]
fn a_failed_call_is_logged_with_its_error() {
    let mut json: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("bench/agent/block.json")).expect("reads"),
    )
    .expect("JSON");
    json["replay"] = serde_json::json!([{"calls": [{"tool": "no_such_tool", "args": {}}]}]);
    let task = Task::parse("broken", &json).expect("parses");
    let mut lines = Vec::new();
    let watch = bench::Watch {
        limit: None,
        log: &mut |line| lines.push(line.to_owned()),
        partial: &mut |_| {},
    };
    let score = bench::watch_task(&task, &mut Replay::of(&task), KernelChoice::Mock, watch);
    assert_eq!(score.failures.len(), 1, "{score:?}");
    assert!(
        lines.iter().any(|l| l.contains("no_such_tool FAILED")),
        "{lines:?}"
    );
}

/// A direct-edit task is about the tool: the same shape without it loses points.
#[test]
fn a_direct_edit_task_needs_its_feature() {
    if !have_occt() {
        return;
    }
    let mut json: Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("bench/agent/block.json")).expect("file"),
    )
    .expect("json");
    json["uses"] = serde_json::json!(["builtin/move_face"]);
    let task = Task::parse("block-uses", &json).expect("parses");
    let score = bench::run_task(&task, &mut Replay::of(&task), KernelChoice::Occt);
    assert_eq!(score.points, FULL - 300, "{score:?}");
}

#[test]
fn only_a_task_with_that_name_runs() {
    let tasks = bench::load(&root().join("bench/agent")).expect("loads");
    let ids = |only| -> Vec<String> {
        bench::select(&tasks, Some(only))
            .iter()
            .map(|t| t.id.clone())
            .collect()
    };
    assert_eq!(ids("cube"), ["cube"]);
    assert!(ids("chamfered").len() > 1);
}

#[test]
fn a_drawing_task_counts_each_size_that_is_dimensioned_once() {
    if !have_occt() {
        return;
    }
    let task = task("drawing-two-hole-plate");
    let whole = bench::run_task(&task, &mut Replay::of(&task), KernelChoice::Occt);
    assert_eq!(whole.points, FULL, "{whole:?}");
}
