//! The Versions panel (R6-5): the history of the project, named versions, branches and
//! comparing two versions.
//!
//! The list shows what [`collet_app_core::Session`] reads from the history; every button asks
//! for an [`Action::Version`], which the model applies between frames like any other action.
//! Merging first shows the merge screen (15-3): my project, theirs and the merged result, each
//! built and listed against mine, with the choice for each conflict. Nothing is recorded until
//! the merge is accepted.
//!
//! Restore, switch and merge replace the whole document through the registry command
//! `document.replace` (one undo step); naming a version and making a branch change only the
//! history. Entries by the agent carry an "Agent" tag. Consecutive edits by the person are
//! grouped under one header.

use std::collections::BTreeSet;

use collet_app_core::compare::{ADDED, CHANGED, ChangeKind, Comparison, REMOVED, Scope};
use collet_app_core::merge_view::{MergeChoice, MergeScreen};
use collet_app_core::vcs::{Branch, Entry, EntryId, Resolution, Side, Version};
use collet_app_core::{MergeReport, Session};
use eframe::egui;
use serde_json::Value;

use crate::Model;
use crate::actions::Action;

/// How many entries the list reads.
const LIMIT: usize = 500;

/// What a button of the panel asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum VersionOp {
    /// Put the project as it was at an entry back.
    Restore(EntryId),
    /// Name an entry.
    Name(EntryId, String),
    /// Make a branch at the newest entry and switch to it.
    NewBranch(String),
    /// Switch to a branch.
    Switch(String),
    /// Remove a branch that is not the current one, after the panel has asked.
    DeleteBranch(String),
    /// Open (or work out again) the merge screen for a branch, with these choices.
    PreviewMerge(String, Vec<Resolution>),
    /// Show another of the merge screen's three projects.
    ShowMerge(MergeChoice),
    /// Accept the merge of a branch into the current one, with these resolutions.
    Merge(String, Vec<Resolution>),
    /// Leave the merge screen without merging.
    CancelMerge,
    /// Compare two entries: the older first.
    Compare(EntryId, EntryId),
    /// Leave the comparison.
    CloseCompare,
}

/// The open merge screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Merging {
    /// The branch merged in.
    pub other: String,
    /// The three projects and the conflicts.
    pub screen: MergeScreen,
    /// The choice for each conflict.
    pub sides: Vec<Side>,
    /// The project the view shows.
    pub shown: MergeChoice,
    /// The newest entry when the screen was worked out; an edit since then redoes it.
    head: Option<EntryId>,
}

impl Merging {
    /// The choices as the merge takes them.
    pub fn resolutions(&self) -> Vec<Resolution> {
        self.screen
            .conflicts
            .iter()
            .zip(&self.sides)
            .map(|(c, side)| Resolution {
                path: c.conflict.path.clone(),
                pointer: c.conflict.pointer.clone(),
                side: *side,
            })
            .collect()
    }
}

/// What the panel remembers: what it read, and what is being typed.
#[derive(Default)]
pub struct Versions {
    entries: Vec<Entry>,
    names: Vec<Version>,
    branches: Vec<Branch>,
    problem: Option<String>,
    /// The build and operation count the lists were read at.
    read_at: Option<(u64, u64)>,
    /// Counts the operations that changed only the history.
    ops: u64,
    /// The entry being named, and the name so far.
    pub naming: Option<(EntryId, String)>,
    /// The name of the branch being made.
    pub new_branch: String,
    /// The branch whose Delete was pressed once.
    pub deleting: Option<String>,
    /// The first entry picked for a comparison.
    pub pick: Option<EntryId>,
    /// Entries (the newest of each run) whose group is open.
    open: BTreeSet<EntryId>,
    /// The merge screen, while one is open.
    pub merging: Option<Merging>,
    /// What the last comparison was between, for its heading.
    pub comparing: Option<(String, String)>,
}

fn is_agent(entry: &Entry) -> bool {
    entry.actor.starts_with("agent")
}

fn ago(seconds: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let age = (now - seconds).max(0);
    match age {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", age / 60),
        3600..=86399 => format!("{} h ago", age / 3600),
        _ => format!("{} d ago", age / 86400),
    }
}

