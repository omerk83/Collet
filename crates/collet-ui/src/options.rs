//! Tools > Options: every setting in one window, a list of pages on the left and a search
//! over all of them. A choice shows at once; OK keeps it and Cancel puts back what was there
//! when the window opened, as in SolidWorks. The agent page also has its own Save.

use collet_app_core::presets::{self, DrawingPresets};
use collet_viewport::Preset;
use eframe::egui;

mod drawings;
mod look;
mod units;

use crate::keyboard::Keyboard;
use crate::property::{theme, widgets};
use crate::settings::{
    ExportDetail, Layout, Preview, ReportTo, Settings, SketchSelection, SlicerFile, Theme,
    UpdateCheck,
};
use crate::{App, panels, shortcuts};

/// A page of the Options window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    General,
    View,
    Sketch,
    Files,
    Units,
    Drawings,
    Keyboard,
    Agent,
    Plugins,
    Packages,
}

impl Page {
    const ALL: [Page; 10] = [
        Page::General,
        Page::View,
        Page::Sketch,
        Page::Files,
        Page::Units,
        Page::Drawings,
        Page::Keyboard,
        Page::Agent,
        Page::Plugins,
        Page::Packages,
    ];

    fn name(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::View => "View and mouse",
            Page::Sketch => "Sketch and features",
            Page::Files => "Files and export",
            Page::Units => "Units",
            Page::Drawings => "Drawings",
            Page::Keyboard => "Keyboard",
            Page::Agent => "Agent",
            Page::Plugins => "Plugins",
            Page::Packages => "Packages",
        }
    }
}

const UPDATES: &str = "Check for new versions when Collet starts";

const OUTSIDE_EDITS: &str = "Ask before applying edits from outside chats";

/// One setting on a page of simple choices.
#[derive(Debug, Clone, Copy)]
enum Row {
    Theme,
    Layout,
    ReportTo,
    Updates,
    Navigation,
    Wheel,
    Selection,
    Preview,
    Slicer,
    Export,
    OutsideEdits,
}

impl Row {
    const ALL: [Row; 11] = [
        Row::Theme,
        Row::Layout,
        Row::ReportTo,
        Row::Updates,
        Row::Navigation,
        Row::Wheel,
        Row::Selection,
        Row::Preview,
        Row::Slicer,
        Row::Export,
        Row::OutsideEdits,
    ];

    fn page(self) -> Page {
        match self {
            Row::Theme | Row::Layout | Row::ReportTo | Row::Updates => Page::General,
            Row::Navigation | Row::Wheel => Page::View,
            Row::Selection | Row::Preview => Page::Sketch,
            Row::Slicer | Row::Export => Page::Files,
            Row::OutsideEdits => Page::Agent,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Row::Theme => "Theme",
            Row::Layout => "Toolbar layout",
            Row::ReportTo => "Bug reports go to",
            Row::Updates => "New versions",
            Row::Navigation => "Mouse navigation",
            Row::Wheel => "Mouse wheel",
            Row::Selection => "Sketch selection",
            Row::Preview => "Preview detail",
            Row::Slicer => "File sent to the slicer",
            Row::Export => "Export detail",
            Row::OutsideEdits => "Outside chats",
        }
    }

    /// What a search also finds the row by: its choices and other names for it.
    fn words(self) -> String {
        let names: Vec<&str> = match self {
            Row::Theme => Theme::ALL.iter().map(|c| c.name()).collect(),
            Row::Layout => Layout::ALL.iter().map(|c| c.name()).collect(),
            Row::ReportTo => ReportTo::ALL.iter().map(|c| c.name()).collect(),
            Row::Updates => vec![UPDATES, "update"],
            Row::Navigation => Preset::ALL.iter().map(|c| c.name()).collect(),
            Row::Wheel => vec!["Reverse wheel zoom"],
            Row::Selection => SketchSelection::ALL.iter().map(|c| c.name()).collect(),
            Row::Preview => Preview::ALL.iter().map(|c| c.name()).collect(),
            Row::Slicer => SlicerFile::ALL.iter().map(|c| c.name()).collect(),
            Row::Export => ExportDetail::ALL.iter().map(|c| c.name()).collect(),
            Row::OutsideEdits => vec![OUTSIDE_EDITS, "MCP"],
        };
        names.join(" ")
    }

