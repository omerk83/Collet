//! The Agent panel: the conversation with the agent, built into the window (stage A1).
//!
//! The panel is a header with the agent's status, two tabs (Chat and Tests), the
//! conversation, and an input with a button at the bottom. What it shows is [`AgentPanel`], a
//! view-model; `turn` runs a request: the model's tool calls become command cards and one
//! open transaction on the project's session (ADR-0005), which the person accepts or rejects
//! as a whole, or stops. `setup` keeps the model and the API key (the OS keychain only), and
//! `tests_tab` runs the plain-language scripts of `tests/pilot` through the pilot.
//!
//! The agent builds features in the tree and nothing else: the tools it is offered are the
//! command registry's, and its system prompt says so. An external chat drives the window
//! through `collet-mcp` and the window's local endpoint (`serve`) as before: the header then
//! says who is connected, the panel lists its calls, and Stop refuses further calls until
//! Allow.

mod concepts;
mod review;
pub(crate) mod setup;
mod tests_tab;
mod turn;

use std::path::PathBuf;
use std::sync::Arc;

use collet_agent::attach::{Attachment, MAX_FILES, MAX_TOTAL};
use collet_agent::provider::{Message, ProviderFactory};
pub use collet_agent::unattended::Budget;
use eframe::egui;

pub use concepts::Concept;
pub use tests_tab::{Pilots, Script, StepResult, Tests, Verdict};
pub(crate) use turn::{end_unattended, pump};

use crate::Model;

/// Whether there is an agent to talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    /// No agent behind the panel: no model or no key yet.
    #[default]
    NotConnected,
    /// An agent is connected and waiting for a request.
    Ready,
    /// The agent is working on a request.
    Working,
    /// The agent has finished and its change waits for Accept or Reject.
    Review,
}

impl Status {
    /// The words in the panel's header.
    pub fn name(self) -> &'static str {
        match self {
            Status::NotConnected => "Not connected",
            Status::Ready => "Ready",
            Status::Working => "Working",
            Status::Review => "Review the change",
        }
    }
}

/// One tool call of an external chat, as the panel lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The client's name, such as `claude-ai`.
    pub client: String,
    /// The tool, such as `feature_create`.
    pub tool: String,
    /// The arguments, shortened for one line.
    pub arguments: String,
    /// `None` if it worked, otherwise why not.
    pub error: Option<String>,
}

/// One command the agent ran, as a card in the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The tool, such as `feature_create`.
    pub tool: String,
    /// What it did, in the registry's words, such as `Create feature`.
    pub label: String,
    /// The arguments, shortened for one line.
    pub arguments: String,
    /// `None` if it worked, otherwise why not.
    pub error: Option<String>,
    /// True if it changed the model (and so can be undone).
    pub changes: bool,
    /// Which change this was among the request's changes; `None` if it changed nothing.
    pub step: Option<usize>,
}

/// One entry of the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// What the person asked.
    User(String),
    /// What the agent said; `plan` for the first words of a request, before any command.
    Agent {
        /// The text, streamed in.
        text: String,
        /// True if it states the plan.
        plan: bool,
    },
    /// A command the agent ran.
    Card(Card),
    /// What the panel says itself: stopped, rejected, a failure.
    Note {
        /// The words.
        text: String,
        /// True if something went wrong.
        error: bool,
    },
    /// The model service refused the key: the note comes with a button for the settings.
    KeyRefused,
}

/// What the panel says when the service answers 401.
pub const KEY_REFUSED: &str = "The API key was refused.";

/// The two tabs of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    /// The conversation.
    #[default]
    Chat,
    /// The test scripts.
    Tests,
}

/// What a click in the panel asks for; `turn` carries it out between frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Intent {
    Send,
    /// Send, and run unattended: the result goes to a branch.
    SendUnattended,
    /// Choose files to attach to the next request.
    Attach,
    Stop,
    /// Ask about an idea, to offer design concepts for it.
    Ideas,
    /// The questions are answered (or left): build the concepts.
    BuildConcepts,
    /// Make the model the concept with this index.
    UseConcept(usize),
    Accept,
    Reject,
    /// Take back this card and the ones after it.
    Undo(usize),
    /// Run the test script with this index.
    RunScript(usize),
}

