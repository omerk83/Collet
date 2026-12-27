//! The window: docked panels around the 3D view.
//!
//! This crate draws what [`collet_app_core::Session`] holds and forwards input to it. It
//! contains no model logic (architecture §2): what a feature is, what a rebuild means and
//! what a name is are all decided below it.
//!
//! - [`App`] is the application as `eframe` runs it.
//! - [`view3d`] is the 3D view panel.
//! - [`dock`] is the set of docked panels; [`model`] is the open project they show.
//! - [`tree`] is the feature list with the rollback bar; [`panels`] are the details and the
//!   status line; [`icons`] is the picture of each feature type and tool.
//! - `menu` and `keys` are the menu bar and the keys that work anywhere.
//! - [`documents`] is the open documents and their tabs; `clipboard` copies a sketch from
//!   one to another.
//! - [`actions`] is how the interface changes the project: commands, queued and applied.
//! - [`agent`] is the Agent panel, where the conversation with the agent will be.
//! - [`serve`] serves the open project to external chats (`collet-mcp`).
//! - [`palette`] is the command palette, made from the registry.
//! - [`property`] is the property panel, made from a feature type's declared inputs.
//! - [`sketch`] is the sketch editor.

pub mod actions;
pub mod agent;
mod appearance;
pub mod assembly;
pub mod bodies;
mod builds;
mod clipboard;
pub mod configurations;
mod copy;
pub mod dock;
pub mod documents;
mod drawing;
pub mod evaluate;
mod feature_menu;
pub mod files;
pub mod flatten;
pub mod icons;
mod in_context;
mod keyboard;
mod keys;
mod lengths;
mod limits;
mod menu;
pub mod model;
mod names;
mod options;
pub mod packages;
pub mod palette;
pub mod panels;
pub mod parameters;
pub mod plugins;
pub mod print_check;
mod print_mass;
pub mod problem;
pub mod properties;
pub mod property;
pub mod report;
pub mod ribbon;
pub mod scripts;
pub mod serve;
pub mod settings;
mod shortcuts;
pub mod sketch;
pub mod tree;
mod updates;
pub mod versions;
pub mod view3d;
mod warnings;

use std::path::PathBuf;

use collet_app_core::KernelChoice;
use eframe::egui;

use crate::actions::{Action, Notice};
use crate::agent::AgentPanel;
pub use crate::dock::Pane;
use crate::dock::{PanelKeys, Panes, dock, set_shown};
pub use crate::model::Model;
use crate::options::OptionsWindow;
use crate::palette::Palette;
use crate::ribbon::Ribbon;
use crate::serve::Serving;
pub use crate::settings::Settings;
use crate::shortcuts::Bindings;
use crate::view3d::View3d;

/// How the application starts.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The project folder to open.
    pub project: Option<PathBuf>,
    /// The kernel to build with; the build's default if `None`.
    pub kernel: Option<KernelChoice>,
    /// The file that remembers the interface settings; `None` to start from the defaults
    /// and remember nothing.
    pub settings: Option<PathBuf>,
}

/// The settings-file key of the ribbon's last used tool of each group.
const RIBBON_LAST: &str = "ribbon_last";

/// The folder the settings file is in, which also holds what else the user keeps.
fn config_folder(settings: Option<&std::path::Path>) -> Option<PathBuf> {
    settings
        .and_then(std::path::Path::parent)
        .map(std::path::Path::to_owned)
}