    /// True when the setting is not what it was in `before`.
    fn changed(self, now: &Settings, before: &Settings) -> bool {
        match self {
            Row::Theme => now.theme != before.theme,
            Row::Layout => now.layout != before.layout,
            Row::ReportTo => now.report_to != before.report_to,
            Row::Updates => now.updates != before.updates,
            Row::Navigation => now.navigation != before.navigation,
            Row::Wheel => now.reverse_wheel != before.reverse_wheel,
            Row::Selection => now.selection != before.selection,
            Row::Preview => now.preview != before.preview,
            Row::Slicer => now.slicer_file != before.slicer_file,
            Row::Export => now.export_detail != before.export_detail,
            Row::OutsideEdits => now.ask_outside_edits != before.ask_outside_edits,
        }
    }

    fn matches(self, search: &str) -> bool {
        [self.title(), self.page().name(), &self.words()]
            .iter()
            .any(|text| text.to_lowercase().contains(search))
    }
}

/// What the settings were when the window opened, for Cancel to put back.
#[derive(Debug)]
struct Before {
    settings: Settings,
    bindings: shortcuts::Bindings,
    units: Option<String>,
    drawings: Option<DrawingPresets>,
}

/// The Options window.
#[derive(Debug, Default)]
pub struct OptionsWindow {
    open: bool,
    page: Page,
    search: String,
    drawings: drawings::Drawings,
    /// The page drawn last frame, to notice a page being entered or left.
    shown: Option<Page>,
    /// The Keyboard page.
    pub(crate) keyboard: Keyboard,
    before: Option<Before>,
}

impl OptionsWindow {
    /// Opens the window on `page`.
    pub(crate) fn open_at(&mut self, page: Page) {
        self.open = true;
        self.page = page;
        self.search.clear();
        if page == Page::Keyboard {
            self.keyboard.reset();
        }
    }

    /// Opens the window where it was last.
    pub(crate) fn open_dialog(&mut self) {
        self.open_at(self.page);
    }

    /// True while the window is shown.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Closes it.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.keyboard.disarm();
    }

    /// A key for the Keyboard page's waiting row, or Escape to close the window. It runs
    /// before the window's own keys, so that Escape works while a search field has the
    /// keyboard.
    pub(crate) fn take_key(&mut self, ui: &egui::Ui, bindings: &mut shortcuts::Bindings) {
        if self.keyboard.is_armed() {
            self.keyboard.take_key(ui, bindings);
        } else if self.open && shortcuts::take_escape(ui) {
            self.close();
        }
    }
}

impl App {
    /// Draws the Options window, if it is open.
    pub(crate) fn options_window(&mut self, ctx: &egui::Context) {
        // The agent panel asks for its settings through this flag.
        if std::mem::take(&mut self.agent.setup.open) {
            self.options.open_at(Page::Agent);
        }
        if self.options.open {
            if self.options.before.is_none() {
                self.options.before = Some(self.snapshot());
            }
            let screen = ctx.content_rect();
            let mut done = None;
            let style = ctx.global_style();
            let tint = theme::tokens_of(&style.visuals).panel;
            egui::Window::new("Options")
                .frame(egui::Frame::window(&style).fill(tint))
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .fixed_size(look::SIZE)
                .default_pos(screen.center() - look::SIZE / 2.0)
                .show(ctx, |ui| {
                    theme::set(ui, true);
                    theme::apply(ui);
                    done = self.options_contents(ui);
                    theme::set(ui, false);
                });
            if let Some(keep) = done {
                if keep {
                    self.options.before = None;
                }
                self.options.close();
            }
        }
        // Closed by Cancel, the close button or Escape.
        if !self.options.open
            && let Some(before) = self.options.before.take()
        {
            self.put_back(before);
        }
        let shown =
            (self.options.open && self.options.search.is_empty()).then_some(self.options.page);
        if self.options.shown == Some(Page::Agent) && shown != Some(Page::Agent) {
            // A choice that was not saved does not stay.
            self.agent.setup.discard();
            self.agent.refresh();
        }
        self.options.shown = shown;
    }

    fn snapshot(&self) -> Before {
        let folder = self.model.config.as_deref();
        Before {
            settings: self.settings,
            bindings: self.bindings.clone(),
            units: folder.map(presets::new_units),
            drawings: folder.map(DrawingPresets::load),
        }
    }

