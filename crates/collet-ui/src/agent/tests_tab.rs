//! The Tests tab: the plain-language scripts of `tests/pilot`, run by the agent.
//!
//! A script is a Markdown file with numbered steps (do this, expect that). Run starts the
//! pilot (`collet-pilot`, a headless copy of the window) on a *copy* of the open project, so
//! nothing the test does reaches the project on screen, and lets the model follow the script
//! through the pilot's tools. The model reports each step with `report_step`; the tab shows
//! pass, fail or blocked per step as the reports arrive (the A4 mock-up).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use collet_agent::host::{Pilot, ToolHost};
use collet_agent::provider::ProviderFactory;
use collet_agent::run::{Event, Run, Setup};
use collet_agent::{TEST_INSTRUCTIONS, Tool, ToolResult};
use eframe::egui;
use serde_json::{Value, json};

use super::{AgentPanel, Intent};
use crate::Model;

/// One script of `tests/pilot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// The file name without `.md`.
    pub name: String,
    /// Its text.
    pub text: String,
    /// The first words of each numbered step.
    pub steps: Vec<String>,
}

/// What the agent found at a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// What was expected happened.
    Pass,
    /// It did not.
    Fail,
    /// The step could not be tried because an earlier one failed.
    Blocked,
}

impl Verdict {
    fn word(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Blocked => "blocked",
        }
    }
}

/// One reported step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    /// The step's number in the script, from 1.
    pub step: usize,
    /// What was found.
    pub verdict: Verdict,
    /// One line of what the agent saw.
    pub seen: String,
}

/// Starts pilots. The real one runs `collet-pilot`; a test gives its own.
pub trait Pilots: Send + Sync {
    /// A pilot on `project`, a folder of its own that nobody else has open.
    fn launch(&self, project: &Path) -> Result<Box<dyn ToolHost>, String>;
}

/// `collet-pilot` as a child process.
pub struct PilotProcess {
    exe: PathBuf,
    kernel: Option<String>,
}

impl Pilots for PilotProcess {
    fn launch(&self, project: &Path) -> Result<Box<dyn ToolHost>, String> {
        let shots = project.with_file_name("shots");
        Pilot::spawn(&self.exe, project, self.kernel.as_deref(), &shots)
            .map(|pilot| Box::new(pilot) as Box<dyn ToolHost>)
    }
}

/// The scripts, and the run in progress or the last one.
#[derive(Default)]
pub struct Tests {
    /// The scripts found, by name.
    pub scripts: Vec<Script>,
    /// Why there are none or none can run, if the tab knows.
    pub problem: Option<String>,
    /// The script the results below belong to.
    pub shown: Option<usize>,
    /// What the agent reported, in the order it reported.
    pub results: Vec<StepResult>,
    /// What the agent said at the end, or why the run failed.
    pub summary: Option<(String, bool)>,
    /// The pilot's calls, one line each.
    pub log: Vec<String>,
    folder: Option<PathBuf>,
    pilots: Option<Arc<dyn Pilots>>,
    launching: Option<Launching>,
    run: Option<Run>,
    scratch: Option<PathBuf>,
}

/// A pilot being started on another thread.
struct Launching {
    ready: Receiver<Result<Box<dyn ToolHost>, String>>,
    provider: Arc<dyn ProviderFactory>,
    request: String,
    wake: egui::Context,
}

impl Tests {
    /// True while a test runs or starts.
    pub fn busy(&self) -> bool {
        self.run.is_some() || self.launching.is_some()
    }

    /// The reported steps that passed, and the number of steps in the script shown.
    pub fn passed(&self) -> (usize, usize) {
        let total = self
            .shown
            .and_then(|i| self.scripts.get(i))
            .map_or(0, |s| s.steps.len());
        let passed = self
            .results
            .iter()
            .filter(|r| r.verdict == Verdict::Pass)
            .count();
        (passed, total)
    }
}