/// The application.
pub struct App {
    model: Model,
    settings: Settings,
    view: View3d,
    dock: egui_tiles::Tree<Pane>,
    panel_keys: PanelKeys,
    palette: Palette,
    ribbon: Ribbon,
    agent: AgentPanel,
    /// Panels the user closed (View > Panels shows them again).
    pub(crate) hidden: Vec<Pane>,
    /// The open project's endpoint for external chats.
    serving: Serving,
    /// Where the settings are remembered, and the settings as last written there.
    remembered: Option<(PathBuf, Settings)>,
    /// The build the 3D view shows.
    shown: u64,
    /// The File menu's state: recent projects, its dialogs and questions.
    files: files::Files,
    /// The Plugins page of the Options window.
    plugins: plugins::Plugins,
    /// The Packages page of the Options window, and its warning.
    packages: packages::Packages,
    /// Shortcuts, and the copy last written to the settings file.
    bindings: Bindings,
    bindings_written: Bindings,
    /// The ribbon's last used tools, as last written to the settings file.
    last_written: ribbon::LastUsed,
    /// Tools > Options.
    options: OptionsWindow,
    /// The command Enter repeats.
    last_repeat: Option<String>,
    /// A menu entry pressed with the keyboard, and the frames since.
    chosen_entry: Option<(egui::Id, u8)>,
    /// Whether a feature panel was open, and a widget had the keyboard, a frame ago.
    was_editing: bool,
    had_focus: bool,
    /// Whether a dialog was up a frame ago.
    dialog_was_open: bool,
    /// The view selector (Space).
    views_open: bool,
    /// Tools > Evaluate > Measure (R10-3).
    measure: evaluate::MeasureTool,
    /// Tools > Evaluate > Mass Properties (R10-4).
    mass: evaluate::MassTool,
    /// Tools > Evaluate > Check for 3D Printing (15-4a).
    print_check: print_check::PrintCheckTool,
    flatten: flatten::FlattenTool,
    /// Tools > Requirements (R10-9).
    requirements: evaluate::RequirementsPanel,
    /// The open documents: the one looked at is in the fields above, the others wait here.
    docs: documents::Documents,
    /// The sketch last copied (Edit > Copy), for Edit > Paste.
    clip: Option<String>,
    /// File > Properties: custom properties and part templates.
    properties: properties::PropertiesTool,
    /// Help > Report a problem.
    report_tool: report::ReportTool,
    /// Where drawing presets and saved sheet formats are kept.
    presets_folder: Option<PathBuf>,
    /// The question about, and the notice of, newer releases.
    updates: updates::Updates,
}

impl App {
    /// Keeps drawing presets and sheet formats in `folder`: what a test does in place of
    /// a settings folder.
    pub fn keep_presets_in(&mut self, folder: PathBuf) {
        self.presets_folder = Some(folder.clone());
        self.model.use_config(Some(folder));
    }

    /// The application as it starts: `options.project` open and built, or nothing open.
    pub fn new(cc: &eframe::CreationContext<'_>, options: &Options) -> App {
        let (files, project) = files::Files::start(options);
        let mut model = match &project {
            Some(folder) => Model::open(folder, options.kernel),
            None => Model::default(),
        };
        let settings = options
            .settings
            .as_deref()
            .map_or_else(Settings::default, Settings::load);
        let bindings = options
            .settings
            .as_deref()
            .map_or_else(Bindings::default, Bindings::load);
        let remembered = options.settings.clone().map(|file| (file, settings));
        // Only a window that remembers its settings (a real run) reads the keychain and looks
        // for the pilot; tests and the pilot's own window do neither.
        let mut agent = AgentPanel::default();
        if let Some(file) = &options.settings {
            agent.use_keychain(file);
            agent.find_pilot(options.kernel.map(|k| k.name()));
        }
        cc.egui_ctx.set_theme(settings.theme.preference());
        property::theme::windows(&cc.egui_ctx);
        readable_weak_text(&cc.egui_ctx);
        model.use_config(config_folder(options.settings.as_deref()));
        model.preview = settings.preview;
        let mut view = View3d::new(cc.wgpu_render_state.clone());
        if let Some(display) = &model.display {
            view.show(&display.bodies);
        }
        let mut serving = Serving::default();
        serving.follow(&mut model, &cc.egui_ctx);
        let ribbon = options
            .settings
            .as_deref()
            .map_or_else(Ribbon::default, |file| {
                Ribbon::with_last(&settings::read_key(file, RIBBON_LAST))
            });
        let last_written = ribbon.last_used().clone();
        let mut app = App {
            presets_folder: config_folder(options.settings.as_deref()),
            model,
            settings,
            view,
            dock: dock(),
            panel_keys: PanelKeys::default(),
            hidden: Vec::new(),
            palette: Palette::default(),
            ribbon,
            agent,
            serving,
            remembered,
            shown: 0,
            files,
            plugins: plugins::Plugins::new(options.settings.as_deref()),
            packages: packages::Packages::new(options.settings.as_deref()),
            bindings: bindings.clone(),
            bindings_written: bindings,
            last_written,
            options: OptionsWindow::default(),
            last_repeat: None,
            chosen_entry: None,
            was_editing: false,
            had_focus: false,
            dialog_was_open: false,
            views_open: false,
            measure: evaluate::MeasureTool::default(),
            mass: evaluate::MassTool::default(),
            requirements: evaluate::RequirementsPanel::default(),
            print_check: print_check::PrintCheckTool::new(options.settings.as_deref()),
            flatten: flatten::FlattenTool::new(config_folder(options.settings.as_deref())),
            properties: properties::PropertiesTool::new(options.settings.as_deref()),
            report_tool: report::ReportTool::default(),
            updates: updates::Updates::default(),
            docs: documents::Documents::default(),
            clip: None,
        };
        if let Some(folder) = options.settings.as_deref().and_then(|file| file.parent()) {
            app.report_tool.use_outbox(folder.join("outbox"));
        }
        app.first_tab();
        app.remember_start();
        app
    }

