//! One request of the agent, as the window carries it out.
//!
//! Send opens a transaction on the project's session (`Actor::Agent`) and starts a
//! [`Run`]. Every tool call the model makes arrives here, between frames, and is executed
//! on that open transaction with [`ToolLayer::call_open`]: it changes the transaction's
//! working copy and nothing else, so the tree and the 3D view show the proposal while the
//! committed document, the undo history and the files stay as they were. When the model is
//! done the panel asks: **Accept** commits the transaction as one undo step, **Reject** drops
//! it. **Stop** drops it too and ends the run. A card's **Undo** rebuilds the proposal
//! without that card and the ones after it, replaying the earlier commands with the ids they
//! minted the first time.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use collet_agent::assembly;
use collet_agent::attach::{Attachment, trim_history};
use collet_agent::engineer::{Engineer, Verdict};
use collet_agent::provider::{Message, Provider, ProviderFactory, Role};
use collet_agent::run::{Event, MAX_STEPS, Run, Setup};
use collet_agent::team::Team;
use collet_agent::unattended::{self, Budget};
use collet_agent::{AGENT_INSTRUCTIONS, ToolLayer, ToolResult, tool_name};
use collet_app_core::{Actor, Session};
use collet_core::{IdSource, RandomIds};
use eframe::egui;
use serde_json::Value;

use super::{AgentPanel, Card, Intent, Item, PICTURES_ONLY, short};
use crate::Model;
use crate::actions::Notice;

/// The longest request label the undo history shows, in characters.
const LABEL: usize = 50;

/// How many messages of earlier requests the model is shown again.
const HISTORY: usize = 20;

/// What the model is asked when files are sent without words.
const BUILD_IT: &str = "Build the part shown in the attached files.";

/// Hands out the ids the commands of a request mint, and remembers them, so that a replay
/// of the first commands gives the same ids again.
struct TurnIds {
    log: Arc<Mutex<Vec<String>>>,
    replay: Vec<String>,
    at: usize,
}

impl IdSource for TurnIds {
    fn suffix(&mut self) -> String {
        let id = if let Some(id) = self.replay.get(self.at) {
            id.clone()
        } else {
            let id = RandomIds.suffix();
            self.log
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(id.clone());
            id
        };
        self.at += 1;
        id
    }
}

/// A request in progress, or finished and waiting for the person's decision.
pub(crate) struct Turn {
    /// Set for an unattended request.
    unattended: Option<Unattended>,
    /// The running request; `None` once the model is done.
    run: Option<Run>,
    layer: ToolLayer,
    folder: Option<PathBuf>,
    request: String,
    /// The files sent with it.
    attachments: Vec<Attachment>,
    /// The label of the undo step, as the history shows it.
    label: String,
    ids: Arc<Mutex<Vec<String>>>,
    /// The commands that changed the model, in order, to be replayed by a card's Undo.
    executed: Vec<(String, Value)>,
    /// What the agent said, joined.
    said: String,
    /// True while the last item of the conversation is agent text still being written.
    open_text: bool,
    /// True once a command has run in this request.
    seen_card: bool,
}

impl Turn {
    /// True for an unattended request that has not ended.
    pub(crate) fn unattended(&self) -> bool {
        self.unattended.is_some()
    }

    /// True once the model is done and the change waits for the person.
    pub(crate) fn reviewing(&self) -> bool {
        self.run.is_none()
    }
}

/// What an unattended request holds besides the run.
struct Unattended {
    budget: Budget,
    began: Instant,
    /// Checks the work and says what to send back.
    engineer: Engineer,
    /// To ask again.
    factory: Arc<dyn ProviderFactory>,
    system: String,
    /// The messages of the model in the history before this request.
    earlier: usize,
    /// For a request that asks for an assembly, the parts there were before it.
    assembly_from: Option<usize>,
}

