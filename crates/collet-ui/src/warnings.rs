//! What the session warns about, in front of the person (issue #312): a dialog for each new
//! warning, and a bar that stays while auto-save is failing.

use eframe::egui;

use crate::App;

/// What the bar and the dialog say while the recovery copy cannot be written.
fn autosave_text(error: &str) -> String {
    format!(
        "Auto-save is not working, so a crash now would lose your unsaved changes. Save your \
         work. ({error})"
    )
}

impl App {
    /// The warnings of the open project that have not been acknowledged yet.
    fn new_warnings(&self) -> Vec<String> {
        let Some(session) = &self.model.session else {
            return Vec::new();
        };
        let auto = session.autosave_error().map(autosave_text);
        session
            .warnings()
            .iter()
            .cloned()
            .chain(auto)
            .filter(|w| !self.model.warnings_seen.contains(w))
            .collect()
    }

    /// True while the warnings dialog is up.
    pub(crate) fn warning(&self) -> bool {
        !self.new_warnings().is_empty()
    }

    /// Shows the new warnings until the person has read them. Waits for other questions.
    pub(crate) fn warnings_dialog(&mut self, ctx: &egui::Context) {
        if self.recovering() || self.asking() || self.new_open() || self.model.report_open {
            return;
        }
        let new = self.new_warnings();
        if new.is_empty() {
            return;
        }
        let (mut close, mut copy) = (false, false);
        egui::Modal::new(egui::Id::unique("collet warnings")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(440.0);
            close = crate::shortcuts::take_escape(ui);
            ui.heading("Warning");
            for warning in &new {
                ui.add_space(6.0);
                ui.label(warning);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                copy = ui.button("Copy").clicked();
                close |= ui.button("OK").clicked();
            });
        });
        if copy {
            ctx.copy_text(new.join("\n"));
        }
        if close {
            self.model.warnings_seen.extend(new);
            ctx.request_repaint();
        }
    }

    /// The bar under the toolbar while auto-save is failing.
    pub(crate) fn autosave_bar(&mut self, ui: &mut egui::Ui) {
        let session = self.model.session.as_ref();
        let Some(error) = session.and_then(|s| s.autosave_error()) else {
            // It works again: a later failure is news.
            self.model
                .warnings_seen
                .retain(|w| !w.starts_with("Auto-save"));
            return;
        };
        let text = autosave_text(error);
        let mut save = false;
        egui::Panel::top("auto-save warning").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                // The button comes first: a long message must not push it out of the bar.
                save = ui.button("Save now").clicked();
                crate::copy::error(ui, &text);
            });
        });
        if save {
            self.file_command("file.save");
        }
    }
}