    /// The open project.
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// The open project, to act on it as the panels do.
    pub fn model_mut(&mut self) -> &mut Model {
        &mut self.model
    }

    /// The interface settings.
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// The interface settings, to set them as a test does.
    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    /// The 3D view.
    /// The Measure tool (Tools > Evaluate > Measure).
    pub fn measure(&self) -> &evaluate::MeasureTool {
        &self.measure
    }

    /// The Measure tool, to open it or change its mode in a test.
    pub fn measure_mut(&mut self) -> &mut evaluate::MeasureTool {
        &mut self.measure
    }

    /// The Mass Properties panel, to open it in a test.
    pub fn mass_mut(&mut self) -> &mut evaluate::MassTool {
        &mut self.mass
    }

    /// The Requirements panel, to open it in a test.
    pub fn requirements_mut(&mut self) -> &mut evaluate::RequirementsPanel {
        &mut self.requirements
    }

    /// The Properties window, to open it in a test.
    pub fn properties_mut(&mut self) -> &mut properties::PropertiesTool {
        &mut self.properties
    }

    /// The report window, to drive it in a test.
    pub fn report_tool_mut(&mut self) -> &mut report::ReportTool {
        &mut self.report_tool
    }

    /// The Check for 3D Printing panel, to open it in a test.
    pub fn print_check_mut(&mut self) -> &mut print_check::PrintCheckTool {
        &mut self.print_check
    }

    /// The Check for 3D Printing panel.
    /// The Flat pattern window.
    pub fn flatten(&self) -> &flatten::FlattenTool {
        &self.flatten
    }

    /// The Flat pattern window, to open it.
    pub fn flatten_mut(&mut self) -> &mut flatten::FlattenTool {
        &mut self.flatten
    }

    /// The print check panel.
    pub fn print_check(&self) -> &print_check::PrintCheckTool {
        &self.print_check
    }

    /// The Mass Properties panel.
    pub fn mass(&self) -> &evaluate::MassTool {
        &self.mass
    }

    /// The 3D view.
    pub fn view(&self) -> &View3d {
        &self.view
    }

    /// The command palette.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// The Packages page's state.
    pub fn packages(&self) -> &packages::Packages {
        &self.packages
    }

    /// The Packages page's state, to set the registry as a test does.
    pub fn packages_mut(&mut self) -> &mut packages::Packages {
        &mut self.packages
    }

    /// The Plugins window's state.
    pub fn plugins(&self) -> &plugins::Plugins {
        &self.plugins
    }

    /// The Plugins window's state, to set limits as a test does.
    pub fn plugins_mut(&mut self) -> &mut plugins::Plugins {
        &mut self.plugins
    }

    /// What the Agent panel shows.
    pub fn agent(&self) -> &AgentPanel {
        &self.agent
    }

    /// What the Agent panel shows, to act on it as the panel does.
    pub fn agent_mut(&mut self) -> &mut AgentPanel {
        &mut self.agent
    }

    /// True while the window serves its project to external chats.
    pub fn serving(&self) -> bool {
        self.serving.serving()
    }

    /// Writes the settings to their file if they changed. What is picked in the view is
    /// not remembered, so it does not count as a change.
    fn remember(&mut self) {
        // The property panel's switch is kept by the model while the window runs.
        self.settings.preview = self.model.preview;
        let Some((file, written)) = &mut self.remembered else {
            return;
        };
        let now = Settings {
            filter: written.filter,
            filter_toolbar: written.filter_toolbar,
            sketches_shown: written.sketches_shown,
            ..self.settings
        };
        if now != *written {
            *written = now;
            if let Err(e) = now.save(file) {
                self.model.notice = Some(Notice {
                    text: format!("The settings could not be saved: {e}"),
                    error: true,
                });
            }
        }
        if self.ribbon.last_used() != &self.last_written {
            self.last_written = self.ribbon.last_used().clone();
            let value = serde_json::json!({ RIBBON_LAST: self.last_written });
            if let Err(e) = settings::write_keys(file, &value) {
                self.model.notice = Some(Notice {
                    text: format!("The ribbon's last used tools could not be saved: {e}"),
                    error: true,
                });
            }
        }
        if self.bindings != self.bindings_written {
            self.bindings_written = self.bindings.clone();
            if let Err(e) = self.bindings.save(file) {
                self.model.notice = Some(Notice {
                    text: format!("The shortcuts could not be saved: {e}"),
                    error: true,
                });
            }
        }
    }

