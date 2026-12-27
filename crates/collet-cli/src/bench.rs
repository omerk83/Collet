//! The agent benchmark (R7-6).
//!
//! `bench/agent/*.json` holds part tasks. Each has a prompt, the answer in closed
//! form (volume, face classes), the named parameters a person would edit and one edit to try.
//! A task is run by giving a [`Provider`] the prompt and the agent's own tools on a fresh
//! project, then scoring what is in the project, out of 1000:
//!
//! | Points | What |
//! |---|---|
//! | 300 | the volume is within 0.01 % of the closed form |
//! | 100 | the face classes are exactly the expected ones |
//! | 100 | one valid body per expected body, and every feature built |
//! | 200 | the named parameters exist (and carry the number the prompt gave) |
//! | 300 | editing a named parameter gives the volume the closed form says |
//!
//! An assembly task (`assembly` in the file, task 19-3) asks for parts put together with
//! mates. Its points:
//!
//! | Points | What |
//! |---|---|
//! | 300 | the assembly's mass is within 0.01 % of the closed form |
//! | 200 | no component overlaps another |
//! | 150 | the expected number of components, mated, and every mate holds |
//! | 100 | every part builds clean |
//! | 100 | the named parameters exist (and carry the number the prompt gave) |
//! | 150 | after editing a named parameter: the closed-form mass, and still no overlap |
//!
//! The overlap and clean points need the expected number of components: an assembly that was
//! never built earns neither.
//!
//! A drawing task (`drawing` in the file) asks for the part and a drawing of it. The part
//! is scored as above and counts 40 %. The drawing, checked with `drawing_check` before the
//! edit, counts the rest:
//!
//! | Points | What |
//! |---|---|
//! | 100 | there is a drawing with a view |
//! | 400 | every size is dimensioned exactly once, in proportion to those that are |
//! | 100 | `drawing_check` says it is complete: nothing lost, doubled or off the sheet |
//!
//! `drawing.sizes` is the fewest sizes the part has when it is built with its named
//! parameters, so that a part with numbers typed into it does not earn the dimension points.
//!
//! A project that does not build clean scores 0 for the shape; a model that makes loose
//! geometry has none to make, because the tools only make features (the core agent rule), so
//! the editability half is where a model that hard-codes numbers loses: the edit then does
//! not move the volume.
//!
//! The recorded replays are the reference solutions in the form of tool calls, played by
//! [`Replay`] through the same loop as a live model, so `cargo test` scores them for free.
//! A live run (`collet-cli bench --live`) calls the API and costs money; it is never started
//! by a test.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use collet_agent::engineer::{Engineer, Verdict};
use collet_agent::provider::{
    Message, Provider, ProviderError, ProviderFactory, Reply, Request, Role, Stop,
};
use collet_agent::{AGENT_INSTRUCTIONS, ToolLayer, ToolResult};
use collet_app_core::{Actor, KernelChoice, Session};
use serde_json::{Value, json};

use crate::script::{Variables, substitute};

/// The most model messages one task may take, as in the window.
pub const MAX_STEPS: usize = 40;

/// Points of one task.
pub const FULL: u32 = 1000;

/// The name of the part a STEP task imports its file into.
pub const REFERENCE: &str = "Reference";

/// Where the stored score is, from the repository root.
pub const SCORE_FILE: &str = "bench/agent/score.json";

/// One tool call of a replay.
#[derive(Debug, Clone)]
pub struct Call {
    tool: String,
    args: Value,
    keep: Option<String>,
}

/// One message of a replay: some words and the calls that follow.
#[derive(Debug, Clone)]
pub struct Step {
    say: String,
    calls: Vec<Call>,
}

/// A named parameter the task expects.
#[derive(Debug, Clone)]
pub struct Named {
    name: String,
    value: Option<f64>,
}

/// What an assembly task expects.
#[derive(Debug, Clone)]
pub struct Assembled {
    /// Mass in grams.
    mass: f64,
    /// Components of the assembly.
    components: usize,
    /// Mass after the edit.
    edited: f64,
}