/// What the Agent panel shows.
pub struct AgentPanel {
    /// Whether there is an agent to talk to.
    pub status: Status,
    /// The conversation so far, oldest first.
    pub items: Vec<Item>,
    /// What is typed in the input and not sent yet.
    pub draft: String,
    /// The files that go with the next request.
    pub attachments: Vec<Attachment>,
    /// True while the window serves its project to external chats.
    pub serving: bool,
    /// The external chats connected now, by name.
    pub clients: Vec<String>,
    /// Their calls, oldest first.
    pub calls: Vec<Call>,
    /// True after Stop: calls are refused until Allow.
    pub stopped: bool,
    /// The tab shown.
    pub tab: Tab,
    /// The test scripts and what the last run found.
    pub tests: Tests,
    /// Who answers, and with what key.
    pub(crate) setup: setup::Setup,
    /// The request in progress or waiting for review.
    pub(crate) turn: Option<turn::Turn>,
    /// Design concepts being asked about or built.
    pub(crate) ideation: Option<concepts::Ideation>,
    /// The concepts last built.
    pub concepts: concepts::Concepts,
    /// The conversation as the model next sees it: what was asked and what came of it.
    pub(crate) history: Vec<Message>,
    /// What a click asked for.
    pub(crate) intent: Option<Intent>,
}

impl Default for AgentPanel {
    fn default() -> AgentPanel {
        AgentPanel {
            status: Status::NotConnected,
            items: Vec::new(),
            draft: String::new(),
            attachments: Vec::new(),
            serving: false,
            clients: Vec::new(),
            calls: Vec::new(),
            stopped: false,
            tab: Tab::Chat,
            tests: Tests::default(),
            setup: setup::Setup::default(),
            turn: None,
            ideation: None,
            concepts: concepts::Concepts::default(),
            history: Vec::new(),
            intent: None,
        }
    }
}

/// The longest arguments the log shows, in characters.
const SHORT: usize = 60;

/// `arguments` as compact JSON on one line, cut in the middle to [`SHORT`] characters, so
/// that the end of a long path still shows.
pub fn short(arguments: &serde_json::Value) -> String {
    let text = if arguments.is_null() {
        String::new()
    } else {
        arguments.to_string()
    };
    let count = text.chars().count();
    if count <= SHORT {
        return text;
    }
    let head: String = text.chars().take(SHORT / 2).collect();
    let tail: String = text.chars().skip(count - SHORT / 2).collect();
    format!("{head}…{tail}")
}

/// What the conversation area says while it is empty and there is an agent.
pub const ABOUT: &str = "Describe a change and the agent builds it as features in the tree. \
     It states its plan, runs the same commands as the ribbon and the palette, checks the \
     result by measuring it, and shows the change for you to accept or reject.";

/// What the conversation area says while there is no agent yet.
pub const NOT_CONNECTED: &str = "The agent builds and changes the model from a conversation, \
     as features in the tree that you can edit afterwards. To start, enter your Anthropic API \
     key and choose a model in the agent's settings.";

/// Why a PDF cannot go to this model.
pub const PICTURES_ONLY: &str =
    "this model reads pictures, not PDF files. Attach the page as a picture, or choose Claude.";

/// The line on driving Collet from a chat outside the window.
pub const MCP: &str = "An external chat such as Claude Desktop or Claude Code can also drive \
     Collet through its MCP server: see docs/mcp.md.";

/// What "Run unattended" does.
pub const UNATTENDED: &str = "The agent works on its own, sent back to its work while a \
     feature fails or a requirement is not met, until it passes or its budget is spent. The \
     result is kept on a new branch. Your model is not changed: compare and \
     merge the branch in Versions. With Claude, every step costs money.";

/// What "Offer concepts" does.
pub const CONCEPTS: &str = "Describe an idea (or attach a sketch or photo). The agent asks \
     what it needs to know, then builds three concepts, each on its own branch, for you to \
     compare. Your model is not changed until you take one. With Claude, every step costs money.";

/// The hint while the agent's questions wait.
pub const ANSWER_HINT: &str = "Answer the questions, or leave empty to let the agent choose…";

/// The hint in the empty input.
pub const HINT: &str = "Describe a change to the model…";

impl AgentPanel {
    /// True once after Attach was clicked: the window asks for the files.
    pub(crate) fn wants_files(&mut self) -> bool {
        self.intent.take_if(|i| *i == Intent::Attach).is_some()
    }

    /// True if something can be typed into the input.
    pub fn can_type(&self) -> bool {
        self.status == Status::Ready
    }

    /// Allows unattended runs with `budget`, as the settings dialog does.
    pub fn allow_unattended(&mut self, budget: Budget) {
        self.setup.unattended = true;
        self.setup.budget = budget;
        self.setup.unattended_saved = Some(budget);
    }

