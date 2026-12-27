//! The Plugins page of the Options window (R7-5): the plugins found for the open project, a form for each command,
//! and the result of the last call.
//!
//! A plugin is a program with the rights of the person's account, so the first run of each
//! asks (and remembers the answer next to the settings). The call runs on a worker thread
//! ([`collet_plugin_host::Job`]); a plugin that crashes or hangs shows up here as a message and
//! the window carries on. What a plugin proposes goes through the command bus as one undo
//! step by the actor `plugin` ([`crate::actions::Action::Plugin`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use collet_plugin_host::{Discovered, Job, Limits, Plugin, Trusted, discover, read_model};
use eframe::egui;
use serde_json::{Map, Value};

use crate::actions::{Action, Notice};
use crate::model::Model;

/// How a finished call went, as the page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The plugin's id.
    pub plugin: String,
    /// The command.
    pub command: String,
    /// True if the plugin answered.
    pub ok: bool,
    /// The answer, or what went wrong.
    pub text: String,
}

/// What the Plugins page remembers.
#[derive(Default)]
pub struct Plugins {
    found: Discovered,
    trusted: Trusted,
    user_dir: Option<PathBuf>,
    /// What is typed in the forms, by `plugin/command/parameter`.
    forms: BTreeMap<String, String>,
    /// The call waiting for the person's yes: plugin id and command.
    asking: Option<(String, String)>,
    job: Option<Job>,
    /// The last finished call.
    pub report: Option<Report>,
    /// How long a call may take.
    pub limits: Option<Limits>,
}

impl Plugins {
    /// Plugins for a window whose settings are in `settings` (`None`: nothing is remembered
    /// and only the project's own folder is searched).
    pub fn new(settings: Option<&Path>) -> Plugins {
        let dir = settings.and_then(Path::parent).map(Path::to_owned);
        Plugins {
            trusted: dir.as_ref().map_or_else(Trusted::in_memory, |d| {
                Trusted::open(&d.join("trusted-plugins.json"))
            }),
            user_dir: dir.map(|d| d.join("plugins")),
            ..Plugins::default()
        }
    }

    /// The plugins found at the last scan.
    pub fn found(&self) -> &Discovered {
        &self.found
    }

