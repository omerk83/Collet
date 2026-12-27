//! Design concepts from an idea (Block 6, 16-2): the flow and the compare window.
//!
//! "Offer concepts" asks the model for its questions (no tools). "Build concepts" then runs
//! one request per concept, each in its own transaction on the model as it is: the tree and
//! the view show it being built, its work is checked like an unattended run's, it is kept on
//! a branch `concept-N`, and the transaction is dropped. The document never changes until
//! the person takes a concept, which is one undo step.

use collet_core::shown::Shown;
use std::path::PathBuf;
use std::sync::Arc;

use collet_agent::attach::Attachment;
use collet_agent::engineer::{Engineer, Verdict};
use collet_agent::ideate::{self, Brief, CONCEPTS, Measures};
use collet_agent::provider::{Message, ProviderFactory, Stop};
use collet_agent::run::{Event, MAX_STEPS, Run, Setup};
use collet_agent::unattended;
use collet_agent::{AGENT_INSTRUCTIONS, ToolLayer};
use collet_app_core::{Actor, Snapshot};

use eframe::egui;
use serde_json::{Value, json};

use super::turn::{execute, note, restore};
use super::{AgentPanel, Item, PICTURES_ONLY};
use crate::Model;
use crate::actions::Notice;

/// The request when only files are given.
const FROM_FILES: &str = "Design a part from the attached files.";

/// One concept as the compare window shows it.
#[derive(Clone)]
pub struct Concept {
    /// The name the model gave it.
    pub name: String,
    /// What it is good at and what it gives up, in the model's words.
    pub description: String,
    /// The branch that holds it.
    pub branch: String,
    /// Volume, bodies and features of what it built.
    pub measures: Measures,
    /// The checks: features that build, requirements met.
    pub checks: String,
    /// A picture of the model with it (PNG), if one could be drawn.
    pub picture: Option<Vec<u8>>,
    texture: Option<egui::TextureHandle>,
}

/// The concepts last built, and whether their window is open.
#[derive(Clone, Default)]
pub struct Concepts {
    /// In the order they were built.
    pub list: Vec<Concept>,
    /// True while the compare window is shown.
    pub open: bool,
    /// The project they belong to.
    folder: Option<PathBuf>,
    /// The model they started from.
    base: Option<Snapshot>,
    /// The count of history operations when the branches were last looked at.
    seen_ops: u64,
}

/// The flow while it runs.
pub(crate) struct Ideation {
    brief: Brief,
    attachments: Vec<Attachment>,
    factory: Arc<dyn ProviderFactory>,
    folder: Option<PathBuf>,
    /// The request in progress: the questions, or a concept.
    run: Option<Run>,
    /// The concept being built (from 1); 0 for the questions.
    number: usize,
    /// What the model said in this request.
    said: String,
    open_text: bool,
    building: Option<Building>,
}

/// What the concept in progress needs.
struct Building {
    layer: ToolLayer,
    engineer: Engineer,
    /// The rebuild report of the model it started from.
    base: Value,
}

impl Ideation {
    /// True while the model is working (and not while its questions wait).
    pub(crate) fn working(&self) -> bool {
        self.run.is_some()
    }

    /// True while the questions wait for answers.
    pub(crate) fn answering(&self) -> bool {
        self.run.is_none() && self.number == 0
    }
}

