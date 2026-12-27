//! The update notice. Collet asks once whether it may look for new versions; if yes, it looks
//! when the window opens and says so under the toolbar. It downloads and installs nothing:
//! "Open download page" hands the release page to the browser. Only the real window does this
//! ([`App::look_for_updates`]); tests and the pilot never reach the network.

use std::sync::mpsc::{Receiver, channel};

use collet_agent::update;
use eframe::egui;
use serde_json::json;

use crate::App;
use crate::settings::{self, UpdateCheck};

/// The settings-file key of the version the user does not want to hear about again.
const SKIPPED: &str = "skipped_update";

/// What the window knows about new versions.
#[derive(Debug, Default)]
pub(crate) struct Updates {
    /// Where the latest release is asked for; `None` where nothing is ever asked.
    url: Option<String>,
    /// Set once this run's check has started.
    started: bool,
    waiting: Option<Receiver<Option<String>>>,
    /// The newer version to tell the user about.
    found: Option<String>,
}

impl App {
    /// Lets this window look for a newer release at `url`, as far as the user's choice allows.
    pub fn look_for_updates(&mut self, url: &str) {
        self.updates.url = Some(url.to_owned());
    }

    /// Starts the check when allowed, and draws the question or the notice under the toolbar.
    pub(crate) fn update_bar(&mut self, ui: &mut egui::Ui) {
        let Some(url) = self.updates.url.clone() else {
            return;
        };
        match self.settings.updates {
            UpdateCheck::Ask => self.update_question(ui),
            UpdateCheck::On => {
                if !std::mem::replace(&mut self.updates.started, true) {
                    self.start_update_check(url, ui.ctx().clone());
                }
                self.update_notice(ui);
            }
            UpdateCheck::Off => {}
        }
    }

    fn start_update_check(&mut self, url: String, ctx: egui::Context) {
        let (send, receive) = channel();
        self.updates.waiting = Some(receive);
        std::thread::spawn(move || {
            let found = update::newer_release(&url, env!("CARGO_PKG_VERSION"));
            // The window may have closed meanwhile.
            let _ = send.send(found);
            ctx.request_repaint();
        });
    }

    fn update_question(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("update question").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Check for new versions").clicked() {
                    self.settings.updates = UpdateCheck::On;
                }
                if ui.button("No").clicked() {
                    self.settings.updates = UpdateCheck::Off;
                }
                ui.label(
                    "May Collet ask GitHub for its latest version when it starts? Nothing about \
                     you or your work is sent, and nothing is installed. Options > General \
                     changes this.",
                );
            });
        });
    }

    fn update_notice(&mut self, ui: &mut egui::Ui) {
        if let Some(answer) = self
            .updates
            .waiting
            .as_ref()
            .and_then(|w| w.try_recv().ok())
        {
            self.updates.waiting = None;
            let skipped = self.settings_file().map(|f| settings::read_key(f, SKIPPED));
            self.updates.found = answer.filter(|v| {
                skipped.and_then(|s| s.as_str().map(str::to_owned)).as_ref() != Some(v)
            });
        }
        let Some(version) = self.updates.found.clone() else {
            return;
        };
        egui::Panel::top("update notice").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open download page").clicked() {
                    let url = update::release_page(&version);
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    self.updates.found = None;
                }
                if ui.button("Later").clicked() {
                    self.updates.found = None;
                }
                if ui.button("Skip this version").clicked() {
                    self.updates.found = None;
                    if let Some(file) = self.settings_file() {
                        // If it cannot be written, the notice only comes back next time.
                        let _ = settings::write_keys(file, &json!({ SKIPPED: version }));
                    }
                }
                ui.label(format!(
                    "Collet {version} is available. This is {}.",
                    env!("CARGO_PKG_VERSION")
                ));
            });
        });
    }
}
