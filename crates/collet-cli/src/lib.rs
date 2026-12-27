//! The command-line runner.
//!
//! ```text
//! collet-cli new <folder> [--name <name>]          create an empty project
//! collet-cli commands                              list every command with its schemas
//! collet-cli tools                                 list the agent and MCP tools with their schemas
//! collet-cli tree --project <folder>               print the model tree
//! collet-cli run <script.json> --project <folder> [--dry-run]
//! collet-cli rebuild --project <folder> [--kernel occt|solidcore|mock]   build the geometry and report
//! collet-cli export --project <folder> --out <file.stl|file.3mf|file.glb> [--format stl|stl-ascii|3mf|glb] [--part <id>] [--tolerance <mm>] [--kernel ...]
//! collet-cli corpus <folder> [--kernel ...] [--renumber <seed>] [--record]   run naming cases
//! collet-cli bench [<folder>] [--only <text>] [--kernel ...] [--record]   score the recorded replays
//! collet-cli bench [<folder>] --live [--provider ollama|claude] [--host <url>] [--model <id>]
//!                  [--think on|off] [--tools short|full] [--time-limit <seconds>]
//!                  [--only <text>]                score a live model (claude costs money)
//! ```
//!
//! `run` applies a script (see [`script`]) and saves. It is all or nothing: if any step fails,
//! nothing is written. Output is JSON on standard output; the exit code is 0 for success, 1 if
//! a step failed, 2 for a usage or file error. `run` without `--dry-run`, and `rebuild`, open
//! the project as its only writer ([`Session::open_exclusive`]) and refuse it, writing nothing,
//! when another program already has it open. `rebuild` prints its report and returns 1 if any
//! feature is in error. `corpus` (see [`corpus`]) returns 1 if a case does not give what was
//! recorded.

pub mod bench;
pub mod corpus;
mod packages;
pub mod script;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use collet_agent::claude::{self, ClaudeFactory};
use collet_agent::keys::Keychain;
use collet_agent::ollama::{self, OllamaFactory};
use collet_agent::provider::ProviderFactory;
use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

/// The usage text.
pub const USAGE: &str = "usage:
  collet-cli new <folder> [--name <name>]
  collet-cli commands
  collet-cli tools
  collet-cli tree --project <folder>
  collet-cli run <script.json> --project <folder> [--dry-run]
  collet-cli rebuild --project <folder> [--kernel occt|solidcore|mock]
  collet-cli export --project <folder> --out <file.stl|file.3mf|file.glb> [--format stl|stl-ascii|3mf|glb]
                    [--part <id>] [--tolerance <mm>] [--kernel occt|solidcore|mock]
  collet-cli packages list|install <name>|update <name>|remove <name>|allow <name> [--yes]
                    --project <folder> [--registry <folder or https url>] [--version <x.y.z>]
  collet-cli packages list|install <name>|update <name>|remove <name> --plugin
  collet-cli packages available [--registry <folder or https url>]
  collet-cli packages index <registry folder>
  collet-cli scripts list|allow <file> [--yes] [--later-edits] --project <folder>
  collet-cli corpus <folder> [--kernel occt|solidcore|mock] [--renumber <seed>] [--record]
  collet-cli bench [<folder>] [--only <text>] [--kernel occt|solidcore|mock] [--record]
  collet-cli bench [<folder>] --live [--provider ollama|claude] [--host <url>] [--model <id>]
                    [--think on|off] [--tools short|full] [--time-limit <seconds>]
                    [--only <text>] [--kernel ...] [--report <file>]";

/// What the program prints and returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Exit code: 0 success, 1 a step failed, 2 usage or file error.
    pub code: u8,
    /// Standard output (JSON).
    pub stdout: String,
    /// Standard error.
    pub stderr: String,
}

fn ok(value: &Value) -> Outcome {
    Outcome {
        code: 0,
        stdout: pretty(value),
        stderr: String::new(),
    }
}

