//! Script and plugin packages in the window (task 24-1): the Packages page of the Options
//! window, and the warning that scripts from elsewhere need the person's yes before their first
//! run, whether they came in a package or with the project.
//!
//! Fetching from a registry runs on a worker thread. Allowing is done only here, by a click:
//! the agent and outside chats have no way to it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use collet_app_core::scripts::{HeldScript, LaterEdits};
use collet_app_core::{Available, PackageInfo, PackageState, registry_packages};
use eframe::egui;
use serde_json::json;

use crate::actions::Notice;
use crate::model::Model;
use crate::settings::{read_key, write_keys};

const SETTING: &str = "package_registry";

/// What the person is told before a package's scripts may run.
const WARNING: &str = "Its scripts run when features made with them are rebuilt. They are \
                       sandboxed (no files, no network), but they decide what your model is. \
                       Allow only a source you trust.";

/// What a worker brings back.
enum Done {
    Listed(Result<Vec<Available>, String>),
    Installed(String, Result<(), String>),
}

/// How many features of the open document are made with package `name`.
fn uses(model: &Model, name: &str) -> usize {
    let prefix = format!("script/{name}/");
    let parts = model
        .display
        .as_ref()
        .and_then(|d| d.report["parts"].as_array());
    parts
        .into_iter()
        .flatten()
        .filter_map(|part| part["features"].as_array())
        .flatten()
        .filter(|f| f["type"].as_str().is_some_and(|t| t.starts_with(&prefix)))
        .count()
}

/// After a yes: the status line stops saying that something is not allowed, and says instead
/// what is still wrong with a script, if anything is (issue 631).
fn answered(model: &mut Model) {
    let stale = |n: &Notice| n.error && n.text.contains("has not been allowed to run");
    if !model.notice.as_ref().is_some_and(stale) {
        return;
    }
    let next = model.session.as_mut().and_then(|session| {
        let broken = session.scripts().into_iter().find_map(|info| info.error);
        broken.map(|text| Notice { text, error: true })
    });
    model.notice = next;
}

/// What the Packages page and the warning remember.
#[derive(Default)]
pub struct Packages {
    /// The settings file; the folder it is in also remembers what was allowed.
    settings: Option<PathBuf>,
    /// The project folder whose session has been told where that is.
    told: Option<PathBuf>,
    /// What is typed as the registry.
    pub registry: String,
    /// What the registry offers, once asked.
    pub available: Vec<Available>,
    /// Content the person answered "Not now" to, so the warning does not come back for it.
    put_off: BTreeSet<String>,
    /// The package whose removal waits for a yes, and how many features use it.
    removing: Option<(String, usize)>,
    job: Option<Receiver<Done>>,
    /// What the last action said, and whether it failed.
    pub message: Option<(String, bool)>,
}

/// What a click asked for.
enum Act {
    List,
    Install(String, bool),
    Remove(String),
    Allow(String, String),
    /// The waiting script files, and whether their later edits run too.
    AllowScripts(Vec<HeldScript>, bool),
}

impl Packages {
    /// For a window whose settings are in `settings` (`None`: the user's usual folder).
    pub fn new(settings: Option<&Path>) -> Packages {
        let registry = settings
            .map(|file| read_key(file, SETTING))
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default();
        Packages {
            settings: settings.map(Path::to_owned),
            registry,
            ..Packages::default()
        }
    }

    /// True while a registry is being read.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Each frame: tells a newly opened project where permissions are kept, takes a worker's
    /// answer, and shows the warning.
    pub(crate) fn poll(&mut self, ctx: &egui::Context, model: &mut Model) {
        self.tell(model);
        self.finish(ctx, model);
        self.warn(ctx, model);
    }

    fn tell(&mut self, model: &mut Model) {
        if self.told == model.folder {
            return;
        }
        self.told.clone_from(&model.folder);
        self.available.clear();
        self.removing = None;
        self.message = None;
        let config = self.settings.as_deref().and_then(Path::parent);
        if let (Some(config), Some(session)) = (config, model.session.as_mut()) {
            session.set_config_folder(Some(config.to_owned()));
            model.show_document();
            model.revision += 1;
        }
    }