    /// Applies what the panels asked for and shows the new bodies if there are any.
    fn apply(&mut self, ctx: &egui::Context) {
        // Calls from external chats, between frames like the panels' own actions.
        let ask = self.settings.ask_outside_edits;
        self.serving.poll(&mut self.model, &mut self.agent, ask);
        self.serving.confirm(ctx, &self.model);
        // The agent's request: what its panel asked for, and what the model said.
        if self.agent.wants_files() {
            let files = self.pick_attachments();
            self.agent.attach(&files);
        }
        agent::pump(&mut self.agent, &mut self.model, ctx);
        // A script saved in an outside editor.
        self.model.watch_scripts();
        // A plugin's answer, and what it proposed.
        self.plugins.poll(ctx, &mut self.model);
        self.packages.poll(ctx, &mut self.model);
        for action in std::mem::take(&mut self.model.pending) {
            match &action {
                Action::ImportTable { part } => {
                    self.import_table(part);
                    continue;
                }
                Action::ExportTable { part, columns } => {
                    self.export_table(part, columns);
                    continue;
                }
                _ => {}
            }
            if let Action::ExportDrawing(format) = action {
                self.export_drawing(format);
                continue;
            }
            if matches!(action, Action::PrintDrawing) {
                self.print_drawing();
                continue;
            }
            if matches!(action, Action::ChooseDrawingModel) {
                self.choose_drawing_model();
                continue;
            }
            if matches!(action, Action::ChoosePicture) {
                self.choose_picture();
                continue;
            }
            if matches!(action, Action::InsertComponent) {
                self.pick_component();
                continue;
            }
            if matches!(action, Action::PackAndGo) {
                self.pack_and_go();
                continue;
            }
            if let Action::EditInContext(component) = &action {
                self.edit_in_context(component);
                continue;
            }
            if matches!(action, Action::EditLayout) {
                self.edit_layout();
                continue;
            }
            if let Action::OpenFile(file) = &action {
                self.open_file(file);
                continue;
            }
            if matches!(action, Action::SendToSlicer) {
                self.send_to_slicer();
                continue;
            }
            if matches!(action, Action::OpenMeasure) {
                self.measure.open();
                continue;
            }
            if matches!(action, Action::OpenMass) {
                self.mass.open();
                continue;
            }
            if matches!(action, Action::OpenFlatten) {
                self.flatten.open();
                continue;
            }
            // The outcome goes to the status line.
            let _ = self.model.apply(action);
        }
        self.follow_context();
        let panel = self.model.follow_panel();
        for after in panel.into_iter().chain(self.model.follow_builds()) {
            ctx.request_repaint_after(after);
        }
        self.view.dim_preview = self.model.preview_dimmed();
        if self.shown != self.model.revision {
            self.shown = self.model.revision;
            let previewed = self.model.previewed();
            self.view
                .show_preview(self.model.view_bodies(), previewed.as_deref());
            self.view.show_overlay_delta(
                self.model.overlay_bodies(),
                self.model.preview_delta(),
                self.model.overlay_made(),
            );
        }
        self.model.adopt_entries(&self.view);
    }
}

