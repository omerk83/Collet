//! The File menu: new, open, recent, close, save as, and the question about unsaved changes
//! that comes before a project is closed. New and Open add a tab (see `documents`) and close
//! nothing.
//!
//! Folders are chosen through [`Folders`]: the system's folder dialog in the application
//! (the `rfd` crate), a list of answers in tests, so that no test opens a dialog.
//!
//! The recent projects (at most [`RECENT`], newest first) are kept in the settings file under
//! the key `recent`, next to the interface settings.

use std::path::{Path, PathBuf};

use collet_app_core::{
    ASSEMBLY_EXTENSION, DRAWING_EXTENSION, EXTENSION, KernelChoice, Session, is_package,
};
use eframe::egui;
use serde_json::json;

mod drawing;
mod home;
mod new;

use crate::actions::{Action, Notice};
use crate::problem::{self, Problem, Target};
use crate::{App, Model, documents};
pub(crate) use new::NewKind;
use new::{NewProject, new_project};

/// How many projects the Open Recent menu remembers.
pub const RECENT: usize = 8;

/// The name of the part a new project starts with (SolidWorks numbers new documents).
pub const FIRST_PART: &str = "Part1";

/// Asks the user for a folder, or for a project file.
pub trait Folders {
    /// A folder chosen by the user, or `None` if they cancelled. `title` says what for;
    /// `start` is where the dialog opens.
    fn pick(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf>;

    /// A file or a folder chosen for opening a project, or `None` if they cancelled. The
    /// application's dialog offers project files; tests answer with the same list as
    /// [`Folders::pick`].
    fn pick_project(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// A `.colletprt` file to save to (it may exist: the dialog asks before replacing it),
    /// or `None` if they cancelled. `name` is the suggested file name. Tests answer with the
    /// same list as [`Folders::pick`]; an answer without the extension is a folder.
    fn pick_save(&mut self, title: &str, start: Option<&Path>, _name: &str) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// A part or sub-assembly file to insert into an assembly, or `None` if they
    /// cancelled. Tests answer with the same list as [`Folders::pick`].
    fn pick_component(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// [`Folders::pick_save`] for an assembly: a `.colletasm` file.
    fn pick_save_assembly(
        &mut self,
        title: &str,
        start: Option<&Path>,
        name: &str,
    ) -> Option<PathBuf> {
        self.pick_save(title, start, name)
    }

    /// [`Folders::pick_save`] for a drawing: a `.colletdrw` file.
    fn pick_save_drawing(
        &mut self,
        title: &str,
        start: Option<&Path>,
        name: &str,
    ) -> Option<PathBuf> {
        self.pick_save(title, start, name)
    }

    /// A file to export to, or `None` if they cancelled. `extension` is `stl` or `3mf`; `name`
    /// is the suggested file name without it. Tests answer with the same list as
    /// [`Folders::pick`].
    fn pick_export(
        &mut self,
        title: &str,
        start: Option<&Path>,
        _name: &str,
        _extension: &str,
    ) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// Pictures and PDF files to attach to a request to the agent; none if cancelled. Tests
    /// answer with one path of the same list as [`Folders::pick`].
    fn pick_attachments(&mut self, title: &str, start: Option<&Path>) -> Vec<PathBuf> {
        self.pick(title, start).into_iter().collect()
    }

    /// A PNG or JPEG picture to read, or `None` if they cancelled. Tests answer with the
    /// same list as [`Folders::pick`].
    fn pick_picture(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// A STEP file to read, or `None` if they cancelled. Tests answer with the same list as
    /// [`Folders::pick`].
    fn pick_step(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// A STEP file to write (the dialog asks before replacing one), or `None` if they
    /// cancelled. `name` is the suggested file name without its extension. Tests answer with
    /// the same list as [`Folders::pick`].
    fn pick_step_save(
        &mut self,
        title: &str,
        start: Option<&Path>,
        _name: &str,
    ) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// A design table (CSV or Excel) to read, or `None` if they cancelled. Tests answer with
    /// the same list as [`Folders::pick`].
    fn pick_table(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        self.pick(title, start)
    }

    /// A design table file to write (the dialog asks before replacing one), or `None` if they
    /// cancelled. Tests answer with the same list as [`Folders::pick`].
    fn pick_table_save(
        &mut self,
        title: &str,
        start: Option<&Path>,
        _name: &str,
    ) -> Option<PathBuf> {
        self.pick(title, start)
    }
}

/// The system's folder and file dialogs.
#[derive(Debug, Default)]
pub struct Native;

impl Folders for Native {
    fn pick(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_folder()
    }

    fn pick_project(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title(title).add_filter(
            "Collet part, assembly, drawing or project",
            &[EXTENSION, ASSEMBLY_EXTENSION, DRAWING_EXTENSION, "json"],
        );
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_file()
    }

    fn pick_attachments(&mut self, title: &str, start: Option<&Path>) -> Vec<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Pictures and PDF", &["png", "jpg", "jpeg", "webp", "pdf"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_files().unwrap_or_default()
    }

    fn pick_picture(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("PNG or JPEG picture", &["png", "jpg", "jpeg"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_file()
    }

    fn pick_step(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("STEP", &["step", "stp"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_file()
    }

    fn pick_table(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Design table", &["xlsx", "csv"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_file()
    }

    fn pick_table_save(
        &mut self,
        title: &str,
        start: Option<&Path>,
        name: &str,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(format!("{name}.xlsx"))
            .add_filter("Excel workbook", &["xlsx"])
            .add_filter("CSV", &["csv"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        confirmed(with_extension(dialog.save_file()?, &["xlsx", "csv"]))
    }

    fn pick_step_save(&mut self, title: &str, start: Option<&Path>, name: &str) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(format!("{name}.step"))
            .add_filter("STEP", &["step", "stp"]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        confirmed(with_extension(dialog.save_file()?, &["step", "stp"]))
    }

    fn pick_component(&mut self, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .add_filter("Collet part or assembly", &[EXTENSION, ASSEMBLY_EXTENSION]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_file()
    }

    fn pick_save_assembly(
        &mut self,
        title: &str,
        start: Option<&Path>,
        name: &str,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(format!("{name}.{ASSEMBLY_EXTENSION}"))
            .add_filter("Collet assembly", &[ASSEMBLY_EXTENSION]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        confirmed(with_extension(dialog.save_file()?, &[ASSEMBLY_EXTENSION]))
    }

    fn pick_save(&mut self, title: &str, start: Option<&Path>, name: &str) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(format!("{name}.{EXTENSION}"))
            .add_filter("Collet part", &[EXTENSION]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        confirmed(with_extension(dialog.save_file()?, &[EXTENSION]))
    }

    fn pick_save_drawing(
        &mut self,
        title: &str,
        start: Option<&Path>,
        name: &str,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(format!("{name}.{DRAWING_EXTENSION}"))
            .add_filter("Collet drawing", &[DRAWING_EXTENSION]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        confirmed(with_extension(dialog.save_file()?, &[DRAWING_EXTENSION]))
    }

    fn pick_export(
        &mut self,
        title: &str,
        start: Option<&Path>,
        name: &str,
        extension: &str,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(format!("{name}.{extension}"))
            .add_filter(extension.to_ascii_uppercase(), &[extension]);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        confirmed(with_extension(dialog.save_file()?, &[extension]))
    }
}

/// The file a save dialog's answer stands for, and whether writing it would replace a file
/// the dialog did not ask about: the dialog only asks about the name as typed, not about
/// the one with the extension added (`bracket v1.2` has none of ours, on Windows either).
fn with_extension(picked: PathBuf, accepted: &[&str]) -> (PathBuf, bool) {
    let has_one = picked
        .extension()
        .is_some_and(|e| accepted.iter().any(|a| e.eq_ignore_ascii_case(a)));
    if has_one {
        return (picked, false);
    }
    let mut name = picked.into_os_string();
    name.push(format!(".{}", accepted[0]));
    let file = PathBuf::from(name);
    let replaces = file.exists();
    (file, replaces)
}

/// Asks before replacing, where the dialog could not; `None` if the answer is no.
fn confirmed((file, replaces): (PathBuf, bool)) -> Option<PathBuf> {
    if replaces {
        let name = file
            .file_name()
            .unwrap_or(file.as_os_str())
            .to_string_lossy();
        let answer = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("Replace file?")
            .set_description(format!("{name} already exists. Do you want to replace it?"))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer != rfd::MessageDialogResult::Yes {
            return None;
        }
    }
    Some(file)
}

#[cfg(test)]
mod save_names {
    use super::*;

    #[test]
    fn an_added_extension_that_lands_on_a_file_is_noticed() {
        let folder = std::env::temp_dir().join(format!("collet-save-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        for name in ["zz.colletprt", "bracket v1.2.colletprt", "part.step"] {
            std::fs::write(folder.join(name), "old").expect("written");
        }
        for (typed, accepted, file, replaces) in [
            ("zz", &[EXTENSION][..], "zz.colletprt", true),
            ("bracket v1.2", &[EXTENSION], "bracket v1.2.colletprt", true),
            ("new", &[EXTENSION], "new.colletprt", false),
            // The dialog saw this very name and asked.
            ("zz.colletprt", &[EXTENSION], "zz.colletprt", false),
            ("zz.COLLETPRT", &[EXTENSION], "zz.COLLETPRT", false),
            ("part", &["step", "stp"], "part.step", true),
        ] {
            let got = with_extension(folder.join(typed), accepted);
            assert_eq!(got, (folder.join(file), replaces), "{typed}");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// `1 body`, `3 bodies`.
fn bodies(count: usize) -> String {
    format!("{count} {}", if count == 1 { "body" } else { "bodies" })
}

/// True if `path` is a project that can be opened: a `.colletprt` file, or a folder with a
/// `project.json`.
fn holds_project(path: &Path) -> bool {
    if is_package(path) {
        path.is_file()
    } else {
        path.join(collet_app_core::PROJECT_FILE).is_file()
    }
}

/// The project a picked path names: a `.colletprt` file, the folder itself, or the folder
/// that holds its `project.json`. Anything else is refused with a message.
pub fn project_folder(picked: &Path) -> Result<PathBuf, String> {
    if is_package(picked) && picked.is_file() {
        return Ok(picked.to_owned());
    }
    if picked.is_dir() {
        return Ok(picked.to_owned());
    }
    let is_project_file =
        picked.file_name() == Some(std::ffi::OsStr::new(collet_app_core::PROJECT_FILE));
    match picked.parent() {
        Some(folder) if is_project_file && picked.is_file() => Ok(folder.to_owned()),
        _ => Err(format!(
            "{} is not a project. Choose a .{EXTENSION} file, {} or a project folder.",
            picked.display(),
            collet_app_core::PROJECT_FILE
        )),
    }
}

/// What happens once the question about unsaved changes is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Make a part file `file` (`name.colletprt`) called `name` and open it.
    New {
        /// The part file.
        folder: PathBuf,
        /// The project's name.
        name: String,
        /// The part or assembly a new drawing is of, if it was made from one, and which
        /// part of it.
        model: Option<(PathBuf, Option<String>)>,
    },
    /// Open the project in this folder.
    Open(PathBuf),
    /// Close the project looked at; the window stays.
    Close,
    /// Close every open project.
    CloseAll,
    /// Close the window.
    Quit,
}

impl Next {
    /// The end of the question "Save the changes to … before …?".
    fn before(&self) -> &'static str {
        match self {
            Next::New { .. } => "making a new project",
            Next::Open(_) => "opening another project",
            Next::Close | Next::CloseAll => "closing it",
            Next::Quit => "closing Collet",
        }
    }
}

/// An answer to the question about unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Save, then go on.
    Save,
    /// Throw the changes away, then go on.
    DontSave,
    /// Stay where we are.
    Cancel,
}

/// What the File menu keeps between frames.
pub struct Files {
    folders: Box<dyn Folders>,
    /// The recent projects, newest first.
    recent: Vec<PathBuf>,
    /// The settings file the recent projects are kept in.
    file: Option<PathBuf>,
    /// The kernel every project is opened with.
    kernel: Option<KernelChoice>,
    /// What waits for the answer to the question about unsaved changes.
    asking: Option<Next>,
    /// The documents whose changes the person chose not to keep, while Exit or Close All
    /// is still asking about others: nothing is thrown away until the last answer.
    discard: Vec<documents::Id>,
    /// What waits for the answer about an unattended run that would be lost.
    run_asking: Option<Next>,
    /// The New Project dialog, while it is open.
    new: Option<NewProject>,
    /// Set once the window may close.
    quitting: bool,
    /// Set once the window was told to close.
    closed: bool,
    /// The window title last asked for.
    title: String,
}

impl Files {
    /// The dialogs.
    pub(crate) fn folders(&mut self) -> &mut dyn Folders {
        self.folders.as_mut()
    }

    /// The File menu's state as the application starts, and the project to open: only one
    /// that was asked for. Without one nothing is open, as in SolidWorks, and the recent
    /// projects are offered.
    pub(crate) fn start(options: &crate::Options) -> (Files, Option<PathBuf>) {
        let recent: Vec<PathBuf> = options.settings.as_deref().map_or_else(Vec::new, |file| {
            let list = crate::settings::read_key(file, "recent");
            let paths = list.as_array().map(Vec::as_slice).unwrap_or_default();
            paths
                .iter()
                .filter_map(|path| path.as_str().map(PathBuf::from))
                .take(RECENT)
                .collect()
        });
        let project = options.project.clone();
        let files = Files {
            folders: Box::new(Native),
            recent,
            file: options.settings.clone(),
            kernel: options.kernel,
            asking: None,
            run_asking: None,
            discard: Vec::new(),
            new: None,
            quitting: false,
            closed: false,
            title: String::new(),
        };
        (files, project)
    }

    /// The name of the kernel projects are opened with, if one was asked for.
    pub(crate) fn kernel_name(&self) -> Option<&'static str> {
        self.kernel.map(|k| k.name())
    }

    /// The recent projects, newest first.
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }

    /// Puts `folder` first in the recent projects and writes the list.
    fn remember(&mut self, folder: &Path) -> Result<(), String> {
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
        self.recent.retain(|f| *f != folder);
        self.recent.insert(0, folder);
        self.recent.truncate(RECENT);
        self.write()
    }

    fn forget(&mut self, folder: &Path) -> Result<(), String> {
        self.recent.retain(|f| f != folder);
        self.write()
    }

    fn write(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let list: Vec<String> = self
            .recent
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect();
        crate::settings::write_keys(file, &json!({"recent": list}))
            .map_err(|e| format!("The list of recent projects could not be saved: {e}"))
    }
}

fn error(text: impl Into<String>) -> Notice {
    Notice {
        text: text.into(),
        error: true,
    }
}

/// True while a property panel or a sketch is open: projects are not switched under them.
fn busy(model: &Model) -> bool {
    model.editing.is_some() || model.sketch.active()
}

/// The name a project is shown by: its own, or its folder's.
pub(crate) fn project_name(model: &Model) -> String {
    // A file is called what the file is called, as in SolidWorks.
    if let Some(file) = model.folder.as_ref().filter(|f| is_package(f))
        && let Some(stem) = file.file_stem()
    {
        return stem.to_string_lossy().into_owned();
    }
    let named = model
        .session
        .as_ref()
        .map(|s| s.bus().committed().project.name.clone());
    named
        .filter(|name| !name.is_empty())
        .or_else(|| {
            let name = model.folder.as_ref()?.file_name()?;
            Some(name.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
}

impl App {
    /// Answers the File menu's questions with `folders` from now on (tests: no dialog).
    pub fn set_folders(&mut self, folders: Box<dyn Folders>) {
        self.files.folders = folders;
    }

    /// Files the person picks to attach to a request to the agent.
    pub(crate) fn pick_attachments(&mut self) -> Vec<PathBuf> {
        self.files
            .folders
            .pick_attachments("Attach pictures or drawings", None)
    }

    /// What the File menu keeps: the recent projects.
    pub fn files(&self) -> &Files {
        &self.files
    }

    /// True while the question about unsaved changes is shown.
    pub fn asking(&self) -> bool {
        self.files.asking.is_some()
    }

    /// True while a dialog is up, so that keys do not act behind it: a question (unsaved
    /// changes, document recovery, an outside chat's change, and so on), New Project, a
    /// problem or a warning, Options, or a report window.
    pub(crate) fn dialog_open(&self) -> bool {
        let problem = self.model.report_open && self.model.report.is_some();
        self.files.asking.is_some()
            || self.files.run_asking.is_some()
            || self.files.new.is_some()
            || self.recovering()
            || self.warning()
            || problem
            || self.chat_asking()
            || self.model.keep_values.is_some()
            || self
                .model
                .sketch
                .editor
                .as_ref()
                .is_some_and(|e| e.discarding)
            || self.options.is_open()
            || self.model.drawing_confirming()
            || self.report_tool.is_open()
            || self.report_tool.waiting_open()
    }

    /// True while the New Project dialog is up.
    pub(crate) fn new_open(&self) -> bool {
        self.files.new.is_some()
    }

    /// True once the window was allowed to close.
    pub fn quitting(&self) -> bool {
        self.files.quitting
    }

    /// The File menu.
    pub(crate) fn file_menu(&mut self, ui: &mut egui::Ui) {
        let bindings = self.bindings.clone();
        let key = |id: &str| {
            let text = bindings.primary_text(id);
            (!text.is_empty()).then_some(text)
        };
        let open = self.model.session.is_some();
        let free = !busy(&self.model);
        let entry = |ui: &mut egui::Ui, enabled: bool, label: &str, keys: Option<String>| {
            let mut button = egui::Button::new(label);
            if let Some(keys) = keys {
                button = button.shortcut_text(keys);
            }
            ui.add_enabled(enabled, button).clicked()
        };
        if entry(ui, true, "New…", key("file.new")) {
            self.start_new();
        }
        if entry(ui, true, "New Assembly…", key("file.new-assembly")) {
            self.start_new_as(NewKind::Assembly);
        }
        if entry(ui, true, "New Drawing…", None) {
            self.start_new_as(NewKind::Drawing);
        }
        let saved = self.model.folder.as_deref().is_some_and(is_package);
        let make = if self.model.is_assembly() {
            "Make Drawing from Assembly…"
        } else {
            "Make Drawing from Part…"
        };
        if open && !self.model.is_drawing() && entry(ui, saved, make, None) {
            self.make_drawing();
        }
        if entry(ui, true, "Open…", key("file.open")) {
            self.open_project();
        }
        if entry(ui, true, "Open Folder…", key("file.open-folder")) {
            self.open_folder();
        }
        ui.add_enabled_ui(!self.files.recent.is_empty(), |ui| {
            ui.menu_button("Open Recent", |ui| {
                for folder in self.files.recent.clone() {
                    let name = folder.file_name().map_or_else(
                        || folder.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    let hover = folder.display().to_string();
                    if ui.button(name).on_hover_text(hover).clicked() {
                        self.request(Next::Open(folder));
                    }
                }
            });
        });
        if entry(ui, free && open, "Close", key("file.close")) {
            self.request(Next::Close);
        }
        ui.separator();
        if entry(ui, open, "Save", key("file.save")) {
            self.model.pending.push(Action::Save);
        }
        if entry(ui, free && open, "Save As…", key("file.save-as")) {
            self.save_as(true);
        }
        if entry(
            ui,
            free && open,
            "Save As Folder…",
            key("file.save-as-folder"),
        ) {
            self.save_as(false);
        }
        // A drawing has no solids to export or print; it has its own.
        let solids = !self.model.is_drawing();
        if !solids {
            self.drawing_file_menu(ui);
        }
        ui.add_enabled_ui(free && open && solids, |ui| {
            ui.menu_button("Export", |ui| {
                for (label, format, id) in [
                    ("STL (binary)…", "stl", "file.export-stl"),
                    ("STL (ASCII)…", "stl-ascii", "file.export-stl-ascii"),
                    ("3MF…", "3mf", "file.export-3mf"),
                    ("glTF for Blender…", "glb", "file.export-glb"),
                ] {
                    if entry(ui, true, label, key(id)) {
                        ui.close();
                        self.export(format);
                    }
                }
                if entry(ui, true, "STEP…", key("file.export-step")) {
                    ui.close();
                    self.export_step();
                }
            });
        });
        if entry(ui, open, "Properties…", None) {
            ui.close();
            self.properties.open();
        }
        if entry(
            ui,
            free && open && solids,
            "Send to Slicer",
            key("file.slicer"),
        ) {
            self.model.pending.push(Action::SendToSlicer);
        }
        ui.separator();
        if entry(
            ui,
            free && open && solids,
            "Import STEP…",
            key("file.import-step"),
        ) {
            self.import_step();
        }
        ui.separator();
        if entry(ui, true, "Exit", key("file.exit")) {
            self.request(Next::Quit);
        }
    }

    /// A File menu shortcut. False if `id` is not one of them.
    pub(crate) fn file_command(&mut self, id: &str) -> bool {
        let dialog = self.dialog_open();
        let blocked = busy(&self.model) || dialog;
        match id {
            "file.new" if !dialog => self.start_new(),
            "file.new-assembly" if !dialog => self.start_new_as(NewKind::Assembly),
            "file.open" if !dialog => self.open_project(),
            "file.open-folder" if !dialog => self.open_folder(),
            "window.next" if !dialog => self.activate_next(1),
            "window.previous" if !dialog => self.activate_next(-1),
            "window.close-all" if !dialog => self.request(Next::CloseAll),
            "file.close" if !blocked && self.model.session.is_some() => self.request(Next::Close),
            "file.save" => self.model.pending.push(Action::Save),
            "file.save-as" if !blocked => self.save_as(true),
            "file.save-as-folder" if !blocked => self.save_as(false),
            "file.export-stl" if !blocked => self.export("stl"),
            "file.export-stl-ascii" if !blocked => self.export("stl-ascii"),
            "file.export-3mf" if !blocked => self.export("3mf"),
            "file.export-glb" if !blocked => self.export("glb"),
            "file.export-step" if !blocked => self.export_step(),
            "file.slicer" => self.model.pending.push(Action::SendToSlicer),
            "file.import-step" if !blocked => self.import_step(),
            "file.exit" => self.request(Next::Quit),
            "file.new"
            | "file.new-assembly"
            | "file.open"
            | "file.open-folder"
            | "window.next"
            | "window.previous"
            | "window.close-all"
            | "file.close"
            | "file.save-as"
            | "file.save-as-folder"
            | "file.export-stl"
            | "file.export-stl-ascii"
            | "file.export-3mf"
            | "file.export-glb"
            | "file.export-step"
            | "file.import-step" => {}
            _ => return false,
        }
        true
    }

    /// Opens the New Project dialog. The location starts next to the open project.
    pub(crate) fn start_new(&mut self) {
        self.start_new_as(NewKind::Part);
    }

    /// The New dialog for a part or an assembly.
    pub(crate) fn start_new_as(&mut self, kind: NewKind) {
        let location = self
            .model
            .folder
            .as_ref()
            .and_then(|f| f.parent())
            .map(Path::to_owned)
            .or_else(|| self.files.recent.first()?.parent().map(Path::to_owned));
        self.files.new = Some(NewProject {
            kind,
            model: None,
            name: String::new(),
            location,
            opened: true,
        });
    }

    /// File > Open: a project file or a project folder, as the dialog gives it.
    fn open_project(&mut self) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let start = start.map(Path::to_owned);
        self.open_project_from(start.as_deref());
    }

    fn open_project_from(&mut self, start: Option<&Path>) {
        let Some(picked) = self.files.folders.pick_project("Open a project", start) else {
            return;
        };
        match project_folder(&picked) {
            Ok(folder) => self.request(Next::Open(folder)),
            Err(text) => self.model.report(Problem::new(
                "Open",
                text,
                "Choose a project folder or a .colletprt file.",
            )),
        }
    }

    /// Asks for the file of a new component and puts it into the assembly.
    pub(crate) fn pick_component(&mut self) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let Some(file) = self
            .files
            .folders
            .pick_component("Insert a component", start)
        else {
            return;
        };
        match self.model.insert_component(&file) {
            // The new component may be beyond what the view shows.
            Ok(()) => self.view.fit(),
            Err(text) => self.model.notice = Some(error(text)),
        }
    }

    /// Pack and Go: copies the assembly and every file it links into a folder.
    pub(crate) fn pack_and_go(&mut self) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let title = "Pack and Go: choose an empty folder";
        let Some(folder) = self.files.folders.pick(title, start) else {
            return;
        };
        self.model.pending.push(Action::run(
            "assembly.pack",
            json!({"folder": folder.to_string_lossy()}),
        ));
    }

    /// File > Export STEP on an assembly: every component where it sits.
    fn export_assembly_step(&mut self, assembly: collet_core::DocId) {
        let name = project_name(&self.model);
        let name = if name.is_empty() { FIRST_PART } else { &name };
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let title = "Export a STEP file";
        let Some(file) = self.files.folders.pick_step_save(title, start, name) else {
            return;
        };
        self.model.pending.push(Action::run(
            "assembly.export_step",
            json!({"assembly": assembly, "path": file.to_string_lossy()}),
        ));
    }

    /// Opens a component's file in a tab.
    pub(crate) fn open_file(&mut self, file: &Path) {
        self.request(Next::Open(file.to_owned()));
    }

    /// File > Open Folder: a folder only.
    fn open_folder(&mut self) {
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        if let Some(folder) = self.files.folders.pick("Open a project folder", start) {
            self.request(Next::Open(folder));
        }
    }

    /// File > Import STEP: the solids of a STEP file become one `Imported` feature at the end
    /// of the part (or at the rollback bar), as the agent's `part.import_step` makes them.
    fn import_step(&mut self) {
        let Some(part) = self.model.target_part() else {
            self.model.notice = Some(error("There is no part to import into."));
            return;
        };
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let Some(file) = self.files.folders.pick_step("Import a STEP file", start) else {
            return;
        };
        self.model.pending.push(Action::run(
            "part.import_step",
            json!({"part": part, "path": file.to_string_lossy()}),
        ));
    }

    /// File > Export STEP: the visible bodies of the part, up to its rollback bar.
    fn export_step(&mut self) {
        if let Err(why) = self.model.unless_busy() {
            self.model.notice = Some(error(&why));
            return;
        }
        if let Some(assembly) = self.model.assembly.as_ref().map(|a| a.doc.clone()) {
            self.export_assembly_step(assembly);
            return;
        }
        let Some(part) = self.model.target_part() else {
            self.model.notice = Some(error("There is no part to export."));
            return;
        };
        let name = self
            .model
            .display
            .as_ref()
            .and_then(|d| {
                d.report["parts"]
                    .as_array()?
                    .iter()
                    .find(|p| p["id"] == part.as_str())
                    .and_then(|p| p["name"].as_str().map(str::to_owned))
            })
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| FIRST_PART.to_owned());
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let Some(file) = self
            .files
            .folders
            .pick_step_save("Export a STEP file", start, &name)
        else {
            return;
        };
        self.model.pending.push(Action::run(
            "part.export_step",
            json!({"part": part, "path": file.to_string_lossy()}),
        ));
    }

    /// The part the tree has selected, else the first one.
    fn export_part(&self) -> Option<String> {
        self.model.selected_row().map(|row| row.part).or_else(|| {
            let display = self.model.display.as_ref()?;
            Some(display.report["parts"][0]["id"].as_str()?.to_owned())
        })
    }

    /// File > Send to Slicer and the Print button: writes the part's STEP (or 3MF, as the
    /// settings say) to its fixed file (`print.send_to_slicer`) and opens OrcaSlicer with it,
    /// or says how to reload. A body that is not valid, or any other failure, opens the
    /// problem dialog.
    pub(crate) fn send_to_slicer(&mut self) {
        const TITLE: &str = "Send to slicer";
        if busy(&self.model) || self.model.session.is_none() {
            self.model.notice = Some(error("Finish or cancel the open panel first."));
            return;
        }
        let mut params = serde_json::json!({
            "format": self.settings.slicer_file.id(),
            "tolerance": self.settings.export_detail.tolerance(),
        });
        let part = self.export_part();
        if let Some(part) = &part {
            params["part"] = serde_json::json!(part);
        }
        if let Err(why) = self.model.unless_busy() {
            self.model.notice = Some(error(&why));
            return;
        }
        let session = self.model.session.as_mut().expect("checked above");
        let id = part.as_deref().and_then(|p| p.parse().ok());
        if let Ok(Some(bad)) = collet_app_core::export::first_invalid(session, id.as_ref()) {
            let mut problem = Problem::new(TITLE, bad.what(), bad.advice());
            problem.target = Some(Target {
                label: format!("body {}, made by feature {}", bad.name, bad.feature_name),
                feature: bad.feature.clone(),
            });
            self.model.report(problem);
            return;
        }
        let result = session.run(collet_app_core::Actor::User, "print.send_to_slicer", params);
        match result {
            Ok(result) => {
                let path = PathBuf::from(result["path"].as_str().unwrap_or_default());
                let opened = collet_app_core::slicer::open(
                    &path,
                    result["replaced"].as_bool().unwrap_or(false),
                );
                if opened.failed {
                    self.model
                        .report(Problem::new(TITLE, opened.message, problem::TRY_AGAIN));
                } else {
                    self.model.notice = Some(Notice {
                        text: opened.message,
                        error: false,
                    });
                }
            }
            Err(e) => self
                .model
                .report(Problem::new(TITLE, e.to_string(), problem::TRY_AGAIN)),
        }
    }

    /// The Flat pattern window's Export DXF: asks for a file and writes it.
    pub(crate) fn export_flat(&mut self) {
        let name = project_name(&self.model);
        let name = if name.is_empty() { FIRST_PART } else { &name };
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let title = "Export flat pattern as DXF";
        let picked = self.files.folders.pick_export(title, start, name, "dxf");
        let Some(mut file) = picked else {
            return;
        };
        if file
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("dxf"))
        {
            let mut text = file.into_os_string();
            text.push(".dxf");
            file = PathBuf::from(text);
        }
        self.flatten.export(&mut self.model, &file);
    }

    /// File > Export: asks for a file and writes the part's visible bodies to it
    /// (`part.export`). `format` is `stl`, `stl-ascii`, `3mf` or `glb`.
    fn export(&mut self, format: &str) {
        if busy(&self.model) || self.model.session.is_none() {
            return;
        }
        let extension = match format {
            "3mf" | "glb" => format,
            _ => "stl",
        };
        let name = project_name(&self.model);
        let name = if name.is_empty() { FIRST_PART } else { &name };
        let start = self.model.folder.as_ref().and_then(|f| f.parent());
        let title = format!("Export as {}", extension.to_ascii_uppercase());
        let Some(mut file) = self
            .files
            .folders
            .pick_export(&title, start, name, extension)
        else {
            return;
        };
        if file
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case(extension))
        {
            let mut text = file.into_os_string();
            text.push(format!(".{extension}"));
            file = PathBuf::from(text);
        }
        let part = self.export_part();
        let mut params = serde_json::json!({
            "path": file.display().to_string(),
            "format": format,
            "tolerance": self.settings.export_detail.tolerance(),
        });
        if let Some(part) = part {
            params["part"] = serde_json::json!(part);
        }
        if let Err(why) = self.model.unless_busy() {
            self.model.notice = Some(error(&why));
            return;
        }
        let session = self.model.session.as_mut().expect("checked above");
        self.model.notice = Some(
            match session.run(collet_app_core::Actor::User, "part.export", params) {
                Ok(result) => Notice {
                    text: format!(
                        "Exported {} to {}",
                        bodies(result["bodies"].as_array().map_or(0, Vec::len)),
                        file.display()
                    ),
                    error: false,
                },
                Err(e) => {
                    self.model
                        .report(Problem::new("Export", e.to_string(), problem::TRY_AGAIN));
                    return;
                }
            },
        );
    }

    /// Does `next`, after asking about unsaved changes if it would lose any.
    pub(crate) fn request(&mut self, next: Next) {
        match next {
            Next::New { .. } | Next::Open(_) => self.go(next, false),
            // A plugin's answer must not land in another document.
            Next::Close | Next::CloseAll if !self.may_leave() => {}
            Next::Close if self.agent.unattended_running() => self.files.run_asking = Some(next),
            Next::CloseAll | Next::Quit if self.running_tab().is_some() => {
                if let Some(id) = self.running_tab() {
                    self.activate(id);
                    self.files.run_asking = Some(next);
                }
            }
            Next::Close if busy(&self.model) => self.refuse_busy(),
            Next::Close if documents::unsaved(&self.model) => self.files.asking = Some(next),
            Next::Close => self.go(next, false),
            Next::CloseAll | Next::Quit => self.ask_the_rest(next),
        }
    }

    /// Answers the question about an unattended run that closing would end: `Some(true)`
    /// keeps its work on a branch, `Some(false)` discards it, `None` stays.
    pub fn answer_run(&mut self, keep: Option<bool>) {
        let Some(next) = self.files.run_asking.take() else {
            return;
        };
        let Some(keep) = keep else {
            return;
        };
        if crate::agent::end_unattended(&mut self.agent, &mut self.model, keep) {
            // On to the next run, or the unsaved changes.
            self.request(next);
        }
    }

    fn run_question(&mut self, ctx: &egui::Context) {
        let Some(next) = &self.files.run_asking else {
            return;
        };
        let text = format!(
            "The agent's unattended run in {} is not finished. Keep what it has made on a new \
             branch before {}?",
            project_name(&self.model),
            next.before()
        );
        let mut answer = None;
        let shown = egui::Modal::new(egui::Id::unique("collet run")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(360.0);
            ui.label(text);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Keep on a branch").clicked() {
                    answer = Some(Some(true));
                }
                if ui.button("Discard the run").clicked() {
                    answer = Some(Some(false));
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(None);
                }
            });
        });
        if shown.should_close() && answer.is_none() {
            answer = Some(None);
        }
        if let Some(answer) = answer {
            self.answer_run(answer);
        }
    }

    fn refuse_busy(&mut self) {
        let title = self.model.editing.as_ref().map(|e| e.title.clone());
        let what = title.map_or("the sketch".to_owned(), |t| format!("\"{t}\""));
        self.files.discard.clear();
        self.model.notice = Some(error(format!("Finish or cancel {what} first.")));
    }

    /// Before every document closes: asks about the next one with unsaved changes, showing
    /// it, or goes on when there is none left.
    fn ask_the_rest(&mut self, next: Next) {
        let Some(id) = self.unsaved_tab(&self.files.discard) else {
            self.go(next, false);
            return;
        };
        self.activate(id);
        if self.active_tab() != Some(id) {
            self.files.discard.clear();
        } else if next == Next::CloseAll && busy(&self.model) {
            self.refuse_busy();
        } else {
            self.files.asking = Some(next);
        }
    }

    /// Closes the tab `id`, after asking about its unsaved changes.
    pub(crate) fn close_tab(&mut self, id: documents::Id) {
        self.activate(id);
        if self.active_tab() == Some(id) {
            self.request(Next::Close);
        }
    }

    /// Answers the question about unsaved changes.
    pub fn answer(&mut self, answer: Answer) {
        let Some(next) = self.files.asking.take() else {
            return;
        };
        let every = matches!(next, Next::CloseAll | Next::Quit);
        match answer {
            Answer::Cancel => self.files.discard.clear(),
            Answer::DontSave if every => {
                self.files.discard.extend(self.active_tab());
                self.ask_the_rest(next);
            }
            Answer::DontSave => self.go(next, true),
            Answer::Save => {
                let saved = self.model.session.as_mut().map(Session::save);
                match saved {
                    Some(Err(e)) => {
                        self.files.discard.clear();
                        self.model.report(Problem::new(
                            "Save",
                            e.to_string(),
                            "Check that the project's place is writable and has room.",
                        ));
                    }
                    _ if every => self.ask_the_rest(next),
                    _ => self.go(next, false),
                }
            }
        }
    }

    /// Does `next`. `discard` throws away what was not saved (journal included) of the
    /// project being closed, otherwise the journal stays for recovery if anything is unsaved.
    fn go(&mut self, next: Next, discard: bool) {
        let opened = match next {
            Next::Quit => {
                let discarded = std::mem::take(&mut self.files.discard);
                self.end_all(&discarded);
                self.files.quitting = true;
                return;
            }
            Next::CloseAll => {
                let discarded = std::mem::take(&mut self.files.discard);
                self.end_all(&discarded);
                self.remove_all();
                return;
            }
            Next::Close => {
                self.end_session(discard);
                self.remove_tab();
                return;
            }
            Next::Open(folder) => {
                // Already open: its tab is shown.
                if let Some(id) = self.tab_of(&folder) {
                    self.activate(id);
                    return;
                }
                if !holds_project(&folder) {
                    let forgot = self.files.forget(&folder);
                    let text = format!("{} holds no project.", folder.display());
                    self.model.report(Problem::new(
                        "Open",
                        forgot.err().unwrap_or(text),
                        "It may have been moved or deleted; open it from where it is now.",
                    ));
                    return;
                }
                if !self.may_leave() {
                    return;
                }
                Model::open(&folder, self.files.kernel)
            }
            Next::New {
                folder,
                name,
                model,
            } => {
                if !self.may_leave() {
                    return;
                }
                let config = self.model.config.clone();
                match new_project(&folder, &name, model.as_ref(), config.as_deref()) {
                    Ok(()) => Model::open(&folder, self.files.kernel),
                    Err(e) => {
                        self.model.notice = Some(error(format!("New project: {e}")));
                        return;
                    }
                }
            }
        };
        if let Some(problem) = &opened.problem {
            // The open projects stay as they were.
            self.model.report(Problem::new(
                "Open",
                problem.clone(),
                "The open project stays as it was. Check that the folder is a Collet project \
                 and that no other window has it open.",
            ));
            return;
        }
        let folder = opened.folder.clone();
        self.add_tab(opened);
        let remembered = folder.as_deref().map(|f| self.files.remember(f));
        self.model.notice = Some(match remembered {
            Some(Err(e)) => error(e),
            _ => Notice {
                text: format!("Opened {}", project_name(&self.model)),
                error: false,
            },
        });
    }

    /// Ends the open project's session.
    fn end_session(&mut self, discard: bool) {
        let Some(session) = self.model.session.take() else {
            return;
        };
        let ended = if discard {
            session.discard()
        } else {
            session.close()
        };
        if let Err(e) = ended {
            self.model.notice = Some(error(e.to_string()));
        }
    }

    /// The File menu's part of a frame: its keys, the dialogs, the question, the closing of
    /// the window and its title. Called once a frame, before the panels.
    pub(crate) fn files_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|input| input.viewport().close_requested()) && !self.files.quitting {
            if self.unsaved_tab(&[]).is_some() || self.running_tab().is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.files.discard.clear();
                self.request(Next::Quit);
            } else {
                self.end_all(&[]);
                self.files.quitting = true;
            }
        }
        self.new_dialog(&ctx);
        self.question(&ctx);
        self.run_question(&ctx);
        self.recovery_dialog(&ctx);
        self.problem_dialog(&ctx);
        self.warnings_dialog(&ctx);
        if self.files.quitting && !self.files.closed {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.files.closed = true;
        }
        let name = project_name(&self.model);
        let dirty = self.model.session.as_ref().is_some_and(Session::is_dirty);
        let title = match (name.is_empty(), dirty) {
            (true, _) => crate::APP_TITLE.to_owned(),
            (false, false) => format!("{name} - {}", crate::APP_TITLE),
            (false, true) => format!("{name} * - {}", crate::APP_TITLE),
        };
        if title != self.files.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.files.title = title;
        }
    }

    fn question(&mut self, ctx: &egui::Context) {
        let Some(next) = &self.files.asking else {
            return;
        };
        let text = format!(
            "Save the changes to {} before {}?",
            project_name(&self.model),
            next.before()
        );
        let mut answer = None;
        let shown = egui::Modal::new(egui::Id::unique("collet unsaved")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(360.0);
            ui.label(text);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    answer = Some(Answer::Save);
                }
                if ui.button("Don't Save").clicked() {
                    answer = Some(Answer::DontSave);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(Answer::Cancel);
                }
            });
        });
        if shown.should_close() && answer.is_none() {
            answer = Some(Answer::Cancel);
        }
        if let Some(answer) = answer {
            self.answer(answer);
        }
    }

    /// True while the Document Recovery question is up.
    pub(crate) fn recovering(&self) -> bool {
        let session = self.model.session.as_ref();
        session.is_some_and(|s| s.recoverable().is_some())
    }

    /// Offers the unsaved work a session that stopped left behind (ADR-0042).
    fn recovery_dialog(&mut self, ctx: &egui::Context) {
        let Some(found) = self.model.session.as_ref().and_then(Session::recoverable) else {
            return;
        };
        let text = format!(
            "{} has unsaved changes from {}, left when Collet stopped unexpectedly.",
            project_name(&self.model),
            found.age()
        );
        let mut recover = None;
        egui::Modal::new(egui::Id::unique("collet recovery")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_max_width(360.0);
            ui.heading("Document Recovery");
            ui.label(&text);
            ui.label("Recovering does not change the saved file until you save.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Recover").clicked() {
                    recover = Some(true);
                }
                if ui.button("Discard").clicked() {
                    recover = Some(false);
                }
            });
        });
        let Some(recover) = recover else {
            return;
        };
        let Some(session) = self.model.session.as_mut() else {
            return;
        };
        let result = if recover {
            session.recover()
        } else {
            session.discard_recovery()
        };
        let done = if recover {
            "Recovered unsaved changes. Save to keep them."
        } else {
            "Discarded the unsaved changes."
        };
        if recover && result.is_ok() {
            self.model.show_document();
            self.model.revision += 1;
            self.view.fit();
        }
        self.model.notice = Some(match result {
            Ok(()) => Notice {
                text: done.to_owned(),
                error: false,
            },
            Err(e) => error(e.to_string()),
        });
    }

    /// Puts the project the window started with first in the recent projects.
    pub(crate) fn remember_start(&mut self) {
        if let Some(folder) = self.model.folder.clone()
            && self.model.session.is_some()
            && let Err(e) = self.files.remember(&folder)
        {
            self.model.notice = Some(error(e));
        }
        // Say where work is waiting after a crash.
        let open = self
            .model
            .folder
            .as_ref()
            .and_then(|f| f.canonicalize().ok());
        let waiting = self
            .files
            .recent
            .iter()
            .find(|path| Some(*path) != open.as_ref() && collet_app_core::has_recovery(path));
        if let Some(path) = waiting {
            self.model.notice = Some(Notice {
                text: format!(
                    "{} has unsaved work to recover: open it to restore.",
                    path.display()
                ),
                error: false,
            });
        }
    }
}
