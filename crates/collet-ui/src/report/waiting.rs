//! Sending, now or later: the upload on its worker thread, the reports put by while there is no
//! connection, and the window that lists them.
//!
//! Nothing is sent by itself. A report waits until the person presses Send, so that nothing
//! leaves the computer at a moment they did not choose.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use collet_agent::keys::ApiKey;
use collet_agent::report_upload::{self, PublicCopy, Upload};
use eframe::egui;

use super::bundle::{self, Identity, Report};
use super::outbox::{Entry, Outbox};
use super::{Destination, ReportTool, random_id};
use crate::Model;
use crate::settings::ReportTo;

/// What outlives the report window: where reports go, and what is waiting or on its way.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) destination: Destination,
    outbox: Option<Outbox>,
    /// The outbox as last read.
    waiting: Vec<Entry>,
    /// Waiting reports still to upload, in turn.
    queue: VecDeque<String>,
    in_flight: Option<InFlight>,
    /// True while the Waiting reports window is open.
    window: bool,
    /// The report whose Remove was pressed once.
    confirm_remove: Option<String>,
    /// Why a waiting report could not be sent.
    problem: Option<String>,
}

struct InFlight {
    result: Receiver<Result<String, String>>,
    from: From,
}

enum From {
    /// The report window of this generation; kept by if there is no connection.
    Window {
        generation: u64,
        fallback: Box<(Entry, Vec<u8>, Vec<u8>)>,
    },
    Waiting {
        id: String,
    },
}

/// What the person reads when a report was put by because there is no connection.
pub const SAVED_OFFLINE: &str =
    "No connection. The report is saved; send it from Help > Waiting reports when you are online.";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn age(created: u64) -> String {
    let seconds = now().saturating_sub(created);
    match seconds {
        0..=119 => "just now".to_owned(),
        120..=7199 => format!("{} minutes ago", seconds / 60),
        7200..=172_799 => format!("{} hours ago", seconds / 3600),
        _ => format!("{} days ago", seconds / 86400),
    }
}

impl ReportTool {
    /// Keeps reports for later in `folder`, and reads what is waiting there.
    pub fn use_outbox(&mut self, folder: impl Into<PathBuf>) {
        self.kept.outbox = Some(Outbox::new(folder));
        self.reread();
    }

    /// The reports waiting to be sent, oldest first.
    pub fn waiting(&self) -> &[Entry] {
        &self.kept.waiting
    }

    /// Shows the Waiting reports window.
    pub fn open_waiting(&mut self) {
        self.reread();
        self.kept.window = true;
    }

    fn reread(&mut self) {
        if let Some(outbox) = &self.kept.outbox {
            self.kept.waiting = outbox.list();
        }
    }

    /// True while an upload runs or waits its turn.
    pub fn is_sending(&self) -> bool {
        self.kept.in_flight.is_some() || !self.kept.queue.is_empty()
    }

    /// Puts the report in the window by, to be sent later.
    pub fn save_for_later(&mut self, model: &Model, to: ReportTo) -> Result<(), String> {
        let report = self.report(model)?;
        let (zip, _) = bundle::zip_bytes(&report, self.include_project)?;
        let entry = self.entry(&report, to);
        let id = self.put_by(entry, &report.annotated, &zip)?;
        self.keep_as(id, to);
        Ok(())
    }

    /// The report as an outbox entry. Sending the same words again keeps the same report id.
    fn entry(&mut self, report: &Report, to: ReportTo) -> Entry {
        let contents = self.contents(to);
        let id = match &self.last_id {
            Some((id, then)) if *then == contents => id.clone(),
            _ => format!("{}{}", random_id(), random_id()),
        };
        self.last_id = Some((id.clone(), contents));
        let mut entry = Entry::new(report, to, id, now());
        entry.picture = self.public_picture;
        entry
    }