/// Asks the model what it needs to know about the idea in the input.
pub(super) fn ask(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context) {
    let idea = match agent.draft.trim() {
        "" if agent.attachments.is_empty() => return,
        "" => FROM_FILES.to_owned(),
        typed => typed.to_owned(),
    };
    if agent.turn.is_some() || agent.ideation.is_some() {
        return;
    }
    let Some(factory) = agent.setup.provider() else {
        return;
    };
    let Some(session) = model.session.as_ref() else {
        note(agent, "No project is open.", true);
        return;
    };
    if session.history().is_none() {
        note(
            agent,
            "Concepts are kept on branches, and this project's history could not be opened.",
            true,
        );
        return;
    }
    if !factory.reads_pdf()
        && let Some(pdf) = agent.attachments.iter().find(|a| a.is_pdf())
    {
        let text = format!("{}: {PICTURES_ONLY}", pdf.name);
        note(agent, &text, true);
        return;
    }
    let attachments = std::mem::take(&mut agent.attachments);
    let shown = if attachments.is_empty() {
        idea.clone()
    } else {
        let names: Vec<_> = attachments.iter().map(|a| a.name.as_str()).collect();
        format!("{idea}\nAttached: {}", names.join(", "))
    };
    let mut ideation = Ideation {
        brief: Brief {
            idea,
            ..Brief::default()
        },
        attachments,
        factory,
        folder: model.folder.clone(),
        run: None,
        number: 0,
        said: String::new(),
        open_text: false,
        building: None,
    };
    let system = ideate::QUESTIONS_SYSTEM.to_owned();
    let request = ideation.brief.idea.clone();
    match start_run(
        &ideation,
        ctx,
        system,
        Vec::new(),
        Vec::new(),
        request,
        true,
    ) {
        Ok(run) => ideation.run = Some(run),
        Err(e) => {
            agent.attachments = ideation.attachments;
            note(agent, &e, true);
            return;
        }
    }
    agent.items.push(Item::User(shown));
    agent.draft.clear();
    agent.ideation = Some(ideation);
}

/// A run for the flow; `with_files` sends the attached files with the request.
fn start_run(
    ideation: &Ideation,
    ctx: &egui::Context,
    system: String,
    tools: Vec<collet_agent::Tool>,
    history: Vec<Message>,
    request: String,
    with_files: bool,
) -> Result<Run, String> {
    let provider = ideation.factory.make()?;
    let attachments = if with_files {
        ideation.attachments.iter().map(Attachment::block).collect()
    } else {
        Vec::new()
    };
    let wake = ctx.clone();
    Ok(Run::start(
        provider,
        Setup {
            system,
            tools,
            history,
            request,
            attachments,
            host: None,
            wake: Arc::new(move || wake.request_repaint()),
            max_steps: MAX_STEPS,
        },
    ))
}

/// The answers are in the input (or not): builds the first concept.
pub(super) fn build(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context) {
    if !agent.ideation.as_ref().is_some_and(Ideation::answering) {
        return;
    }
    if model.editing.is_some() || model.sketch.active() {
        note(agent, "Finish what you are editing first.", true);
        return;
    }
    let Some(session) = model.session.as_ref() else {
        return;
    };
    let answers = agent.draft.trim().to_owned();
    if !answers.is_empty() {
        agent.items.push(Item::User(answers.clone()));
        agent.draft.clear();
    }
    agent.concepts = Concepts {
        list: Vec::new(),
        open: false,
        folder: model.folder.clone(),
        base: Some(session.working_snapshot()),
        seen_ops: model.versions.ops(),
    };
    if let Some(ideation) = agent.ideation.as_mut() {
        ideation.brief.answers = answers;
    }
    next(agent, model, ctx, 1);
}

/// Opens a transaction and starts concept `number`; past the last one, shows them.
fn next(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context, number: usize) {
    let Some(mut ideation) = agent.ideation.take() else {
        return;
    };
    let Some(session) = model.session.as_mut() else {
        return;
    };
    if number > CONCEPTS {
        done(agent);
        return;
    }
    let base = session.rebuild();
    let project = session.working_snapshot().project;
    let mut engineer = Engineer::new(&project);
    engineer.ignore_failures_of(&project, &base);
    let label = format!("Agent: concept {number}");
    if let Err(e) = session.begin(Actor::Agent, &label) {
        note(agent, &e.to_string(), true);
        done(agent);
        return;
    }
    let mut layer = ToolLayer::for_window(session);
    layer.set_origin("agent");
    if let Some(web) = agent.setup.web_config() {
        layer = layer.with_web(web);
    }
    let earlier: Vec<_> = agent
        .concepts
        .list
        .iter()
        .map(|c| (c.name.clone(), c.description.clone()))
        .collect();
    let request = ideate::request(&ideation.brief, number, &earlier);
    let system = format!(
        "{AGENT_INSTRUCTIONS}{}{}",
        unattended::ADDENDUM,
        ideate::ADDENDUM
    );
    match start_run(
        &ideation,
        ctx,
        system,
        layer.agent_tools(),
        Vec::new(),
        request,
        true,
    ) {
        Ok(run) => ideation.run = Some(run),
        Err(e) => {
            let _ = session.abort();
            note(agent, &e, true);
            done(agent);
            return;
        }
    }
    model.agent_open = Some(label);
    note(
        agent,
        &format!("Building concept {number} of {CONCEPTS}…"),
        false,
    );
    ideation.number = number;
    ideation.said.clear();
    ideation.open_text = false;
    ideation.building = Some(Building {
        layer,
        engineer,
        base,
    });
    agent.ideation = Some(ideation);
}

