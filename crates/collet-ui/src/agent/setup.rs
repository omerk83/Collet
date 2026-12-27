//! Who answers: Claude or a local model (Ollama), the model name, the key, and the settings
//! dialog that sets them.
//!
//! The choice and the names are kept in the settings file (`agent_provider`, `agent_model`,
//! `agent_ollama_model`, `agent_ollama_host`). The keys are kept in the OS keychain by
//! `collet_agent::keys::Keychain` and nowhere else: not in the settings file, not in a
//! project, not in a log. The Anthropic key is needed for Claude; the Ollama key is optional
//! (a server behind a proxy). The text field that takes a key shows dots, and the text is
//! cleared the moment it is saved. A window without a settings file (a test, the pilot) does
//! not touch the keychain at all.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use collet_agent::claude::{ClaudeFactory, DEFAULT_MODEL};
use collet_agent::keys::{ApiKey, KeyStore, Keychain};
use collet_agent::ollama::{self, OllamaFactory, ServerModel};
use collet_agent::provider::ProviderFactory;
use collet_agent::unattended::Budget;
use eframe::egui;
use serde_json::json;

use super::AgentPanel;
use crate::settings::{read_key, write_keys};

/// The settings key of the provider (`claude` or `ollama`).
const PROVIDER_KEY: &str = "agent_provider";
/// The settings key of Claude's model name.
const MODEL_KEY: &str = "agent_model";
/// The settings key of the Ollama model name.
const OLLAMA_MODEL_KEY: &str = "agent_ollama_model";
/// The settings key of the Ollama server's address.
const OLLAMA_HOST_KEY: &str = "agent_ollama_host";

/// The settings key of the Ollama thinking switch (off unless set).
const OLLAMA_THINK_KEY: &str = "agent_ollama_think";

/// The settings key of the short tool list for a local model (on unless set).
const OLLAMA_SHORT_KEY: &str = "agent_ollama_short_tools";

/// The settings key of the web tools switch (off unless set).
const WEB_KEY: &str = "agent_web";
/// The settings key of the SearXNG server's address (empty: DuckDuckGo).
const WEB_SEARCH_URL_KEY: &str = "agent_web_search_url";

/// The settings key of the unattended-runs switch (off unless set), and its budget.
const UNATTENDED_KEY: &str = "agent_unattended";
const STEPS_KEY: &str = "agent_unattended_steps";
const MINUTES_KEY: &str = "agent_unattended_minutes";

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// Claude through the Anthropic API.
    #[default]
    Claude,
    /// A model on this machine (or one's own server) through Ollama.
    Ollama,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::Ollama => "ollama",
        }
    }
}

/// The state of the agent's settings.
#[derive(Default)]
pub struct Setup {
    /// Set to ask for the Agent page of the Options window.
    pub open: bool,
    /// Who answers, as chosen in the dialog (applies on Save).
    pub kind: Kind,
    /// Who answers now.
    active: Kind,
    /// Claude's model name as typed.
    pub model: String,
    /// The Ollama model name as typed.
    pub ollama_model: String,
    /// The Ollama server's address as typed.
    pub ollama_host: String,
    /// True if the local model may think before it answers.
    pub ollama_think: bool,
    /// True if the local model is sent the short tool list.
    pub ollama_short: bool,
    /// True if the agent may search the web (as chosen in the dialog; applies on Save).
    pub web: bool,
    /// The SearXNG server's address as typed; empty for DuckDuckGo.
    pub web_search_url: String,
    /// The web choice as saved.
    web_saved: bool,
    /// True if unattended runs are allowed (as chosen in the dialog; applies on Save).
    pub unattended: bool,
    /// What one may spend.
    pub budget: Budget,
    /// The budget as saved, while unattended runs are allowed; `None` while they are not.
    pub(super) unattended_saved: Option<Budget>,
    /// The key as typed, until it is saved.
    key_input: String,
    /// True while the key is shown in the clear instead of as dots.
    show_key: bool,
    /// What the last Save or Remove said, and whether it was an error.
    message: Option<(String, bool)>,
    /// The keychain (Anthropic key), if this window uses it.
    keys: Option<Arc<dyn KeyStore>>,
    /// The keychain's optional Ollama key.
    ollama_keys: Option<Arc<dyn KeyStore>>,
    /// Where the model name is kept.
    file: Option<PathBuf>,
    /// A look at the Ollama server that has not answered yet.
    checking: Option<Receiver<Result<Vec<ServerModel>, String>>>,
    /// What the last look found, and at which address.
    checked: Option<(String, Result<Vec<ServerModel>, String>)>,
    /// Who answers.
    provider: Option<Arc<dyn ProviderFactory>>,
    /// True if `provider` is the one this module makes from the settings.
    own: bool,
    /// True if the keychain holds an Anthropic key (asked when it changes, not every frame).
    has_key: bool,
    /// True if the keychain holds an Ollama key.
    has_ollama_key: bool,
}

