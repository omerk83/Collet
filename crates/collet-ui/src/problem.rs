//! The problem dialog: an action the user asked for that failed explains itself.
//!
//! The status bar keeps its short line. The dialog says what failed in a sentence, which
//! body or feature it concerns, what to try, and has a Copy button and "Show it", which
//! selects the feature. The last problem stays reachable from the status bar ("Show problem").

use eframe::egui;

use crate::actions::Notice;
use crate::{App, Model};

/// What a problem points at, for "Show it".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// What it is called, as the person sees it.
    pub label: String,
    /// The id of the feature to select.
    pub feature: String,
}

/// One failed action, as the dialog tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The action that failed, such as "Send to slicer".
    pub title: String,
    /// What failed, in a sentence.
    pub what: String,
    /// What to try.
    pub advice: String,
    /// The body or feature it is about, if it has one.
    pub target: Option<Target>,
}

impl Problem {
    /// A problem with no body or feature behind it.
    pub fn new(title: &str, what: impl Into<String>, advice: &str) -> Problem {
        Problem {
            title: title.to_owned(),
            what: what.into(),
            advice: advice.to_owned(),
            target: None,
        }
    }

    /// The text of the Copy button.
    pub fn text(&self) -> String {
        let mut text = format!("{}\n{}\n", self.title, self.what);
        if let Some(target) = &self.target {
            text.push_str(&format!("Concerns: {}\n", target.label));
        }
        text.push_str(&format!("To try: {}\n", self.advice));
        text
    }
}

/// Words for "what to try" when a command's own error does not say.
pub const TRY_AGAIN: &str =
    "Check the message, fix what it names, then try again. Copy it if you ask for help.";

/// The marker the status bar leaves for the application (the data store is keyed by type).
#[derive(Clone, Copy, Default)]
struct DetailsAsked;

/// The status bar's "Show problem" button asks for the dialog; the application opens it.
pub(crate) fn ask_for_details(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::NULL, DetailsAsked));
    ctx.request_repaint();
}

fn details_asked(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<DetailsAsked>(egui::Id::NULL).is_some())
}

impl Model {
    /// Puts `problem` in front of the person and leaves its short line in the status bar.
    pub fn report(&mut self, problem: Problem) {
        let first = problem.what.split(". ").next().unwrap_or(&problem.what);
        self.notice = Some(Notice {
            text: format!("{} failed: {first}", problem.title),
            error: true,
        });
        self.report = Some(problem);
        self.report_open = true;
    }

    /// True while the status bar still shows the short line of the last problem.
    pub fn report_is_current(&self) -> bool {
        match (&self.report, &self.notice) {
            (Some(problem), Some(notice)) => {
                notice.error
                    && notice
                        .text
                        .starts_with(&format!("{} failed", problem.title))
            }
            _ => false,
        }
    }

    /// "Show it": selects the feature the open problem is about.
    fn show_problem(&mut self) {
        let Some(target) = self.report.as_ref().and_then(|p| p.target.clone()) else {
            return;
        };
        if self.rows().iter().any(|row| row.id == target.feature) {
            self.selected = Some(target.feature);
        }
    }
}

impl App {
    /// The dialog of the last problem, while it is open.
    pub(crate) fn problem_dialog(&mut self, ctx: &egui::Context) {
        if details_asked(ctx) && self.model.report.is_some() {
            self.model.report_open = true;
        }
        if !self.model.report_open {
            return;
        }
        let Some(problem) = self.model.report.clone() else {
            self.model.report_open = false;
            return;
        };
        let (mut copy, mut show, mut close, mut send) = (false, false, false, false);
        let shown = egui::Modal::new(egui::Id::unique("collet problem")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(440.0);
            ui.heading(format!("{} failed", problem.title));
            ui.add_space(6.0);
            ui.label(&problem.what);
            if let Some(target) = &problem.target {
                ui.add_space(4.0);
                ui.label(format!("Concerns: {}", target.label));
            }
            ui.add_space(4.0);
            ui.label(format!("To try: {}", problem.advice));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Copy").clicked() {
                    copy = true;
                }
                if problem.target.is_some() && ui.button("Show it").clicked() {
                    show = true;
                }
                if ui.button("Report this").clicked() {
                    send = true;
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if send {
            self.report_tool.open(ctx, Some(problem.text()));
            close = true;
        }
        if copy {
            ctx.copy_text(problem.text());
        }
        if show {
            self.model.show_problem();
            close = true;
        }
        if close || shown.should_close() {
            self.model.report_open = false;
        }
    }
}