/// A branch name made from what a person typed: spaces become hyphens.
pub fn branch_name(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join("-")
}

impl Versions {
    fn read(&mut self, session: &Session, revision: u64) {
        let now = (revision, self.ops);
        if self.read_at == Some(now) {
            return;
        }
        self.read_at = Some(now);
        let read = (|| -> Result<_, collet_app_core::SessionError> {
            Ok((
                session.log(LIMIT)?,
                session.versions()?,
                session.branches()?,
            ))
        })();
        match read {
            Ok((entries, names, branches)) => {
                (self.entries, self.names, self.branches, self.problem) =
                    (entries, names, branches, None);
            }
            Err(e) => self.problem = Some(e.to_string()),
        }
    }

    /// Counts the operations on the history, for what keeps a copy of something in it.
    pub(crate) fn ops(&self) -> u64 {
        self.ops
    }

    fn name_of(&self, entry: &EntryId) -> Option<&str> {
        self.names
            .iter()
            .find(|v| &v.entry == entry)
            .map(|v| v.name.as_str())
    }

    fn current(&self) -> Option<&Branch> {
        self.branches.iter().find(|b| b.current)
    }
}

impl Model {
    /// Does what the Versions panel asked; see [`VersionOp`].
    pub(crate) fn version_op(&mut self, op: VersionOp) -> Result<(String, Value), String> {
        if !matches!(op, VersionOp::Name(..)) {
            self.unless_busy()?;
        }
        let session = self.session.as_mut().ok_or("No project is open.")?;
        self.versions.ops += 1;
        let text = |e: collet_app_core::SessionError| e.to_string();
        let (text, changed) = match op {
            VersionOp::Restore(entry) => {
                session.restore_version(&entry).map_err(text)?;
                ("Restored the version".to_owned(), true)
            }
            VersionOp::Name(entry, name) => {
                let name = name.trim();
                if name.is_empty() {
                    return Err("A version needs a name.".to_owned());
                }
                session.name_version(&entry, name, "").map_err(text)?;
                (format!("Named the version \"{name}\""), false)
            }
            VersionOp::NewBranch(name) => {
                let name = branch_name(&name);
                if name.is_empty() {
                    return Err("A branch needs a name.".to_owned());
                }
                session.create_branch(&name, None).map_err(text)?;
                session.switch_branch(&name).map_err(text)?;
                self.versions.new_branch.clear();
                (format!("On the new branch {name}"), true)
            }
            VersionOp::DeleteBranch(name) => {
                session.delete_branch(&name).map_err(text)?;
                self.versions.deleting = None;
                (format!("Deleted the branch {name}"), false)
            }
            VersionOp::Switch(name) => {
                session.switch_branch(&name).map_err(text)?;
                (format!("Switched to {name}"), true)
            }
            VersionOp::PreviewMerge(other, resolutions) => {
                return self.preview_merge(other, &resolutions);
            }
            VersionOp::ShowMerge(choice) => {
                if let Some(merging) = &mut self.versions.merging {
                    merging.shown = choice;
                }
                self.show_merge();
                return Ok(("Showing the merge".to_owned(), Value::Null));
            }
            VersionOp::CancelMerge => {
                self.versions.merging = None;
                self.compare = None;
                self.revision += 1;
                return Ok(("Nothing was merged".to_owned(), Value::Null));
            }
            VersionOp::Merge(other, resolutions) => {
                match session.merge_branch(&other, &resolutions).map_err(text)? {
                    MergeReport::UpToDate => (format!("{other} has nothing new"), false),
                    MergeReport::Merged { failing: 0 } => (format!("Merged {other}"), true),
                    MergeReport::Merged { failing } => (
                        format!(
                            "Merged {other}; {failing} feature(s) no longer build. \
                             Restore the version before the merge to take it back."
                        ),
                        true,
                    ),
                    // A branch changed under the screen: show what there is to settle now.
                    MergeReport::Conflicts(_) => {
                        return self.preview_merge(other, &resolutions);
                    }
                }
            }
            VersionOp::Compare(old, new) => {
                // What the list does not show is known by its version's name.
                let label = |id: &EntryId| {
                    let listed = self.versions.entries.iter().find(|e| &e.id == id);
                    listed.map_or_else(
                        || self.versions.name_of(id).unwrap_or_default().to_owned(),
                        |e| e.label.clone(),
                    )
                };
                let heading = (label(&old), label(&new));
                let comparison = session.compare(&old, &new).map_err(text)?;
                self.versions.comparing = Some(heading);
                self.versions.pick = None;
                self.versions.merging = None;
                self.compare = Some(comparison);
                self.revision += 1;
                return Ok(("Comparing two versions".to_owned(), Value::Null));
            }
            VersionOp::CloseCompare => {
                self.compare = None;
                self.versions.comparing = None;
                self.revision += 1;
                return Ok(("Closed the comparison".to_owned(), Value::Null));
            }
        };
        if changed {
            self.versions.merging = None;
            self.compare = None;
            self.versions.comparing = None;
            self.show_document();
            self.revision += 1;
            if self.selected_row().is_none() {
                self.selected = None;
            }
        }
        Ok((text, Value::Null))
    }
}

