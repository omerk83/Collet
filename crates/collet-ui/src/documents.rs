//! Several documents open at once, each in a tab (15-2), as SolidWorks keeps its document
//! windows.
//!
//! The panels, the ribbon and the File menu always work on one document, held in [`App`]
//! itself (`model`, `agent`, `serving` and the tools that look at the model). The others are
//! parked here, whole, and change places with it when their tab is chosen: nothing of a
//! document is lost or reloaded by looking at another. A parked document goes on serving its
//! external chats and running its agent.
//!
//! A tab is known by its [`Id`], never by its place, which closing another tab changes.

use std::path::{Path, PathBuf};

use collet_app_core::Session;
use eframe::egui;

use crate::actions::Notice;
use crate::agent::{self, AgentPanel};
use crate::evaluate::{MassTool, MeasureTool, RequirementsPanel};
use crate::palette::Palette;
use crate::properties::PropertiesTool;
use crate::serve::Serving;
use crate::view3d::Standpoint;
use crate::{App, Model};

/// Which tab: given when a document is opened and never used again.
pub type Id = u64;

/// A document that is open but not looked at.
pub(crate) struct Document {
    pub(crate) model: Model,
    agent: AgentPanel,
    serving: Serving,
    at: Standpoint,
    measure: MeasureTool,
    mass: MassTool,
    requirements: RequirementsPanel,
}

/// The open documents in the order of their tabs. The one looked at has no [`Document`]
/// here: its parts are the application's.
#[derive(Default)]
pub(crate) struct Documents {
    tabs: Vec<(Id, Option<Box<Document>>)>,
    active: usize,
    next: Id,
}

impl Documents {
    fn index(&self, id: Id) -> Option<usize> {
        self.tabs.iter().position(|(tab, _)| *tab == id)
    }

    pub(crate) fn len(&self) -> usize {
        self.tabs.len()
    }

    fn add(&mut self, document: Option<Box<Document>>) -> usize {
        self.next += 1;
        self.tabs.push((self.next, document));
        self.tabs.len() - 1
    }
}

/// One tab as the strip and the Window menu show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfo {
    /// Which it is.
    pub id: Id,
    /// The document's name.
    pub name: String,
    /// Its project folder or file.
    pub folder: Option<PathBuf>,
    /// True if it has unsaved changes.
    pub dirty: bool,
    /// True if it is the one looked at.
    pub active: bool,
    /// What tells a drawing or an assembly from a part of the same name; empty for a part.
    pub kind: &'static str,
}

impl TabInfo {
    /// The name as the tab shows it.
    pub fn title(&self) -> String {
        format!("{}{}", self.name, self.kind)
    }
}

/// True if both paths name the same project.
fn same(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    full(a) == full(b)
}

/// True if `model` has changes that are not saved.
pub(crate) fn unsaved(model: &Model) -> bool {
    model.session.as_ref().is_some_and(Session::is_dirty)
}

impl App {
    /// The open documents, in the order of their tabs.
    pub fn tabs(&self) -> Vec<TabInfo> {
        let info = |(at, (id, parked)): (usize, &(Id, Option<Box<Document>>))| {
            let model = parked.as_ref().map_or(&self.model, |d| &d.model);
            TabInfo {
                id: *id,
                name: crate::files::project_name(model),
                folder: model.folder.clone(),
                dirty: unsaved(model),
                active: at == self.docs.active,
                kind: if model.is_drawing() {
                    " (drawing)"
                } else if model.is_assembly() {
                    " (assembly)"
                } else {
                    ""
                },
            }
        };
        self.docs.tabs.iter().enumerate().map(info).collect()
    }

    /// The document looked at, if one is open.
    pub(crate) fn active_tab(&self) -> Option<Id> {
        self.docs.tabs.get(self.docs.active).map(|(id, _)| *id)
    }

    /// The tab holding the project at `folder`.
    pub(crate) fn tab_of(&self, folder: &Path) -> Option<Id> {
        self.tabs()
            .into_iter()
            .find(|tab| tab.folder.as_deref().is_some_and(|f| same(f, folder)))
            .map(|tab| tab.id)
    }