fn fail(message: impl std::fmt::Display) -> Outcome {
    Outcome {
        code: 2,
        stdout: String::new(),
        stderr: message.to_string(),
    }
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

/// Splits arguments into positionals and `--flag [value]` options.
struct Args<'a> {
    positional: Vec<&'a str>,
    options: Vec<(&'a str, Option<&'a str>)>,
}

impl<'a> Args<'a> {
    fn parse(args: &'a [String], with_value: &[&str]) -> Self {
        let mut parsed = Args {
            positional: Vec::new(),
            options: Vec::new(),
        };
        let mut iter = args.iter().map(String::as_str);
        while let Some(arg) = iter.next() {
            match arg.strip_prefix("--") {
                Some(name) if with_value.contains(&name) => {
                    parsed.options.push((name, iter.next()))
                }
                Some(name) => parsed.options.push((name, None)),
                None => parsed.positional.push(arg),
            }
        }
        parsed
    }

    fn value(&self, name: &str) -> Option<&'a str> {
        self.options
            .iter()
            .find(|(n, _)| *n == name)
            .and_then(|(_, v)| *v)
    }

    fn flag(&self, name: &str) -> bool {
        self.options.iter().any(|(n, _)| *n == name)
    }

    /// True if only the named options were given.
    fn only(&self, allowed: &[&str]) -> bool {
        self.options.iter().all(|(n, _)| allowed.contains(n))
    }
}

/// The kernel `--kernel` names, or the default one.
fn kernel(args: &Args) -> Result<KernelChoice, Outcome> {
    match args.value("kernel").map(KernelChoice::named) {
        None if args.flag("kernel") => Err(fail(USAGE)),
        None => Ok(KernelChoice::default()),
        Some(Some(kernel)) => Ok(kernel),
        Some(None) => Err(fail("--kernel: expected `occt`, `solidcore` or `mock`")),
    }
}

