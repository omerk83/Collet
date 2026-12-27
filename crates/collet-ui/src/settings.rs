//! What the user has chosen about the interface, and the file that remembers it.
//!
//! The file is `settings.json` in the user's configuration folder (`%APPDATA%\Collet` on
//! Windows, `~/Library/Application Support/Collet` on macOS, `$XDG_CONFIG_HOME/collet` or
//! `~/.config/collet` elsewhere). It holds interface choices only, nothing of a project. A
//! file that is missing or cannot be read means the defaults; unknown keys are ignored, so
//! an older build can read a newer file, and kept when the file is written. The list of
//! recent projects is kept in the same file by [`crate::files`].

use std::path::{Path, PathBuf};

use collet_viewport::{Filter, Preset};
use eframe::egui;
use serde_json::{Value, json};

/// Light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// Whatever the operating system is set to.
    #[default]
    System,
    /// Dark text on a light background.
    Light,
    /// Light text on a dark background.
    Dark,
}

impl Theme {
    /// Every choice, in the order of a menu.
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Theme::System => "Follow the system",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    /// What egui calls it.
    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// How the tools are laid out above the panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// As the SolidWorks CommandManager: large buttons with SolidWorks' names, in tabs.
    #[default]
    SolidWorks,
    /// As Onshape: one row of small buttons, no tabs.
    Onshape,
}

impl Layout {
    /// Every layout, in the order of a menu.
    pub const ALL: [Layout; 2] = [Layout::SolidWorks, Layout::Onshape];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Layout::SolidWorks => "SolidWorks (tabs)",
            Layout::Onshape => "Onshape (one row)",
        }
    }

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Layout::SolidWorks => "solidworks",
            Layout::Onshape => "onshape",
        }
    }
}

/// How a click selects in a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SketchSelection {
    /// As SolidWorks: a click selects one item, Ctrl+click adds it or takes it out.
    #[default]
    SolidWorks,
    /// As Onshape: a click adds an item or takes it out, a click on empty space clears.
    Onshape,
}

impl SketchSelection {
    /// Every style, in the order of a menu.
    pub const ALL: [SketchSelection; 2] = [SketchSelection::SolidWorks, SketchSelection::Onshape];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            SketchSelection::SolidWorks => "SolidWorks (Ctrl adds)",
            SketchSelection::Onshape => "Onshape (click adds)",
        }
    }

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            SketchSelection::SolidWorks => "solidworks",
            SketchSelection::Onshape => "onshape",
        }
    }
}

/// Whether a property panel shows the feature as it would be built while its inputs are
/// typed (SolidWorks' preview), or the model as it was before the feature. SolidWorks has
/// full, partial and none; so does this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preview {
    /// The feature is built on every change and shown as a preview, with the material it
    /// adds (yellow) and removes (red).
    #[default]
    On,
    /// Built on every change, without the material: a cheaper build for large parts.
    Partial,
    /// Nothing is built until OK.
    Off,
}

impl Preview {
    /// True if the panel previews.
    pub fn on(self) -> bool {
        self != Preview::Off
    }

    /// True if the preview works out the material the feature adds and removes.
    pub fn material(self) -> bool {
        self == Preview::On
    }

    /// `On` for true.
    pub fn of(on: bool) -> Preview {
        if on { Preview::On } else { Preview::Off }
    }

    /// The three settings, in the order of the menu.
    pub const ALL: [Preview; 3] = [Preview::On, Preview::Partial, Preview::Off];

    /// The name in the menu.
    pub fn name(self) -> &'static str {
        match self {
            Preview::On => "Full (shows added and removed material)",
            Preview::Partial => "Partial (faster on large parts)",
            Preview::Off => "Off",
        }
    }

    /// The word the settings file uses.
    pub fn id(self) -> &'static str {
        match self {
            Preview::On => "full",
            Preview::Partial => "partial",
            Preview::Off => "off",
        }
    }

    /// What a settings file holds: true and false as before, so older builds still read it,
    /// and a word for partial.
    pub fn to_json(self) -> Value {
        match self {
            Preview::On => json!(true),
            Preview::Off => json!(false),
            Preview::Partial => json!(self.id()),
        }
    }

    /// Reads what [`Preview::to_json`] wrote (or any of the words).
    pub fn from_json(value: &Value) -> Option<Preview> {
        match value {
            Value::Bool(on) => Some(Preview::of(*on)),
            Value::String(word) => Preview::ALL.into_iter().find(|p| p.id() == word),
            _ => None,
        }
    }
}