/// What is wrong with the assemblies of the request's working copy.
fn assembly_findings(session: &mut Session, from: Option<usize>) -> Vec<assembly::Finding> {
    let mut found = assembly::findings(session);
    found.extend(from.and_then(|before| assembly::unassembled(session, before)));
    found
}

/// The checks of an unattended request, from the model as it stands before it.
fn engineer_for(session: &mut Session) -> Engineer {
    let mut engineer = Engineer::new(&session.working_snapshot().project);
    engineer.ignore_findings(assembly::findings(session));
    engineer
}

/// The messages of the model in `history`.
fn replies(history: &[Message]) -> usize {
    history.iter().filter(|m| m.role == Role::Assistant).count()
}

/// Carries out what the panel asked for, and takes in what the running request says. Called
/// once per frame, between frames of drawing.
pub(crate) fn pump(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context) {
    // A turn's tools use the kernel on this thread: they wait while a worker is in it.
    if model.kernel_busy() {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        return;
    }
    if let Some(asked) = model.repair.take() {
        repair(agent, model, ctx, asked);
    }
    match agent.intent.take() {
        Some(Intent::Ideas) => super::concepts::ask(agent, model, ctx),
        Some(Intent::BuildConcepts) => super::concepts::build(agent, model, ctx),
        Some(Intent::UseConcept(index)) => super::concepts::take(agent, model, index),
        Some(Intent::Stop) if agent.ideation.is_some() => super::concepts::stop(agent, model),
        Some(Intent::Send) => start(agent, model, ctx, None),
        Some(Intent::SendUnattended) => {
            if let Some(budget) = agent.setup.unattended_budget() {
                start(agent, model, ctx, Some(budget));
            }
        }
        // The window opens the file dialog before this is called.
        Some(Intent::Attach) => {}
        Some(Intent::Stop) if agent.turn.is_none() => super::tests_tab::stop_run(agent),
        Some(Intent::Stop) if agent.turn.as_ref().is_some_and(|t| t.unattended.is_some()) => {
            keep_on_branch(agent, model, "Stopped.");
        }
        Some(Intent::Stop) => finish(
            agent,
            model,
            "Stopped. What the agent changed in this request was rolled back.",
            "stopped, rolled back",
        ),
        Some(Intent::Reject) => finish(
            agent,
            model,
            "Rejected. The model is as it was before the request.",
            "rejected by the user",
        ),
        Some(Intent::Accept) => accept(agent, model),
        Some(Intent::Undo(step)) => undo_from(agent, model, step),
        Some(Intent::RunScript(index)) => super::tests_tab::start(agent, model, ctx, index),
        None => {}
    }
    poll(agent, model, ctx);
    super::concepts::poll(agent, model, ctx);
    super::concepts::prune(agent, model);
    super::tests_tab::poll(agent, model);
    agent.refresh();
}

/// A note in the conversation.
pub(super) fn note(agent: &mut AgentPanel, text: &str, error: bool) {
    agent.items.push(Item::Note {
        text: text.to_owned(),
        error,
    });
}