impl Model {
    /// Works out the merge screen for `other`, keeping the choices and the view of an open one.
    fn preview_merge(
        &mut self,
        other: String,
        resolutions: &[Resolution],
    ) -> Result<(String, Value), String> {
        let session = self.session.as_mut().ok_or("No project is open.")?;
        let screen = session
            .preview_merge(&other, resolutions)
            .map_err(|e| e.to_string())?;
        let head = session.log(1).map_err(|e| e.to_string())?.pop();
        let open = self.versions.merging.take().filter(|m| m.other == other);
        self.versions.comparing = None;
        let Some(screen) = screen else {
            self.compare = None;
            self.revision += 1;
            return Ok((format!("{other} has nothing new"), Value::Null));
        };
        let sides = screen
            .conflicts
            .iter()
            .map(|c| {
                resolutions
                    .iter()
                    .find(|r| r.path == c.conflict.path && r.pointer == c.conflict.pointer)
                    .map_or(Side::Ours, |r| r.side)
            })
            .collect();
        self.versions.merging = Some(Merging {
            other: other.clone(),
            screen,
            sides,
            shown: open.map_or(MergeChoice::Merged, |m| m.shown),
            head: head.map(|e| e.id),
        });
        self.show_merge();
        Ok((
            format!("Look over the merge of {other}, then accept it"),
            Value::Null,
        ))
    }

    /// Puts the merge screen's chosen project into the 3D view.
    fn show_merge(&mut self) {
        let shown = self.versions.merging.as_ref().and_then(|m| {
            let side = m.screen.side(m.shown).ok()?;
            Some(side.comparison.clone())
        });
        self.compare = shown;
        self.revision += 1;
    }
}

fn swatch(ui: &mut egui::Ui, colour: [f32; 3], text: String) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        let [r, g, b] = colour.map(|c| (c * 255.0).round() as u8);
        ui.painter()
            .rect_filled(rect, 2.0, egui::Color32::from_rgb(r, g, b));
        ui.label(text);
    });
}

fn comparison(ui: &mut egui::Ui, model: &mut Model, actions: &mut Vec<Action>) {
    if model.versions.merging.is_some() {
        return;
    }
    let Some(result) = &model.compare else { return };
    let heading = model.versions.comparing.clone().unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!(
            "Comparing \"{}\" with \"{}\"",
            heading.0, heading.1
        ));
        if ui.button("Close comparison").clicked() {
            actions.push(Action::Version(VersionOp::CloseCompare));
        }
    });
    legend(ui, result);
    changes(ui, result);
    ui.separator();
}

fn legend(ui: &mut egui::Ui, result: &Comparison) {
    let (added, removed, changed) = result.counts;
    swatch(ui, ADDED, format!("{added} body added"));
    swatch(ui, CHANGED, format!("{changed} body changed"));
    swatch(ui, REMOVED, format!("{removed} body removed"));
}

