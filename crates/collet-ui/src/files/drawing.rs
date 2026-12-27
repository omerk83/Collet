//! Save As, which keeps the kind of the document, and what the File menu does for drawings.

use std::path::{Component, Path, PathBuf};

use collet_app_core::Actor;
use eframe::egui;
use serde_json::json;

use super::{FIRST_PART, NewKind, Notice, busy, error, project_name};
use crate::App;
use crate::documents::Id;
use crate::problem::Problem;

/// `path` without its `.` and `..` steps, which a Windows verbatim path does not resolve.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for step in path.components() {
        match step {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

impl App {
    /// The first open document that the drawing shown draws and that has changes not saved.
    fn unsaved_model(&self) -> Option<(Id, String)> {
        let drawing = self.model.drawing_document()?;
        let own = self.model.folder.as_ref()?;
        let dir = if own.is_file() {
            own.parent()?
        } else {
            own.as_path()
        };
        let sources = drawing
            .model
            .iter()
            .chain(drawing.views.iter().map(|v| &v.source));
        sources.filter_map(|s| s.file.as_ref()).find_map(|file| {
            let id = self.tab_of(&lexical(&dir.join(file)))?;
            let tab = self.tabs().into_iter().find(|t| t.id == id && t.dirty)?;
            Some((id, tab.name))
        })
    }

    /// A drawing is made from its model's file on disk. While that model is open with changes
    /// not saved, a bar says so and saves it.
    pub(crate) fn unsaved_model_bar(&mut self, ui: &mut egui::Ui) {
        let Some((id, name)) = self.unsaved_model() else {
            return;
        };
        let mut save = false;
        egui::Panel::top("unsaved model").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("This drawing shows {name} as last saved, without its newer changes."),
                );
                save = ui.button(format!("Save {name} and update")).clicked();
            });
        });
        if !save {
            return;
        }
        let saved = self
            .parked(id)
            .and_then(|model| model.session.as_mut())
            .map(|session| session.save());
        match saved {
            Some(Ok(_)) => {
                if let Some(drawing) = &mut self.model.drawing {
                    drawing.views.key = None;
                }
                self.model.show_document();
                self.model.revision += 1;
            }
            Some(Err(e)) => self.model.problem = Some(e.to_string()),
            None => {}
        }
    }

    /// A new drawing of the part or assembly shown, next to it and named after it.
    pub(super) fn make_drawing(&mut self) {
        let Some(file) = self.model.folder.clone() else {
            return;
        };
        self.start_new_as(NewKind::Drawing);
        if let Some(new) = &mut self.files.new {
            new.name = file
                .file_stem()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            // In a file with several documents, the assembly shown or the part picked is drawn.
            let document = match &self.model.assembly {
                Some(assembly) => Some(assembly.doc.to_string()),
                None => self
                    .model
                    .current_part()
                    .and_then(|p| p["id"].as_str().map(str::to_owned)),
            };
            new.model = Some((file, document));
        }
    }

    /// The File menu's Export and Print of a drawing.
    pub(super) fn drawing_file_menu(&mut self, ui: &mut eframe::egui::Ui) {
        let free = !busy(&self.model) && !self.model.exporting();
        ui.add_enabled_ui(free, |ui| {
            ui.menu_button("Export", |ui| {
                for (label, format) in [("PDF…", "pdf"), ("DXF…", "dxf")] {
                    if ui.button(label).clicked() {
                        ui.close();
                        self.export_drawing(format);
                    }
                }
            });
            if ui.button("Print…").clicked() {
                ui.close();
                self.model
                    .pending
                    .push(crate::actions::Action::PrintDrawing);
            }
        });
    }

    /// File > Export: every sheet of the drawing shown, as `pdf` or `dxf`.
    pub(crate) fn export_drawing(&mut self, format: &str) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let name = project_name(&self.model);
        let title = format!("Export {}", format.to_ascii_uppercase());
        if let Some(file) = self.files.folders.pick_export(&title, start, &name, format) {
            self.model.start_export(&file, format, false);
        }
    }

    /// Print: the drawing as a PDF, opened with the system's viewer.
    pub(crate) fn print_drawing(&mut self) {
        let file = crate::drawing::print_file(&project_name(&self.model));
        self.model.start_export(&file, "pdf", true);
    }

    /// A picture, such as a logo, for the sheet format being edited.
    pub(crate) fn choose_picture(&mut self) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        if let Some(file) = self
            .files
            .folders
            .pick_picture("Picture to put on the sheet format", start)
        {
            self.model.add_picture(&file);
        }
    }

    /// The part or assembly the drawing shown is of.
    pub(crate) fn choose_drawing_model(&mut self) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let Some(file) = self
            .files
            .folders
            .pick_component("The part or assembly to draw", start)
        else {
            return;
        };
        // A renamed or moved model is found again for every view of it.
        let doc = self.model.drawing.as_ref().map(|s| s.doc.clone());
        let moved = match (doc, &mut self.model.session) {
            (Some(doc), Some(session)) => session.drawing_relinks(&doc, &file),
            _ => Vec::new(),
        };
        if moved.is_empty() {
            self.model
                .drawing_command("drawing.set", json!({"model": {"path": file}}));
        } else {
            self.model
                .drawing_command("drawing.link", json!({"files": moved}));
        }
    }

    /// Save As: to a `.colletprt` file (`file`), or to a folder.
    pub(super) fn save_as(&mut self, file: bool) {
        if busy(&self.model) || self.model.session.is_none() {
            return;
        }
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let picked = if file {
            let name = project_name(&self.model);
            let name = if name.is_empty() { FIRST_PART } else { &name };
            if self.model.is_drawing() {
                self.files.folders.pick_save_drawing("Save as", start, name)
            } else if self.model.is_assembly() {
                self.files
                    .folders
                    .pick_save_assembly("Save as", start, name)
            } else {
                self.files.folders.pick_save("Save as", start, name)
            }
        } else {
            self.files
                .folders
                .pick("Save the project as a copy in", start)
        };
        let Some(folder) = picked else {
            return;
        };
        let was = project_name(&self.model);
        let part_file = file && !self.model.is_drawing() && !self.model.is_assembly();
        let session = self.model.session.as_mut().expect("checked above");
        match session.save_as(&folder) {
            Ok(_) => {
                self.model.saved_from = self.model.folder.replace(folder.clone());
                if part_file {
                    self.rename_part_with_file(&was);
                }
                let remembered = self.files.remember(&folder);
                self.model.notice = Some(match remembered {
                    Ok(()) => Notice {
                        text: format!("Saved as {}", folder.display()),
                        error: false,
                    },
                    Err(e) => error(e),
                });
            }
            Err(e) => self.model.report(Problem::new(
                "Save As",
                e.to_string(),
                "Check that the place is writable and has room, or choose another one.",
            )),
        }
    }

    /// After Save As, the part that was named after the old file takes the new name.
    fn rename_part_with_file(&mut self, was: &str) {
        let now = project_name(&self.model);
        let Some(session) = self.model.session.as_mut() else {
            return;
        };
        let part = {
            let snapshot = session.working_snapshot();
            let mut parts = snapshot.project.parts();
            match (parts.next(), parts.next()) {
                (Some(part), None) if part.name == was && now != was => part.id.to_string(),
                _ => return,
            }
        };
        let params = json!({"part": part, "name": now});
        let renamed = match session.run(Actor::User, "part.rename", params) {
            Ok(_) => session.save().map(|_| ()).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        if let Err(e) = renamed {
            self.model.notice = Some(error(e));
        }
    }
}