impl Setup {
    /// Puts the choices back to what is saved.
    pub(crate) fn discard(&mut self) {
        self.kind = self.active;
        self.web = self.web_saved;
        self.unattended = self.unattended_saved.is_some();
    }

    /// Uses the OS keychain for the key and `settings` for the model name.
    pub(crate) fn use_keychain(&mut self, settings: &Path) {
        self.use_keys(
            settings,
            Arc::new(Keychain::default()),
            Arc::new(Keychain::ollama()),
        );
    }

    /// As [`Setup::use_keychain`] with other places for the Anthropic key and the Ollama key.
    pub(crate) fn use_keys(
        &mut self,
        settings: &Path,
        claude: Arc<dyn KeyStore>,
        ollama: Arc<dyn KeyStore>,
    ) {
        let text = |key: &str, default: &str| {
            read_key(settings, key)
                .as_str()
                .unwrap_or(default)
                .to_owned()
        };
        self.model = text(MODEL_KEY, DEFAULT_MODEL);
        self.ollama_model = text(OLLAMA_MODEL_KEY, ollama::DEFAULT_MODEL);
        self.ollama_host = text(OLLAMA_HOST_KEY, ollama::DEFAULT_HOST);
        self.ollama_think = read_key(settings, OLLAMA_THINK_KEY)
            .as_bool()
            .unwrap_or(false);
        self.ollama_short = read_key(settings, OLLAMA_SHORT_KEY)
            .as_bool()
            .unwrap_or(true);
        self.web_saved = read_key(settings, WEB_KEY).as_bool().unwrap_or(false);
        self.web = self.web_saved;
        self.web_search_url = text(WEB_SEARCH_URL_KEY, "");
        let number = |key: &str, default: u64| read_key(settings, key).as_u64().unwrap_or(default);
        let default = Budget::default();
        self.budget = Budget {
            steps: usize::try_from(number(STEPS_KEY, default.steps as u64))
                .unwrap_or(default.steps),
            minutes: u32::try_from(number(MINUTES_KEY, default.minutes.into()))
                .unwrap_or(default.minutes),
        }
        .at_least_one();
        self.unattended = read_key(settings, UNATTENDED_KEY)
            .as_bool()
            .unwrap_or(false);
        self.unattended_saved = self.unattended.then_some(self.budget);
        self.kind = if text(PROVIDER_KEY, "claude") == Kind::Ollama.key() {
            Kind::Ollama
        } else {
            Kind::Claude
        };
        self.file = Some(settings.to_owned());
        self.keys = Some(claude);
        self.ollama_keys = Some(ollama);
        self.own = true;
        self.rebuild();
    }

    /// Answers with `provider`, whatever the key and model say.
    pub(crate) fn use_provider(&mut self, provider: Arc<dyn ProviderFactory>) {
        self.provider = Some(provider);
        self.own = false;
    }

