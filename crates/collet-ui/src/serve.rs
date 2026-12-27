//! The window serves its open project to external chats (`collet-mcp`).
//!
//! The endpoint itself is `collet_agent::live`: a thread that accepts local connections and
//! hands each request over. Here the window answers them, once per frame on the interface
//! thread, through the same [`ToolLayer`] the headless server uses, on the window's own
//! session. So a chat's change is one step in the window's undo history, the tree and the
//! view follow at once, and nothing is saved until the person saves. A call is refused while
//! the person is editing a feature or a sketch, and after Stop in the Agent panel.
//!
//! Save As leaves the old file's endpoint open (`Left`): a chat connected there is told that
//! the document was saved under another name, instead of finding the window gone and writing
//! the old file with nobody asked.
//!
//! With the setting "Ask before applying edits from outside chats" (on unless turned off), a
//! call that would change the project is not run at once: a dialog shows it and the
//! call waits for Apply or Don't apply.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use collet_agent::live::protocol::{self, Message};
use collet_agent::live::{Event, Listener, Request};
use collet_agent::{ToolLayer, ToolResult, WINDOW_INSTRUCTIONS};
use eframe::egui;

use crate::Model;
use crate::actions::Notice;
use crate::agent::{AgentPanel, Call, short};

/// The endpoint of the open project and who is connected to it.
#[derive(Default)]
pub struct Serving {
    /// The folder served, with its endpoint and tools.
    open: Option<Open>,
    /// The name of each connection's client (`mcp` until it says).
    clients: BTreeMap<u64, String>,
    /// Edits waiting for the person's yes, oldest first.
    waiting: VecDeque<Request>,
    /// The answer to the oldest of them, not yet acted on.
    decided: Option<bool>,
    /// Endpoints of files the document was saved away from.
    left: Vec<Left>,
}

/// The endpoint of a file the document was saved away from, and who is connected to it.
struct Left {
    open: Open,
    /// Where the document went.
    to: PathBuf,
    clients: BTreeMap<u64, String>,
}

struct Open {
    folder: PathBuf,
    listener: Listener,
    layer: ToolLayer,
}

/// The longest error the log shows, in characters.
const SHORT_ERROR: usize = 100;

impl Serving {
    /// Serves the project open in `model`, if it is not served yet; stops serving a project
    /// that is no longer open. `ctx` is woken when a request waits.
    pub fn follow(&mut self, model: &mut Model, ctx: &egui::Context) {
        let open = model
            .session
            .as_ref()
            .filter(|session| session.is_exclusive())
            .zip(model.folder.clone());
        if self.open.as_ref().map(|o| &o.folder) == open.as_ref().map(|(_, f)| f) {
            return;
        }
        // Set by Save As only: a document that was closed or replaced just stops being served.
        let saved_from = model.saved_from.take();
        let old = self.open.take();
        let clients = std::mem::take(&mut self.clients);
        self.waiting.clear();
        self.decided = None;
        let Some((session, folder)) = open else {
            return;
        };
        // Saved back over a file that was left: its endpoint is made anew.
        self.release(std::slice::from_ref(&folder));
        if let Some(old) = old
            && saved_from.as_ref() == Some(&old.folder)
        {
            if !clients.is_empty() {
                model.notice = Some(Notice {
                    text: format!(
                        "Saved as {}. The connected chat is still on {} and cannot change \
                         this copy.",
                        file_name(&folder),
                        file_name(&old.folder)
                    ),
                    error: false,
                });
            }
            self.left.push(Left {
                open: old,
                to: folder.clone(),
                clients,
            });
        }
        let ctx = ctx.clone();
        match Listener::start(&folder, move || ctx.request_repaint()) {
            Ok(listener) => {
                self.open = Some(Open {
                    layer: ToolLayer::for_window(session),
                    listener,
                    folder,
                });
            }
            Err(e) => {
                // The window works without it; the status line says why chats cannot reach it.
                model.notice = Some(Notice {
                    text: format!("External chats cannot reach this window: {e}"),
                    error: true,
                });
            }
        }
    }

    /// Lets go of the left endpoints of `folders`, which are about to be served again.
    pub fn release(&mut self, folders: &[PathBuf]) {
        let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        self.left.retain(|l| {
            let old = canonical(&l.open.folder);
            !folders.iter().any(|f| canonical(f) == old)
        });
    }

    /// True while the window serves a project.
    pub fn serving(&self) -> bool {
        self.open.is_some()
    }