    /// True while an unattended run has not ended.
    pub fn unattended_running(&self) -> bool {
        self.turn.as_ref().is_some_and(turn::Turn::unattended)
    }

    /// True if Send would send the draft.
    pub fn can_send(&self) -> bool {
        self.can_type() && (!self.draft.trim().is_empty() || !self.attachments.is_empty())
    }

    /// Attaches the files at `paths` to the next request; a file that cannot go says why in
    /// the conversation.
    pub fn attach(&mut self, paths: &[PathBuf]) {
        let pictures_only = self.setup.pictures_only();
        for path in paths {
            let taken: usize = self.attachments.iter().map(|a| a.bytes().len()).sum();
            let added = Attachment::load(path).and_then(|file| {
                if self.attachments.len() >= MAX_FILES {
                    Err(format!("A request takes at most {MAX_FILES} files."))
                } else if file.is_pdf() && pictures_only {
                    Err(format!("{}: {PICTURES_ONLY}", file.name))
                } else if taken + file.bytes().len() > MAX_TOTAL {
                    Err(format!(
                        "{}: the attached files would be more than {} MB together.",
                        file.name,
                        MAX_TOTAL >> 20
                    ))
                } else {
                    Ok(file)
                }
            });
            match added {
                Ok(file) if self.attachments.contains(&file) => {}
                Ok(file) => self.attachments.push(file),
                Err(text) => self.items.push(Item::Note { text, error: true }),
            }
        }
    }

    /// The words in the header: who is connected, or the agent's status.
    pub fn header(&self) -> String {
        if self.clients.is_empty() {
            self.status.name().to_owned()
        } else {
            format!("Connected: {}", self.clients.join(", "))
        }
    }

    /// The commands the agent has run in the request on screen, in order.
    pub fn cards(&self) -> Vec<&Card> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Card(card) => Some(card),
                _ => None,
            })
            .collect()
    }

    /// The words the agent has said, joined; for tests.
    pub fn agent_text(&self) -> String {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Agent { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The agent this build talks to unless told otherwise. Unlike a test's, it reads the
    /// key from the OS keychain, so only a window with a settings file asks for it.
    pub fn use_keychain(&mut self, settings: &std::path::Path) {
        self.setup.use_keychain(settings);
        self.refresh();
    }

    /// How many models the last server check found, and the local model's name as typed.
    pub fn checked_models(&self) -> (usize, &str) {
        (self.setup.found_models(), &self.setup.ollama_model)
    }

    /// As [`AgentPanel::use_keychain`] with other places for the keys (a test's memory).
    pub fn use_keys(
        &mut self,
        settings: &std::path::Path,
        claude: Arc<dyn collet_agent::keys::KeyStore>,
        ollama: Arc<dyn collet_agent::keys::KeyStore>,
    ) {
        self.setup.use_keys(settings, claude, ollama);
        self.refresh();
    }

    /// Who answers, as the panel names it (`Claude · claude-opus-5-5`, `Ollama · qwen3:8b`).
    pub fn provider_name(&self) -> Option<String> {
        self.setup.provider_name()
    }

    /// Answers with `provider` from now on (tests drive the panel with a scripted one).
    pub fn use_provider(&mut self, provider: Arc<dyn ProviderFactory>) {
        self.setup.use_provider(provider);
        self.refresh();
    }

    /// Sets the status from what the panel has: a request, a change to review, a provider.
    pub(crate) fn refresh(&mut self) {
        self.status = match &self.turn {
            Some(turn) if turn.reviewing() => Status::Review,
            Some(_) => Status::Working,
            None if self
                .ideation
                .as_ref()
                .is_some_and(concepts::Ideation::working) =>
            {
                Status::Working
            }
            None if self.tests.busy() => Status::Working,
            None if self.setup.ready() => Status::Ready,
            None => Status::NotConnected,
        };
    }
}

/// Draws the panel.
pub(crate) fn panel(ui: &mut egui::Ui, agent: &mut AgentPanel, model: &Model) {
    egui::Frame::NONE
        .inner_margin(6.0)
        .show(ui, |ui| contents(ui, agent, model));
}

/// The header, the tabs, and the tab's content from the top down.
fn contents(ui: &mut egui::Ui, agent: &mut AgentPanel, model: &Model) {
    // A status is short and sits at the right; a list of chats may be long, so it wraps.
    if agent.clients.is_empty() {
        ui.horizontal(|ui| {
            ui.heading("Agent");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(agent.header()).weak());
            });
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Agent");
            ui.label(egui::RichText::new(agent.header()).weak());
        });
    }
    if agent.serving {
        external(ui, agent);
    }
    // Wrapped, not aligned to both sides: in a narrow panel the two would cover each other.
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut agent.tab, Tab::Chat, "Chat");
        ui.selectable_value(&mut agent.tab, Tab::Tests, "Tests");
        if ui.button("Agent settings…").clicked() {
            agent.setup.open = true;
        }
    });
    ui.separator();
    if agent.status == Status::Review && agent.tab == Tab::Chat {
        review::show(ui, model);
    }
    match agent.tab {
        Tab::Chat => chat(ui, agent),
        Tab::Tests => tests_tab::tab(ui, agent, model),
    }
    concepts::window(ui.ctx(), agent, model);
}