    /// This window's report is now the outbox entry `id`, which replaces any older one.
    fn keep_as(&mut self, id: String, to: ReportTo) {
        self.drop_kept_copy();
        self.kept_copy = Some((id, self.contents(to)));
        self.queued = true;
    }

    /// Removes the copy of this window's report from the outbox.
    pub(super) fn drop_kept_copy(&mut self) {
        if let Some((id, _)) = self.kept_copy.take() {
            self.remove_waiting(&id);
        }
        self.queued = false;
    }

    /// Everything the person can change in the report.
    fn contents(&self, to: ReportTo) -> String {
        format!(
            "{:?}",
            (
                &self.title,
                &self.description,
                self.kind,
                &self.marks,
                to,
                self.include_project,
                self.public_picture,
            )
        )
    }

    /// After an edit the report put by is out of date, so it can be saved or sent again.
    pub(super) fn notice_edits(&mut self, to: ReportTo) {
        let edited = matches!(&self.kept_copy, Some((_, then)) if *then != self.contents(to));
        if self.queued && edited {
            self.queued = false;
            self.error = None;
        }
    }

    /// Writes a report to the outbox and returns the entry's id.
    fn put_by(&mut self, entry: Entry, screenshot: &[u8], zip: &[u8]) -> Result<String, String> {
        let outbox = self
            .kept
            .outbox
            .as_ref()
            .ok_or("There is no folder to keep reports in.")?;
        let entry = outbox.put(entry, screenshot, zip)?;
        self.reread();
        Ok(entry.id)
    }

    /// Uploads the report on a worker thread; [`ReportTool::sent`] or
    /// [`ReportTool::error`] is set when it is done. With [`ReportTo::Public`] the relay also
    /// opens a public issue with the words the window showed.
    pub fn send(&mut self, ctx: &egui::Context, model: &Model, to: ReportTo) {
        self.error = None;
        self.sent = None;
        let (report, zip) = match self.report(model).and_then(|report| {
            let (zip, _) = bundle::zip_bytes(&report, self.include_project)?;
            Ok((report, zip))
        }) {
            Ok(both) => both,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        if to == ReportTo::Public && self.kept.destination.relay.is_none() {
            self.error = Some("A public issue needs the report server.".to_owned());
            return;
        }
        let entry = self.entry(&report, to);
        if self.kept.in_flight.is_some() {
            // Another upload is on its way: this one takes its turn from the outbox.
            match self.put_by(entry, &report.annotated, &zip) {
                Ok(id) => self.keep_as(id, to),
                Err(e) => self.error = Some(e),
            }
            return;
        }
        let token = match self.token() {
            Ok(token) => token,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let fallback = Box::new((entry.clone(), report.annotated.clone(), zip.clone()));
        let from = From::Window {
            generation: self.generation,
            fallback,
        };
        self.upload(ctx, token, report, zip, &entry, from);
    }

    /// The token to send with; none is needed with a relay.
    fn token(&mut self) -> Result<Option<ApiKey>, String> {
        if self.kept.destination.relay.is_some() {
            return Ok(None);
        }
        match self.kept.destination.keys.get()? {
            Some(token) => Ok(Some(token)),
            None => {
                self.has_token = false;
                Err("Paste a GitHub token first.".to_owned())
            }
        }
    }

    fn upload(
        &mut self,
        ctx: &egui::Context,
        token: Option<ApiKey>,
        report: Report,
        zip: Vec<u8>,
        entry: &Entry,
        from: From,
    ) {
        let id = format!("{}-{}", now(), std::process::id());
        let destination = &self.kept.destination;
        let relay = destination.relay.clone();
        let (api, repo) = (destination.api.clone(), destination.repo.clone());
        let report_id = entry.report_id.clone();
        let public = (entry.to == ReportTo::Public).then(|| {
            let words = bundle::public_words(&report, &Identity::here(), entry.picture);
            (words.0, words.1, entry.picture)
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let body = bundle::issue_body(&report);
            let upload = Upload {
                api: &api,
                repo: &repo,
                id: &id,
                title: bundle::issue_title(&report),
                body: &body,
                label: report.kind.label(),
                screenshot: &report.annotated,
                zip: &zip,
                report_id: &report_id,
                public: public.as_ref().map(|(title, body, picture)| PublicCopy {
                    title,
                    body,
                    picture: *picture,
                }),
            };
            let result = match (&relay, &token) {
                (Some(url), _) => {
                    report_upload::send_to_relay(url, &upload).map(Option::unwrap_or_default)
                }
                (None, _) if upload.public.is_some() => {
                    Err("A public issue needs the report server.".to_owned())
                }
                (None, Some(token)) => report_upload::send(token, &upload),
                (None, None) => Err("Paste a GitHub token first.".to_owned()),
            };
            let _ = tx.send(result);
            wake.request_repaint();
        });
        self.kept.in_flight = Some(InFlight { result: rx, from });
        ctx.request_repaint();
    }

    /// Takes the upload's answer if it has come, and starts the next waiting one; the window
    /// does this every frame.
    pub fn poll_send(&mut self, ctx: &egui::Context) {
        let answer = match &self.kept.in_flight {
            Some(flight) => match flight.result.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    Err("The upload stopped without an answer.".to_owned())
                }
            },
            None => return self.send_next(ctx),
        };
        let Some(flight) = self.kept.in_flight.take() else {
            return;
        };
        match flight.from {
            From::Window {
                generation,
                fallback,
            } => self.window_answer(generation, *fallback, answer),
            From::Waiting { id } => self.waiting_answer(&id, answer),
        }
        self.send_next(ctx);
    }