impl AgentPanel {
    /// Lists the scripts in `scripts` and runs them with `pilots`.
    pub fn use_pilot(&mut self, scripts: &Path, pilots: Arc<dyn Pilots>) {
        self.tests.pilots = Some(pilots);
        self.tests.problem = None;
        self.scan(scripts);
    }

    /// Finds the scripts and `collet-pilot` where a build of Collet keeps them: next to the
    /// program, or in the checkout it runs from. `COLLET_PILOT` and `COLLET_PILOT_SCRIPTS`
    /// override both. `kernel` is passed on to the pilot.
    pub fn find_pilot(&mut self, kernel: Option<&str>) {
        let exe = std::env::current_exe().ok();
        let beside = exe.as_deref().and_then(Path::parent);
        let name = if cfg!(windows) {
            "collet-pilot.exe"
        } else {
            "collet-pilot"
        };
        let pilot = env_path("COLLET_PILOT")
            .or_else(|| beside.map(|d| d.join(name)).filter(|p| p.is_file()));
        let scripts = env_path("COLLET_PILOT_SCRIPTS").or_else(|| {
            let mut places: Vec<PathBuf> = beside
                .into_iter()
                .flat_map(|d| {
                    d.ancestors()
                        .take(4)
                        .map(Path::to_path_buf)
                        .collect::<Vec<_>>()
                })
                .collect();
            places.extend(std::env::current_dir().ok());
            places
                .into_iter()
                .map(|d| d.join("tests/pilot"))
                .find(|d| d.is_dir())
        });
        if let Some(scripts) = &scripts {
            self.scan(scripts);
        }
        match pilot {
            Some(exe) => {
                self.tests.pilots = Some(Arc::new(PilotProcess {
                    exe,
                    kernel: kernel.map(str::to_owned),
                }));
            }
            None => {
                self.tests.problem =
                    Some("collet-pilot was not found next to Collet. Build it with `cargo build -p collet-pilot`, or set COLLET_PILOT.".to_owned());
            }
        }
    }

    fn scan(&mut self, dir: &Path) {
        let mut scripts: Vec<Script> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .filter(|p| p.file_stem().is_some_and(|s| s != "README"))
            .filter_map(|p| {
                let text = std::fs::read_to_string(&p).ok()?;
                let name = p.file_stem()?.to_string_lossy().into_owned();
                Some(Script {
                    steps: steps(&text),
                    name,
                    text,
                })
            })
            .collect();
        scripts.sort_by(|a, b| a.name.cmp(&b.name));
        self.tests.scripts = scripts;
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The numbered steps of a script: the first words of each.
fn steps(text: &str) -> Vec<String> {
    let mut steps = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.contains("**Steps**") {
            inside = true;
            continue;
        }
        if inside && line.starts_with("**") {
            break;
        }
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        if inside && digits > 0 && line[digits..].starts_with(". ") {
            let words = &line[digits + 2..];
            let first = words.split(". ").next().unwrap_or(words);
            steps.push(first.chars().take(70).collect());
        }
    }
    steps
}

/// The tab: the scripts, and the steps of the one run last.
pub(crate) fn tab(ui: &mut egui::Ui, agent: &mut AgentPanel, model: &Model) {
    let can_run = agent.setup.ready()
        && agent.turn.is_none()
        && !agent.tests.busy()
        && model.session.is_some()
        && agent.tests.pilots.is_some();
    let mut wanted = None;
    let mut stop = false;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            if let Some(problem) = &agent.tests.problem {
                ui.label(egui::RichText::new(problem).weak());
            }
            if agent.tests.scripts.is_empty() {
                ui.label("No test scripts were found (tests/pilot/*.md).");
            }
            if !agent.setup.ready() {
                ui.label(egui::RichText::new("Set the agent's model and key first.").weak());
            }
            for (index, script) in agent.tests.scripts.iter().enumerate() {
                let button = egui::Button::new(format!("Run {}", script.name))
                    .min_size(egui::vec2(ui.available_width(), 0.0));
                if ui.add_enabled(can_run, button).clicked() {
                    wanted = Some(index);
                }
            }
            ui.separator();
            results(ui, agent, &mut stop);
        });
    if let Some(index) = wanted {
        agent.intent = Some(Intent::RunScript(index));
    }
    if stop {
        stop_run(agent);
    }
}