    /// Reads the keychain and makes the provider with the settings as they are now.
    fn rebuild(&mut self) {
        let (Some(keys), Some(ollama_keys)) = (&self.keys, &self.ollama_keys) else {
            return;
        };
        let mut problem = None;
        for (store, has) in [
            (keys, &mut self.has_key),
            (ollama_keys, &mut self.has_ollama_key),
        ] {
            match store.get() {
                Ok(key) => *has = key.is_some(),
                Err(e) => {
                    *has = false;
                    problem = Some(e);
                }
            }
        }
        if let Some(e) = problem {
            self.message = Some((e, true));
        }
        self.active = self.kind;
        self.provider = Some(match self.kind {
            Kind::Claude => Arc::new(ClaudeFactory::new(Arc::clone(keys), &self.model)),
            Kind::Ollama => Arc::new(
                OllamaFactory::new(
                    Arc::clone(ollama_keys),
                    &self.ollama_host,
                    &self.ollama_model,
                )
                .with_thinking(self.ollama_think)
                .with_short_tools(self.ollama_short),
            ),
        });
    }

    /// True if a request can be made.
    pub(crate) fn ready(&self) -> bool {
        match &self.provider {
            Some(provider) if self.own && self.active == Kind::Claude => {
                self.has_key && provider.ready().is_ok()
            }
            Some(provider) => provider.ready().is_ok(),
            None => false,
        }
    }

    /// The web tools' settings if the person has switched them on.
    pub(crate) fn web_config(&self) -> Option<collet_agent::web::WebConfig> {
        self.web_saved.then(|| collet_agent::web::WebConfig {
            search_url: self.web_search_url.trim().to_owned(),
        })
    }

    /// The budget of an unattended run, if the person has allowed them.
    pub(crate) fn unattended_budget(&self) -> Option<Budget> {
        self.unattended_saved
    }

    /// True if the model in use takes no PDF files.
    pub(crate) fn pictures_only(&self) -> bool {
        self.provider().is_some_and(|p| !p.reads_pdf())
    }

    /// Who answers, for the header (`Ollama · qwen3:8b`).
    pub(crate) fn provider_name(&self) -> Option<String> {
        self.provider.as_ref().map(|p| p.name())
    }

    /// Who answers.
    pub(crate) fn provider(&self) -> Option<Arc<dyn ProviderFactory>> {
        self.provider.clone()
    }

    /// How many models the last server check found.
    pub(crate) fn found_models(&self) -> usize {
        let found = self.checked.as_ref().and_then(|c| c.1.as_ref().ok());
        found.map_or(0, Vec::len)
    }

    /// Asks the server at the typed address for its models, on a thread of its own.
    fn check_server(&mut self) {
        let host = self.ollama_host.trim().to_owned();
        let typed = self.key_input.trim();
        let key = if typed.is_empty() {
            let stored = self.ollama_keys.as_ref().map(|k| k.get());
            stored.and_then(Result::ok).flatten()
        } else {
            Some(ApiKey::new(typed))
        };
        let (send, receive) = channel();
        self.checking = Some(receive);
        self.checked = Some((host.clone(), Ok(Vec::new())));
        std::thread::spawn(move || {
            let _ = send.send(ollama::server_models(&host, key.as_ref()));
        });
    }

    /// The server check's button and what it found. A click on a model takes its name.
    fn server_check(&mut self, ui: &mut egui::Ui) {
        if let Some(job) = &self.checking {
            match job.try_recv() {
                Ok(found) => {
                    if let Some((_, result)) = &mut self.checked {
                        *result = found;
                    }
                    self.checking = None;
                }
                Err(_) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        ui.horizontal(|ui| {
            let free = self.checking.is_none();
            if ui
                .add_enabled(free, egui::Button::new("Check the server"))
                .clicked()
            {
                self.check_server();
            }
            if !free {
                ui.spinner();
            }
        });
        let Some((host, found)) = &self.checked else {
            return;
        };
        if self.checking.is_some() {
            return;
        }
        let host = ollama::normalize_host(host);
        match found {
            Err(e) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("No answer from {host}: {e}"),
                );
                ui.label("Install Ollama from ollama.com and start it, then check again.");
            }
            Ok(models) if models.is_empty() => {
                ui.label("The server answers but has no model. In a terminal run:");
                ui.monospace(format!("ollama pull {}", ollama::DEFAULT_MODEL));
            }
            Ok(models) => {
                ui.label(format!("{host} answers. Pick a model, then Save:"));
                for model in models {
                    let chosen = self.ollama_model.trim() == model.name;
                    let note = match model.tools {
                        Some(false) => " (cannot call tools: the agent cannot use it)",
                        _ => "",
                    };
                    if ui
                        .selectable_label(chosen, format!("{}{note}", model.name))
                        .clicked()
                    {
                        self.ollama_model.clone_from(&model.name);
                    }
                }
            }
        }
    }