    fn window_answer(
        &mut self,
        generation: u64,
        (entry, screenshot, zip): (Entry, Vec<u8>, Vec<u8>),
        answer: Result<String, String>,
    ) {
        let current = generation == self.generation;
        match answer {
            Ok(url) => {
                if current {
                    self.drop_kept_copy();
                    self.sent = Some(url);
                }
            }
            // Kept whether or not the window that sent it is still open.
            Err(e) if e.starts_with(report_upload::UNREACHABLE) => {
                let to = entry.to;
                let kept = self.put_by(entry, &screenshot, &zip);
                if current {
                    match kept {
                        Ok(id) => {
                            self.keep_as(id, to);
                            self.error = Some(SAVED_OFFLINE.to_owned());
                        }
                        Err(_) => self.error = Some(e),
                    }
                }
            }
            Err(e) => {
                if current {
                    self.error = Some(e);
                } else if self.put_by(entry, &screenshot, &zip).is_ok() {
                    self.kept.problem = Some(e);
                }
            }
        }
    }

    fn waiting_answer(&mut self, id: &str, answer: Result<String, String>) {
        let Some(outbox) = self.kept.outbox.clone() else {
            return;
        };
        let result = answer.and_then(|_| outbox.remove(id));
        if let Err(e) = result {
            // Without a connection, or past the server's limit, the rest would fail the same
            // way; a report refused for itself does not hold up the others.
            if e.starts_with(report_upload::UNREACHABLE) || e.contains("Too many reports") {
                self.kept.queue.clear();
            }
            self.kept.problem = Some(e);
        }
        self.reread();
    }

    /// Uploads a waiting report when its turn comes.
    pub fn send_waiting(&mut self, ctx: &egui::Context, id: &str) {
        self.kept.problem = None;
        let busy = matches!(&self.kept.in_flight, Some(InFlight { from: From::Waiting { id: sending }, .. }) if sending == id);
        if !busy && !self.kept.queue.iter().any(|queued| queued == id) {
            self.kept.queue.push_back(id.to_owned());
        }
        self.send_next(ctx);
    }

    /// Uploads everything that waits for an upload.
    pub fn send_all(&mut self, ctx: &egui::Context) {
        let ids: Vec<String> = self.kept.waiting.iter().map(|e| e.id.clone()).collect();
        for id in ids {
            self.send_waiting(ctx, &id);
        }
    }