/// Ends the flow and opens the compare window if anything was built.
fn done(agent: &mut AgentPanel) {
    agent.ideation = None;
    let built = agent.concepts.list.len();
    if built == 0 {
        note(
            agent,
            "No concept was built. Your model is as it was.",
            false,
        );
    } else {
        agent.concepts.open = true;
        note(
            agent,
            &format!(
                "{built} concept(s) to compare, each on its own branch. Your model is as it was."
            ),
            false,
        );
    }
}

/// Stops the flow: the concept in progress is dropped, the finished ones stay.
pub(super) fn stop(agent: &mut AgentPanel, model: &mut Model) {
    let Some(ideation) = agent.ideation.take() else {
        return;
    };
    if let Some(run) = &ideation.run {
        run.stop();
    }
    if ideation.building.is_some() {
        if let Some(session) = model.session.as_mut() {
            let _ = session.abort();
        }
        restore(model, true);
    }
    if agent.concepts.list.is_empty() || ideation.number == 0 {
        note(agent, "Stopped. Your model is as it was.", false);
    } else {
        done(agent);
    }
}

/// Takes in the events of the flow's request.
pub(super) fn poll(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context) {
    let Some(mut ideation) = agent.ideation.take() else {
        return;
    };
    if ideation.folder != model.folder {
        if let Some(run) = &ideation.run {
            run.stop();
        }
        if ideation.building.is_some() {
            model.agent_open = None;
        }
        agent.concepts = Concepts::default();
        note(
            agent,
            "The project was closed; the concepts were dropped.",
            true,
        );
        return;
    }
    while let Some(event) = ideation.run.as_ref().and_then(Run::poll) {
        match event {
            Event::Text(piece) => text(agent, &mut ideation, &piece),
            Event::Call {
                id,
                tool,
                arguments,
            } => {
                ideation.open_text = false;
                let Some(building) = ideation.building.as_mut() else {
                    // The questions step has no tools.
                    if let Some(run) = &ideation.run {
                        run.answer(
                            &id,
                            collet_agent::ToolResult::error("refused", "Ask in words only."),
                        );
                    }
                    continue;
                };
                if let Some((result, card)) = execute(&mut building.layer, model, &tool, &arguments)
                {
                    agent.items.push(Item::Card(card));
                    if let Some(run) = &ideation.run {
                        run.answer(&id, result);
                    }
                }
            }
            Event::HostCall { .. } => {}
            Event::Done { stop, history } => {
                ideation.run = None;
                if ideation.number == 0 {
                    ideation.brief.questions = ideation.said.trim().to_owned();
                    break;
                }
                if stop == Stop::MaxTokens {
                    note(agent, "The agent ran out of room mid-answer.", true);
                }
                agent.ideation = Some(ideation);
                check(agent, model, ctx, history);
                return;
            }
            Event::OutOfSteps => {
                ideation.run = None;
                note(agent, "This concept took too many steps.", true);
                agent.ideation = Some(ideation);
                keep(agent, model, ctx);
                return;
            }
            Event::Failed(message) => {
                if message.contains("refused the request (401)") {
                    agent.items.push(Item::KeyRefused);
                } else {
                    note(agent, &message, true);
                }
                if ideation.number == 0 {
                    // The files go back to the input, to be sent again or taken off.
                    agent.attachments.append(&mut ideation.attachments);
                    agent.draft = ideation.brief.idea;
                    return;
                }
                agent.ideation = Some(ideation);
                stop(agent, model);
                return;
            }
        }
    }
    agent.ideation = Some(ideation);
}