    fn put_back(&mut self, before: Before) {
        if self.settings.preview != before.settings.preview {
            self.model.set_preview_detail(before.settings.preview);
        }
        // What the window does not show stays as it is now.
        self.settings = Settings {
            filter: self.settings.filter,
            filter_toolbar: self.settings.filter_toolbar,
            agent_panel: self.settings.agent_panel,
            sketches_shown: self.settings.sketches_shown,
            ..before.settings
        };
        self.bindings = before.bindings;
        let Some(folder) = self.model.config.clone() else {
            return;
        };
        let mut failed = None;
        if let Some(units) = before.units
            && units != presets::new_units(&folder)
        {
            failed = presets::save_new_units(&folder, &units).err();
        }
        if let Some(drawings) = before.drawings
            && drawings != DrawingPresets::load(&folder)
        {
            failed = drawings.save(&folder).err().or(failed);
        }
        if let Some(e) = failed {
            self.model.notice = Some(crate::actions::Notice {
                text: format!("The old settings could not be put back: {e}"),
                error: true,
            });
        }
    }

    /// The pages whose settings are not what they were when the window opened.
    fn changed_pages(&self) -> Vec<&'static str> {
        let Some(before) = &self.options.before else {
            return Vec::new();
        };
        let folder = self.model.config.as_deref();
        Page::ALL
            .into_iter()
            .filter(|&page| match page {
                Page::Units => folder.map(presets::new_units) != before.units,
                Page::Drawings => folder.map(DrawingPresets::load) != before.drawings,
                Page::Keyboard => self.bindings != before.bindings,
                _ => Row::ALL
                    .into_iter()
                    .any(|r| r.page() == page && r.changed(&self.settings, &before.settings)),
            })
            .map(Page::name)
            .collect()
    }

    /// The window's parts. `Some(true)` to close and keep, `Some(false)` to close and put
    /// back.
    fn options_contents(&mut self, ui: &mut egui::Ui) -> Option<bool> {
        let mut done = look::header(ui).then_some(false);
        ui.separator();
        let body = look::SIZE.y - look::HEADER - look::FOOTER;
        let search = self.options.search.to_lowercase();
        ui.horizontal_top(|ui| {
            ui.set_height(body);
            ui.vertical(|ui| {
                ui.set_width(look::SIDEBAR);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.options.search)
                        .hint_text("Search options")
                        .desired_width(look::SIDEBAR - 8.0),
                );
                field.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search options")
                });
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
                    field.request_focus();
                }
                for page in Page::ALL {
                    let current = search.is_empty() && self.options.page == page;
                    let faded = !search.is_empty() && !page_matches(page, &search);
                    if look::entry(ui, page.name(), current, faded) {
                        self.options.open_at(page);
                    }
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.set_height(body);
                if !search.is_empty() {
                    egui::ScrollArea::vertical()
                        .auto_shrink(false)
                        .show(ui, |ui| self.found(ui, &search));
                    return;
                }
                let page = self.options.page;
                ui.label(egui::RichText::new(page.name()).strong().size(15.0));
                ui.add_space(4.0);
                if page == Page::Keyboard {
                    let entries = shortcuts::entries(self);
                    self.options
                        .keyboard
                        .contents(ui, &mut self.bindings, &entries);
                    return;
                }
                let entered = self.options.shown != Some(page);
                egui::ScrollArea::vertical()
                    .id_salt(page.name())
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if self.page_contents(ui, page, entered) {
                            done = Some(true);
                        }
                    });
            });
        });
        ui.separator();
        let changed = self.changed_pages();
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            if !changed.is_empty() {
                ui.add_space(8.0);
                look::dot(ui);
                ui.colored_label(look::CHANGED, format!("Changed: {}", changed.join(", ")));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if widgets::mark(ui, true, "OK", true, 28.0) {
                    done = Some(true);
                }
                if widgets::mark(ui, false, "Cancel", true, 28.0) {
                    done = Some(false);
                }
            });
        });
        done
    }

    /// One page. True when the agent page asks for the window to close.
    fn page_contents(&mut self, ui: &mut egui::Ui, page: Page, entered: bool) -> bool {
        match page {
            Page::Units => look::card(ui, |ui| {
                units::contents(ui, self.model.config.as_deref());
            }),
            Page::Drawings => {
                let config = self.model.config.clone();
                look::card(ui, |ui| {
                    self.options.drawings.contents(ui, config.as_deref());
                });
            }
            Page::Agent => {
                self.row(ui, Row::OutsideEdits, "");
                let mut close = false;
                look::card(ui, |ui| {
                    close = crate::agent::setup::contents(ui, &mut self.agent);
                });
                return close;
            }
            Page::Plugins => {
                if entered {
                    let folder = self.model.folder.clone();
                    self.plugins.scan(folder.as_deref());
                }
                self.plugins.contents(ui, &mut self.model);
            }
            Page::Packages => self.packages.contents(ui, &mut self.model),
            // Drawn without the page's scroll area: it has its own.
            Page::Keyboard => {}
            Page::General | Page::View | Page::Sketch | Page::Files => {
                for row in Row::ALL.into_iter().filter(|r| r.page() == page) {
                    self.row(ui, row, "");
                }
            }
        }
        false
    }

    /// The settings and pages a search finds.
    fn found(&mut self, ui: &mut egui::Ui, search: &str) {
        let mut any = false;
        for row in Row::ALL.into_iter().filter(|r| r.matches(search)) {
            any = true;
            ui.weak(format!("Options > {}", row.page().name()));
            self.row(ui, row, search);
        }
        for page in [
            Page::Units,
            Page::Drawings,
            Page::Keyboard,
            Page::Agent,
            Page::Plugins,
            Page::Packages,
        ] {
            if page_words(page).contains(search) {
                any = true;
                if ui.button(format!("Go to {}", page.name())).clicked() {
                    self.options.open_at(page);
                }
            }
        }
        if !any {
            ui.label("No option matches.");
        }
    }

    /// One setting: its name and its choices.
    fn row(&mut self, ui: &mut egui::Ui, row: Row, search: &str) {
        let before = self.options.before.as_ref().map(|b| b.settings);
        look::card(ui, |ui| {
            let changed = before.is_some_and(|b| row.changed(&self.settings, &b));
            look::title(ui, row.title(), search, changed);
            self.choices(ui, row);
        });
    }

    /// The controls of one setting.
    fn choices(&mut self, ui: &mut egui::Ui, row: Row) {
        let settings = &mut self.settings;
        match row {
            Row::Theme => {
                for theme in Theme::ALL {
                    look::radio(ui, &mut settings.theme, theme, theme.name());
                }
            }
            Row::Layout => {
                for layout in Layout::ALL {
                    look::radio(ui, &mut settings.layout, layout, layout.name());
                }
            }
            Row::Updates => {
                // Not asked yet shows as off: nothing is looked for.
                let mut on = settings.updates == UpdateCheck::On;
                if widgets::check(ui, &mut on, UPDATES).changed() {
                    settings.updates = if on {
                        UpdateCheck::On
                    } else {
                        UpdateCheck::Off
                    };
                }
                ui.weak("Sends nothing about you, and installs nothing by itself.");
            }
            Row::ReportTo => {
                for to in ReportTo::ALL {
                    look::radio(ui, &mut settings.report_to, to, to.name());
                }
            }
            Row::Navigation => {
                for preset in Preset::ALL {
                    look::radio(ui, &mut settings.navigation, preset, preset.name())
                        .on_hover_text(panels::describe(preset));
                }
                ui.label(egui::RichText::new(panels::describe(settings.navigation)).weak());
            }
            Row::Wheel => {
                widgets::check(ui, &mut settings.reverse_wheel, "Reverse wheel zoom");
            }
            Row::Selection => {
                for style in SketchSelection::ALL {
                    look::radio(ui, &mut settings.selection, style, style.name());
                }
            }
            Row::Preview => {
                for detail in Preview::ALL {
                    if look::radio(ui, &mut settings.preview, detail, detail.name()).changed() {
                        self.model.set_preview_detail(detail);
                    }
                }
            }
            Row::Slicer => {
                for file in SlicerFile::ALL {
                    look::radio(ui, &mut settings.slicer_file, file, file.name());
                }
            }
            Row::Export => {
                for detail in ExportDetail::ALL {
                    look::radio(ui, &mut settings.export_detail, detail, detail.name());
                }
            }
            Row::OutsideEdits => {
                widgets::check(ui, &mut settings.ask_outside_edits, OUTSIDE_EDITS);
            }
        }
    }
}

/// The words a search finds a page without rows of choices by.
fn page_words(page: Page) -> &'static str {
    match page {
        Page::Units => "units millimetre inch metre mmgs ips",
        Page::Drawings => "drawings tolerances sheet format paper projection title block",
        Page::Keyboard => "keyboard shortcuts keys",
        Page::Agent => "agent claude ollama local model api key web search unattended",
        Page::Packages => "packages registry scripts install",
        Page::Plugins => "plugins add-ins",
        Page::General | Page::View | Page::Sketch | Page::Files => "",
    }
}

/// True when a search finds something on `page`.
fn page_matches(page: Page, search: &str) -> bool {
    page_words(page).contains(search)
        || Row::ALL
            .into_iter()
            .any(|r| r.page() == page && r.matches(search))
}