    fn send_next(&mut self, ctx: &egui::Context) {
        while self.kept.in_flight.is_none() {
            let Some(id) = self.kept.queue.pop_front() else {
                return;
            };
            let Some(outbox) = self.kept.outbox.clone() else {
                return;
            };
            let Some(entry) = outbox.list().into_iter().find(|e| e.id == id) else {
                continue;
            };
            let ready = self
                .token()
                .and_then(|token| Ok((token, outbox.files(&id)?)));
            match ready {
                Ok((token, (screenshot, zip))) => {
                    let report = entry.report(screenshot);
                    self.upload(ctx, token, report, zip, &entry, From::Waiting { id });
                }
                Err(e) => {
                    self.kept.queue.clear();
                    self.kept.problem = Some(e);
                }
            }
        }
    }

    /// Deletes a waiting report without sending it.
    pub fn remove_waiting(&mut self, id: &str) {
        self.kept.queue.retain(|queued| queued != id);
        if let Some(outbox) = &self.kept.outbox
            && let Err(e) = outbox.remove(id)
        {
            self.kept.problem = Some(e);
        }
        self.reread();
    }

    /// True while the Waiting reports window is open.
    pub(crate) fn waiting_open(&self) -> bool {
        self.kept.window
    }

    /// Shows the Waiting reports window while it is open.
    pub(super) fn show_waiting(&mut self, ctx: &egui::Context) {
        if !self.kept.window {
            return;
        }
        let mut open = true;
        egui::Window::new("Waiting reports")
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                self.waiting_list(ui, ctx)
            });
        if !open {
            self.kept.window = false;
            self.kept.confirm_remove = None;
        }
    }

    fn waiting_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if let Some(problem) = &self.kept.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        if self.kept.waiting.is_empty() {
            ui.label("No reports are waiting.");
            return;
        }
        ui.label("Nothing is sent until you press a button here.");
        let busy = self.is_sending();
        let (mut send, mut remove) = (None, None);
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .show(ui, |ui| {
                for entry in &self.kept.waiting {
                    ui.separator();
                    let title = if entry.title.is_empty() {
                        "(no title)"
                    } else {
                        &entry.title
                    };
                    ui.strong(title);
                    if entry.to == ReportTo::Public {
                        egui::CollapsingHeader::new("What will be public")
                            .id_salt(&entry.id)
                            .show(ui, |ui| {
                                let words = entry.report(Vec::new());
                                let (title, body) =
                                    bundle::public_words(&words, &Identity::here(), entry.picture);
                                ui.label(format!("{title}\n\n{body}"));
                            });
                    }
                    ui.label(format!(
                        "{} · {} · {}",
                        entry.kind.name(),
                        match entry.to {
                            ReportTo::Public if entry.picture => "Public, with the picture",
                            ReportTo::Public => "Public, words only",
                            ReportTo::Private => "Private",
                        },
                        age(entry.created)
                    ));
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, egui::Button::new("Send")).clicked() {
                            send = Some(entry.id.clone());
                        }
                        let sure = self.kept.confirm_remove.as_deref() == Some(&entry.id);
                        let label = if sure { "Really remove?" } else { "Remove" };
                        if ui.button(label).clicked() {
                            remove = Some(entry.id.clone());
                        }
                    });
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Send all"))
                .clicked()
            {
                self.send_all(ctx);
            }
            if busy {
                ui.spinner();
                ui.label("Sending…");
            }
        });
        if let Some(id) = send {
            self.send_waiting(ctx, &id);
        }
        if let Some(id) = remove {
            if self.kept.confirm_remove.as_deref() == Some(&id) {
                self.kept.confirm_remove = None;
                self.remove_waiting(&id);
            } else {
                self.kept.confirm_remove = Some(id);
            }
        }
    }
}