/// Runs the program with `args` (without the program name).
pub fn run(args: &[String]) -> Outcome {
    let Some((command, rest)) = args.split_first() else {
        return fail(USAGE);
    };
    let args = Args::parse(
        rest,
        &[
            "name",
            "project",
            "kernel",
            "renumber",
            "out",
            "format",
            "part",
            "tolerance",
            "only",
            "model",
            "provider",
            "host",
            "think",
            "tools",
            "time-limit",
            "report",
            "registry",
            "version",
        ],
    );
    match (command.as_str(), args.positional.as_slice()) {
        ("new", [folder]) if args.only(&["name"]) => {
            let folder = Path::new(folder);
            let name = args
                .value("name")
                .map(str::to_owned)
                .or_else(|| {
                    let name = if collet_app_core::is_package(folder) {
                        folder.file_stem()
                    } else {
                        folder.file_name()
                    };
                    name.map(|n| n.to_string_lossy().into_owned())
                })
                .unwrap_or_else(|| "Project".to_owned());
            match Session::create(folder, &name).and_then(Session::close) {
                Ok(()) => ok(&json!({"created": folder.display().to_string(), "name": name})),
                Err(e) => fail(e),
            }
        }
        ("commands", []) if args.only(&[]) => {
            let registry = collet_app_core::registry();
            let list: Vec<Value> = registry
                .commands()
                .map(|c| {
                    json!({
                        "command": c.id,
                        "kind": c.kind,
                        "label": c.label,
                        "description": c.description,
                        "params": c.params,
                        "result": c.result,
                    })
                })
                .collect();
            ok(&Value::Array(list))
        }
        ("tools", []) if args.only(&[]) => {
            let Some(modeler) = collet_app_core::Modeler::new(KernelChoice::Mock) else {
                return fail("the test kernel is missing");
            };
            let layer =
                collet_agent::ToolLayer::from_parts(&collet_app_core::registry(), modeler.kinds());
            let list: Vec<Value> = layer
                .tools()
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "mutating": t.mutating,
                        "description": t.description,
                        "input_schema": t.input_schema,
                    })
                })
                .collect();
            ok(&Value::Array(list))
        }
        ("packages", words) => packages::run(words, &args),
        ("scripts", words) => packages::scripts(words, &args),
        ("tree", []) if args.only(&["project"]) => {
            let Some(project) = args.value("project") else {
                return fail(USAGE);
            };
            let mut session = match Session::open(Path::new(project)) {
                Ok(session) => session,
                Err(e) => return fail(e),
            };
            let tree = session.run(Actor::Cli, "model.tree", Value::Null);
            let recovery = session
                .recoverable()
                .map(|found| format!("unsaved changes written {}", found.age()));
            let cannot: Vec<String> = session
                .warnings()
                .iter()
                .filter(|warning| warning.starts_with("Cannot recover"))
                .cloned()
                .collect();
            let _ = session.discard();
            match tree {
                Ok(mut tree) => {
                    if let Some(object) = tree.as_object_mut() {
                        if let Some(recovery) = recovery {
                            object.insert("recovery".to_owned(), json!(recovery));
                        }
                        if !cannot.is_empty() {
                            object.insert("recovery_error".to_owned(), json!(cannot));
                        }
                    }
                    ok(&tree)
                }
                Err(e) => fail(e),
            }
        }
        ("corpus", [folder]) if args.only(&["kernel", "renumber", "record"]) => {
            let kernel = match kernel(&args) {
                Ok(kernel) => kernel,
                Err(outcome) => return outcome,
            };
            let renumber = match args.value("renumber").map(str::parse::<u64>) {
                None if args.flag("renumber") => return fail(USAGE),
                None => None,
                Some(Ok(seed)) => Some(seed),
                Some(Err(_)) => return fail("--renumber: expected a whole number"),
            };
            if renumber.is_some() && args.flag("record") {
                return fail("--record records the kernel's own numbering; leave --renumber out");
            }
            let options = corpus::Options { kernel, renumber };
            match corpus::check(Path::new(folder), options, args.flag("record")) {
                Ok((agrees, report)) => Outcome {
                    code: u8::from(!agrees),
                    stdout: pretty(&report),
                    stderr: String::new(),
                },
                Err(e) => fail(e),
            }
        }
        ("bench", folder)
            if folder.len() <= 1
                && args.only(&[
                    "only",
                    "model",
                    "kernel",
                    "record",
                    "live",
                    "provider",
                    "host",
                    "think",
                    "tools",
                    "time-limit",
                    "report",
                ]) =>
        {
            let kernel = match kernel(&args) {
                Ok(kernel) => kernel,
                Err(outcome) => return outcome,
            };
            bench_command(
                Path::new(folder.first().copied().unwrap_or("bench/agent")),
                &args,
                kernel,
            )
        }
        ("rebuild", []) if args.only(&["project", "kernel"]) => {
            let Some(project) = args.value("project") else {
                return fail(USAGE);
            };
            let kernel = match kernel(&args) {
                Ok(kernel) => kernel,
                Err(outcome) => return outcome,
            };
            let mut session = match Session::open_exclusive(Path::new(project)) {
                Ok(session) => session,
                Err(e) => return fail(e),
            };
            if let Err(e) = session.use_kernel(kernel) {
                let _ = session.discard();
                return fail(e);
            }
            let report = session.rebuild();
            let _ = session.discard();
            let clean = report.get("clean") == Some(&Value::Bool(true));
            Outcome {
                code: u8::from(!clean),
                stdout: pretty(&report),
                stderr: String::new(),
            }
        }
        ("export", [])
            if args.only(&["project", "kernel", "out", "format", "part", "tolerance"]) =>
        {
            let (Some(project), Some(out)) = (args.value("project"), args.value("out")) else {
                return fail(USAGE);
            };
            let kernel = match kernel(&args) {
                Ok(kernel) => kernel,
                Err(outcome) => return outcome,
            };
            let mut params = json!({"path": out});
            if let Some(format) = args.value("format") {
                params["format"] = json!(format);
            }
            if let Some(part) = args.value("part") {
                params["part"] = json!(part);
            }
            if let Some(tolerance) = args.value("tolerance") {
                let Ok(tolerance) = tolerance.parse::<f64>() else {
                    return fail("--tolerance: expected a number of millimetres");
                };
                params["tolerance"] = json!(tolerance);
            }
            let mut session = match Session::open(Path::new(project)) {
                Ok(session) => session,
                Err(e) => return fail(e),
            };
            if let Err(e) = session.use_kernel(kernel) {
                let _ = session.discard();
                return fail(e);
            }
            // A relative --out is relative to where the program runs, as for any program.
            if std::path::Path::new(out).is_relative() {
                match std::env::current_dir() {
                    Ok(dir) => params["path"] = json!(dir.join(out).display().to_string()),
                    Err(e) => return fail(e),
                }
            }
            let result = session.run(Actor::Cli, collet_app_core::export::COMMAND, params);
            let _ = session.discard();
            match result {
                Ok(result) => ok(&result),
                Err(e) => Outcome {
                    code: 1,
                    stdout: String::new(),
                    stderr: e.to_string(),
                },
            }
        }
        ("run", [file]) if args.only(&["project", "dry-run"]) => {
            let Some(project) = args.value("project") else {
                return fail(USAGE);
            };
            run_script(Path::new(file), Path::new(project), args.flag("dry-run"))
        }
        _ => fail(USAGE),
    }
}