    /// The document of tab `id`, if it is open and not the one looked at.
    pub(crate) fn parked(&mut self, id: Id) -> Option<&mut Model> {
        let at = self.docs.index(id)?;
        self.docs.tabs[at].1.as_mut().map(|d| &mut d.model)
    }

    /// Gives the document the window started with its tab.
    pub(crate) fn first_tab(&mut self) {
        if self.model.session.is_some() {
            self.docs.active = self.docs.add(None);
        }
    }

    /// Why the document looked at cannot be left now, if it cannot.
    fn held(&self) -> Option<&'static str> {
        self.plugins
            .running()
            .then_some("Wait for the plugin to finish first.")
    }

    /// True if another tab may be looked at; says why not otherwise.
    pub(crate) fn may_leave(&mut self) -> bool {
        match self.held() {
            Some(why) => {
                self.model.notice = Some(Notice {
                    text: why.to_owned(),
                    error: true,
                });
                false
            }
            None => true,
        }
    }

    /// Looks at the document of tab `id`.
    pub fn activate(&mut self, id: Id) {
        let Some(to) = self.docs.index(id) else {
            return;
        };
        if to == self.docs.active || !self.may_leave() {
            return;
        }
        let Some(incoming) = self.docs.tabs[to].1.take() else {
            return;
        };
        let outgoing = self.exchange(*incoming);
        self.docs.tabs[self.docs.active].1 = Some(Box::new(outgoing));
        self.docs.active = to;
    }

    /// The next tab to the right (`step` 1) or left (-1), around the ends.
    pub(crate) fn activate_next(&mut self, step: isize) {
        let len = self.docs.len() as isize;
        if len < 2 {
            return;
        }
        let to = (self.docs.active as isize + step).rem_euclid(len) as usize;
        let id = self.docs.tabs[to].0;
        self.activate(id);
    }

    /// Puts `document` in the application's place and returns what was there, the view
    /// showing the bodies of the one that came.
    fn exchange(&mut self, mut document: Document) -> Document {
        // What belongs to the window goes along to the next document.
        document.model.preview = self.model.preview;
        std::mem::swap(&mut document.agent.setup, &mut self.agent.setup);
        std::mem::swap(&mut self.model, &mut document.model);
        std::mem::swap(&mut self.agent, &mut document.agent);
        std::mem::swap(&mut self.serving, &mut document.serving);
        std::mem::swap(&mut self.measure, &mut document.measure);
        std::mem::swap(&mut self.mass, &mut document.mass);
        std::mem::swap(&mut self.requirements, &mut document.requirements);
        let leaving = self.view.standpoint();
        let coming = std::mem::replace(&mut document.at, leaving);
        self.agent.refresh();
        if let Some(context) = &mut self.model.context {
            context.stale = true;
        }
        // The parts an assembly links to may have been saved since it was last looked at.
        // The model files may have been saved since: their views are made again.
        if let Some(drawing) = &mut self.model.drawing {
            drawing.views.key = None;
        }
        if self.model.is_assembly() || self.model.is_drawing() {
            self.model.show_document();
            self.model.revision += 1;
        }
        self.show_again(coming);
        document
    }

    /// Shows the bodies of the document looked at, from where it stood.
    fn show_again(&mut self, at: Standpoint) {
        self.view.dim_preview = self.model.preview_dimmed();
        let previewed = self.model.previewed();
        self.view
            .show_preview(self.model.view_bodies(), previewed.as_deref());
        self.view.show_overlay_delta(
            self.model.overlay_bodies(),
            self.model.preview_delta(),
            self.model.overlay_made(),
        );
        self.view.stand(at);
        self.shown = self.model.revision;
        // Their forms and lists were about the other document.
        self.palette = Palette::default();
        self.properties = PropertiesTool::new(self.settings_file());
    }

    pub(crate) fn settings_file(&self) -> Option<&Path> {
        self.remembered.as_ref().map(|(file, _)| file.as_path())
    }

    /// Opens `model` in a tab of its own and looks at it.
    pub(crate) fn add_tab(&mut self, mut model: Model) {
        model.preview = self.model.preview;
        model.use_config(self.presets_folder.clone());
        // A new count, so that the view takes the new bodies.
        model.revision = self.model.revision + 1;
        if self.docs.len() == 0 {
            model.notice = self.model.notice.take();
            self.model = model;
            self.docs.active = self.docs.add(None);
            self.show_again(Standpoint::default());
            return;
        }
        let mut panel = AgentPanel::default();
        // As the first panel: only a window that remembers its settings reads the keychain.
        if let Some(file) = self.settings_file() {
            panel.use_keychain(file);
            panel.find_pilot(self.files.kernel_name());
        }
        panel.tab = self.agent.tab;
        let incoming = Document {
            model,
            agent: panel,
            serving: Serving::default(),
            at: Standpoint::default(),
            measure: MeasureTool::default(),
            mass: MassTool::default(),
            requirements: RequirementsPanel::default(),
        };
        let outgoing = self.exchange(incoming);
        self.docs.tabs[self.docs.active].1 = Some(Box::new(outgoing));
        self.docs.active = self.docs.add(None);
    }

    /// Takes the tab looked at away, its session ended already, and looks at its neighbour
    /// (the one to the right, or the last). With none left the window shows no document.
    pub(crate) fn remove_tab(&mut self) {
        if self.docs.len() == 0 {
            return;
        }
        let gone = self.docs.active;
        self.docs.tabs.remove(gone);
        let to = gone.min(self.docs.len().saturating_sub(1));
        match self.docs.tabs.get_mut(to).and_then(|(_, d)| d.take()) {
            Some(incoming) => {
                let notice = self.model.notice.take();
                // The closed document's parts are dropped with what comes back.
                drop(self.exchange(*incoming));
                self.docs.active = to;
                if notice.is_some() {
                    self.model.notice = notice;
                }
            }
            None => {
                let mut empty = Model::default();
                empty.preview = self.model.preview;
                empty.notice = self.model.notice.take();
                empty.revision = self.model.revision + 1;
                self.model = empty;
                self.serving = Serving::default();
                self.measure = MeasureTool::default();
                self.mass = MassTool::default();
                self.requirements = RequirementsPanel::default();
                let setup = std::mem::take(&mut self.agent.setup);
                self.agent = AgentPanel {
                    setup,
                    ..AgentPanel::default()
                };
                self.agent.refresh();
                self.show_again(Standpoint::default());
                self.docs.active = 0;
            }
        }
    }

    /// The first parked document with unsaved changes that is not in `but`.
    pub(crate) fn unsaved_tab(&self, but: &[Id]) -> Option<Id> {
        let active = self.active_tab();
        let tabs = self.tabs();
        let wanted = |tab: &&TabInfo| tab.dirty && !but.contains(&tab.id);
        tabs.iter()
            .filter(wanted)
            .find(|tab| Some(tab.id) == active)
            .or_else(|| tabs.iter().find(wanted))
            .map(|tab| tab.id)
    }

    /// The first tab whose unattended agent run has not ended.
    pub(crate) fn running_tab(&self) -> Option<Id> {
        let running = |(id, parked): &(Id, Option<Box<Document>>)| {
            let agent = parked.as_ref().map_or(&self.agent, |d| &d.agent);
            agent.unattended_running().then_some(*id)
        };
        self.docs.tabs.iter().find_map(running)
    }

    /// Ends every session: those in `discard` throw away what was not saved.
    pub(crate) fn end_all(&mut self, discard: &[Id]) {
        for (id, parked) in &mut self.docs.tabs {
            let model = match parked {
                Some(document) => &mut document.model,
                None => &mut self.model,
            };
            let Some(session) = model.session.take() else {
                continue;
            };
            let ended = if discard.contains(id) {
                session.discard()
            } else {
                session.close()
            };
            if let Err(e) = ended {
                self.model.notice = Some(Notice {
                    text: e.to_string(),
                    error: true,
                });
            }
        }
    }

    /// Removes every tab, their sessions ended already.
    pub(crate) fn remove_all(&mut self) {
        self.docs.tabs.retain(|(_, parked)| parked.is_none());
        self.docs.active = 0;
        self.remove_tab();
    }

    /// What goes on in the documents that are not looked at: external chats are answered,
    /// their agents run, and what either asked for is applied.
    pub(crate) fn tick_parked(&mut self, ctx: &egui::Context) {
        for (_, parked) in &mut self.docs.tabs {
            let Some(document) = parked else {
                continue;
            };
            let Document {
                model,
                agent,
                serving,
                ..
            } = document.as_mut();
            serving.follow(model, ctx);
            serving.poll(model, agent, self.settings.ask_outside_edits);
            serving.confirm(ctx, model);
            agent::pump(agent, model, ctx);
            model.watch_scripts();
            for action in std::mem::take(&mut model.pending) {
                let _ = model.apply(action);
            }
        }
    }

    /// A file that was saved away from and is open again, in any tab, is served by the
    /// document that has it.
    pub(crate) fn release_left_endpoints(&mut self) {
        let parked = self.docs.tabs.iter().filter_map(|(_, d)| d.as_ref());
        let open: Vec<_> = std::iter::once(&self.model)
            .chain(parked.map(|d| &d.model))
            .filter_map(|model| model.folder.clone())
            .collect();
        // Not what a Serving serves now: only endpoints it has left are let go.
        self.serving.release(&open);
        for (_, parked) in &mut self.docs.tabs {
            if let Some(document) = parked {
                document.serving.release(&open);
            }
        }
    }

    /// True while an outside chat's change waits for the person, in any tab.
    pub(crate) fn chat_asking(&self) -> bool {
        self.serving.asking()
            || self.docs.tabs.iter().any(|(_, parked)| {
                parked
                    .as_ref()
                    .is_some_and(|document| document.serving.asking())
            })
    }

    /// The strip of tabs, shown while more than one document is open.
    pub(crate) fn tab_strip(&mut self, ui: &mut egui::Ui) {
        if self.docs.len() < 2 {
            return;
        }
        let mut chosen = None;
        let mut close = None;
        egui::Panel::top("documents").show(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for tab in self.tabs() {
                        let mark = if tab.dirty { " *" } else { "" };
                        let hover = tab
                            .folder
                            .as_ref()
                            .map(|f| f.display().to_string())
                            .unwrap_or_default();
                        let label = ui
                            .selectable_label(tab.active, format!("{}{mark}", tab.title()))
                            .on_hover_text(hover);
                        if label.clicked() {
                            chosen = Some(tab.id);
                        }
                        if label.middle_clicked() {
                            close = Some(tab.id);
                        }
                        let button = ui.add(egui::Button::new("×").small().frame(false));
                        let name = format!("Close {}", tab.title());
                        button.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &name)
                        });
                        if button.on_hover_text(&name).clicked() {
                            close = Some(tab.id);
                        }
                        ui.separator();
                    }
                });
            });
        });
        if let Some(id) = close {
            self.close_tab(id);
        } else if let Some(id) = chosen {
            self.activate(id);
        }
    }

    /// The Window menu: the open documents, and closing them.
    pub(crate) fn window_menu(&mut self, ui: &mut egui::Ui) {
        let tabs = self.tabs();
        let several = tabs.len() > 1;
        let entry = |ui: &mut egui::Ui, enabled: bool, label: &str, id: &str| {
            let mut button = egui::Button::new(label);
            let keys = self.bindings.primary_text(id);
            if !keys.is_empty() {
                button = button.shortcut_text(keys);
            }
            ui.add_enabled(enabled, button).clicked()
        };
        let next = entry(ui, several, "Next Document", "window.next");
        let previous = entry(ui, several, "Previous Document", "window.previous");
        let close = entry(ui, !tabs.is_empty(), "Close Document", "file.close");
        let all = entry(ui, !tabs.is_empty(), "Close All", "window.close-all");
        if !tabs.is_empty() {
            ui.separator();
        }
        let mut chosen = None;
        for (number, tab) in tabs.iter().enumerate() {
            let mark = if tab.dirty { " *" } else { "" };
            let label = format!("{} {}{mark}", number + 1, tab.title());
            if ui.radio(tab.active, label).clicked() {
                chosen = Some(tab.id);
            }
        }
        if next {
            self.activate_next(1);
        }
        if previous {
            self.activate_next(-1);
        }
        if close {
            self.file_command("file.close");
        }
        if all {
            self.file_command("window.close-all");
        }
        if let Some(id) = chosen {
            self.activate(id);
        }
        if next || previous || close || all || chosen.is_some() {
            ui.close();
        }
    }
}