/// The panel width under which the buttons below the input take two rows.
const NARROW: f32 = 250.0;

fn unattended(ui: &mut egui::Ui, agent: &mut AgentPanel, can_send: bool) {
    if ui
        .add_enabled(can_send, egui::Button::new("Run unattended"))
        .on_hover_text(UNATTENDED)
        .clicked()
    {
        agent.intent = Some(Intent::SendUnattended);
    }
}

/// The conversation with the input and the buttons below it.
fn chat(ui: &mut egui::Ui, agent: &mut AgentPanel) {
    let answering = agent.ideation.as_ref().is_some_and(|i| i.answering());
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        // From the bottom up: the buttons, the input, then the conversation in what is left.
        let can_send = agent.can_send();
        let can_type = agent.can_type();
        let status = agent.status;
        if answering && !matches!(status, Status::Working | Status::Review) {
            ui.horizontal(|ui| {
                if ui.button("Build concepts").clicked() {
                    agent.intent = Some(Intent::BuildConcepts);
                }
                if ui.button("Cancel concepts").clicked() {
                    agent.intent = Some(Intent::Stop);
                }
            });
        }
        // A wrapped row would grow downwards out of the panel here, so in a narrow one
        // "Run unattended" gets a row of its own.
        let budget = agent.setup.unattended_budget().is_some();
        let narrow = ui.available_width() < NARROW;
        let offers_run =
            budget && !answering && matches!(status, Status::Ready | Status::NotConnected);
        if offers_run && narrow {
            ui.horizontal(|ui| unattended(ui, agent, can_send));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(can_type, egui::Button::new("Attach…"))
                .on_hover_text(
                    "Photos, sketches or drawing PDFs of the part. You can also drop them here.",
                )
                .clicked()
            {
                agent.intent = Some(Intent::Attach);
            }
            match status {
                Status::Working => {
                    if ui.button("Stop agent").clicked() {
                        agent.intent = Some(Intent::Stop);
                    }
                }
                Status::Review => {
                    if ui.button("Accept").clicked() {
                        agent.intent = Some(Intent::Accept);
                    }
                    if ui.button("Reject").clicked() {
                        agent.intent = Some(Intent::Reject);
                    }
                }
                // On a row of their own, below.
                _ if answering => {}
                _ => {
                    if ui
                        .add_enabled(can_send, egui::Button::new("Send"))
                        .clicked()
                    {
                        agent.intent = Some(Intent::Send);
                    }
                    if offers_run && !narrow {
                        unattended(ui, agent, can_send);
                    }
                }
            }
        });
        let input = egui::Id::unique("agent-draft");
        // Enter sends and Shift+Enter makes a new line, as in a chat program. The key is
        // taken before the field sees it, so it adds no line.
        if can_type
            && ui.memory(|m| m.has_focus(input))
            && enter_sends(ui.ctx())
            && (can_send || answering)
        {
            agent.intent = Some(if answering {
                Intent::BuildConcepts
            } else {
                Intent::Send
            });
        }
        ui.add_enabled(
            can_type,
            egui::TextEdit::multiline(&mut agent.draft)
                .id(input)
                .hint_text(if answering { ANSWER_HINT } else { HINT })
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        if can_type {
            let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_path_buf())
                    .collect()
            });
            agent.attach(&dropped);
        }
        attached(ui, agent);
        ui.horizontal_wrapped(|ui| {
            if matches!(status, Status::Ready | Status::NotConnected)
                && !answering
                && ui
                    .add_enabled(can_send, egui::Button::new("Offer concepts"))
                    .on_hover_text(CONCEPTS)
                    .clicked()
            {
                agent.intent = Some(Intent::Ideas);
            }
            if !agent.concepts.list.is_empty() && ui.button("Compare concepts").clicked() {
                agent.concepts.open = true;
            }
        });
        ui.separator();
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .stick_to_bottom(true)
                .show(ui, |ui| conversation(ui, agent));
        });
    });
}