/// Writes the report so far to `file`, if one was asked for. A failure only warns: the run
/// goes on and prints the report at its end.
fn save_report(file: Option<&Path>, scores: &[bench::Score]) {
    if let Some(file) = file
        && let Err(e) = std::fs::write(file, pretty(&bench::report(scores)) + "\n")
    {
        eprintln!("{}: {e}", file.display());
    }
}

/// `bench`: the replays, or a live model with `--live`.
fn bench_command(folder: &Path, args: &Args, kernel: KernelChoice) -> Outcome {
    let tasks = match bench::load(folder) {
        Ok(tasks) if !tasks.is_empty() => tasks,
        Ok(_) => return fail(format!("{}: no tasks", folder.display())),
        Err(e) => return fail(e),
    };
    if !kernel.available() {
        return fail(format!(
            "the `{}` kernel is not in this build (docs/building.md)",
            kernel.name()
        ));
    }
    let only = args.value("only");
    let live = args.flag("live");
    if live && args.flag("record") {
        return fail("--record stores the replays' score; leave --live out");
    }
    if !live
        && [
            "model",
            "provider",
            "host",
            "think",
            "tools",
            "time-limit",
            "report",
        ]
        .iter()
        .any(|f| args.flag(f))
    {
        return fail(
            "--provider, --host, --model, --think, --tools, --time-limit and --report need --live",
        );
    }
    let scores = if live {
        let factory = match live_factory(args) {
            Ok(factory) => factory,
            Err(outcome) => return outcome,
        };
        // One task at a time, saying each score at once: a local model takes long, and a
        // run that is stopped must not lose what it has measured.
        let limit = match args.value("time-limit").map(str::parse::<u64>) {
            None if args.flag("time-limit") => return fail(USAGE),
            None => None,
            Some(Ok(seconds)) if seconds > 0 => Some(Duration::from_secs(seconds)),
            Some(_) => return fail("--time-limit: expected a whole number of seconds"),
        };
        let file = args.value("report").map(PathBuf::from);
        if args.flag("report") && file.is_none() {
            return fail(USAGE);
        }
        let mut scores: Vec<bench::Score> = Vec::new();
        for task in bench::select(&tasks, only) {
            let one = std::slice::from_ref(task);
            let watch = bench::Watch {
                limit,
                log: &mut |line| eprintln!("{line}"),
                partial: &mut |score| {
                    let mut so_far = scores.clone();
                    so_far.push(score.clone());
                    save_report(file.as_deref(), &so_far);
                },
            };
            let run = bench::run_watched(one, None, kernel, watch, bench::live(factory.as_ref()));
            for score in run {
                eprintln!(
                    "{}: {} of {} ({} messages, {} calls, {} failed)",
                    score.id,
                    score.points,
                    bench::FULL,
                    score.messages,
                    score.calls,
                    score.failed
                );
                scores.push(score);
                save_report(file.as_deref(), &scores);
            }
        }
        scores
    } else {
        bench::run(&tasks, only, kernel, |task| {
            Ok(Box::new(bench::Replay::of(task)))
        })
    };
    if args.flag("record") {
        if only.is_some() {
            return fail("--record scores every task; leave --only out");
        }
        let file = folder.join("score.json");
        if let Err(e) = std::fs::write(&file, pretty(&bench::stored(&scores)) + "\n") {
            return fail(format!("{}: {e}", file.display()));
        }
    }
    let report = bench::report(&scores);
    Outcome {
        code: 0,
        stdout: pretty(&report),
        stderr: String::new(),
    }
}