fn changes(ui: &mut egui::Ui, result: &Comparison) {
    if result.changes.is_empty() {
        ui.weak("The features and parameters are the same.");
        return;
    }
    for change in &result.changes {
        let (mark, colour) = match change.kind {
            ChangeKind::Added => ("+", ADDED),
            ChangeKind::Removed => ("-", REMOVED),
            ChangeKind::Changed => ("~", CHANGED),
        };
        let [r, g, b] = colour.map(|c| (c * 255.0).round() as u8);
        let what = match change.scope {
            Scope::Part => "part",
            Scope::Feature => "feature",
            Scope::Parameter => "parameter",
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(egui::Color32::from_rgb(r, g, b), mark);
            let place = if change.part.is_empty() {
                String::new()
            } else {
                format!(" in {}", change.part)
            };
            ui.label(format!("{what} {}{place}", change.name));
            if !change.detail.is_empty() {
                ui.weak(&change.detail);
            }
        });
    }
}

fn branches(ui: &mut egui::Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let versions = &mut model.versions;
    let current = versions.current().map(|b| b.name.clone());
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Branch");
        let shown = current.clone().unwrap_or_default();
        egui::ComboBox::from_id_salt("branch")
            .selected_text(shown.clone())
            .show_ui(ui, |ui| {
                for branch in &versions.branches {
                    let chosen = branch.name == shown;
                    if ui.selectable_label(chosen, &branch.name).clicked() && !chosen {
                        actions.push(Action::Version(VersionOp::Switch(branch.name.clone())));
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut versions.new_branch)
                .desired_width(ui.available_width().min(110.0))
                .hint_text("New branch"),
        )
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "New branch name"));
        if ui
            .add_enabled(
                !branch_name(&versions.new_branch).is_empty(),
                egui::Button::new("Make branch"),
            )
            .clicked()
        {
            actions.push(Action::Version(VersionOp::NewBranch(
                versions.new_branch.clone(),
            )));
        }
    });
    let mut deleting = versions.deleting.clone();
    for branch in versions.branches.iter().filter(|b| !b.current) {
        ui.horizontal_wrapped(|ui| {
            ui.label(&branch.name);
            if deleting.as_deref() == Some(branch.name.as_str()) {
                ui.label("Delete it? What is only on it is lost.");
                if ui.small_button("Delete branch").clicked() {
                    actions.push(Action::Version(VersionOp::DeleteBranch(
                        branch.name.clone(),
                    )));
                }
                if ui.small_button("Keep").clicked() {
                    deleting = None;
                }
                return;
            }
            let button = ui.small_button("Merge into current").on_hover_text(format!(
                "Merge {} into {}",
                branch.name,
                shown_name(&current)
            ));
            if button.clicked() {
                actions.push(Action::Version(VersionOp::PreviewMerge(
                    branch.name.clone(),
                    Vec::new(),
                )));
            }
            if ui
                .small_button("Delete…")
                .on_hover_text(format!("Delete the branch {}", branch.name))
                .clicked()
            {
                deleting = Some(branch.name.clone());
            }
        });
    }
    versions.deleting = deleting;
}

fn shown_name(current: &Option<String>) -> &str {
    current.as_deref().unwrap_or("this branch")
}