/// One task of the benchmark.
#[derive(Debug, Clone)]
pub struct Task {
    /// The file's name without `.json`.
    pub id: String,
    /// What the model is asked.
    pub prompt: String,
    volume: f64,
    surfaces: BTreeMap<String, u64>,
    bodies: u64,
    parameters: Vec<Named>,
    edit: (String, String, f64),
    /// How many requirements a designer task expects the agent to record (0: not a design task).
    requirements: usize,
    /// Set for a task that asks for an assembly.
    assembly: Option<Assembled>,
    /// Set for a task that also asks for a drawing: the fewest sizes it has to show.
    drawing: Option<usize>,
    /// Feature types the model must have made, for tasks about a tool (direct edits) whose
    /// result could be modelled without it.
    uses: Vec<String>,
    /// A STEP file (next to the task file) imported as the part [`REFERENCE`] before the
    /// model starts; the model rebuilds it in another part.
    step: Option<String>,
    /// The task file's folder; set by [`load`].
    folder: PathBuf,
    replay: Vec<Step>,
}

fn number(value: &Value, what: &str) -> Result<f64, String> {
    value
        .as_f64()
        .ok_or_else(|| format!("`{what}` must be a number"))
}

fn text<'a>(value: &'a Value, what: &str) -> Result<&'a str, String> {
    value
        .as_str()
        .ok_or_else(|| format!("`{what}` must be a text"))
}