/// How finely File > Export meshes a part: the largest distance between the file's triangles
/// and the true surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportDetail {
    /// 0.2 mm: small files, visibly faceted curves.
    Draft,
    /// 0.05 mm: fine for printing most parts.
    #[default]
    Standard,
    /// 0.01 mm: smooth curves, large files.
    Fine,
}

impl ExportDetail {
    /// Every level, in the order of a menu.
    pub const ALL: [ExportDetail; 3] = [
        ExportDetail::Draft,
        ExportDetail::Standard,
        ExportDetail::Fine,
    ];

    /// The largest distance between mesh and surface, millimetres.
    pub fn tolerance(self) -> f64 {
        match self {
            ExportDetail::Draft => 0.2,
            ExportDetail::Standard => 0.05,
            ExportDetail::Fine => 0.01,
        }
    }

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            ExportDetail::Draft => "Draft (0.2 mm)",
            ExportDetail::Standard => "Standard (0.05 mm)",
            ExportDetail::Fine => "Fine (0.01 mm)",
        }
    }

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            ExportDetail::Draft => "draft",
            ExportDetail::Standard => "standard",
            ExportDetail::Fine => "fine",
        }
    }
}

/// The file Send to Slicer writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SlicerFile {
    /// Exact geometry; the slicer meshes it itself.
    #[default]
    Step,
    /// A mesh, one named object per body.
    ThreeMf,
}

impl SlicerFile {
    /// Every choice, in the order of a menu.
    pub const ALL: [SlicerFile; 2] = [SlicerFile::Step, SlicerFile::ThreeMf];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            SlicerFile::Step => "STEP (exact geometry)",
            SlicerFile::ThreeMf => "3MF (mesh)",
        }
    }

    /// The name in the settings file, and the `format` of `print.send_to_slicer`.
    pub fn id(self) -> &'static str {
        match self {
            SlicerFile::Step => "step",
            SlicerFile::ThreeMf => "3mf",
        }
    }
}

/// Where a bug report (Help > Report a problem) goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReportTo {
    /// A public issue on the project's GitHub: text and pins only, names scrubbed.
    #[default]
    Public,
    /// The developer only: the whole report, including the project files.
    Private,
}

impl ReportTo {
    /// Every choice, in the order of a menu.
    pub const ALL: [ReportTo; 2] = [ReportTo::Public, ReportTo::Private];

    /// The name shown in the interface.
    pub fn name(self) -> &'static str {
        match self {
            ReportTo::Public => "Private report and a public issue",
            ReportTo::Private => "Private (developer only)",
        }
    }

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            ReportTo::Public => "public",
            ReportTo::Private => "private",
        }
    }
}

/// Whether Collet looks for a newer release when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateCheck {
    /// Not asked yet: nothing is looked for until the user says.
    #[default]
    Ask,
    /// Look when the window opens.
    On,
    /// Never look.
    Off,
}

impl UpdateCheck {
    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            UpdateCheck::Ask => "ask",
            UpdateCheck::On => "on",
            UpdateCheck::Off => "off",
        }
    }
}

/// What the user has chosen about the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// The mouse conventions of the 3D view.
    pub navigation: Preset,
    /// Swaps the wheel's zoom direction against the preset's.
    pub reverse_wheel: bool,
    /// What a click in the 3D view can select. Not remembered between runs.
    pub filter: Filter,
    /// Whether the selection filter toolbar (F5) is shown. Not remembered between runs.
    pub filter_toolbar: bool,
    /// Light or dark.
    pub theme: Theme,
    /// How the tools are laid out.
    pub layout: Layout,
    /// Whether the Agent panel is shown.
    pub agent_panel: bool,
    /// The Preview switch of the property panels.
    pub preview: Preview,
    /// How a click selects in a sketch.
    pub selection: SketchSelection,
    /// How finely File > Export meshes a part.
    pub export_detail: ExportDetail,
    /// View > Hide/Show > Sketches: false hides every sketch in the 3D view. Not remembered
    /// between runs.
    pub sketches_shown: bool,
    /// The file Send to Slicer writes.
    pub slicer_file: SlicerFile,
    /// Where bug reports go; also chosen on the report window itself.
    pub report_to: ReportTo,
    /// Whether an edit asked for by an outside chat (MCP) waits for the user's yes.
    pub ask_outside_edits: bool,
    /// Whether a newer release is looked for.
    pub updates: UpdateCheck,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            navigation: Preset::default(),
            reverse_wheel: false,
            filter: Filter::default(),
            filter_toolbar: false,
            theme: Theme::default(),
            layout: Layout::default(),
            agent_panel: true,
            preview: Preview::default(),
            selection: SketchSelection::default(),
            export_detail: ExportDetail::default(),
            sketches_shown: true,
            slicer_file: SlicerFile::default(),
            report_to: ReportTo::default(),
            ask_outside_edits: true,
            updates: UpdateCheck::default(),
        }
    }
}