/// The merge screen: which project the view shows, what differs, the conflicts and the
/// decision.
fn merge_screen(ui: &mut egui::Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let current = model.versions.current().map(|b| b.name.clone());
    let newest = model.versions.entries.first().map(|e| e.id.clone());
    let Some(merging) = &mut model.versions.merging else {
        return;
    };
    let mut op = None;
    if newest != merging.head {
        // Edited since: what is on the screen is not what would be merged.
        merging.head = newest;
        op = Some(VersionOp::PreviewMerge(
            merging.other.clone(),
            merging.resolutions(),
        ));
    }
    ui.strong(format!(
        "Merge {} into {}",
        merging.other,
        shown_name(&current)
    ));
    ui.label("Nothing changes until you accept.");
    ui.horizontal_wrapped(|ui| {
        ui.label("Show");
        for (choice, name) in [
            (MergeChoice::Mine, "Mine"),
            (MergeChoice::Theirs, "Theirs"),
            (MergeChoice::Merged, "Merged result"),
        ] {
            if ui.selectable_label(merging.shown == choice, name).clicked() {
                op = Some(VersionOp::ShowMerge(choice));
            }
        }
    });
    match merging.screen.side(merging.shown) {
        Ok(side) => {
            if side.failing > 0 {
                crate::copy::error(ui, &format!("{} feature(s) do not build.", side.failing));
            }
            if merging.shown == MergeChoice::Mine {
                ui.weak("The project as it is now.");
            } else {
                ui.weak("Compared with mine:");
                legend(ui, &side.comparison);
                changes(ui, &side.comparison);
            }
        }
        Err(problem) => {
            crate::copy::error(ui, problem);
        }
    }
    if !merging.screen.conflicts.is_empty() {
        ui.separator();
        ui.strong("Both sides changed");
        let mut chosen = false;
        for (conflict, side) in merging.screen.conflicts.iter().zip(&mut merging.sides) {
            ui.label(&conflict.place);
            ui.horizontal_wrapped(|ui| {
                let mine = format!("Keep mine: {}", conflict.mine);
                let theirs = format!("Take theirs: {}", conflict.theirs);
                chosen |= ui.radio_value(side, Side::Ours, mine).changed();
                chosen |= ui.radio_value(side, Side::Theirs, theirs).changed();
            });
        }
        if chosen {
            op = Some(VersionOp::PreviewMerge(
                merging.other.clone(),
                merging.resolutions(),
            ));
        }
    }
    ui.horizontal(|ui| {
        let accept = egui::Button::new("Accept merge");
        if ui
            .add_enabled(merging.screen.merged.is_ok(), accept)
            .clicked()
        {
            op = Some(VersionOp::Merge(
                merging.other.clone(),
                merging.resolutions(),
            ));
        }
        if ui.button("Cancel merge").clicked() {
            op = Some(VersionOp::CancelMerge);
        }
    });
    actions.extend(op.map(Action::Version));
    ui.separator();
}

/// One entry: its label, who made it, and what can be done with it.
fn entry_row(
    ui: &mut egui::Ui,
    versions: &mut Versions,
    entry: &Entry,
    newest: bool,
    actions: &mut Vec<Action>,
) {
    ui.horizontal_wrapped(|ui| {
        if let Some(name) = versions.name_of(&entry.id) {
            ui.strong(name);
        }
        ui.label(&entry.label);
        if is_agent(entry) {
            ui.colored_label(ui.visuals().hyperlink_color, "by Agent")
                .on_hover_text(format!("Made by {}", entry.actor));
        }
        ui.weak(ago(entry.time));
        if newest {
            ui.weak("(current)");
        }
    });
    // The name box was opened just now: it takes the keys.
    let mut opened = false;
    ui.horizontal_wrapped(|ui| {
        let id = &entry.id;
        if !newest
            && ui
                .small_button("Restore")
                .on_hover_text("Put the project back as it was here")
                .clicked()
        {
            actions.push(Action::Version(VersionOp::Restore(id.clone())));
        }
        if ui.small_button("Name").clicked() {
            opened = true;
            versions.naming = Some((id.clone(), String::new()));
        }
        compare_button(ui, versions, id, actions);
    });
    if let Some((target, typed)) = &mut versions.naming
        && target == &entry.id
    {
        let mut done = false;
        let text: &mut String = typed;
        ui.vertical(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut *text)
                    .desired_width(ui.available_width())
                    .hint_text("Version name"),
            );
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Version name")
            });
            if opened {
                field.request_focus();
            }
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Save name").clicked() || entered {
                    actions.push(Action::Version(VersionOp::Name(
                        target.clone(),
                        text.clone(),
                    )));
                    done = true;
                }
                if ui.button("Cancel").clicked() {
                    done = true;
                }
            });
        });
        if done {
            versions.naming = None;
        }
    }
}