    /// Answers every request that is waiting. With `ask`, an edit is kept for
    /// [`Serving::confirm`] instead.
    pub fn poll(&mut self, model: &mut Model, agent: &mut AgentPanel, ask: bool) {
        agent.serving = self.open.is_some();
        // A tool call uses the kernel on this thread: it waits in the queue while a worker
        // is in it (#346).
        if model.kernel_busy() {
            return;
        }
        if let Some(apply) = self.decided.take()
            && let Some(request) = self.waiting.pop_front()
        {
            self.answer(request, model, agent, Some(apply));
        }
        // Stop refuses what is waiting too.
        if agent.stopped {
            while let Some(request) = self.waiting.pop_front() {
                self.answer(request, model, agent, Some(true));
            }
        }
        while let Some(event) = self.open.as_ref().and_then(|o| o.listener.try_next()) {
            match event {
                Event::Connected(id) => {
                    self.clients.insert(id, "mcp".to_owned());
                }
                Event::Disconnected(id) => {
                    self.clients.remove(&id);
                    // A chat that has gone does not have its question left to say yes to.
                    self.waiting.retain(|request| request.connection != id);
                }
                Event::Request(request) => {
                    if ask && self.is_edit(&request) && refusal(model, agent).is_none() {
                        self.waiting.push_back(request);
                    } else {
                        self.answer(request, model, agent, None);
                    }
                }
            }
        }
        self.poll_left(model, agent);
        agent.clients = self.clients.values().cloned().collect();
        for left in &self.left {
            let on = file_name(&left.open.folder);
            let names = left.clients.values();
            agent
                .clients
                .extend(names.map(|name| format!("{name} (still on {on})")));
        }
    }

    /// Answers the chats connected to files the document was saved away from.
    fn poll_left(&mut self, model: &Model, agent: &mut AgentPanel) {
        for left in &mut self.left {
            while let Some(event) = left.open.listener.try_next() {
                match event {
                    Event::Connected(id) => {
                        left.clients.insert(id, "mcp".to_owned());
                    }
                    Event::Disconnected(id) => {
                        left.clients.remove(&id);
                    }
                    Event::Request(request) => {
                        let reply = match &request.message {
                            Message::Hello { client } => {
                                let name = if client.is_empty() { "mcp" } else { client };
                                left.clients.insert(request.connection, name.to_owned());
                                protocol::hello_reply(&project_name(model))
                            }
                            Message::List => {
                                protocol::list_reply(left.open.layer.tools(), WINDOW_INSTRUCTIONS)
                            }
                            Message::Call { tool, arguments } => {
                                let result = saved_elsewhere(&left.open.folder, &left.to, tool);
                                agent.calls.push(Call {
                                    client: left
                                        .clients
                                        .get(&request.connection)
                                        .cloned()
                                        .unwrap_or_else(|| "mcp".to_owned()),
                                    tool: tool.clone(),
                                    arguments: short(arguments),
                                    error: Some(error_text(&result)),
                                });
                                protocol::call_reply(&result)
                            }
                            Message::Bad(reason) => protocol::error_reply(reason),
                        };
                        request.reply(reply);
                    }
                }
            }
        }
    }

    /// True if `request` is a call of a tool that changes something.
    fn is_edit(&self, request: &Request) -> bool {
        let Message::Call { tool, .. } = &request.message else {
            return false;
        };
        let open = self.open.as_ref();
        open.is_some_and(|o| o.layer.tool(tool).is_some_and(|t| t.mutating))
    }