/// The steps of the script run last, with what was found.
fn results(ui: &mut egui::Ui, agent: &AgentPanel, stop: &mut bool) {
    let tests = &agent.tests;
    let Some(script) = tests.shown.and_then(|i| tests.scripts.get(i)) else {
        return;
    };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(&script.name).heading());
        if tests.busy() {
            ui.label(egui::RichText::new("Running…").weak());
            *stop = ui.button("Stop test").clicked();
        }
    });
    let (passed, total) = tests.passed();
    let failed = tests.results.iter().any(|r| r.verdict != Verdict::Pass);
    let finished = !tests.busy() && tests.summary.is_some();
    if finished {
        let word = if failed || passed < total {
            "FAIL"
        } else {
            "PASS"
        };
        ui.label(egui::RichText::new(format!("{word} ({passed} of {total} steps)")).strong());
    }
    for (number, words) in script.steps.iter().enumerate().map(|(i, s)| (i + 1, s)) {
        let found = tests.results.iter().rev().find(|r| r.step == number);
        ui.horizontal_wrapped(|ui| {
            let (mark, color) = match found.map(|r| r.verdict) {
                Some(Verdict::Pass) => ("OK", egui::Color32::from_rgb(70, 160, 90)),
                Some(Verdict::Fail) => ("FAIL", ui.visuals().error_fg_color),
                Some(Verdict::Blocked) => ("--", ui.visuals().weak_text_color()),
                None => ("·", ui.visuals().weak_text_color()),
            };
            ui.colored_label(color, mark);
            ui.label(format!("{number}. {words}"));
            if let Some(found) = found {
                ui.label(
                    egui::RichText::new(format!("{}: {}", found.verdict.word(), found.seen)).weak(),
                );
            }
        });
    }
    match &tests.summary {
        Some((text, true)) => {
            crate::copy::error(ui, text);
        }
        Some((text, false)) => {
            ui.label(egui::RichText::new(text).weak());
        }
        None => {}
    }
}

/// The tool the model reports a step with.
fn report_tool() -> Tool {
    Tool {
        name: "report_step".to_owned(),
        description: "Report the result of one step of the script.".to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "step": {"type": "integer", "description": "The step's number, from 1."},
                "result": {"type": "string", "enum": ["pass", "fail", "blocked"]},
                "seen": {"type": "string", "description": "One line of what you saw."}
            },
            "required": ["step", "result", "seen"]
        }),
        mutating: false,
    }
}

/// Starts script `index`: the pilot first (on its own thread), then the model.
pub(crate) fn start(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context, index: usize) {
    let (Some(folder), Some(pilots), Some(provider)) = (
        model.folder.clone(),
        agent.tests.pilots.clone(),
        agent.setup.provider(),
    ) else {
        return;
    };
    if agent.turn.is_some() || agent.tests.busy() {
        return;
    }
    let Some(script) = agent.tests.scripts.get(index).cloned() else {
        return;
    };
    let tests = &mut agent.tests;
    tests.shown = Some(index);
    tests.results.clear();
    tests.log.clear();
    tests.summary = None;
    let scratch =
        std::env::temp_dir().join(format!("collet-test-{}-{}", std::process::id(), index));
    let (tx, ready) = channel();
    let wake = ctx.clone();
    let copy = scratch.join("project");
    let from = folder.clone();
    std::thread::spawn({
        let wake = wake.clone();
        move || {
            let _ = std::fs::remove_dir_all(copy.parent().unwrap_or(&copy));
            let launched = copy_project(&from, &copy).and_then(|()| pilots.launch(&copy));
            let _ = tx.send(launched);
            wake.request_repaint();
        }
    });
    tests.scratch = Some(scratch);
    tests.folder = Some(folder);
    tests.launching = Some(Launching {
        ready,
        provider,
        request: format!("Run this script and report every step.\n\n{}", script.text),
        wake,
    });
}