/// The files that go with the next request, each with a button that takes it off.
fn attached(ui: &mut egui::Ui, agent: &mut AgentPanel) {
    if agent.attachments.is_empty() {
        return;
    }
    let mut removed = None;
    ui.horizontal_wrapped(|ui| {
        for (index, file) in agent.attachments.iter().enumerate() {
            if ui
                .button(format!("{}  ×", file.name))
                .on_hover_text("Remove this file")
                .clicked()
            {
                removed = Some(index);
            }
        }
    });
    if let Some(index) = removed {
        agent.attachments.remove(index);
    }
}

/// Takes an Enter without Shift from the input; true if there was one.
fn enter_sends(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| {
        let plain = i.key_pressed(egui::Key::Enter) && !i.modifiers.shift;
        plain && i.consume_key(i.modifiers, egui::Key::Enter)
    })
}

/// The line about external chats with Stop or Allow.
fn external(ui: &mut egui::Ui, agent: &mut AgentPanel) {
    ui.horizontal_wrapped(|ui| {
        let (text, button) = if agent.stopped {
            ("Chat calls are stopped.", "Allow")
        } else {
            ("External chats can change this project.", "Stop")
        };
        ui.label(egui::RichText::new(text).weak());
        if ui.button(button).clicked() {
            agent.stopped = !agent.stopped;
        }
    });
}

/// The calls of external chats, newest last.
fn calls(ui: &mut egui::Ui, agent: &AgentPanel) {
    for call in &agent.calls {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&call.tool).strong());
            ui.label(egui::RichText::new(&call.arguments).weak().monospace());
            match &call.error {
                None => ui.label("ok"),
                Some(error) => crate::copy::error(ui, error),
            };
        });
    }
}

/// The conversation, or what the agent does while there is none.
fn conversation(ui: &mut egui::Ui, agent: &mut AgentPanel) {
    if agent.items.is_empty() {
        if !agent.calls.is_empty() {
            calls(ui, agent);
            return;
        }
        ui.add_space(4.0);
        ui.label(if agent.setup.ready() {
            ABOUT
        } else {
            NOT_CONNECTED
        });
        ui.add_space(8.0);
        ui.label(egui::RichText::new(MCP).weak());
        return;
    }
    let reviewing = agent.status == Status::Review;
    let mut undo = None;
    let mut open_settings = false;
    for item in &agent.items {
        match item {
            Item::User(text) => {
                ui.label(egui::RichText::new("You").strong());
                crate::copy::selectable(ui.label(text), text);
            }
            Item::Agent { text, plan } => {
                ui.label(egui::RichText::new(if *plan { "Plan" } else { "Agent" }).strong());
                crate::copy::selectable(ui.label(text), text);
            }
            Item::Card(card) => {
                if let Some(index) = card_row(ui, card, reviewing) {
                    undo = Some(index);
                }
            }
            Item::Note { text, error } => {
                if *error {
                    crate::copy::error(ui, text);
                } else {
                    crate::copy::selectable(ui.label(egui::RichText::new(text).weak()), text);
                }
            }
            Item::KeyRefused => {
                crate::copy::error(ui, KEY_REFUSED);
                if ui.button("Open Agent settings").clicked() {
                    open_settings = true;
                }
            }
        }
        ui.add_space(6.0);
    }
    if let Some(index) = undo {
        agent.intent = Some(Intent::Undo(index));
    }
    if open_settings {
        agent.setup.open = true;
    }
}

/// One command card; the step to undo if its Undo was clicked.
fn card_row(ui: &mut egui::Ui, card: &Card, reviewing: bool) -> Option<usize> {
    let mut undo = None;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&card.label).strong());
            ui.label(egui::RichText::new(&card.arguments).weak().monospace());
        });
        ui.horizontal(|ui| {
            match &card.error {
                None => ui.label("done"),
                Some(error) => crate::copy::error(ui, error),
            };
            if let (Some(step), true) = (card.step, reviewing)
                && ui.small_button("Undo").clicked()
            {
                undo = Some(step);
            }
        });
    });
    undo
}