/// The named versions that the list above does not show: they are on another branch, or one
/// that was deleted, or older than the list goes. A version someone named stays in reach.
fn other_named(ui: &mut egui::Ui, versions: &mut Versions, actions: &mut Vec<Action>) {
    let listed = |id: &EntryId| versions.entries.iter().any(|e| &e.id == id);
    let others: Vec<Version> = versions
        .names
        .iter()
        .filter(|v| !listed(&v.entry))
        .cloned()
        .collect();
    if others.is_empty() {
        return;
    }
    ui.strong("Other named versions");
    for version in others {
        ui.horizontal_wrapped(|ui| {
            ui.label(&version.name);
            ui.weak(ago(version.time));
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("Restore")
                .on_hover_text(format!(
                    "Put the project back as it was in {}",
                    version.name
                ))
                .clicked()
            {
                actions.push(Action::Version(VersionOp::Restore(version.entry.clone())));
            }
            compare_button(ui, versions, &version.entry, actions);
        });
        ui.separator();
    }
}

/// "Compare": the first press picks, the second compares the two.
fn compare_button(
    ui: &mut egui::Ui,
    versions: &mut Versions,
    id: &EntryId,
    actions: &mut Vec<Action>,
) {
    let label = if versions.pick.is_some() {
        "Compare with this"
    } else {
        "Compare"
    };
    if !ui.small_button(label).clicked() {
        return;
    }
    let Some(first) = versions.pick.take() else {
        versions.pick = Some(id.clone());
        return;
    };
    // The older of the two comes first: the list is newest first, and what it does not
    // show counts as older than what it does.
    let position = |e: &EntryId| {
        let listed = versions.entries.iter().position(|x| &x.id == e);
        listed.unwrap_or(usize::MAX)
    };
    let (old, new) = if position(&first) > position(id) {
        (first, id.clone())
    } else {
        (id.clone(), first)
    };
    actions.push(Action::Version(VersionOp::Compare(old, new)));
}

/// The entries newest first, with each run of two or more of the person's plain edits (no
/// name, not the newest) under one header.
fn groups(versions: &Versions) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for (index, entry) in versions.entries.iter().enumerate() {
        let plain = entry.actor == "user"
            && index != 0
            && entry.parents.len() < 2
            && versions.name_of(&entry.id).is_none();
        match out.last_mut() {
            Some(run)
                if plain
                    && run.iter().all(|&i| {
                        let e = &versions.entries[i];
                        e.actor == "user" && i != 0 && versions.name_of(&e.id).is_none()
                    }) =>
            {
                run.push(index);
            }
            _ => out.push(vec![index]),
        }
    }
    out
}

/// The panel.
pub fn panel(ui: &mut egui::Ui, model: &mut Model) {
    let Some(session) = model.session.as_ref() else {
        ui.weak("No project is open.");
        return;
    };
    model.versions.read(session, model.revision);
    let mut actions: Vec<Action> = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(problem) = &model.versions.problem {
                crate::copy::error(ui, problem);
                return;
            }
            comparison(ui, model, &mut actions);
            merge_screen(ui, model, &mut actions);
            branches(ui, model, &mut actions);
            ui.separator();
            if model.versions.pick.is_some() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Pick the second version to compare with.");
                    if ui.small_button("Cancel").clicked() {
                        model.versions.pick = None;
                    }
                });
            }
            if model.versions.entries.is_empty() {
                ui.weak("Nothing is recorded yet. Every change you make becomes an entry here.");
                other_named(ui, &mut model.versions, &mut actions);
                return;
            }
            let versions = &mut model.versions;
            for run in groups(versions) {
                if run.len() == 1 {
                    let entry = versions.entries[run[0]].clone();
                    entry_row(ui, versions, &entry, run[0] == 0, &mut actions);
                    ui.separator();
                    continue;
                }
                let first = versions.entries[run[0]].id.clone();
                let title = format!("{} edits by you", run.len());
                let open = versions.open.contains(&first);
                let header = egui::CollapsingHeader::new(title)
                    .id_salt(("run", first.0.as_str()))
                    .open(Some(open))
                    .show(ui, |ui| {
                        for &index in &run {
                            let entry = versions.entries[index].clone();
                            entry_row(ui, versions, &entry, false, &mut actions);
                            ui.separator();
                        }
                    });
                if header.header_response.clicked() {
                    if open {
                        versions.open.remove(&first);
                    } else {
                        versions.open.insert(first);
                    }
                }
            }
            other_named(ui, versions, &mut actions);
        });
    model.pending.extend(actions);
}