impl Task {
    /// Reads a task file's JSON.
    pub fn parse(id: &str, json: &Value) -> Result<Task, String> {
        let expect = &json["expect"];
        let edit = &json["edit"];
        let assembly = json
            .get("assembly")
            .map(|a| {
                Ok::<_, String>(Assembled {
                    mass: number(&a["mass"], "assembly.mass")?,
                    components: a["components"]
                        .as_u64()
                        .ok_or("`assembly.components` must be a number")?
                        as usize,
                    edited: number(&edit["mass"], "edit.mass")?,
                })
            })
            .transpose()?;
        let none = serde_json::Map::new();
        let surfaces = expect["surfaces"]
            .as_object()
            .or(assembly.as_ref().map(|_| &none))
            .ok_or("`expect.surfaces` must be an object")?
            .iter()
            .map(|(k, v)| {
                Ok((
                    k.clone(),
                    v.as_u64().ok_or("surface counts are whole numbers")?,
                ))
            })
            .collect::<Result<_, &str>>()?;
        let parameters = json["parameters"]
            .as_array()
            .ok_or("`parameters` must be a list")?
            .iter()
            .map(|p| {
                Ok(Named {
                    name: text(&p["name"], "parameters[].name")?.to_owned(),
                    value: p.get("value").and_then(Value::as_f64),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let replay = json["replay"]
            .as_array()
            .ok_or("`replay` must be a list")?
            .iter()
            .map(|step| {
                let calls = step["calls"]
                    .as_array()
                    .ok_or("a replay step needs `calls`")?
                    .iter()
                    .map(|c| {
                        Ok(Call {
                            tool: text(&c["tool"], "tool")?.to_owned(),
                            args: c.get("args").cloned().unwrap_or(Value::Null),
                            keep: c.get("as").and_then(Value::as_str).map(str::to_owned),
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(Step {
                    say: step["say"].as_str().unwrap_or_default().to_owned(),
                    calls,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let task = Task {
            id: id.to_owned(),
            prompt: text(&json["prompt"], "prompt")?.to_owned(),
            volume: match assembly {
                Some(_) => 0.0,
                None => number(&expect["volume"], "expect.volume")?,
            },
            surfaces,
            bodies: expect["bodies"].as_u64().unwrap_or(1),
            parameters,
            edit: (
                text(&edit["name"], "edit.name")?.to_owned(),
                text(&edit["expr"], "edit.expr")?.to_owned(),
                match assembly {
                    Some(_) => 0.0,
                    None => number(&edit["volume"], "edit.volume")?,
                },
            ),
            requirements: json["requirements"].as_u64().unwrap_or(0) as usize,
            uses: json["uses"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| text(v, "uses[]").map(str::to_owned))
                .collect::<Result<_, _>>()?,
            step: json.get("step").and_then(Value::as_str).map(str::to_owned),
            assembly,
            drawing: json
                .get("drawing")
                .map(|d| {
                    d["sizes"]
                        .as_u64()
                        .ok_or("`drawing.sizes` must be a number")
                })
                .transpose()?
                .map(|n| n as usize),
            folder: PathBuf::new(),
            replay,
        };
        if !task.parameters.iter().any(|p| p.name == task.edit.0) {
            return Err(format!(
                "the edited `{}` is not in `parameters`",
                task.edit.0
            ));
        }
        Ok(task)
    }

    /// This task with another's reference solution, for tests of what the score catches.
    pub fn with_replay_of(&self, other: &Task) -> Task {
        Task {
            replay: other.replay.clone(),
            ..self.clone()
        }
    }
}

/// Every task of `folder` (`*.json`, without the score file), in name order.
pub fn load(folder: &Path) -> Result<Vec<Task>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter(|p| p.file_stem().is_some_and(|s| s != "score"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|file| {
            let id = file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let text = std::fs::read_to_string(file).map_err(|e| format!("{id}: {e}"))?;
            let json: Value = serde_json::from_str(&text).map_err(|e| format!("{id}: {e}"))?;
            let mut task = Task::parse(&id, &json).map_err(|e| format!("{id}: {e}"))?;
            folder.clone_into(&mut task.folder);
            Ok(task)
        })
        .collect()
}

/// The reference solution of a task as a provider: it says its words and makes its calls, and
/// keeps what earlier calls gave back for the references (`$part.id`) of later ones.
pub struct Replay {
    steps: VecDeque<Step>,
    waiting: Vec<(String, Option<String>)>,
    variables: Variables,
    sent: usize,
}

impl Replay {
    /// A provider that plays the replay of `task`.
    pub fn of(task: &Task) -> Replay {
        Replay {
            steps: task.replay.clone().into(),
            waiting: Vec::new(),
            variables: Variables::new(),
            sent: 0,
        }
    }

    fn learn(&mut self, request: &Request<'_>) {
        let Some(last) = request.messages.last() else {
            return;
        };
        for block in &last.content {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            let Some((_, Some(name))) = self.waiting.iter().find(|(w, _)| w == id) else {
                continue;
            };
            let body = match &block["content"] {
                Value::String(s) => s.clone(),
                Value::Array(blocks) => blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str())
                    .collect::<String>(),
                _ => String::new(),
            };
            if let Ok(value) = serde_json::from_str::<Value>(&body) {
                let kept = value.get("result").cloned().unwrap_or(value);
                self.variables.insert(name.clone(), kept);
            }
        }
        self.waiting.clear();
    }
}

impl Provider for Replay {
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        self.learn(request);
        let Some(step) = self.steps.pop_front() else {
            return Ok(Reply::say("Done."));
        };
        let mut calls = Vec::new();
        for call in &step.calls {
            self.sent += 1;
            let id = format!("toolu_replay_{}", self.sent);
            let args = substitute(&call.args, &self.variables)
                .map_err(|e| ProviderError::Stream(format!("the replay: {e}")))?;
            self.waiting.push((id.clone(), call.keep.clone()));
            calls.push((id, call.tool.clone(), args));
        }
        if !step.say.is_empty() {
            on_text(&step.say);
        }
        let borrowed: Vec<(&str, &str, Value)> = calls
            .iter()
            .map(|(i, t, a)| (i.as_str(), t.as_str(), a.clone()))
            .collect();
        Ok(Reply::call(&step.say, &borrowed))
    }
}

/// How a task went.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    /// The task.
    pub id: String,
    /// Points out of [`FULL`].
    pub points: u32,
    /// What lost points, and other things worth knowing.
    pub notes: Vec<String>,
    /// Messages the model sent.
    pub messages: usize,
    /// Tool calls it made.
    pub calls: usize,
    /// Of those, the ones that failed.
    pub failed: usize,
    /// Each failed call: the tool, its arguments and what it answered.
    pub failures: Vec<Value>,
}

/// How a run is watched and bounded.
pub struct Watch<'a> {
    /// The most time one task may take; what exists by then is scored.
    pub limit: Option<Duration>,
    /// Gets a line per message of the model and per tool call.
    pub log: &'a mut dyn FnMut(&str),
    /// Gets the score so far after each failed call, so that a run that is stopped keeps it.
    pub partial: &'a mut dyn FnMut(&Score),
}

fn unique_folder(id: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    std::env::temp_dir().join(format!("collet-bench-{id}-{}-{nanos}", std::process::id()))
}

fn result_block(id: &str, result: &ToolResult) -> Value {
    json!({
        "type": "tool_result",
        "tool_use_id": id,
        "content": result.value.to_string(),
        "is_error": result.is_error,
    })
}

/// One line of at most 300 characters.
fn shorten(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(300) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// What the model made, read back from the project.
struct Made {
    clean: bool,
    volume: f64,
    bodies: u64,
    valid: bool,
    surfaces: BTreeMap<String, u64>,
}

/// The parts of a rebuild report without the import a STEP task starts with.
fn own_parts<'a>(report: &'a Value, reference: Option<&'a str>) -> impl Iterator<Item = &'a Value> {
    report["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |p| reference.is_none() || p["id"].as_str() != reference)
}

fn made(report: &Value, reference: Option<&str>) -> Made {
    let mut out = Made {
        clean: report["clean"] == true,
        volume: 0.0,
        bodies: 0,
        valid: true,
        surfaces: BTreeMap::new(),
    };
    for body in
        own_parts(report, reference).flat_map(|p| p["bodies"].as_array().into_iter().flatten())
    {
        out.bodies += 1;
        out.volume += body["volume"].as_f64().unwrap_or(0.0);
        out.valid &= body["valid"] != false;
        for (class, n) in body["surfaces"].as_object().into_iter().flatten() {
            *out.surfaces.entry(class.clone()).or_insert(0) += n.as_u64().unwrap_or(0);
        }
    }
    out
}

fn close(value: f64, want: f64) -> bool {
    (value - want).abs() <= want.abs() * 1e-4
}

/// Runs `task` with `provider` on a fresh project and scores what is left.
pub fn run_task(task: &Task, provider: &mut dyn Provider, kernel: KernelChoice) -> Score {
    let watch = Watch {
        limit: None,
        log: &mut |_| {},
        partial: &mut |_| {},
    };
    watch_task(task, provider, kernel, watch)
}

/// [`run_task`], with a time limit and a log.
pub fn watch_task(
    task: &Task,
    provider: &mut dyn Provider,
    kernel: KernelChoice,
    mut watch: Watch<'_>,
) -> Score {
    let folder = unique_folder(&task.id);
    let mut score = Score {
        id: task.id.clone(),
        points: 0,
        notes: Vec::new(),
        messages: 0,
        calls: 0,
        failed: 0,
        failures: Vec::new(),
    };
    match Session::create(&folder, "Bench").and_then(|mut s| s.use_kernel(kernel).map(|()| s)) {
        Ok(mut session) => {
            match import_reference(task, &mut session) {
                Ok(reference) => attempt(
                    task,
                    provider,
                    &mut session,
                    reference.as_deref(),
                    &mut score,
                    &mut watch,
                ),
                Err(e) => score.notes.push(format!("the STEP file: {e}")),
            }
            let _ = session.discard();
        }
        Err(e) => score.notes.push(format!("no project: {e}")),
    }
    // Cleaning up never fails a run.
    let _ = std::fs::remove_dir_all(&folder);
    score
}

/// Makes the part [`REFERENCE`] from the task's STEP file and gives its id; `None` for a
/// task without one.
fn import_reference(task: &Task, session: &mut Session) -> Result<Option<String>, String> {
    let Some(file) = &task.step else {
        return Ok(None);
    };
    let path = std::path::absolute(task.folder.join(file)).map_err(|e| e.to_string())?;
    let part = session
        .run(Actor::User, "part.create", json!({"name": REFERENCE}))
        .map_err(|e| e.to_string())?["id"]
        .clone();
    session
        .run(
            Actor::User,
            "part.import_step",
            json!({"part": part, "path": path}),
        )
        .map_err(|e| e.to_string())?;
    Ok(part.as_str().map(str::to_owned))
}

fn attempt(
    task: &Task,
    provider: &mut dyn Provider,
    session: &mut Session,
    reference: Option<&str>,
    score: &mut Score,
    watch: &mut Watch<'_>,
) {
    let layer = ToolLayer::new(session);
    let tools = layer.agent_tools();
    let system = if task.requirements > 0 {
        collet_agent::designer_instructions()
    } else {
        AGENT_INSTRUCTIONS.to_owned()
    };
    let mut history = vec![Message::user(&task.prompt)];
    // A design task is checked and sent back, as an unattended run in the window is.
    let mut engineer = (task.requirements > 0 || task.assembly.is_some())
        .then(|| Engineer::new(&session.working_snapshot().project));
    let began = Instant::now();
    let deadline = watch.limit.map(|limit| began + limit);
    if let Some(deadline) = deadline {
        provider.set_deadline(deadline);
    }
    let at = |id: &str| format!("{id} [{:.0} s]", began.elapsed().as_secs_f64());
    let out_of_time = || deadline.is_some_and(|d| Instant::now() >= d);
    let limit_note = |limit: Option<Duration>| {
        format!(
            "the time limit of {} s was reached",
            limit.unwrap_or_default().as_secs()
        )
    };
    for _ in 0..MAX_STEPS {
        if out_of_time() {
            score.notes.push(limit_note(watch.limit));
            break;
        }
        score.messages += 1;
        (watch.log)(&format!(
            "{} asking for message {}",
            at(&task.id),
            score.messages
        ));
        let reply = match provider.complete(
            &Request {
                system: &system,
                tools: &tools,
                messages: &history,
            },
            &mut |_| {},
        ) {
            Ok(reply) => reply,
            Err(e) => {
                // A request's own timer can fire a few milliseconds before the deadline (Windows
                // timers are coarse): a failure that close to it is the time limit.
                let slack = Duration::from_millis(100);
                score
                    .notes
                    .push(if deadline.is_some_and(|d| Instant::now() + slack >= d) {
                        limit_note(watch.limit)
                    } else {
                        format!("the model broke off: {e}")
                    });
                break;
            }
        };
        let cost = provider.usage().map_or_else(String::new, |u| {
            format!(
                ", sent {} kB, prompt {} and answer {} tokens",
                u.sent_bytes / 1024,
                u.prompt_tokens,
                u.answer_tokens
            )
        });
        let words = reply.text();
        (watch.log)(&format!(
            "{} message {}: {} calls{cost}{}{}",
            at(&task.id),
            score.messages,
            reply.tool_calls().len(),
            if words.is_empty() { "" } else { ": " },
            shorten(&words)
        ));
        history.push(Message {
            role: Role::Assistant,
            content: reply.content.clone(),
        });
        let calls = reply.tool_calls();
        if reply.stop != Stop::ToolUse || calls.is_empty() {
            let Some(engineer) = &mut engineer else {
                break;
            };
            let report = session.rebuild();
            engineer.see_assemblies(collet_agent::assembly::findings(session));
            match engineer.judge(&session.working_snapshot().project, &report) {
                Verdict::Retry(again) => history.push(Message::user(&again)),
                Verdict::Passed(_) | Verdict::GaveUp(_) => break,
            }
            continue;
        }
        let mut results = Vec::new();
        for call in calls {
            let arguments = call.arguments.to_string();
            let result = layer.call(session, &call.name, call.arguments);
            score.calls += 1;
            if result.is_error {
                let error = result.value["error"]
                    .as_str()
                    .map_or_else(|| result.value.to_string(), str::to_owned);
                (watch.log)(&format!(
                    "{}   {} FAILED: {error} with {}",
                    at(&task.id),
                    call.name,
                    shorten(&arguments)
                ));
                score.failures.push(json!({
                    "tool": call.name,
                    "arguments": arguments,
                    "error": error,
                }));
                (watch.partial)(score);
            } else {
                (watch.log)(&format!("{}   {} ok", at(&task.id), call.name));
            }
            score.failed += usize::from(result.is_error);
            results.push(result_block(&call.id, &result));
        }
        history.push(Message {
            role: Role::User,
            content: results,
        });
    }
    let report = layer.call(session, "rebuild", Value::Null).value;
    judge(task, &layer, session, &report, reference, score);
}

/// Whether the one part with bodies matches the import (`step_compare`), with a note if not.
fn matches_import(
    layer: &ToolLayer,
    session: &mut Session,
    report: &Value,
    reference: &str,
    score: &mut Score,
) -> bool {
    let rebuilt: Vec<&str> = own_parts(report, Some(reference))
        .filter(|p| p["bodies"].as_array().is_some_and(|b| !b.is_empty()))
        .filter_map(|p| p["id"].as_str())
        .collect();
    let [rebuilt] = rebuilt.as_slice() else {
        score
            .notes
            .push(format!("{} parts were built, expected one", rebuilt.len()));
        return false;
    };
    let args = json!({"reference": reference, "rebuilt": rebuilt});
    let result = layer.call(session, "step_compare", args);
    let within = result.value["within_limit"] == true;
    if !within {
        score
            .notes
            .push(format!("not the import: {}", result.value));
    }
    within
}

fn judge(
    task: &Task,
    layer: &ToolLayer,
    session: &mut Session,
    report: &Value,
    reference: Option<&str>,
    score: &mut Score,
) {
    let shape = made(report, reference);
    let mut points = 0;
    if let Some(expected) = &task.assembly {
        points += judge_assembly(expected, layer, session, shape.clean, score);
    } else if shape.clean && shape.bodies > 0 {
        let same = reference
            .is_none_or(|reference| matches_import(layer, session, report, reference, score));
        if !close(shape.volume, task.volume) {
            score.notes.push(format!(
                "volume {:.3}, expected {:.3}",
                shape.volume, task.volume
            ));
        } else if same {
            points += 300;
        }
        if shape.surfaces == task.surfaces {
            points += 100;
        } else {
            score.notes.push(format!(
                "faces {:?}, expected {:?}",
                shape.surfaces, task.surfaces
            ));
        }
        if shape.valid && shape.bodies == task.bodies {
            points += 100;
        } else {
            score.notes.push(format!(
                "{} bodies (valid: {}), expected {}",
                shape.bodies, shape.valid, task.bodies
            ));
        }
    } else {
        score
            .notes
            .push("the model does not build clean, or has no body".to_owned());
        for feature in own_parts(report, reference)
            .flat_map(|p| p["features"].as_array().into_iter().flatten())
            .filter(|f| f["status"] != "built")
        {
            score.notes.push(format!(
                "{}: {} {}",
                feature["name"].as_str().unwrap_or("?"),
                feature["status"],
                feature["message"].as_str().unwrap_or_default()
            ));
        }
    }

    // Before the edit, which may give two sizes the same number.
    let drawn = task
        .drawing
        .map(|sizes| judge_drawing(sizes, layer, session, score));

    // Editability: the parameters a person would edit.
    let tree = layer.call(session, "model_tree", Value::Null).value;
    let mut found: BTreeMap<String, (String, f64)> = BTreeMap::new();
    // Project parameters count too: a person edits them the same way (the part id is empty).
    for p in tree["parameters"].as_array().into_iter().flatten() {
        if let Some(name) = p["name"].as_str() {
            found.insert(
                name.to_owned(),
                (
                    String::new(),
                    p["value"]["value"].as_f64().unwrap_or(f64::NAN),
                ),
            );
        }
    }
    for part in own_parts(&tree, reference) {
        for p in part["parameters"].as_array().into_iter().flatten() {
            if let Some(name) = p["name"].as_str() {
                found.insert(
                    name.to_owned(),
                    (
                        part["id"].as_str().unwrap_or_default().to_owned(),
                        p["value"]["value"].as_f64().unwrap_or(f64::NAN),
                    ),
                );
            }
        }
    }
    let mut right = 0;
    for want in &task.parameters {
        match (found.get(&want.name), want.value) {
            (None, _) => score.notes.push(format!("no parameter `{}`", want.name)),
            (Some(_), None) => right += 1,
            (Some((_, have)), Some(v)) if close(*have, v) => right += 1,
            (Some((_, have)), Some(v)) => score
                .notes
                .push(format!("`{}` is {have}, expected {v}", want.name)),
        }
    }
    if !task.parameters.is_empty() {
        let worth = if task.assembly.is_some() { 100 } else { 200 };
        points += worth * right / u32::try_from(task.parameters.len()).unwrap_or(1);
    }
    let (name, expr, volume) = &task.edit;
    match found.get(name) {
        Some((part, _)) => {
            let mut args = json!({"name": name, "expr": expr});
            if !part.is_empty() {
                args["part"] = json!(part);
            }
            let edited = layer.call(session, "parameter_set", args);
            let after = made(&edited.value["rebuild"], reference).volume;
            if let Some(expected) = &task.assembly {
                let (mass, overlaps) = measure_assembly(layer, session);
                if !edited.is_error && close(mass, expected.edited) && overlaps == Some(0) {
                    points += 150;
                } else {
                    score.notes.push(format!(
                        "after `{name}` = {expr}: mass {mass:.3} g, expected {:.3}, \
                         overlaps {overlaps:?}",
                        expected.edited
                    ));
                }
            } else if !edited.is_error && close(after, *volume) {
                points += 300;
            } else {
                score.notes.push(format!(
                    "after `{name}` = {expr}: volume {after:.3}, expected {volume:.3}"
                ));
            }
        }
        None => score
            .notes
            .push(format!("the edit needs `{name}`, which is missing")),
    }
    for kind in &task.uses {
        let used = own_parts(&tree, reference)
            .flat_map(|p| p["features"].as_array().into_iter().flatten())
            .any(|f| f["type"] == kind.as_str());
        if !used {
            score.notes.push(format!("no `{kind}` feature"));
            points = points.saturating_sub(300);
        }
    }
    // A design task: the requirements the agent wrote are on the part and all met.
    if task.requirements > 0 {
        let list: Vec<&Value> = report["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|p| p["requirements"].as_array().into_iter().flatten())
            .collect();
        let met = list.iter().filter(|r| r["passed"] == true).count();
        if list.len() < task.requirements || met < list.len() {
            score.notes.push(format!(
                "{} requirements recorded (expected {}), {met} met",
                list.len(),
                task.requirements
            ));
            points = points.saturating_sub(200);
        }
    }
    if let Some(drawn) = drawn {
        points = points * 2 / 5 + drawn;
    }
    score.points = points;
}

/// The drawing's points of a drawing task, out of 600, for the best of its drawings.
fn judge_drawing(sizes: usize, layer: &ToolLayer, session: &mut Session, score: &mut Score) -> u32 {
    let tree = layer.call(session, "model_tree", Value::Null).value;
    let mut best: Option<(u32, String)> = None;
    for drawing in tree["drawings"].as_array().into_iter().flatten() {
        let result = layer.call(session, "drawing_check", json!({"drawing": drawing["id"]}));
        if result.is_error {
            continue;
        }
        let check = result.value;
        let list = |key: &str| check[key].as_array().cloned().unwrap_or_default();
        let mut points = 0;
        let views = !list("notes")
            .iter()
            .any(|n| n == "the drawing has no views yet");
        if views {
            points += 100;
        }
        // An entry reads `a, b (10 mm)` or ``hole `name` ``.
        let shown: usize = list("dimensioned")
            .iter()
            .filter_map(Value::as_str)
            .map(|e| e.split(" (").next().unwrap_or(e).split(", ").count())
            .sum();
        let once = shown.saturating_sub(list("doubled").len());
        let all = (shown + list("missing").len()).max(sizes).max(1);
        points += u32::try_from(400 * once / all).unwrap_or(0);
        if check["complete"] == true && shown >= sizes {
            points += 100;
        }
        let note = format!(
            "drawing: missing {}, doubled {}, lost {}, layout {}",
            check["missing"], check["doubled"], check["lost"], check["layout"]
        );
        if best.as_ref().is_none_or(|(b, _)| points > *b) {
            best = Some((points, note));
        }
    }
    match best {
        Some((points, note)) => {
            if points < 600 {
                score.notes.push(note);
            }
            points
        }
        None => {
            score.notes.push("there is no drawing".to_owned());
            0
        }
    }
}

/// The mass of the one assembly, and how many pairs of its components overlap (`None` if it
/// cannot be checked).
fn measure_assembly(layer: &ToolLayer, session: &mut Session) -> (f64, Option<usize>) {
    let mass = layer.call(session, "assembly_mass_properties", json!({}));
    let overlaps = layer.call(session, "assembly_interference", json!({}));
    (
        mass.value["mass"].as_f64().unwrap_or(f64::NAN),
        overlaps.value["interferences"]
            .as_array()
            .filter(|_| !overlaps.is_error)
            .map(Vec::len),
    )
}

/// The points of an assembly task, without its parameters and edit.
fn judge_assembly(
    expected: &Assembled,
    layer: &ToolLayer,
    session: &mut Session,
    clean: bool,
    score: &mut Score,
) -> u32 {
    let mut points = 0;
    let status = layer.call(session, "assembly_mate_status", json!({})).value;
    let components = status["components"].as_array().map_or(0, Vec::len);
    let mates = status["mates"].as_array().map_or(0, Vec::len);
    // An assembly that was never built earns nothing for building clean or not overlapping.
    let built = components == expected.components;
    if clean && built {
        points += 100;
    } else if !clean {
        score.notes.push("a part does not build clean".to_owned());
    }
    let (mass, overlaps) = measure_assembly(layer, session);
    if close(mass, expected.mass) {
        points += 300;
    } else {
        score
            .notes
            .push(format!("mass {mass:.3} g, expected {:.3}", expected.mass));
    }
    if overlaps == Some(0) && built {
        points += 200;
    } else if overlaps != Some(0) {
        score.notes.push(format!("overlaps: {overlaps:?}"));
    }
    if status["ok"] == true && built && mates > 0 {
        points += 150;
    } else {
        score.notes.push(format!(
            "{components} components (expected {}), {mates} mates, mates hold: {}",
            expected.components,
            mates > 0 && status["ok"] == true
        ));
    }
    points
}

/// The tasks `only` asks for: the one with that id, or else those whose id contains it (so
/// that `cube` is not also `chamfered-cube`).
pub fn select<'a>(tasks: &'a [Task], only: Option<&str>) -> Vec<&'a Task> {
    let exact = only.is_some_and(|o| tasks.iter().any(|t| t.id == o));
    tasks
        .iter()
        .filter(|t| only.is_none_or(|o| t.id == o || (!exact && t.id.contains(o))))
        .collect()
}

/// Scores every task with a provider made by `make` for it. `only` limits the run to tasks
/// with that id, or else those whose id contains it (so that `cube` is not also
/// `chamfered-cube`).
pub fn run(
    tasks: &[Task],
    only: Option<&str>,
    kernel: KernelChoice,
    make: impl FnMut(&Task) -> Result<Box<dyn Provider>, String>,
) -> Vec<Score> {
    let watch = Watch {
        limit: None,
        log: &mut |_| {},
        partial: &mut |_| {},
    };
    run_watched(tasks, only, kernel, watch, make)
}

/// [`run`], with a time limit per task and a log.
pub fn run_watched(
    tasks: &[Task],
    only: Option<&str>,
    kernel: KernelChoice,
    watch: Watch<'_>,
    mut make: impl FnMut(&Task) -> Result<Box<dyn Provider>, String>,
) -> Vec<Score> {
    select(tasks, only)
        .into_iter()
        .map(|task| match make(task) {
            Ok(mut provider) => {
                let watch = Watch {
                    limit: watch.limit,
                    log: &mut *watch.log,
                    partial: &mut *watch.partial,
                };
                watch_task(task, provider.as_mut(), kernel, watch)
            }
            Err(e) => Score {
                id: task.id.clone(),
                points: 0,
                notes: vec![e],
                messages: 0,
                calls: 0,
                failed: 0,
                failures: Vec::new(),
            },
        })
        .collect()
}

/// The report of a run as JSON; `total` is the mean over the tasks, in points out of
/// [`FULL`], rounded down.
pub fn report(scores: &[Score]) -> Value {
    let sum: u32 = scores.iter().map(|s| s.points).sum();
    let total = sum / u32::try_from(scores.len().max(1)).unwrap_or(1);
    json!({
        "total": total,
        "of": FULL,
        "tasks": scores.iter().map(|s| json!({
            "id": s.id,
            "points": s.points,
            "messages": s.messages,
            "calls": s.calls,
            "failed_calls": s.failed,
            "failures": s.failures,
            "notes": s.notes,
        })).collect::<Vec<_>>(),
    })
}

/// The stored score file's content for `scores`: points per task and the total, in the form
/// `{"replay": {"total": n, "tasks": {id: points}}}`.
pub fn stored(scores: &[Score]) -> Value {
    let sum: u32 = scores.iter().map(|s| s.points).sum();
    json!({"replay": {
        "total": sum / u32::try_from(scores.len().max(1)).unwrap_or(1),
        "tasks": scores.iter().map(|s| (s.id.clone(), json!(s.points))).collect::<serde_json::Map<_, _>>(),
    }})
}

/// What a live run needs: a factory for the model, and nothing else.
pub fn live(
    factory: &dyn ProviderFactory,
) -> impl FnMut(&Task) -> Result<Box<dyn Provider>, String> + '_ {
    move |_| factory.make()
}

/// The lower scores of `new` than `old`, task by task and in total. A task that is new or
/// gone is not a fall.
pub fn falls(old: &str, new: &str) -> Result<Vec<String>, String> {
    let read = |text: &str| -> Result<(u64, BTreeMap<String, u64>), String> {
        let json: Value = serde_json::from_str(text).map_err(|e| format!("{SCORE_FILE}: {e}"))?;
        let tasks = json["replay"]["tasks"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_u64()?)))
            .collect();
        Ok((json["replay"]["total"].as_u64().unwrap_or(0), tasks))
    };
    let ((old_total, old_tasks), (new_total, new_tasks)) = (read(old)?, read(new)?);
    let mut found = Vec::new();
    if new_total < old_total {
        found.push(format!("total {old_total} -> {new_total}"));
    }
    for (id, before) in old_tasks {
        if let Some(now) = new_tasks.get(&id)
            && *now < before
        {
            found.push(format!("{id}: {before} -> {now}"));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{close, falls};

    #[test]
    fn closeness_is_relative() {
        assert!(close(10000.5, 10000.0));
        assert!(!close(10002.0, 10000.0));
    }

    #[test]
    fn a_lower_score_is_a_fall() {
        let old = r#"{"replay": {"total": 900, "tasks": {"a": 1000, "b": 800}}}"#;
        assert_eq!(falls(old, old), Ok(vec![]));
        let new = r#"{"replay": {"total": 700, "tasks": {"a": 1000, "b": 400, "c": 0}}}"#;
        assert_eq!(
            falls(old, new),
            Ok(vec![
                "total 900 -> 700".to_owned(),
                "b: 800 -> 400".to_owned()
            ])
        );
        let higher = r#"{"replay": {"total": 1000, "tasks": {"a": 1000, "b": 1000}}}"#;
        assert_eq!(falls(old, higher), Ok(vec![]));
        assert!(falls(old, "nope").is_err());
    }
}