/// egui's faint text (hints, greyed rows) is well below the 4.5 to 1 contrast that small
/// text needs. These greys reach it on the panels of each theme.
fn readable_weak_text(ctx: &egui::Context) {
    for (theme, grey) in [(egui::Theme::Dark, 133), (egui::Theme::Light, 110)] {
        ctx.style_mut_of(theme, |style| {
            style.visuals.weak_text_color = Some(egui::Color32::from_gray(grey));
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.files_frame(ui);
        self.release_left_endpoints();
        self.serving.follow(&mut self.model, ui.ctx());
        self.tick_parked(ui.ctx());
        self.clipboard_keys(ui);
        self.options.take_key(ui, &mut self.bindings);
        self.keys(ui);
        let bar = |ui: &egui::Ui| {
            egui::Frame::side_top_panel(ui.style()).fill(property::theme::tokens(ui).panel)
        };
        egui::Panel::top("menu").frame(bar(ui)).show(ui, |ui| {
            property::theme::colors(ui.visuals_mut());
            self.menu(ui);
        });
        ui.ctx().set_theme(self.settings.theme.preference());
        let layout = self.settings.layout;
        let bindings = self.bindings.clone();
        self.context_bar(ui);
        egui::Panel::top("toolbar").frame(bar(ui)).show(ui, |ui| {
            property::theme::colors(ui.visuals_mut());
            self.ribbon
                .show(ui, &mut self.model, &mut self.palette, layout, &bindings);
        });
        self.tab_strip(ui);
        self.autosave_bar(ui);
        self.update_bar(ui);
        self.unsaved_model_bar(ui);
        let reading = self.view.reading(&self.model.selection);
        let units = egui::Panel::bottom("status")
            .frame(bar(ui))
            .show(ui, |ui| panels::status(ui, &self.model, reading))
            .inner;
        if let Some(length) = units {
            // A refusal (the document already holds numbers) shows in the status bar.
            let _ = self.model.apply(actions::Action::run(
                "project.set_units",
                serde_json::json!({"length": length}),
            ));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if self.model.session.is_none() {
                    self.welcome(ui);
                    return;
                }
                set_shown(&mut self.dock, Pane::Agent, self.settings.agent_panel);
                self.panel_keys.begin(ui.ctx());
                let mut panes = Panes {
                    model: &mut self.model,
                    settings: self.settings,
                    view: &mut self.view,
                    agent: &mut self.agent,
                    closed: Vec::new(),
                    keys: &mut self.panel_keys,
                };
                self.dock.ui(&mut panes, ui);
                for pane in panes.closed {
                    if pane == Pane::Agent {
                        self.settings.agent_panel = false;
                    } else if !self.hidden.contains(&pane) {
                        self.hidden.push(pane);
                    }
                }
                for pane in [Pane::Details, Pane::Parameters, Pane::Versions] {
                    // A drawing has no parameters.
                    let none = pane == Pane::Parameters && self.model.is_drawing();
                    set_shown(&mut self.dock, pane, !none && !self.hidden.contains(&pane));
                }
            });
        self.options_window(ui.ctx());
        shortcuts::view_selector(ui.ctx(), &mut self.views_open, &mut self.view);
        view3d::filters::show(ui.ctx(), &mut self.settings);
        self.palette.show(ui.ctx(), &mut self.model);
        self.measure.show(ui.ctx(), &mut self.model, &self.view);
        self.mass.show(ui.ctx(), &mut self.model);
        self.assembly_checks(ui.ctx());
        self.properties.show(ui.ctx(), &mut self.model);
        self.requirements.show(ui.ctx(), &mut self.model);
        self.print_check.show(ui.ctx(), &mut self.model);
        if self.flatten.show(ui.ctx(), &mut self.model) {
            self.export_flat();
        }
        parameters::manager::show(ui.ctx(), &mut self.model);
        parameters::keeping(ui.ctx(), &mut self.model);
        configurations::show(ui.ctx(), &mut self.model);
        if let Some((title, description)) = self.model.limit.take() {
            self.report_tool.open(ui.ctx(), Some(description));
            self.report_tool.kind = report::bundle::Kind::KernelLimit;
            self.report_tool.title = title;
        }
        self.report_tool
            .show(ui.ctx(), &self.model, &mut self.settings.report_to);
        self.apply(ui.ctx());
        self.remember();
    }
}

/// The window and taskbar icon (the Collet logo, assets/branding). A broken picture is not worth a
/// crash: the window then opens with the system's default icon.
fn window_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/window-icon.png")).ok()
}

/// The version and the commit it was built from: `0.1.0 (a1d7768)`.
pub const BUILD: &str = env!("COLLET_BUILD");

/// The name and build the title bar shows.
pub const APP_TITLE: &str = concat!("Collet ", env!("COLLET_BUILD"));

/// Shows `message` in a system message box and waits for it to be closed. For errors that
/// end the program before or without its window.
pub fn show_error(message: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Collet")
        .set_description(message)
        .show();
}

/// Opens the window and runs until it is closed.
pub fn run(options: Options) -> Result<(), String> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_TITLE)
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([640.0, 400.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let native = eframe::NativeOptions {
        viewport,
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "Collet",
        native,
        Box::new(move |cc| {
            let mut app = App::new(cc, &options);
            // Only where the answer can be remembered. The variable is for trying the notice
            // before there is a public release.
            if options.settings.is_some() {
                let url = std::env::var("COLLET_UPDATE_URL")
                    .unwrap_or_else(|_| collet_agent::update::LATEST_RELEASE_URL.to_owned());
                app.look_for_updates(&url);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod window_icon_tests {
    #[test]
    fn the_window_icon_decodes_to_a_square_picture() {
        let icon = super::window_icon().expect("window-icon.png is a valid png");
        assert_eq!(icon.width, icon.height);
        assert!(icon.width >= 64);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
