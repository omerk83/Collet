//! File > New: the dialog for a new part or assembly, and making it.

use std::path::{Path, PathBuf};

use collet_app_core::{
    ASSEMBLY_EXTENSION, Actor, DRAWING_EXTENSION, EXTENSION, Session, is_assembly, is_drawing,
};
use eframe::egui;
use serde_json::json;

use super::Next;
use crate::App;

/// What New makes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NewKind {
    #[default]
    Part,
    Assembly,
    Drawing,
}

impl NewKind {
    fn word(self) -> &'static str {
        match self {
            NewKind::Part => "part",
            NewKind::Assembly => "assembly",
            NewKind::Drawing => "drawing",
        }
    }
}

/// The New Project dialog as it is being filled in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct NewProject {
    pub(super) kind: NewKind,
    /// The part or assembly file a new drawing is of, if it was made from one, and which
    /// part of it.
    pub(super) model: Option<(PathBuf, Option<String>)>,
    pub(super) name: String,
    pub(super) location: Option<PathBuf>,
    /// True until the dialog has been drawn once: the name box takes the keys then.
    pub(super) opened: bool,
}

impl NewProject {
    fn extension(&self) -> &'static str {
        match self.kind {
            NewKind::Part => EXTENSION,
            NewKind::Assembly => ASSEMBLY_EXTENSION,
            NewKind::Drawing => DRAWING_EXTENSION,
        }
    }

    /// The file the dialog would make: `name.colletprt` (or `.colletasm`) in the chosen
    /// location.
    fn file(&self) -> Option<PathBuf> {
        let name = self.name.trim();
        let ok = !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != "..";
        let file = format!("{}.{}", name_without_extension(name), self.extension());
        ok.then(|| self.location.as_ref().map(|l| l.join(file)))
            .flatten()
    }
}

/// `name` without an extension of ours the person typed themselves.
fn name_without_extension(name: &str) -> &str {
    for extension in [EXTENSION, ASSEMBLY_EXTENSION, DRAWING_EXTENSION] {
        let suffix = format!(".{extension}");
        if let Some(at) = name.len().checked_sub(suffix.len())
            && name.is_char_boundary(at)
            && name[at..].eq_ignore_ascii_case(&suffix)
        {
            return &name[..at];
        }
    }
    name
}

impl App {
    pub(super) fn new_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut new) = self.files.new.take() else {
            return;
        };
        let mut done = None;
        let mut browse = false;
        egui::Modal::new(egui::Id::unique("collet new project")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(360.0);
            if crate::shortcuts::take_escape(ui) {
                done = Some(false);
            }
            ui.heading(format!("New {}", new.kind.word()));
            ui.add_space(4.0);
            egui::Grid::new("new project")
                .num_columns(2)
                .show(ui, |ui| {
                    let label = ui.label("Name");
                    let field = ui
                        .add(egui::TextEdit::singleline(&mut new.name).hint_text("Bracket"))
                        .labelled_by(label.id);
                    if std::mem::take(&mut new.opened) {
                        field.request_focus();
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        done = Some(true);
                    }
                    ui.end_row();
                    ui.label("In");
                    ui.horizontal_wrapped(|ui| {
                        match &new.location {
                            Some(location) => {
                                let text = location.display().to_string();
                                ui.add(egui::Label::new(&text).truncate())
                                    .on_hover_text(text);
                            }
                            None => {
                                ui.weak("no folder chosen");
                            }
                        }
                        browse = ui.button("Browse…").clicked();
                    });
                    ui.end_row();
                });
            if let Some(file) = new.file() {
                ui.weak(format!(
                    "The {} goes into {}",
                    new.kind.word(),
                    file.display()
                ));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ready = new.file().is_some();
                if ui.add_enabled(ready, egui::Button::new("Create")).clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
        });
        if browse {
            let start = new.location.clone();
            if let Some(location) = self.files.folders.pick("New project in", start.as_deref()) {
                new.location = Some(location);
            }
        }
        match done {
            Some(true) => match new.file() {
                Some(folder) => {
                    let name = name_without_extension(new.name.trim()).to_owned();
                    let model = new.model;
                    self.request(Next::New {
                        folder,
                        name,
                        model,
                    });
                }
                None => self.files.new = Some(new),
            },
            Some(false) => {}
            None => self.files.new = Some(new),
        }
    }
}

/// Makes a project called `name` in `folder` with one part, saved.
pub(super) fn new_project(
    folder: &Path,
    name: &str,
    model: Option<&(PathBuf, Option<String>)>,
    config: Option<&Path>,
) -> Result<(), String> {
    let mut session = Session::create(folder, name).map_err(|e| e.to_string())?;
    if let Some(config) = config {
        let length = collet_app_core::presets::new_units(config);
        if length != "mm" {
            session
                .run(Actor::User, "project.set_units", json!({"length": length}))
                .map_err(|e| e.to_string())?;
        }
    }
    // A new assembly or drawing file starts with its document already.
    if !is_assembly(folder) && !is_drawing(folder) {
        session
            .run(Actor::User, "part.create", json!({"name": name}))
            .map_err(|e| e.to_string())?;
    }
    if let Some(config) = config
        && let Some(drawing) = session.drawing_document()
    {
        session
            .apply_presets(&drawing, config)
            .map_err(|e| e.to_string())?;
    }
    if let Some((model, part)) = model
        && let Some(drawing) = session.drawing_document()
    {
        let mut of = json!({"path": model});
        if let Some(part) = part {
            of["document"] = json!(part);
        }
        let set = json!({"drawing": drawing, "model": of});
        if let Err(e) = session.run(Actor::User, "drawing.set", set) {
            // Nothing half made is left behind to be in the way of a second try.
            let _ = session.close();
            let _ = std::fs::remove_file(folder);
            return Err(e.to_string());
        }
    }
    session.save().map_err(|e| e.to_string())?;
    session.close().map_err(|e| e.to_string())
}