    /// True while a call runs.
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    /// Scans for plugins: in the project's `plugins` folder, in the settings folder's, and
    /// next to the application.
    pub fn scan(&mut self, project: Option<&Path>) {
        let mut roots = Vec::new();
        roots.extend(project.map(|p| p.join("plugins")));
        roots.extend(self.user_dir.clone());
        if let Some(beside) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.join("plugins")))
        {
            roots.push(beside);
        }
        self.found = discover(&roots);
    }

    /// Draws the Plugins page of the Options window.
    pub(crate) fn contents(&mut self, ui: &mut egui::Ui, model: &mut Model) {
        if ui.button("Scan again").clicked() {
            let folder = model.folder.clone();
            self.scan(folder.as_deref());
        }
        if self.found.plugins.is_empty() {
            ui.label("No plugins found. Put a folder with a plugin.json in the project's plugins folder.");
        }
        let mut start: Option<(Plugin, String)> = None;
        let mut asked: Option<(String, String)> = None;
        for plugin in &self.found.plugins {
            let m = &plugin.manifest;
            ui.separator();
            ui.strong(format!("{} {}", m.name, m.version));
            if !m.description.is_empty() {
                ui.label(&m.description);
            }
            for command in &m.commands {
                ui.horizontal_wrapped(|ui| {
                    for (name, schema) in properties(&command.params) {
                        let key = format!("{}/{}/{name}", m.id, command.id);
                        let text = self
                            .forms
                            .entry(key)
                            .or_insert_with(|| default_text(schema));
                        ui.label(schema["description"].as_str().unwrap_or(&name));
                        ui.add(egui::TextEdit::singleline(text).desired_width(70.0));
                    }
                    let enabled = self.job.is_none();
                    let button = ui.add_enabled(enabled, egui::Button::new(&command.label));
                    if !command.description.is_empty() {
                        button.clone().on_hover_text(&command.description);
                    }
                    if button.clicked() {
                        if self.trusted.allows(plugin) {
                            start = Some((plugin.clone(), command.id.clone()));
                        } else {
                            asked = Some((m.id.clone(), command.id.clone()));
                        }
                    }
                });
            }
        }
        for problem in &self.found.problems {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
        }
        if asked.is_some() {
            self.asking = asked;
        }
        if let Some((id, command)) = self.asking.clone() {
            ui.separator();
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "\"{id}\" is a program that runs with your account's rights, like any \
                     installed program. Run it?"
                ),
            );
            ui.horizontal(|ui| {
                if ui.button("Trust and run").clicked() {
                    if let Some(plugin) = self.plugin(&id) {
                        if let Err(e) = self.trusted.allow(&plugin) {
                            model.notice = Some(Notice {
                                text: format!("The choice could not be remembered: {e}"),
                                error: true,
                            });
                        }
                        start = Some((plugin, command));
                    }
                    self.asking = None;
                }
                if ui.button("Do not run").clicked() {
                    self.asking = None;
                }
            });
        }
        if let Some((plugin, command)) = start {
            self.begin(plugin, &command, model);
        }
        if let Some(job) = &self.job {
            ui.separator();
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Running {} …", job.command));
                if ui.button("Cancel").clicked() {
                    job.cancel();
                }
            });
        }
        if let Some(report) = &self.report {
            ui.separator();
            let title = format!("{}: {}", report.plugin, report.command);
            if report.ok {
                ui.strong(title);
            } else {
                ui.colored_label(ui.visuals().error_fg_color, title);
            }
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(&report.text).monospace())
                            .selectable(true),
                    );
                });
        }
    }

    fn plugin(&self, id: &str) -> Option<Plugin> {
        self.found
            .plugins
            .iter()
            .find(|p| p.manifest.id == id)
            .cloned()
    }

    fn begin(&mut self, plugin: Plugin, command: &str, model: &mut Model) {
        let id = plugin.manifest.id.clone();
        let Some(declared) = plugin.manifest.commands.iter().find(|c| c.id == command) else {
            return;
        };
        let mut params = Map::new();
        for (name, schema) in properties(&declared.params) {
            let text = self
                .forms
                .get(&format!("{id}/{command}/{name}"))
                .cloned()
                .unwrap_or_default();
            match typed(schema, &text) {
                Some(value) => {
                    params.insert(name, value);
                }
                None => {
                    self.report = Some(Report {
                        plugin: id,
                        command: command.to_owned(),
                        ok: false,
                        text: format!("`{name}` is not a valid value: \"{text}\""),
                    });
                    return;
                }
            }
        }
        let data = model.session.as_mut().map_or(Value::Null, read_model);
        self.job = Some(Job::start(
            plugin,
            command,
            Value::Object(params),
            data,
            self.limits.unwrap_or_default(),
        ));
        self.report = None;
    }

    /// Takes up a finished call: shows its answer and queues what it proposed. Called every
    /// frame; asks for another frame while a call runs.
    pub fn poll(&mut self, ctx: &egui::Context, model: &mut Model) {
        let Some(job) = &self.job else {
            return;
        };
        let Some(outcome) = job.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        let (plugin, command) = (job.plugin.clone(), job.command.clone());
        self.job = None;
        let report = match outcome {
            Ok(out) => {
                for proposal in out.proposals {
                    model.pending.push(Action::Plugin {
                        label: proposal.label,
                        commands: proposal.commands,
                    });
                }
                Report {
                    plugin,
                    command,
                    ok: true,
                    text: serde_json::to_string_pretty(&out.result).unwrap_or_default(),
                }
            }
            Err(failure) => {
                let text = format!("The plugin {plugin} {failure}");
                model.notice = Some(Notice {
                    text: text.clone(),
                    error: true,
                });
                Report {
                    plugin,
                    command,
                    ok: false,
                    text,
                }
            }
        };
        self.report = Some(report);
    }
}

/// The parameters a command's schema lists, in the schema's order.
fn properties(schema: &Value) -> Vec<(String, &Value)> {
    schema["properties"]
        .as_object()
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v)).collect())
        .unwrap_or_default()
}

fn default_text(schema: &Value) -> String {
    match &schema["default"] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// What was typed, as the schema's type wants it.
fn typed(schema: &Value, text: &str) -> Option<Value> {
    let text = text.trim();
    match schema["type"].as_str() {
        Some("number") => text
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(Value::from),
        Some("integer") => text.parse::<i64>().ok().map(Value::from),
        Some("boolean") => text.parse::<bool>().ok().map(Value::from),
        _ => Some(Value::String(text.to_owned())),
    }
}