/// The first `LABEL` characters of `text`.
fn cut(text: &str) -> String {
    match text.char_indices().nth(LABEL) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn start(
    agent: &mut AgentPanel,
    model: &mut Model,
    ctx: &egui::Context,
    unattended: Option<Budget>,
) {
    let typed = agent.draft.trim();
    let request = match typed {
        "" if agent.attachments.is_empty() => return,
        "" => BUILD_IT.to_owned(),
        typed => typed.to_owned(),
    };
    begin(
        agent,
        model,
        ctx,
        Ask {
            shown: request.clone(),
            request,
            system: match unattended {
                Some(_) => format!("{AGENT_INSTRUCTIONS}{}", unattended::ADDENDUM),
                None => AGENT_INSTRUCTIONS.to_owned(),
            },
            with_files: true,
            unattended,
        },
    );
}

/// What a request is: the line the conversation shows, what the model is sent, and the
/// system prompt it runs under.
struct Ask {
    shown: String,
    request: String,
    system: String,
    /// True if the files attached in the panel go with it.
    with_files: bool,
    /// The budget, if nobody is watching.
    unattended: Option<Budget>,
}

/// "Ask the agent" on a feature of the tree or of its panel: the agent is sent the failure
/// and the feature's definition and told to look, explain and repair (R6-7). The fix is
/// the commands of a normal request, one proposal to accept or reject.
fn repair(
    agent: &mut AgentPanel,
    model: &mut Model,
    ctx: &egui::Context,
    (part, feature): (String, String),
) {
    agent.tab = super::Tab::Chat;
    if agent.turn.is_some() || !agent.setup.ready() {
        let text = if agent.turn.is_some() {
            "Finish the agent's current request first, then ask again."
        } else {
            "The agent is not connected: enter your key and choose a model in the agent's settings."
        };
        note(agent, text, true);
        return;
    }
    // The panel of the feature is open on it: its unfinished edit is not what failed.
    if model
        .editing
        .as_ref()
        .is_some_and(|e| e.feature.as_deref() == Some(feature.as_str()))
    {
        model.finish(false);
    }
    let Some(session) = model.session.as_mut() else {
        return;
    };
    let report = session.rebuild();
    let Some(broken) = collet_agent::repair::broken(&report)
        .into_iter()
        .find(|b| b.part == part && b.feature == feature)
    else {
        note(agent, "That feature builds without an error.", false);
        return;
    };
    let Some(request) = collet_agent::repair::request(session, &part, &feature) else {
        note(agent, "That feature is not in the project any more.", true);
        return;
    };
    begin(
        agent,
        model,
        ctx,
        Ask {
            shown: collet_agent::repair::title(&broken),
            request,
            system: collet_agent::repair::system(),
            with_files: false,
            unattended: None,
        },
    );
}

fn begin(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context, ask: Ask) {
    let Ask {
        shown: request,
        request: sent,
        system,
        with_files,
        unattended,
    } = ask;
    if agent.turn.is_some() {
        return;
    }
    if agent.ideation.is_some() {
        note(agent, "Finish or cancel the design concepts first.", true);
        return;
    }
    let Some(factory) = agent.setup.provider() else {
        return;
    };
    if let Some(editing) = &model.editing {
        let text = format!(
            "Finish or cancel \"{}\" first, then ask again.",
            editing.title
        );
        note(agent, &text, true);
        return;
    }
    if model.sketch.active() {
        note(agent, "Leave the sketch first, then ask again.", true);
        return;
    }
    // The model may have changed since a PDF was attached.
    if with_files
        && !factory.reads_pdf()
        && let Some(pdf) = agent.attachments.iter().find(|a| a.is_pdf())
    {
        let text = format!("{}: {PICTURES_ONLY}", pdf.name);
        note(agent, &text, true);
        return;
    }
    let Some(session) = model.session.as_mut() else {
        note(agent, "No project is open.", true);
        return;
    };
    if unattended.is_some() && session.history().is_none() {
        note(
            agent,
            "An unattended run keeps its result on a branch, and this project's history \
             could not be opened.",
            true,
        );
        return;
    }
    let provider = match factory.make() {
        Ok(provider) => provider,
        Err(e) => {
            note(agent, &e, true);
            return;
        }
    };
    let label = format!("Agent: {}", cut(&request));
    if let Err(e) = session.begin(Actor::Agent, &label) {
        note(agent, &e.to_string(), true);
        return;
    }
    let ids = Arc::new(Mutex::new(Vec::new()));
    session.use_ids(Box::new(TurnIds {
        log: Arc::clone(&ids),
        replay: Vec::new(),
        at: 0,
    }));
    let mut layer = ToolLayer::for_window(session);
    layer.set_origin("agent");
    if let Some(web) = agent.setup.web_config() {
        layer = layer.with_web(web);
    }
    let attachments = if with_files {
        std::mem::take(&mut agent.attachments)
    } else {
        Vec::new()
    };
    let mut history = agent.history.clone();
    trim_history(
        &mut history,
        attachments.iter().map(|a| a.bytes().len()).sum(),
    );
    // The model is told the files' names; the conversation shows them.
    let names = attachments
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let (sent, shown) = if attachments.is_empty() {
        (sent, request.clone())
    } else {
        (
            format!("{sent}\n\nAttached files: {names}"),
            format!("{request}\nAttached: {names}"),
        )
    };
    let unattended = unattended.map(|budget| Unattended {
        budget,
        began: Instant::now(),
        engineer: engineer_for(session),
        assembly_from: Team::wanted(&request).then(|| assembly::part_count(session)),
        factory: Arc::clone(&factory),
        system: system.clone(),
        earlier: replies(&history),
    });
    // Nobody is waiting, so an assembly can be built by one agent per part.
    let provider = if unattended.is_some() && Team::wanted(&request) {
        Box::new(Team::new(provider)) as Box<dyn Provider>
    } else {
        provider
    };
    let wake = ctx.clone();
    let run = Run::start(
        provider,
        Setup {
            system,
            tools: layer.agent_tools(),
            history,
            request: sent,
            attachments: attachments.iter().map(Attachment::block).collect(),
            host: None,
            wake: Arc::new(move || wake.request_repaint()),
            max_steps: unattended.as_ref().map_or(MAX_STEPS, |u| u.budget.steps),
        },
    );
    model.agent_open = Some(label.clone());
    model.agent_running = true;
    agent.items.push(Item::User(shown));
    if agent.draft.trim() == request {
        agent.draft.clear();
    }
    if let Some(u) = &unattended {
        // The time limit needs a frame even if the model says nothing until then.
        ctx.request_repaint_after(u.budget.time());
    }
    agent.turn = Some(Turn {
        unattended,
        run: Some(run),
        layer,
        folder: model.folder.clone(),
        request,
        attachments,
        label,
        ids,
        executed: Vec::new(),
        said: String::new(),
        open_text: false,
        seen_card: false,
    });
}

/// Takes in the events of the running request.
fn poll(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context) {
    let Some(mut turn) = agent.turn.take() else {
        return;
    };
    if turn.folder != model.folder {
        // Another project was opened: the proposal went with the old session.
        if let Some(run) = &turn.run {
            run.stop();
        }
        note(
            agent,
            "The project was closed; the request was dropped.",
            true,
        );
        model.agent_open = None;
        return;
    }
    if let Some(u) = &turn.unattended
        && u.began.elapsed() >= u.budget.time()
        && turn.run.is_some()
    {
        agent.turn = Some(turn);
        keep_on_branch(agent, model, "The time budget is spent.");
        return;
    }
    while let Some(event) = turn.run.as_ref().and_then(Run::poll) {
        match event {
            Event::Text(piece) => text(agent, &mut turn, &piece),
            Event::Call {
                id,
                tool,
                arguments,
            } => call(agent, &mut turn, model, &id, &tool, arguments),
            Event::HostCall { .. } => {}
            Event::Done { stop, history } => {
                turn.run = None;
                // An unattended request may be sent back to work below.
                model.agent_running = turn.unattended.is_some();
                if stop == collet_agent::provider::Stop::MaxTokens {
                    note(agent, "The agent ran out of room mid-answer.", true);
                }
                if turn.unattended.is_some() {
                    agent.turn = Some(turn);
                    engineer(agent, model, ctx, history);
                    return;
                }
                let changed = model.session.as_ref().is_some_and(|s| {
                    s.bus().open_label().is_some() && s.bus().working() != s.bus().committed()
                });
                if !changed {
                    agent.turn = Some(turn);
                    finish(agent, model, "No change to the model.", "no change");
                    return;
                }
                break;
            }
            Event::OutOfSteps if turn.unattended.is_some() => {
                agent.turn = Some(turn);
                keep_on_branch(agent, model, "The step budget is spent.");
                return;
            }
            Event::OutOfSteps => {
                agent.turn = Some(turn);
                note(
                    agent,
                    &format!(
                        "The request took more than {MAX_STEPS} steps. Ask for less at a time."
                    ),
                    true,
                );
                finish(
                    agent,
                    model,
                    "The request failed; what it changed was rolled back.",
                    "failed, rolled back",
                );
                return;
            }
            Event::Failed(message) if turn.unattended.is_some() => {
                agent.turn = Some(turn);
                note(agent, &message, true);
                keep_on_branch(agent, model, "The request failed.");
                return;
            }
            Event::Failed(message) => {
                // The files may be why: they go back to the input, not into the history,
                // where they would fail every later request too.
                for file in turn.attachments.drain(..) {
                    if !agent.attachments.contains(&file) {
                        agent.attachments.push(file);
                    }
                }
                agent.turn = Some(turn);
                if message.contains("refused the request (401)") {
                    agent.items.push(Item::KeyRefused);
                } else {
                    note(agent, &message, true);
                }
                finish(
                    agent,
                    model,
                    "The request failed; what it changed was rolled back.",
                    "failed, rolled back",
                );
                return;
            }
        }
    }
    agent.turn = Some(turn);
}

/// Ends the unattended run of this panel, keeping what it made on a branch or not, because
/// the document is about to close. False if the branch could not be written: the change
/// then waits for Accept or Reject and the document must stay open.
pub(crate) fn end_unattended(agent: &mut AgentPanel, model: &mut Model, keep: bool) -> bool {
    if !agent.unattended_running() {
        return true;
    }
    if keep {
        keep_on_branch(agent, model, "Stopped to close the document.");
    } else {
        finish(
            agent,
            model,
            "Stopped. What the agent changed in this run was discarded.",
            "discarded",
        );
    }
    agent.refresh();
    agent.turn.is_none()
}

/// The model of an unattended request has stopped: the work is checked, and sent back to it
/// while something fails and there is budget left. Otherwise the request ends.
fn engineer(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context, history: Vec<Message>) {
    let Some(turn) = agent.turn.as_mut() else {
        return;
    };
    let (Some(u), Some(session)) = (turn.unattended.as_mut(), model.session.as_mut()) else {
        return;
    };
    let report = session.rebuild();
    u.engineer
        .see_assemblies(assembly_findings(session, u.assembly_from));
    let verdict = u
        .engineer
        .judge(&session.working_snapshot().project, &report);
    let Verdict::Retry(again) = verdict else {
        keep_on_branch(agent, model, "Done.");
        return;
    };
    let left = u.budget.steps.saturating_sub(replies(&history) - u.earlier);
    if left == 0 {
        keep_on_branch(agent, model, "The step budget is spent.");
        return;
    }
    let provider = match u.factory.make() {
        Ok(provider) => provider,
        Err(e) => {
            note(agent, &e, true);
            keep_on_branch(agent, model, "The request failed.");
            return;
        }
    };
    let wake = ctx.clone();
    turn.run = Some(Run::start(
        provider,
        Setup {
            system: u.system.clone(),
            tools: turn.layer.agent_tools(),
            history,
            request: again,
            attachments: Vec::new(),
            host: None,
            wake: Arc::new(move || wake.request_repaint()),
            max_steps: left,
        },
    ));
    turn.open_text = false;
    note(agent, "The checks fail; the agent is trying again.", false);
}

/// The model's text: appended to what it was saying, or a new item.
fn text(agent: &mut AgentPanel, turn: &mut Turn, piece: &str) {
    turn.said.push_str(piece);
    if turn.open_text
        && let Some(Item::Agent { text, .. }) = agent.items.last_mut()
    {
        text.push_str(piece);
        return;
    }
    agent.items.push(Item::Agent {
        text: piece.to_owned(),
        plan: !turn.seen_card,
    });
    turn.open_text = true;
}

/// Runs a tool call of the model on the open transaction and makes its card.
fn call(
    agent: &mut AgentPanel,
    turn: &mut Turn,
    model: &mut Model,
    id: &str,
    tool: &str,
    arguments: Value,
) {
    turn.open_text = false;
    turn.seen_card = true;
    let Some((result, mut card)) = execute(&mut turn.layer, model, tool, &arguments) else {
        return;
    };
    card.step = card.changes.then(|| {
        turn.executed.push((tool.to_owned(), arguments));
        turn.executed.len() - 1
    });
    agent.items.push(Item::Card(card));
    if let Some(run) = &turn.run {
        run.answer(id, result);
    }
}

/// Runs a tool on the open transaction, shows what it changed, and describes it as a card.
pub(super) fn execute(
    layer: &mut ToolLayer,
    model: &mut Model,
    tool: &str,
    arguments: &Value,
) -> Option<(ToolResult, Card)> {
    layer.set_selection(model.selection.to_json());
    let session = model.session.as_mut()?;
    let result = layer.call_open(session, tool, arguments.clone());
    let changes = !result.is_error && layer.tool(tool).is_some_and(|t| t.mutating);
    let label = session
        .bus()
        .registry()
        .commands()
        .find(|c| tool_name(&c.id) == tool)
        .map_or_else(|| humanise(tool), |c| c.label.clone());
    if changes {
        model.show_document();
        model.revision += 1;
        if model.selected_row().is_none() {
            model.selected = None;
        }
    }
    let card = Card {
        tool: tool.to_owned(),
        label,
        arguments: short(arguments),
        error: result.is_error.then(|| error_text(&result)),
        changes,
        step: None,
    };
    Some((result, card))
}

/// `feature_schema` as `Feature schema`.
fn humanise(tool: &str) -> String {
    let words = tool.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The error of a failed call, for its card.
fn error_text(result: &ToolResult) -> String {
    result.value["error"]
        .as_str()
        .map_or_else(|| result.value.to_string(), str::to_owned)
}

/// Commits the proposal as one undo step.
fn accept(agent: &mut AgentPanel, model: &mut Model) {
    let Some(turn) = agent.turn.take_if(|t| t.reviewing()) else {
        return;
    };
    let Some(session) = model.session.as_mut() else {
        return;
    };
    let had: Vec<_> = session
        .bus()
        .committed()
        .project
        .assemblies()
        .map(|a| a.id.clone())
        .collect();
    match session.commit() {
        Ok(done) => {
            // An assembly the agent made is shown: a project with parts would not show it.
            let made = session
                .bus()
                .committed()
                .project
                .assemblies()
                .find(|a| !had.contains(&a.id))
                .map(|a| a.id.clone());
            if made.is_some() {
                session.view_assembly(made);
            }
            restore(model, true);
            model.notice = Some(Notice {
                text: format!("Accepted: {}", done.label),
                error: false,
            });
            note(
                agent,
                "Accepted. It is one step in the undo history.",
                false,
            );
            remember(agent, &turn, "accepted by the user");
        }
        Err(e) => {
            note(agent, &e.to_string(), true);
            agent.turn = Some(turn);
        }
    }
}

/// Drops the proposal (and stops the request if it still runs).
fn finish(agent: &mut AgentPanel, model: &mut Model, words: &str, outcome: &str) {
    let Some(turn) = agent.turn.take() else {
        return;
    };
    if let Some(run) = &turn.run {
        run.stop();
    }
    if let Some(session) = model.session.as_mut() {
        let _ = session.abort();
    }
    restore(model, true);
    note(agent, words, false);
    remember(agent, &turn, outcome);
}

/// Ends an unattended request, `why` in words with the state of the checks: what it changed
/// becomes one entry on a new
/// branch and the document stays as it was. If the branch cannot be written, the change
/// waits for Accept or Reject like any other, so that it is not lost.
fn keep_on_branch(agent: &mut AgentPanel, model: &mut Model, why: &str) {
    let Some(mut turn) = agent.turn.take() else {
        return;
    };
    if let Some(run) = turn.run.take() {
        run.stop();
    }
    let Some(session) = model.session.as_mut() else {
        return;
    };
    let changed = session.bus().open_label().is_some()
        && session.bus().working() != session.bus().committed();
    if !changed {
        agent.turn = Some(turn);
        finish(
            agent,
            model,
            &format!("{why} No change to the model."),
            "no change",
        );
        return;
    }
    let proposal = session.working_snapshot();
    let report = session.rebuild();
    if let Some(u) = turn.unattended.as_mut() {
        u.engineer
            .see_assemblies(assembly_findings(session, u.assembly_from));
    }
    let why = match turn.unattended.as_mut() {
        Some(u) => format!(
            "{why} {}",
            u.engineer.checks(&proposal.project, &report).summary()
        ),
        None => why.to_owned(),
    };
    let kept = session.branches().and_then(|branches| {
        let name = unattended::branch_name(branches.iter().map(|b| b.name.as_str()));
        session.commit_to_branch(&name, &turn.label, &proposal)?;
        Ok(name)
    });
    match kept {
        Ok(name) => {
            let words = format!(
                "{why} The result is on branch {name}; your model is as it was. \
                 Compare and merge it in Versions."
            );
            agent.turn = Some(turn);
            finish(agent, model, &words, &format!("kept on branch {name}"));
        }
        Err(e) => {
            note(
                agent,
                &format!("{why} The branch could not be written: {e}"),
                true,
            );
            turn.unattended = None;
            model.agent_running = false;
            agent.turn = Some(turn);
        }
    }
}

/// What the model is told about this request next time: what was asked, what the agent said
/// and what the person did with it. Its tool calls are not kept: the model reads the model
/// tree again, and the ids in old results would be stale after a rejection.
fn remember(agent: &mut AgentPanel, turn: &Turn, outcome: &str) {
    let said = turn.said.trim();
    let mut asked = Message {
        role: Role::User,
        content: turn.attachments.iter().map(Attachment::block).collect(),
    };
    asked.content.extend(Message::user(&turn.request).content);
    agent.history.push(asked);
    agent
        .history
        .push(Message::assistant(&format!("{said}\n\n[{outcome}]")));
    let extra = agent.history.len().saturating_sub(HISTORY);
    agent.history.drain(..extra);
    trim_history(&mut agent.history, 0);
}

/// The model as the session has it: ids random again, nothing open, the view rebuilt.
pub(super) fn restore(model: &mut Model, rebuild: bool) {
    model.agent_open = None;
    let Some(session) = model.session.as_mut() else {
        return;
    };
    session.use_ids(Box::new(RandomIds));
    if rebuild {
        model.show_document();
        model.revision += 1;
        if model.selected_row().is_none() {
            model.selected = None;
        }
    }
}

/// Takes back change number `step` and the ones after it.
fn undo_from(agent: &mut AgentPanel, model: &mut Model, step: usize) {
    let Some(turn) = agent.turn.as_mut().filter(|t| t.reviewing()) else {
        return;
    };
    let Some(session) = model.session.as_mut() else {
        return;
    };
    let keep: Vec<(String, Value)> = turn.executed.iter().take(step).cloned().collect();
    let _ = session.abort();
    if session.begin(Actor::Agent, &turn.label).is_err() {
        return;
    }
    let replay = turn
        .ids
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    session.use_ids(Box::new(TurnIds {
        log: Arc::clone(&turn.ids),
        replay,
        at: 0,
    }));
    for (tool, arguments) in keep {
        turn.layer.call_open(session, &tool, arguments);
    }
    turn.executed.truncate(step);
    let cut_at = agent
        .items
        .iter()
        .position(|i| matches!(i, Item::Card(c) if c.step == Some(step)));
    if let Some(at) = cut_at {
        agent.items.truncate(at);
    }
    model.show_document();
    model.revision += 1;
    if model.selected_row().is_none() {
        model.selected = None;
    }
    note(
        agent,
        &format!("Undid change {} and what came after it.", step + 1),
        false,
    );
}