/// Appends the model's text to what it was saying, or starts a new item.
fn text(agent: &mut AgentPanel, ideation: &mut Ideation, piece: &str) {
    if !ideation.open_text && !ideation.said.is_empty() {
        // Another message: a paragraph of its own, so that the name stays on its line.
        ideation.said.push_str("\n\n");
    }
    ideation.said.push_str(piece);
    if ideation.open_text
        && let Some(Item::Agent { text, .. }) = agent.items.last_mut()
    {
        text.push_str(piece);
        return;
    }
    agent.items.push(Item::Agent {
        text: piece.to_owned(),
        plan: false,
    });
    ideation.open_text = true;
}

/// The model is done with a concept: what fails goes back to it, otherwise it is kept.
fn check(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context, history: Vec<Message>) {
    let Some(mut ideation) = agent.ideation.take() else {
        return;
    };
    let (Some(building), Some(session)) = (ideation.building.as_mut(), model.session.as_mut())
    else {
        return;
    };
    let report = session.rebuild();
    let project = session.working_snapshot().project;
    if let Verdict::Retry(again) = building.engineer.judge(&project, &report) {
        let system = format!(
            "{AGENT_INSTRUCTIONS}{}{}",
            unattended::ADDENDUM,
            ideate::ADDENDUM
        );
        let tools = building.layer.agent_tools();
        match start_run(&ideation, ctx, system, tools, history, again, false) {
            Ok(run) => {
                ideation.run = Some(run);
                ideation.open_text = false;
                note(agent, "The checks fail; the agent is trying again.", false);
                agent.ideation = Some(ideation);
                return;
            }
            Err(e) => note(agent, &e, true),
        }
    }
    agent.ideation = Some(ideation);
    keep(agent, model, ctx);
}

/// Keeps the concept in progress on a branch, drops the transaction and goes on.
fn keep(agent: &mut AgentPanel, model: &mut Model, ctx: &egui::Context) {
    let Some(mut ideation) = agent.ideation.take() else {
        return;
    };
    let number = ideation.number;
    let (Some(mut building), Some(session)) = (ideation.building.take(), model.session.as_mut())
    else {
        return;
    };
    let changed = session.bus().open_label().is_some()
        && session.bus().working() != session.bus().committed();
    let mut failed = None;
    if changed {
        let proposal = session.working_snapshot();
        let report = session.rebuild();
        let name = ideate::name(&ideation.said, number);
        let checks = building
            .engineer
            .checks(&proposal.project, &report)
            .summary();
        // Without a graphics device there is simply no picture.
        let picture = building
            .layer
            .call_open(session, "view_picture", picture_of(&building.base, &report))
            .images
            .into_iter()
            .next()
            .map(|image| image.data);
        let kept = session.branches().and_then(|branches| {
            let branch =
                unattended::free_branch("concept", branches.iter().map(|b| b.name.as_str()));
            session.commit_to_branch(&branch, &format!("Agent: {name}"), &proposal)?;
            Ok(branch)
        });
        match kept {
            Ok(branch) => agent.concepts.list.push(Concept {
                name,
                description: ideate::description(&ideation.said),
                branch,
                measures: ideate::measures(&building.base, &report),
                checks,
                picture,
                texture: None,
            }),
            Err(e) => failed = Some(format!("The branch could not be written: {e}")),
        }
    } else {
        note(
            agent,
            &format!("Concept {number} built nothing and was left out."),
            false,
        );
    }
    let _ = session.abort();
    restore(model, true);
    agent.ideation = Some(ideation);
    if let Some(text) = failed {
        note(agent, &text, true);
        done(agent);
        return;
    }
    next(agent, model, ctx, number + 1);
}

/// What the picture shows: the one part the concept made or changed, so that the rest of
/// the model does not hide it; everything if there are several.
fn picture_of(base: &Value, report: &Value) -> Value {
    match ideate::changed_parts(base, report).as_slice() {
        [part] => json!({ "part": part }),
        _ => json!({}),
    }
}