    /// True while an edit waits for the person's yes.
    pub fn asking(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Shows the oldest edit that waits for the person's yes, if there is one.
    pub fn confirm(&mut self, ctx: &egui::Context, model: &Model) {
        let (Some(open), Some(request), None) = (&self.open, self.waiting.front(), self.decided)
        else {
            return;
        };
        let Message::Call { tool, arguments } = &request.message else {
            return;
        };
        let client = self.clients.get(&request.connection);
        let client = client.map_or("mcp", String::as_str);
        let project = file_name(&open.folder);
        let mut decided = None;
        let id = egui::Id::unique(("outside-edit", &open.folder));
        let outside = model.session.as_ref().and_then(|session| {
            let (path, outside) = collet_agent::write_target(session, tool, arguments)?;
            outside.then(|| path.display().to_string())
        });
        let linked = model.session.as_ref().and_then(|session| {
            collet_agent::outside_read(session, tool, arguments).map(|p| p.display().to_string())
        });
        egui::Modal::new(id).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(420.0);
            if crate::shortcuts::take_escape(ui) {
                decided = Some(false);
            }
            ui.heading(format!("A chat wants to change {project}"));
            ui.label(format!("{client} asks to run {tool}:"));
            // All of it: what a person says yes to is what they can read.
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(arguments.to_string()).monospace())
                            .wrap(),
                    );
                });
            if let Some(path) = outside {
                let color = ui.visuals().warn_fg_color;
                ui.colored_label(
                    color,
                    format!("This writes outside the project folder: {path}"),
                );
                ui.colored_label(color, "A file that is already there is replaced.");
            }
            if let Some(path) = linked {
                let color = ui.visuals().warn_fg_color;
                ui.colored_label(
                    color,
                    format!("This links a file outside the project folder: {path}"),
                );
            }
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    decided = Some(true);
                }
                if ui.button("Don't apply").clicked() {
                    decided = Some(false);
                }
            });
            if self.waiting.len() > 1 {
                ui.weak(format!("{} more waiting", self.waiting.len() - 1));
            }
        });
        if decided.is_some() {
            self.decided = decided;
            ctx.request_repaint();
        }
    }

    /// Answers one request. `approved` is the person's answer if they were asked.
    fn answer(
        &mut self,
        request: Request,
        model: &mut Model,
        agent: &mut AgentPanel,
        approved: Option<bool>,
    ) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let reply = match &request.message {
            Message::Hello { client } => {
                let name = if client.is_empty() { "mcp" } else { client };
                self.clients.insert(request.connection, name.to_owned());
                protocol::hello_reply(&project_name(model))
            }
            Message::List => protocol::list_reply(open.layer.tools(), WINDOW_INSTRUCTIONS),
            Message::Call { tool, arguments } => {
                let client = self
                    .clients
                    .get(&request.connection)
                    .cloned()
                    .unwrap_or_else(|| "mcp".to_owned());
                open.layer.set_origin(&format!("mcp/{client}"));
                open.layer.set_selection(model.selection.to_json());
                // Save As may have run since the window last looked at what it serves.
                let moved = model.folder.as_ref().filter(|now| **now != open.folder);
                let result = if let Some(now) = moved {
                    saved_elsewhere(&open.folder, now, tool)
                } else if approved == Some(false) {
                    protocol::refused(
                        "The user chose not to apply this change in the Collet window. \
                         Nothing was changed.",
                    )
                } else {
                    // Only a call the person was shown may write outside the project.
                    open.layer.set_outside_allowed(approved == Some(true));
                    let result = call(&open.layer, model, agent, tool, arguments.clone());
                    open.layer.set_outside_allowed(false);
                    result
                };
                agent.calls.push(Call {
                    client,
                    tool: tool.clone(),
                    arguments: short(arguments),
                    error: result.is_error.then(|| error_text(&result)),
                });
                protocol::call_reply(&result)
            }
            Message::Bad(reason) => protocol::error_reply(reason),
        };
        request.reply(reply);
    }
}

/// The name of the document open in the window.
fn project_name(model: &Model) -> String {
    model
        .session
        .as_ref()
        .map(|s| s.bus().committed().project.name.clone())
        .unwrap_or_default()
}

/// The last part of a path, for people.
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The answer to a chat that is still on the file the document was saved away from.
fn saved_elsewhere(from: &Path, to: &Path, tool: &str) -> ToolResult {
    protocol::refused(&format!(
        "The user saved this document as {} in the Collet window, which is still open. This \
         chat is still set to {}, so `{tool}` was not run and nothing was changed. To go on \
         with the copy, the user sets --project to it and restarts the chat; to go on with \
         the old file, they open it in the Collet window.",
        to.display(),
        from.display()
    ))
}

/// Why the window takes no call now, if it does not.
fn refusal(model: &Model, agent: &AgentPanel) -> Option<ToolResult> {
    if agent.stopped {
        return Some(protocol::refused(
            "The user pressed Stop in the Agent panel of the Collet window, so calls are \
             refused until they press Allow. Nothing was changed.",
        ));
    }
    if model.agent_open.is_some() {
        return Some(protocol::refused(
            "The built-in agent of the Collet window has a change open that the user has not \
             accepted or rejected yet. Wait until they have, then try again. Nothing was \
             changed.",
        ));
    }
    if let Some(editing) = &model.editing {
        return Some(protocol::refused(&format!(
            "The user is editing \"{}\" in the Collet window. Wait until they finish or \
             cancel it, then try again. Nothing was changed.",
            editing.title
        )));
    }
    if model.sketch.active() {
        return Some(protocol::refused(
            "The user is editing a sketch in the Collet window. Wait until they leave the \
             sketch, then try again. Nothing was changed.",
        ));
    }
    None
}

/// Runs one tool call in the window, or says why not.
fn call(
    layer: &ToolLayer,
    model: &mut Model,
    agent: &AgentPanel,
    tool: &str,
    arguments: serde_json::Value,
) -> ToolResult {
    if let Some(refused) = refusal(model, agent) {
        return refused;
    }
    let Some(session) = model.session.as_mut() else {
        return protocol::refused("No project is open in the Collet window.");
    };
    let result = layer.call(session, tool, arguments);
    let changes = layer.tool(tool).is_some_and(|t| t.mutating);
    if changes && !result.is_error {
        // As after the person's own change: build again, and let the view take the bodies.
        model.show_document();
        model.revision += 1;
        if model.selected_row().is_none() {
            model.selected = None;
        }
        model.notice = Some(Notice {
            text: format!("Changed by the chat: {tool}"),
            error: false,
        });
    }
    result
}

/// The error of a failed call, shortened for the log.
fn error_text(result: &ToolResult) -> String {
    let text = result.value["error"]
        .as_str()
        .map_or_else(|| result.value.to_string(), str::to_owned);
    match text.char_indices().nth(SHORT_ERROR) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    }
}