    /// Keeps the choice, the names and, if one was typed, the key of the chosen provider.
    fn save(&mut self) {
        let store = match self.kind {
            Kind::Claude => self.keys.clone(),
            Kind::Ollama => self.ollama_keys.clone(),
        };
        let Some(store) = store else {
            return;
        };
        for (field, default) in [
            (&mut self.model, DEFAULT_MODEL),
            (&mut self.ollama_model, ollama::DEFAULT_MODEL),
            (&mut self.ollama_host, ollama::DEFAULT_HOST),
        ] {
            *field = field.trim().to_owned();
            if field.is_empty() {
                default.clone_into(field);
            }
        }
        let mut problem = None;
        if let Some(file) = &self.file
            && let Err(e) = write_keys(
                file,
                &json!({
                    PROVIDER_KEY: self.kind.key(),
                    MODEL_KEY: self.model,
                    OLLAMA_MODEL_KEY: self.ollama_model,
                    OLLAMA_HOST_KEY: self.ollama_host,
                    OLLAMA_THINK_KEY: self.ollama_think,
                    OLLAMA_SHORT_KEY: self.ollama_short,
                    WEB_KEY: self.web,
                    WEB_SEARCH_URL_KEY: self.web_search_url.trim(),
                    UNATTENDED_KEY: self.unattended,
                    STEPS_KEY: self.budget.steps,
                    MINUTES_KEY: self.budget.minutes,
                }),
            )
        {
            problem = Some(format!("The settings could not be saved: {e}"));
        }
        if !self.key_input.trim().is_empty() {
            let key = ApiKey::new(&self.key_input);
            if let Err(e) = store.set(&key) {
                problem = Some(e);
            }
        }
        self.key_input.clear();
        self.show_key = false;
        self.web_saved = self.web;
        self.budget = self.budget.at_least_one();
        self.unattended_saved = self.unattended.then_some(self.budget);
        self.rebuild();
        self.message = Some(problem.map_or_else(|| ("Saved.".to_owned(), false), |p| (p, true)));
    }

    /// Forgets the key of the chosen provider.
    fn remove(&mut self) {
        let store = match self.kind {
            Kind::Claude => self.keys.clone(),
            Kind::Ollama => self.ollama_keys.clone(),
        };
        let Some(keys) = store else {
            return;
        };
        self.key_input.clear();
        self.show_key = false;
        let outcome = keys.delete();
        self.rebuild();
        self.message = Some(match outcome {
            Ok(()) => ("The key was removed from the keychain.".to_owned(), false),
            Err(e) => (e, true),
        });
    }
}