/// Makes the model the concept `index`, as one undo step.
pub(super) fn take(agent: &mut AgentPanel, model: &mut Model, index: usize) {
    if agent.turn.is_some() || agent.ideation.is_some() {
        note(agent, "Finish the agent's current request first.", true);
        return;
    }
    if model.editing.is_some() || model.sketch.active() {
        note(agent, "Finish what you are editing first.", true);
        return;
    }
    if agent.concepts.folder != model.folder {
        return;
    }
    let Some(concept) = agent.concepts.list.get(index) else {
        return;
    };
    let Some(session) = model.session.as_mut() else {
        return;
    };
    let (name, branch) = (concept.name.clone(), concept.branch.clone());
    match session.take_branch(&branch, &format!("Use concept: {name}")) {
        Ok(()) => {
            restore(model, true);
            agent.concepts.open = false;
            model.notice = Some(Notice {
                text: format!("Using the concept \"{name}\""),
                error: false,
            });
            note(
                agent,
                &format!("Your model is now \"{name}\". Undo brings the earlier one back."),
                false,
            );
        }
        Err(e) => note(agent, &e.to_string(), true),
    }
}

/// Drops the concepts whose branch was deleted in the Versions panel.
pub(super) fn prune(agent: &mut AgentPanel, model: &Model) {
    let ops = model.versions.ops();
    let concepts = &mut agent.concepts;
    if concepts.seen_ops == ops || concepts.folder != model.folder {
        return;
    }
    let Some(Ok(branches)) = model.session.as_ref().map(|s| s.branches()) else {
        return;
    };
    concepts.seen_ops = ops;
    concepts
        .list
        .retain(|c| branches.iter().any(|b| b.name == c.branch));
    concepts.open &= !concepts.list.is_empty();
}

/// The compare window: one column per concept.
pub(super) fn window(ctx: &egui::Context, agent: &mut AgentPanel, model: &Model) {
    if !agent.concepts.open || agent.concepts.folder != model.folder {
        return;
    }
    let busy = agent.turn.is_some() || agent.ideation.is_some();
    let shown = Shown(model.length_unit());
    let changed = model
        .session
        .as_ref()
        .is_some_and(|s| Some(s.working_snapshot()) != agent.concepts.base);
    let mut open = true;
    let mut chosen = None;
    egui::Window::new("Compare concepts")
        .open(&mut open)
        .collapsible(true)
        .default_width(800.0)
        .default_pos([40.0, 80.0])
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            if changed {
                ui.label(
                    "The model has changed since these were made. Using one replaces it; \
                     Undo brings it back.",
                );
            }
            egui::ScrollArea::both().show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for (index, concept) in agent.concepts.list.iter_mut().enumerate() {
                        ui.group(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(230.0);
                                if column(ui, concept, busy, shown) {
                                    chosen = Some(index);
                                }
                            });
                        });
                    }
                });
            });
        });
    agent.concepts.open = open;
    if let Some(index) = chosen {
        agent.intent = Some(super::Intent::UseConcept(index));
    }
}

/// One concept; true if its button was clicked.
fn column(ui: &mut egui::Ui, concept: &mut Concept, busy: bool, shown: Shown) -> bool {
    ui.heading(&concept.name);
    if concept.texture.is_none()
        && let Some(picture) = &concept.picture
        && let Ok(image) = image::load_from_memory(picture)
    {
        let image = image.to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        concept.texture = Some(ui.ctx().load_texture(
            format!("concept {}", concept.branch),
            egui::ColorImage::from_rgba_unmultiplied(size, &image),
            egui::TextureOptions::LINEAR,
        ));
    }
    match &concept.texture {
        Some(texture) => {
            ui.add(egui::Image::new(texture).max_width(230.0));
        }
        None => {
            ui.label(egui::RichText::new("No picture").weak());
        }
    }
    let m = &concept.measures;
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    ui.label(format!(
        "{}, {}, {}",
        shown.volume(m.volume, 0),
        plural(m.bodies, "body", "bodies"),
        plural(m.features, "feature", "features")
    ));
    ui.label(&concept.checks);
    ui.label(&concept.description);
    ui.label(egui::RichText::new(format!("Branch {}", concept.branch)).weak());
    ui.add_enabled(!busy, egui::Button::new(format!("Use {}", concept.name)))
        .clicked()
}