    fn finish(&mut self, ctx: &egui::Context, model: &mut Model) {
        let Some(job) = &self.job else {
            return;
        };
        let done = match job.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                self.message = Some(("The download stopped.".to_owned(), true));
                return;
            }
        };
        self.job = None;
        match done {
            Done::Listed(Ok(list)) => {
                self.message = list
                    .is_empty()
                    .then(|| ("The registry is empty.".to_owned(), false));
                self.available = list;
            }
            Done::Listed(Err(e)) => self.message = Some((e, true)),
            Done::Installed(_, Err(e)) => self.message = Some((e, true)),
            Done::Installed(name, Ok(())) => {
                let kept = model.session.as_mut().map(|s| s.packages_changed());
                model.show_document();
                model.revision += 1;
                self.message = Some(match kept {
                    Some(Err(e)) => (e, true),
                    _ => (format!("Installed {name}."), false),
                });
            }
        }
    }

    /// The first package that waits for an answer.
    fn waiting(&self, model: &Model) -> Option<PackageInfo> {
        model
            .session
            .as_ref()?
            .packages()
            .into_iter()
            .find(|p| p.state == PackageState::NeedsPermission && !self.put_off.contains(&p.digest))
    }

    fn warn(&mut self, ctx: &egui::Context, model: &mut Model) {
        let Some(package) = self.waiting(model) else {
            self.warn_scripts(ctx, model);
            return;
        };
        let mut act = None;
        egui::Window::new("Allow scripts from a package?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                ui.set_max_width(420.0);
                ui.strong(format!("{} {}", package.name, package.version));
                ui.label(format!("It says it came from {}", package.source));
                ui.label(WARNING);
                ui.horizontal(|ui| {
                    if ui.button("Allow").clicked() {
                        act = Some(Act::Allow(package.name.clone(), package.digest.clone()));
                    }
                    if ui.button("Not now").clicked() {
                        self.put_off.insert(package.digest.clone());
                    }
                });
            });
        if let Some(act) = act {
            self.act(act, model);
        }
    }

    /// The project's own script files that wait and were not put off.
    fn waiting_scripts(&self, model: &Model) -> Vec<HeldScript> {
        let Some(session) = model.session.as_ref() else {
            return Vec::new();
        };
        let held = session.held_scripts().into_iter();
        held.filter(|h| !self.put_off.contains(&h.digest)).collect()
    }

    fn warn_scripts(&mut self, ctx: &egui::Context, model: &mut Model) {
        let held = self.waiting_scripts(model);
        if held.is_empty() {
            return;
        }
        let mut act = None;
        egui::Window::new("Allow this project's scripts?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                ui.set_max_width(420.0);
                ui.label("Collet did not write these on this computer:");
                for script in &held {
                    ui.strong(&script.file);
                }
                ui.label(WARNING);
                if ui.button("Allow").clicked() {
                    act = Some(Act::AllowScripts(held.clone(), false));
                }
                if ui
                    .button("Allow, and my edits while open")
                    .on_hover_text(
                        "For scripts you write in another program. Until you close the \
                         project, whatever the file holds runs without asking",
                    )
                    .clicked()
                {
                    act = Some(Act::AllowScripts(held.clone(), true));
                }
                if ui.button("Not now").clicked() {
                    self.put_off.extend(held.iter().map(|h| h.digest.clone()));
                }
            });
        if let Some(act) = act {
            self.act(act, model);
        }
    }

    /// Draws the Packages page of the Options window.
    pub(crate) fn contents(&mut self, ui: &mut egui::Ui, model: &mut Model) {
        let mut act = None;
        ui.label("Registry: a folder or an https:// address");
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.registry)
                .hint_text("None set")
                .desired_width(f32::INFINITY),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Package registry")
        });
        if field.lost_focus() {
            self.keep_registry();
        }
        let open = model.session.is_some();
        let free = open && !self.busy() && !self.registry.trim().is_empty();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(free, egui::Button::new("Show what it offers"))
                .clicked()
            {
                act = Some(Act::List);
            }
            if self.busy() {
                ui.spinner();
            }
        });
        if let Some((text, error)) = &self.message {
            if *error {
                ui.colored_label(ui.visuals().warn_fg_color, text);
            } else {
                ui.label(text);
            }
        }
        if !open {
            ui.label("Open a project to install packages into it.");
            return;
        }
        let held = model.session.as_ref().map(|s| s.held_scripts());
        let held = held.unwrap_or_default();
        if !held.is_empty() {
            ui.separator();
            ui.label(format!(
                "{} script file(s) of this project wait for permission.",
                held.len()
            ));
            if ui.button("Ask about the scripts again").clicked() {
                for script in &held {
                    self.put_off.remove(&script.digest);
                }
            }
        }
        let installed = model.session.as_ref().map(|s| s.packages());
        let installed = installed.unwrap_or_default();
        ui.separator();
        ui.strong("In this project");
        if installed.is_empty() {
            ui.label("No script packages.");
        }
        for package in &installed {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} {}", package.name, package.version));
                match &package.state {
                    PackageState::Ready => {
                        ui.label("allowed");
                    }
                    PackageState::NeedsPermission => {
                        ui.label("not allowed yet");
                        if ui.button(format!("Allow {}…", package.name)).clicked() {
                            self.put_off.remove(&package.digest);
                        }
                    }
                    PackageState::Changed(what) => {
                        ui.colored_label(ui.visuals().warn_fg_color, what);
                    }
                }
                if ui.button(format!("Remove {}", package.name)).clicked() {
                    match uses(model, &package.name) {
                        0 => act = Some(Act::Remove(package.name.clone())),
                        count => self.removing = Some((package.name.clone(), count)),
                    }
                }
            });
        }
        if let Some((name, count)) = self.removing.clone() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{count} feature(s) here use {name}. They stay in the tree, failed, until it \
                     is installed again."
                ),
            );
            ui.horizontal(|ui| {
                if ui.button("Remove anyway").clicked() {
                    act = Some(Act::Remove(name));
                    self.removing = None;
                }
                if ui.button("Keep it").clicked() {
                    self.removing = None;
                }
            });
        }
        if !self.available.is_empty() {
            ui.separator();
            ui.strong("In the registry");
        }
        for offered in &self.available {
            ui.horizontal_wrapped(|ui| {
                let kind = if offered.plugin { "plugin" } else { "scripts" };
                ui.label(format!("{} {} ({kind})", offered.name, offered.version));
                if !offered.description.is_empty() {
                    ui.label(&offered.description);
                }
                let button = egui::Button::new(format!("Install {}", offered.name));
                if ui.add_enabled(free, button).clicked() {
                    act = Some(Act::Install(offered.name.clone(), offered.plugin));
                }
            });
        }
        if let Some(act) = act {
            self.act(act, model);
        }
    }

    fn keep_registry(&mut self) {
        let Some(file) = &self.settings else {
            return;
        };
        let text = self.registry.trim();
        if read_key(file, SETTING).as_str().unwrap_or_default() == text {
            return;
        }
        if let Err(e) = write_keys(file, &json!({ SETTING: text })) {
            self.message = Some((e.to_string(), true));
        }
    }

    fn act(&mut self, act: Act, model: &mut Model) {
        let registry = self.registry.trim().to_owned();
        match act {
            Act::List => {
                self.keep_registry();
                self.run(move || Done::Listed(registry_packages(&registry)));
            }
            Act::Install(name, plugin) => {
                let Some(session) = model.session.as_ref() else {
                    return;
                };
                match session.install_job(Some(&registry), &name, None, plugin) {
                    Ok(job) => self.run(move || Done::Installed(name, job())),
                    Err(e) => self.message = Some((e, true)),
                }
            }
            Act::Remove(name) => {
                let Some(session) = model.session.as_mut() else {
                    return;
                };
                if let Err(e) = session.remove_package(&name) {
                    self.message = Some((e, true));
                }
                model.show_document();
                model.revision += 1;
            }
            Act::AllowScripts(held, later_edits) => {
                self.allow_scripts(&held, later_edits, model);
            }
            Act::Allow(name, digest) => {
                let Some(session) = model.session.as_mut() else {
                    return;
                };
                let allowed = session.allow_package(&name, &digest);
                model.show_document();
                model.revision += 1;
                match allowed {
                    Ok(_) => answered(model),
                    Err(text) => {
                        self.put_off.insert(digest);
                        model.notice = Some(Notice { text, error: true });
                    }
                }
            }
        }
    }

    fn allow_scripts(&mut self, held: &[HeldScript], later_edits: bool, model: &mut Model) {
        let Some(session) = model.session.as_mut() else {
            return;
        };
        let mut failed = false;
        for script in held {
            if let Err(text) = session.allow_script(
                &script.file,
                &script.digest,
                if later_edits {
                    LaterEdits::WhileOpen
                } else {
                    LaterEdits::Ask
                },
            ) {
                self.put_off.insert(script.digest.clone());
                model.notice = Some(Notice { text, error: true });
                failed = true;
            }
        }
        model.show_document();
        model.revision += 1;
        if !failed {
            answered(model);
        }
    }

    fn run(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let (send, receive) = channel();
        self.job = Some(receive);
        self.message = None;
        std::thread::spawn(move || {
            let _ = send.send(work());
        });
    }
}