/// The Agent page of the Options window. True when its Close button is pressed.
pub(crate) fn contents(ui: &mut egui::Ui, agent: &mut AgentPanel) -> bool {
    let mut close = false;
    let setup = &mut agent.setup;
    if setup.keys.is_none() {
        ui.label("This window has no keychain, so the agent's model and key cannot be set here.");
        return false;
    }
    ui.horizontal(|ui| {
        ui.selectable_value(&mut setup.kind, Kind::Claude, "Claude");
        ui.selectable_value(&mut setup.kind, Kind::Ollama, "Local model (Ollama)");
    });
    ui.add_space(6.0);
    let has_key = match setup.kind {
        Kind::Claude => {
            field(ui, "Model", &mut setup.model);
            ui.add_space(6.0);
            field_key(ui, "Anthropic API key", setup, Kind::Claude);
            setup.has_key
        }
        Kind::Ollama => {
            field(
                ui,
                "Model (as `ollama list` shows it)",
                &mut setup.ollama_model,
            );
            ui.add_space(6.0);
            field(ui, "Server address", &mut setup.ollama_host);
            setup.server_check(ui);
            ui.add_space(6.0);
            ui.checkbox(&mut setup.ollama_think, "Let the model think first")
                .on_hover_text(
                    "For models that reason before they answer. On is several times \
                     slower on a small computer and may make fewer mistakes.",
                );
            ui.checkbox(&mut setup.ollama_short, "Send a short tool list")
                .on_hover_text(
                    "Much faster on a small computer. Tools for export, printing, \
                     configurations and the like are sent only when your request \
                     mentions them.",
                );
            ui.add_space(6.0);
            field_key(
                ui,
                "Key (only if your server asks for one)",
                setup,
                Kind::Ollama,
            );
            setup.has_ollama_key
        }
    };
    ui.add_space(6.0);
    ui.separator();
    ui.checkbox(&mut setup.web, "Let the agent search the web")
        .on_hover_text(
            "Adds web_search and web_fetch: the agent can look up a standard part or \
             a datasheet. Only the search words leave this computer, never the project.",
        );
    if setup.web {
        field(
            ui,
            "Search server (SearXNG address; empty uses DuckDuckGo)",
            &mut setup.web_search_url,
        );
    }
    ui.checkbox(&mut setup.unattended, "Allow unattended runs")
        .on_hover_text(super::UNATTENDED);
    if setup.unattended {
        ui.horizontal(|ui| {
            let name = ui.label("Stop after");
            ui.add(egui::DragValue::new(&mut setup.budget.steps).range(1..=1000))
                .labelled_by(name.id);
            ui.label("steps or");
            ui.add(egui::DragValue::new(&mut setup.budget.minutes).range(1..=1440));
            ui.label("minutes");
        });
    }
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new("A key is kept in the system keychain only: never in a file or a log.")
            .weak(),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            setup.save();
        }
        if ui
            .add_enabled(has_key, egui::Button::new("Remove key"))
            .clicked()
        {
            setup.remove();
        }
        if ui.button("Close").clicked() {
            close = true;
        }
    });
    if let Some((text, error)) = &setup.message {
        if *error {
            ui.colored_label(ui.visuals().error_fg_color, text);
        } else {
            ui.label(text);
        }
    }
    agent.refresh();
    close
}

/// A labelled text field (the label names it for screen readers).
fn field(ui: &mut egui::Ui, label: &str, text: &mut String) {
    let name = ui.label(label);
    ui.add(egui::TextEdit::singleline(text).desired_width(260.0))
        .labelled_by(name.id);
}

/// The key field of provider `kind`, with its hint.
fn field_key(ui: &mut egui::Ui, label: &str, setup: &mut Setup, kind: Kind) {
    let has = match kind {
        Kind::Claude => setup.has_key,
        Kind::Ollama => setup.has_ollama_key,
    };
    let hint = match (kind, has) {
        (_, true) => "A key is saved; type to replace it",
        (Kind::Claude, false) => "sk-ant-…",
        (Kind::Ollama, false) => "none",
    };
    let name = ui.label(label);
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut setup.key_input)
                .password(!setup.show_key)
                .hint_text(hint)
                .desired_width(230.0),
        )
        .labelled_by(name.id);
        let (icon, tip) = if setup.show_key {
            ("Hide", "Hide the key")
        } else {
            ("Show", "Show the key")
        };
        if ui.small_button(icon).on_hover_text(tip).clicked() {
            setup.show_key = !setup.show_key;
        }
    });
}