impl Settings {
    /// The settings as the file stores them.
    pub fn to_json(&self) -> Value {
        json!({
            "navigation": self.navigation.id(),
            "reverse_wheel": self.reverse_wheel,
            "theme": self.theme.id(),
            "layout": self.layout.id(),
            "agent_panel": self.agent_panel,
            "preview": self.preview.to_json(),
            "selection": self.selection.id(),
            "export_detail": self.export_detail.id(),
            "slicer_file": self.slicer_file.id(),
            "report_to": self.report_to.id(),
            "ask_outside_edits": self.ask_outside_edits,
            "updates": self.updates.id(),
        })
    }

    /// The settings a file holds; whatever it does not say, or says wrongly, is the default.
    pub fn from_json(value: &Value) -> Settings {
        let default = Settings::default();
        let text = |key: &str| value[key].as_str();
        Settings {
            navigation: text("navigation")
                .and_then(Preset::with_id)
                .unwrap_or(default.navigation),
            reverse_wheel: value["reverse_wheel"]
                .as_bool()
                .unwrap_or(default.reverse_wheel),
            filter: default.filter,
            filter_toolbar: default.filter_toolbar,
            theme: text("theme")
                .and_then(|id| Theme::ALL.into_iter().find(|t| t.id() == id))
                .unwrap_or(default.theme),
            layout: text("layout")
                .and_then(|id| Layout::ALL.into_iter().find(|l| l.id() == id))
                .unwrap_or(default.layout),
            agent_panel: value["agent_panel"]
                .as_bool()
                .unwrap_or(default.agent_panel),
            preview: Preview::from_json(&value["preview"]).unwrap_or(default.preview),
            selection: text("selection")
                .and_then(|id| SketchSelection::ALL.into_iter().find(|s| s.id() == id))
                .unwrap_or(default.selection),
            export_detail: text("export_detail")
                .and_then(|id| ExportDetail::ALL.into_iter().find(|d| d.id() == id))
                .unwrap_or(default.export_detail),
            sketches_shown: default.sketches_shown,
            slicer_file: text("slicer_file")
                .and_then(|id| SlicerFile::ALL.into_iter().find(|f| f.id() == id))
                .unwrap_or(default.slicer_file),
            report_to: text("report_to")
                .and_then(|id| ReportTo::ALL.into_iter().find(|r| r.id() == id))
                .unwrap_or(default.report_to),
            ask_outside_edits: value["ask_outside_edits"]
                .as_bool()
                .unwrap_or(default.ask_outside_edits),
            updates: text("updates")
                .and_then(|id| {
                    [UpdateCheck::On, UpdateCheck::Off]
                        .into_iter()
                        .find(|u| u.id() == id)
                })
                .unwrap_or(default.updates),
        }
    }

    /// Reads `file`; the defaults if it is not there or not readable.
    pub fn load(file: &Path) -> Settings {
        let read = std::fs::read_to_string(file).ok();
        let value = read.and_then(|text| serde_json::from_str(&text).ok());
        value.map_or_else(Settings::default, |value| Settings::from_json(&value))
    }

    /// Writes `file`, making its folder if needed. Keys the file holds that are not
    /// settings (the recent projects, keys of a newer build) are kept.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        write_keys(file, &self.to_json())
    }
}

/// Writes the keys of `value` (an object) into `file` over what it holds, keeping its other
/// keys, and makes its folder if needed.
pub(crate) fn write_keys(file: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let read = std::fs::read_to_string(file).ok();
    let mut all = read
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if let (Some(all), Some(keys)) = (all.as_object_mut(), value.as_object()) {
        all.extend(keys.clone());
    }
    let text = serde_json::to_string_pretty(&all)?;
    std::fs::write(file, text + "\n")
}

/// Reads key `key` of `file`; `Null` if the file or the key is not there.
pub(crate) fn read_key(file: &Path, key: &str) -> Value {
    let read = std::fs::read_to_string(file).ok();
    let value = read.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    value.map_or(Value::Null, |value| value[key].clone())
}

/// Where the settings file of this user is; `None` if the system does not say where a
/// user's configuration goes.
pub fn file() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let folder = if cfg!(target_os = "windows") {
        var("APPDATA")?.join("Collet")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support/Collet")
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| Some(var("HOME")?.join(".config")))?
            .join("collet")
    };
    Some(folder.join("settings.json"))
}