/// Copies a project folder, leaving out the lock.
fn copy_project(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name == "lock" {
            continue;
        }
        let target = to.join(&name);
        if entry.path().is_dir() {
            copy_project(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

/// Ends the run in progress.
pub(crate) fn stop_run(agent: &mut AgentPanel) {
    if let Some(run) = &agent.tests.run {
        run.stop();
    }
    agent.tests.launching = None;
    end(
        agent,
        "Stopped. Steps not reported were not run.".to_owned(),
        false,
    );
}

/// Cleans up after a run.
fn end(agent: &mut AgentPanel, summary: String, error: bool) {
    let tests = &mut agent.tests;
    tests.run = None;
    tests.launching = None;
    if let Some(scratch) = tests.scratch.take() {
        let _ = std::fs::remove_dir_all(scratch);
    }
    tests.summary = Some((summary, error));
}

/// Takes in the pilot's start and the running test's events.
pub(crate) fn poll(agent: &mut AgentPanel, _model: &mut Model) {
    if let Some(launching) = &agent.tests.launching
        && let Ok(launched) = launching.ready.try_recv()
    {
        let Some(launching) = agent.tests.launching.take() else {
            return;
        };
        match launched {
            Ok(host) => {
                let provider = match launching.provider.make() {
                    Ok(provider) => provider,
                    Err(e) => return end(agent, e, true),
                };
                let wake = launching.wake;
                agent.tests.run = Some(Run::start(
                    provider,
                    Setup {
                        system: TEST_INSTRUCTIONS.to_owned(),
                        tools: vec![report_tool()],
                        history: Vec::new(),
                        request: launching.request,
                        attachments: Vec::new(),
                        host: Some(host),
                        wake: Arc::new(move || wake.request_repaint()),
                        max_steps: collet_agent::run::MAX_STEPS,
                    },
                ));
            }
            Err(e) => end(agent, format!("The pilot could not start: {e}"), true),
        }
    }
    while let Some(event) = agent.tests.run.as_ref().and_then(Run::poll) {
        match event {
            Event::Text(_) => {}
            Event::HostCall { tool, result } => {
                let mark = if result.is_error { " (failed)" } else { "" };
                agent.tests.log.push(format!("{tool}{mark}"));
            }
            Event::Call {
                id,
                tool,
                arguments,
            } => {
                let answer = if tool == "report_step" {
                    report(&mut agent.tests, &arguments)
                } else {
                    ToolResult::error("unknown_tool", format!("there is no tool named `{tool}`"))
                };
                if let Some(run) = &agent.tests.run {
                    run.answer(&id, answer);
                }
            }
            Event::Done { history, .. } => {
                let said = history
                    .iter()
                    .rev()
                    .find(|m| m.role == collet_agent::provider::Role::Assistant)
                    .and_then(|m| {
                        m.content
                            .iter()
                            .find_map(|b| b["text"].as_str().map(str::to_owned))
                    })
                    .unwrap_or_default();
                return end(agent, said, false);
            }
            Event::OutOfSteps => {
                return end(agent, "The test took too many steps.".to_owned(), true);
            }
            Event::Failed(message) => return end(agent, message, true),
        }
    }
}

/// Records a `report_step` call.
fn report(tests: &mut Tests, arguments: &Value) -> ToolResult {
    let step = arguments["step"]
        .as_u64()
        .and_then(|s| usize::try_from(s).ok());
    let verdict = match arguments["result"].as_str() {
        Some("pass") => Some(Verdict::Pass),
        Some("fail") => Some(Verdict::Fail),
        Some("blocked") => Some(Verdict::Blocked),
        _ => None,
    };
    let (Some(step), Some(verdict)) = (step, verdict) else {
        return ToolResult::error(
            "bad_report",
            "give `step` (a number) and `result` (pass, fail or blocked)",
        );
    };
    tests.results.push(StepResult {
        step,
        verdict,
        seen: arguments["seen"].as_str().unwrap_or_default().to_owned(),
    });
    ToolResult::ok(json!({"recorded": step}))
}