/// The model a `bench --live` run asks. A local one unless `--provider claude` says otherwise,
/// so that nothing costs money by accident.
fn live_factory(args: &Args) -> Result<Box<dyn ProviderFactory>, Outcome> {
    for name in ["model", "provider", "host", "think", "tools"] {
        if args.flag(name) && args.value(name).is_none() {
            return Err(fail(USAGE));
        }
    }
    let thinking = match args.value("think") {
        None | Some("off") => false,
        Some("on") => true,
        Some(_) => return Err(fail("--think: expected `on` or `off`")),
    };
    let short = match args.value("tools") {
        None | Some("short") => true,
        Some("full") => false,
        Some(_) => return Err(fail("--tools: expected `short` or `full`")),
    };
    let claude = args.value("provider") == Some("claude");
    if claude && (args.flag("think") || args.flag("tools")) {
        return Err(fail("--think and --tools are for --provider ollama"));
    }
    let factory: Box<dyn ProviderFactory> = match args.value("provider").unwrap_or("ollama") {
        "ollama" => Box::new(
            OllamaFactory::new(
                Arc::new(Keychain::ollama()),
                args.value("host").unwrap_or(ollama::DEFAULT_HOST),
                args.value("model").unwrap_or(ollama::DEFAULT_MODEL),
            )
            .with_thinking(thinking)
            .with_short_tools(short),
        ),
        "claude" if args.flag("host") => return Err(fail("--host is for --provider ollama")),
        "claude" => Box::new(ClaudeFactory::new(
            Arc::new(Keychain::default()),
            args.value("model").unwrap_or(claude::DEFAULT_MODEL),
        )),
        _ => return Err(fail("--provider: expected `ollama` or `claude`")),
    };
    factory.ready().map_err(fail)?;
    Ok(factory)
}

fn run_script(file: &Path, project: &Path, dry_run: bool) -> Outcome {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) => return fail(format!("{}: {e}", file.display())),
    };
    let steps: Value = match serde_json::from_str(&text) {
        Ok(steps) => steps,
        Err(e) => return fail(format!("{}: {e}", file.display())),
    };
    // `--dry-run` only reads. A real run writes, so it takes the folder's lock, the same way
    // the window does, and leaves the project untouched when that lock is already held.
    let mut session = match if dry_run {
        Session::open(project)
    } else {
        Session::open_exclusive(project)
    } {
        Ok(session) => session,
        Err(e) => return fail(e),
    };
    let report = script::run(&mut session, &steps);
    let mut output = json!({
        "ok": report.ok,
        "steps": report.steps,
        "warnings": session.warnings(),
        "saved": Value::Null,
    });
    if !report.ok || dry_run {
        let _ = session.discard();
        let code = if report.ok { 0 } else { 1 };
        return Outcome {
            code,
            stdout: pretty(&output),
            stderr: String::new(),
        };
    }
    match session.save() {
        Ok(saved) => {
            output["saved"] = json!({"written": saved.written, "removed": saved.removed});
            match session.close() {
                Ok(()) => ok(&output),
                Err(e) => fail(e),
            }
        }
        Err(e) => fail(e),
    }
}
