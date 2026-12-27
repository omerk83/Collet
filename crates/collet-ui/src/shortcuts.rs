//! The shortcut table: every command has an id, a context and a key.
//!
//! Defaults follow SolidWorks. A key the user has changed is stored in the settings file
//! under `shortcuts`; a missing entry means the default, and `null` means no key.

use std::collections::BTreeMap;
use std::path::Path;

use collet_viewport::StandardView;
use eframe::egui::{self, Key, Modifiers};
use serde_json::{Map, Value, json};

use crate::settings::{self, ExportDetail, Layout, SketchSelection, SlicerFile, Theme};
use crate::sketch;
use crate::{App, panels};

/// Where a shortcut is live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A part with no sketch open, and while a plane is being chosen.
    Part,
    /// While a sketch is open.
    Sketch,
    /// Either place.
    Any,
}

impl Place {
    /// The word in the Customize dialog.
    pub fn name(self) -> &'static str {
        match self {
            Place::Part => "Part",
            Place::Sketch => "Sketch",
            Place::Any => "Anywhere",
        }
    }

    fn overlaps(self, other: Place) -> bool {
        self == Place::Any || other == Place::Any || self == other
    }
}

/// One key, with the modifiers that must be held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// Ctrl, or Command on macOS.
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    fn modifier_count(self) -> u8 {
        u8::from(self.command) + u8::from(self.shift) + u8::from(self.alt)
    }

    fn plain(key: Key) -> Chord {
        Chord {
            command: false,
            shift: false,
            alt: false,
            key,
        }
    }

    fn ctrl(key: Key) -> Chord {
        Chord {
            command: true,
            ..Chord::plain(key)
        }
    }

    fn alt(key: Key) -> Chord {
        Chord {
            alt: true,
            ..Chord::plain(key)
        }
    }

    fn ctrl_shift(key: Key) -> Chord {
        Chord {
            shift: true,
            ..Chord::ctrl(key)
        }
    }

    /// What a menu shows: `Ctrl+Shift+P`.
    pub fn menu_text(self) -> String {
        let mut parts = Vec::new();
        if self.command {
            parts.push(if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            });
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        parts.push(key_label(self.key));
        parts.join("+")
    }

    /// What the settings file stores: `ctrl+shift+p`.
    fn storage(self) -> String {
        let mut parts = Vec::new();
        if self.command {
            parts.push("ctrl");
        }
        if self.shift {
            parts.push("shift");
        }
        if self.alt {
            parts.push("alt");
        }
        parts.push(key_storage(self.key));
        parts.join("+")
    }

    fn parse(text: &str) -> Option<Chord> {
        let mut command = false;
        let mut shift = false;
        let mut alt = false;
        let mut key = None;
        for part in text.split('+') {
            match part.trim() {
                "ctrl" | "cmd" | "command" => command = true,
                "shift" => shift = true,
                "alt" => alt = true,
                name => key = Some(parse_key(name)?),
            }
        }
        Some(Chord {
            command,
            shift,
            alt,
            key: key?,
        })
    }

    fn modifiers(self) -> Modifiers {
        let mut modifiers = Modifiers::NONE;
        if self.command {
            modifiers |= Modifiers::COMMAND;
        }
        if self.shift {
            modifiers |= Modifiers::SHIFT;
        }
        if self.alt {
            modifiers |= Modifiers::ALT;
        }
        modifiers
    }

    fn from_press(key: Key, modifiers: Modifiers) -> Chord {
        Chord {
            command: modifiers.command || modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
            key,
        }
    }
}

/// One command that can have a shortcut.
struct Command {
    id: &'static str,
    label: &'static str,
    place: Place,
    /// Also while a text field has the keyboard.
    while_typing: bool,
    /// Enter repeats it.
    repeatable: bool,
    key: Option<Chord>,
    /// A second default that works until the user sets their own key.
    alt: Option<Chord>,
}

fn command(id: &'static str, label: &'static str, place: Place, key: Option<Chord>) -> Command {
    Command {
        id,
        label,
        place,
        while_typing: false,
        repeatable: false,
        key,
        alt: None,
    }
}

fn typed(mut command: Command) -> Command {
    command.while_typing = true;
    command
}

fn repeatable(mut command: Command) -> Command {
    command.repeatable = true;
    command
}

fn alt(mut command: Command, chord: Chord) -> Command {
    command.alt = Some(chord);
    command
}

fn feature(type_name: &str, operation: Option<&str>, label: &'static str) -> Command {
    let id: &'static str = match (type_name, operation) {
        ("builtin/extrude", Some("join")) => "feature.builtin/extrude.join",
        ("builtin/extrude", Some("cut")) => "feature.builtin/extrude.cut",
        ("builtin/extrude", None) => "feature.builtin/extrude",
        ("builtin/revolve", Some("join")) => "feature.builtin/revolve.join",
        ("builtin/revolve", Some("cut")) => "feature.builtin/revolve.cut",
        ("builtin/revolve", None) => "feature.builtin/revolve",
        ("builtin/fillet", None) => "feature.builtin/fillet",
        ("builtin/chamfer", None) => "feature.builtin/chamfer",
        ("builtin/shell", None) => "feature.builtin/shell",
        ("builtin/draft", None) => "feature.builtin/draft",
        ("builtin/move_face", None) => "feature.builtin/move_face",
        ("builtin/delete_face", None) => "feature.builtin/delete_face",
        ("builtin/plane", None) => "feature.builtin/plane",
        ("builtin/axis", None) => "feature.builtin/axis",
        ("builtin/point", None) => "feature.builtin/point",
        ("builtin/csys", None) => "feature.builtin/csys",
        _ => "feature.unknown",
    };
    repeatable(command(id, label, Place::Part, None))
}

/// Every command, in the order the Customize dialog shows before it filters.
fn commands() -> &'static [Command] {
    use std::sync::OnceLock;
    static COMMANDS: OnceLock<Vec<Command>> = OnceLock::new();
    COMMANDS.get_or_init(command_list).as_slice()
}

fn command_list() -> Vec<Command> {
    use Place::{Any, Part, Sketch};
    let c = command;
    let k = Chord::plain;
    let ctrl = Chord::ctrl;
    vec![
        c("file.new", "New…", Any, Some(ctrl(Key::N))),
        c("file.new-assembly", "New Assembly…", Any, None),
        c("file.open", "Open…", Any, Some(ctrl(Key::O))),
        c("file.open-folder", "Open Folder…", Any, None),
        c("file.close", "Close", Any, Some(ctrl(Key::W))),
        typed(c("file.save", "Save", Any, Some(ctrl(Key::S)))),
        c("file.save-as", "Save As…", Any, None),
        c("file.save-as-folder", "Save As Folder…", Any, None),
        c("file.export-stl", "Export STL (binary)…", Any, None),
        c("file.export-stl-ascii", "Export STL (ASCII)…", Any, None),
        c("file.export-3mf", "Export 3MF…", Any, None),
        c("file.export-glb", "Export glTF for Blender…", Any, None),
        c("file.export-step", "Export STEP…", Any, None),
        c("file.slicer", "Send to Slicer", Any, None),
        c("file.import-step", "Import STEP…", Any, None),
        c("file.exit", "Exit", Any, None),
        typed(c("window.next-panel", "Next Panel", Any, Some(k(Key::F6)))),
        typed(c(
            "window.previous-panel",
            "Previous Panel",
            Any,
            Some(Chord {
                shift: true,
                ..Chord::plain(Key::F6)
            }),
        )),
        typed(c("window.next", "Next Document", Any, Some(ctrl(Key::Tab)))),
        typed(c(
            "window.previous",
            "Previous Document",
            Any,
            Some(Chord::ctrl_shift(Key::Tab)),
        )),
        c("window.close-all", "Close All", Any, None),
        c("edit.undo", "Undo", Any, Some(ctrl(Key::Z))),
        alt(
            c("edit.redo", "Redo", Any, Some(ctrl(Key::Y))),
            Chord::ctrl_shift(Key::Z),
        ),
        typed(c(
            "edit.commands",
            "Commands…",
            Any,
            Some(Chord::ctrl_shift(Key::P)),
        )),
        c(
            "edit.repeat",
            "Repeat last command",
            Any,
            Some(k(Key::Enter)),
        ),
        c("edit.rename", "Rename", Any, Some(k(Key::F2))),
        c("edit.delete", "Delete", Any, Some(k(Key::Delete))),
        c("edit.cancel", "Cancel", Any, Some(k(Key::Escape))),
        c("view.front", "Front", Any, Some(ctrl(Key::Num1))),
        c("view.back", "Back", Any, Some(ctrl(Key::Num2))),
        c("view.left", "Left", Any, Some(ctrl(Key::Num3))),
        c("view.right", "Right", Any, Some(ctrl(Key::Num4))),
        c("view.top", "Top", Any, Some(ctrl(Key::Num5))),
        c("view.bottom", "Bottom", Any, Some(ctrl(Key::Num6))),
        c("view.isometric", "Isometric", Any, Some(ctrl(Key::Num7))),
        c("view.fit", "Zoom to fit", Any, Some(k(Key::F))),
        c("view.perspective", "Perspective", Any, None),
        c("view.planes", "Planes", Any, None),
        c("view.origins", "Origins", Any, None),
        c("view.sketches", "Sketches", Any, None),
        c("view.agent", "Agent panel", Any, None),
        c(
            "help.report",
            "Report a problem",
            Any,
            Some(Chord::ctrl_shift(Key::R)),
        ),
        c("view.normal", "Normal to", Any, Some(ctrl(Key::Num8))),
        c("view.selector", "View selector", Any, Some(k(Key::Space))),
        c("insert.part", "New part", Part, None),
        c("select.faces", "Select faces", Any, None),
        c("select.edges", "Select edges", Any, None),
        c("select.vertices", "Select vertices", Any, None),
        c("select.planes", "Select planes", Any, None),
        c("select.axes", "Select axes", Any, None),
        c("select.sketches", "Select sketch entities", Any, None),
        c(
            "select.filter-toolbar",
            "Selection filter toolbar",
            Any,
            Some(k(Key::F5)),
        ),
        c("select.clear", "Clear selection", Any, None),
        c("tools.measure", "Measure", Part, None),
        c("tools.mass", "Mass Properties", Part, None),
        c("tools.requirements", "Requirements", Part, None),
        c("tools.print-check", "Check for 3D Printing", Part, None),
        c("tools.theme.system", "Theme: Follow the system", Any, None),
        c("tools.theme.light", "Theme: Light", Any, None),
        c("tools.theme.dark", "Theme: Dark", Any, None),
        c(
            "tools.layout.solidworks",
            "Layout: SolidWorks (tabs)",
            Any,
            None,
        ),
        c(
            "tools.layout.onshape",
            "Layout: Onshape (one row)",
            Any,
            None,
        ),
        c(
            "tools.selection.solidworks",
            "Sketch selection: SolidWorks",
            Any,
            None,
        ),
        c(
            "tools.selection.onshape",
            "Sketch selection: Onshape",
            Any,
            None,
        ),
        c("tools.slicer.step", "Slicer file: STEP", Any, None),
        c("tools.slicer.3mf", "Slicer file: 3MF", Any, None),
        c("tools.plugins", "Plugins…", Any, None),
        c("tools.packages", "Packages…", Any, None),
        c("tools.export.draft", "Export detail: Draft", Any, None),
        c(
            "tools.export.standard",
            "Export detail: Standard",
            Any,
            None,
        ),
        c("tools.export.fine", "Export detail: Fine", Any, None),
        c("tools.options", "Options…", Any, None),
        c("tools.keyboard", "Customize Keyboard…", Any, None),
        c("nav.solidworks", "Navigation: SolidWorks", Any, None),
        c("nav.onshape", "Navigation: Onshape", Any, None),
        c("nav.blender", "Navigation: Blender", Any, None),
        c("nav.reverse-wheel", "Reverse wheel zoom", Any, None),
        c("sketch.start", "Sketch", Part, None),
        c("sketch.start3d", "3D Sketch", Part, None),
        c("sketch.exit", "Exit Sketch", Sketch, None),
        c(
            "sketch.extrude",
            "Exit Sketch and Extrude",
            Sketch,
            Some(ctrl(Key::E)),
        ),
        repeatable(c("sketch.dimension", "Smart Dimension", Sketch, None)),
        repeatable(c("sketch.line", "Line", Sketch, Some(k(Key::L)))),
        repeatable(c("sketch.rectangle", "Corner Rectangle", Sketch, None)),
        repeatable(c(
            "sketch.center_rectangle",
            "Center Rectangle",
            Sketch,
            None,
        )),
        repeatable(c("sketch.circle", "Circle", Sketch, None)),
        repeatable(c("sketch.arc", "Centerpoint Arc", Sketch, None)),
        repeatable(c("sketch.ellipse", "Ellipse", Sketch, None)),
        repeatable(c("sketch.spline", "Spline", Sketch, None)),
        repeatable(c("sketch.text", "Sketch Text", Sketch, None)),
        repeatable(c("sketch.point", "Point", Sketch, None)),
        repeatable(c("sketch.trim", "Trim Entities", Sketch, None)),
        repeatable(c("sketch.extend", "Extend Entities", Sketch, None)),
        repeatable(c("sketch.offset", "Offset Entities", Sketch, None)),
        repeatable(c("sketch.mirror", "Mirror Entities", Sketch, None)),
        repeatable(c("sketch.fillet", "Sketch Fillet", Sketch, None)),
        repeatable(c("sketch.slot", "Straight Slot", Sketch, None)),
        repeatable(c(
            "sketch.center_slot",
            "Centerpoint Straight Slot",
            Sketch,
            None,
        )),
        repeatable(c("sketch.arc_slot", "Centerpoint Arc Slot", Sketch, None)),
        repeatable(c("sketch.polygon", "Polygon", Sketch, None)),
        repeatable(c("sketch.convert", "Convert Entities", Sketch, None)),
        repeatable(c("sketch.intersection", "Intersection Curve", Sketch, None)),
        c("sketch.relations", "Show Relations", Sketch, None),
        c(
            "sketch.relation.horizontal",
            "Add Relation: Horizontal",
            Sketch,
            Some(Chord::alt(Key::H)),
        ),
        c(
            "sketch.relation.vertical",
            "Add Relation: Vertical",
            Sketch,
            Some(Chord::alt(Key::V)),
        ),
        c(
            "sketch.relation.coincident",
            "Add Relation: Coincident",
            Sketch,
            Some(Chord::alt(Key::C)),
        ),
        c(
            "sketch.relation.collinear",
            "Add Relation: Collinear",
            Sketch,
            Some(Chord::alt(Key::L)),
        ),
        c(
            "sketch.relation.parallel",
            "Add Relation: Parallel",
            Sketch,
            Some(Chord::alt(Key::P)),
        ),
        c(
            "sketch.relation.perpendicular",
            "Add Relation: Perpendicular",
            Sketch,
            Some(Chord::alt(Key::R)),
        ),
        c(
            "sketch.relation.equal",
            "Add Relation: Equal",
            Sketch,
            Some(Chord::alt(Key::E)),
        ),
        c(
            "sketch.relation.tangent",
            "Add Relation: Tangent",
            Sketch,
            Some(Chord::alt(Key::T)),
        ),
        c(
            "sketch.relation.concentric",
            "Add Relation: Concentric",
            Sketch,
            Some(Chord::alt(Key::O)),
        ),
        c(
            "sketch.relation.midpoint",
            "Add Relation: Midpoint",
            Sketch,
            Some(Chord::alt(Key::M)),
        ),
        c(
            "sketch.relation.symmetric",
            "Add Relation: Symmetric",
            Sketch,
            Some(Chord::alt(Key::Y)),
        ),
        c(
            "sketch.relation.fix",
            "Add Relation: Fix",
            Sketch,
            Some(Chord::alt(Key::X)),
        ),
        c("sketch.construction", "Construction Geometry", Sketch, None),
        feature("builtin/extrude", Some("join"), "Extruded Boss/Base"),
        feature("builtin/extrude", Some("cut"), "Extruded Cut"),
        feature("builtin/revolve", Some("join"), "Revolved Boss/Base"),
        feature("builtin/revolve", Some("cut"), "Revolved Cut"),
        feature("builtin/extrude", None, "Extrude"),
        feature("builtin/revolve", None, "Revolve"),
        feature("builtin/fillet", None, "Fillet"),
        feature("builtin/chamfer", None, "Chamfer"),
        feature("builtin/shell", None, "Shell"),
        feature("builtin/draft", None, "Draft"),
        feature("builtin/move_face", None, "Move Face"),
        feature("builtin/delete_face", None, "Delete Face"),
        feature("builtin/plane", None, "Plane"),
        feature("builtin/axis", None, "Axis"),
        feature("builtin/point", None, "Point"),
        feature("builtin/csys", None, "Coordinate System"),
        c("row.edit", "Edit feature", Part, None),
        c("row.rename", "Rename feature", Part, None),
        c("row.suppress", "Suppress", Part, None),
        c("row.up", "Move up", Part, None),
        c("row.down", "Move down", Part, None),
        c("row.rollback", "Roll back to here", Part, None),
        c("row.end", "Roll to end", Part, None),
        c("row.script", "Open script in editor", Part, None),
        c("edit.rebuild", "Rebuild", Part, Some(ctrl(Key::B))),
        c("edit.rebuild-all", "Rebuild all", Part, Some(ctrl(Key::Q))),
    ]
}

/// A row of the Customize dialog.
pub struct Entry {
    pub id: String,
    pub label: String,
    pub place: Place,
    /// The menu or ribbon tab the command lives in.
    pub category: &'static str,
}

/// The menu or ribbon tab a command id belongs to.
pub fn category_of(id: &str) -> &'static str {
    match id.split(['.', '/']).next() {
        Some("file") => "File",
        Some("window") => "Window",
        Some("edit") => "Edit",
        Some("view") => "View",
        Some("insert") => "Insert",
        Some("select") => "Select",
        Some("tools") => "Tools",
        Some("nav") => "Navigation",
        Some("sketch") => "Sketch",
        Some("feature" | "row") => "Features",
        _ => "Other",
    }
}

/// The keys the user has changed. Missing ids keep their default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bindings {
    /// `None` clears the default.
    overrides: BTreeMap<String, Option<Chord>>,
}

impl Bindings {
    /// The shortcuts in `file`; the defaults if the key is missing or unreadable.
    pub fn load(file: &Path) -> Bindings {
        let mut bindings = Bindings::default();
        let Value::Object(map) = settings::read_key(file, "shortcuts") else {
            return bindings;
        };
        for (id, value) in map {
            if !known(&id) {
                continue;
            }
            let chord = match value {
                Value::Null => None,
                Value::String(text) => Chord::parse(&text),
                _ => continue,
            };
            bindings.overrides.insert(id, chord);
        }
        bindings
    }

    /// Writes the changes into `file`, keeping every other key.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let mut map = Map::new();
        for (id, chord) in &self.overrides {
            let value = chord.map_or(Value::Null, |chord| Value::String(chord.storage()));
            map.insert(id.clone(), value);
        }
        settings::write_keys(file, &json!({ "shortcuts": map }))
    }

    /// The key a menu or tooltip shows, or an empty string.
    pub fn primary_text(&self, id: &str) -> String {
        self.primary(id).map_or(String::new(), Chord::menu_text)
    }

    /// `hint` with the current key in parentheses, when there is one.
    pub fn hint(&self, id: &str, hint: &str) -> String {
        let key = self.primary_text(id);
        if key.is_empty() {
            hint.to_owned()
        } else if hint.is_empty() {
            key
        } else {
            format!("{hint} ({key})")
        }
    }

    /// Sets `id` to `chord` (`None` clears it). A key already used in an overlapping
    /// context is refused and the table is left as it was.
    pub fn assign(&mut self, id: &str, chord: Option<Chord>) -> Result<(), String> {
        if let Some(chord) = chord
            && let Some(label) = self.clash(id, &chord)
        {
            return Err(format!(
                "{} is already {label}. Clear that shortcut before using it here.",
                chord.menu_text()
            ));
        }
        if chord == self.default_key(id) {
            self.overrides.remove(id);
        } else {
            self.overrides.insert(id.to_owned(), chord);
        }
        Ok(())
    }

    /// Back to the SolidWorks defaults.
    pub fn reset(&mut self) {
        self.overrides.clear();
    }

    fn primary(&self, id: &str) -> Option<Chord> {
        if let Some(over) = self.overrides.get(id) {
            return *over;
        }
        self.default_key(id)
    }

    fn chords(&self, id: &str) -> Vec<Chord> {
        if let Some(over) = self.overrides.get(id) {
            return over.iter().copied().collect();
        }
        let Some(command) = find(id) else {
            return Vec::new();
        };
        command.key.into_iter().chain(command.alt).collect()
    }

    fn default_key(&self, id: &str) -> Option<Chord> {
        find(id).and_then(|command| command.key)
    }

    fn clash(&self, id: &str, chord: &Chord) -> Option<String> {
        let place = place_of(id);
        for command in commands() {
            if command.id == id || !place.overlaps(command.place) {
                continue;
            }
            if self.chords(command.id).iter().any(|have| have == chord) {
                return Some(command.label.to_owned());
            }
        }
        None
    }
}

fn find(id: &str) -> Option<&'static Command> {
    commands().iter().find(|command| command.id == id)
}

fn known(id: &str) -> bool {
    find(id).is_some() || id.starts_with("feature.")
}

fn place_of(id: &str) -> Place {
    find(id).map_or(Place::Part, |command| command.place)
}

fn allows(app: &App, id: &str) -> bool {
    let sketching = app.model.sketch.open();
    let choosing = app.model.sketch.choosing.is_some();
    // The mate panel takes Enter and Escape itself.
    let mating = app
        .model
        .assembly
        .as_ref()
        .is_some_and(|a| a.mate.is_some());
    if mating && matches!(id, "edit.cancel" | "edit.repeat") {
        return false;
    }
    let solids = matches!(id, "file.slicer" | "file.import-step") || id.starts_with("file.export");
    if app.model.is_drawing() && solids {
        return false;
    }
    // A drawing's boxes take Escape themselves: it leaves what was there.
    let over = app.palette.is_open() || app.options.is_open() || app.views_open;
    if app.model.is_drawing() && id == "edit.cancel" && !over {
        return false;
    }
    match place_of(id) {
        Place::Any => true,
        Place::Sketch => sketching,
        Place::Part => !sketching && !choosing,
    }
}

/// The id of a feature tool, from its type and the operation it seeds.
pub fn feature_id(type_name: &str, seed: &Map<String, Value>) -> String {
    let variant = seed.get("operation").or_else(|| seed.get("kind"));
    match variant.and_then(Value::as_str) {
        Some(variant) => format!("feature.{type_name}.{variant}"),
        None => format!("feature.{type_name}"),
    }
}

/// The shortcut id of a feature's menu entry, if it has one.
pub fn row_id(label: &str) -> Option<&'static str> {
    Some(match label {
        "Edit feature" => "row.edit",
        "Rename" => "row.rename",
        "Suppress" | "Unsuppress" => "row.suppress",
        "Move up" => "row.up",
        "Move down" => "row.down",
        "Roll back to here" => "row.rollback",
        "Roll to end" => "row.end",
        "Delete" => "edit.delete",
        "Open script in editor" => "row.script",
        _ => return None,
    })
}

/// Static commands, then feature types the ribbon shows that are not in the table (a
/// script or a plugin).
pub fn entries(app: &App) -> Vec<Entry> {
    let mut entries: Vec<Entry> = commands()
        .iter()
        .map(|command| Entry {
            id: command.id.to_owned(),
            label: command.label.to_owned(),
            place: command.place,
            category: category_of(command.id),
        })
        .collect();
    let Some(session) = &app.model.session else {
        return entries;
    };
    for tool in crate::ribbon::tools(app.settings.layout, &session.kinds()) {
        let id = feature_id(&tool.type_name, &tool.seed);
        if find(&id).is_none() {
            entries.push(Entry {
                id,
                label: tool.label,
                place: Place::Part,
                category: "Features",
            });
        }
    }
    entries
}

/// Keys that are down this frame, unless the Customize dialog is waiting for a key of its
/// own. One command runs.
pub fn keys(app: &mut App, ui: &egui::Ui) {
    if app.options.keyboard.is_armed() {
        return;
    }
    // A button or a row that Tab has reached is not typing (#640).
    let typing = ui.ctx().text_edit_focused();
    let pressed =
        |chord: Chord| ui.input_mut(|input| input.consume_key(chord.modifiers(), chord.key));
    let mut ids: Vec<&str> = commands().iter().map(|command| command.id).collect();
    let extra: Vec<String> = app
        .bindings
        .overrides
        .keys()
        .filter(|id| find(id).is_none())
        .cloned()
        .collect();
    ids.sort_by_key(|id| match place_of(id) {
        Place::Sketch => 0,
        Place::Part => 1,
        Place::Any => 2,
    });
    let listed = ids.into_iter().filter(|id| {
        (!typing || find(id).is_some_and(|command| command.while_typing))
            // The command palette has the keyboard: only Save, the palette itself and
            // Escape.
            && (!app.palette.is_open()
                || *id == "edit.cancel"
                || find(id).is_some_and(|command| command.while_typing))
    });
    let others = extra
        .iter()
        .map(String::as_str)
        .filter(|_| !typing && !app.palette.is_open());
    let mut chords: Vec<(Chord, &str)> = listed
        .chain(others)
        .filter(|id| allows(app, id))
        .flat_map(|id| {
            app.bindings
                .chords(id)
                .into_iter()
                .map(move |chord| (chord, id))
        })
        .collect();
    // Keys without Ctrl or Alt belong to an open menu (Escape closes it), and Enter and
    // Space to the button that Tab has reached (they press it).
    let menu = egui::Popup::is_any_open(ui.ctx());
    let on_control = ui.ctx().memory(|memory| memory.focused()).is_some();
    chords.retain(|(chord, _)| {
        let bare = !chord.command && !chord.alt;
        let presses = matches!(chord.key, Key::Enter | Key::Space);
        !(bare && (menu || (on_control && presses)))
    });
    // egui lets an extra Shift or Alt through (some keys need Shift to type), so a chord
    // with more modifiers is tried first: Ctrl+Shift+Z is Redo, not Ctrl+Z with Shift held.
    chords.sort_by_key(|(chord, _)| std::cmp::Reverse(chord.modifier_count()));
    if let Some((_, id)) = chords.into_iter().find(|(chord, _)| pressed(*chord)) {
        let id = id.to_owned();
        run(app, &id, true);
    }
}

/// Does what `id` asks. `record` is false when Enter is repeating, so a repeat does not
/// become the new last command.
pub fn run(app: &mut App, id: &str, record: bool) {
    if id == "edit.repeat" {
        if let Some(last) = app.last_repeat.clone() {
            run(app, &last, false);
        }
        return;
    }
    if !allows(app, id) {
        return;
    }
    let repeatable = find(id).is_some_and(|command| command.repeatable)
        || (find(id).is_none() && id.starts_with("feature."));
    if record && repeatable {
        app.last_repeat = Some(id.to_owned());
    }
    if app.file_command(id) || sketch::command(&mut app.model, id) {
        return;
    }
    match id {
        "edit.undo" => {
            if !sketch::on_undo(&mut app.model) {
                app.model.pending.push(crate::actions::Action::Undo);
            }
        }
        "edit.redo" => app.model.pending.push(crate::actions::Action::Redo),
        "edit.commands" => app.palette.open(),
        "window.next-panel" => app.panel_keys.step = Some(false),
        "window.previous-panel" => app.panel_keys.step = Some(true),
        "help.report" => app.report_tool.request(None),
        "edit.rename" => {
            if let Some(row) = app.model.selected_row() {
                app.model.choose(&row, crate::actions::Do::Rename);
            }
        }
        "edit.delete" => {
            if app.model.is_drawing() {
                app.model.delete_picked_view();
            } else if app.model.is_assembly() {
                crate::assembly::delete_selected(&mut app.model);
            } else if app.model.sketch.open() {
                sketch::on_delete(&mut app.model);
            } else if let Some(row) = app.model.selected_row() {
                choose_label(&mut app.model, &row, "Delete");
            }
        }
        "edit.cancel" => cancel(app),
        "sketch.extrude" => {
            // The sketch is kept and selected, so the Extrude panel takes it as its profile.
            app.model.exit_sketch(true);
            if !app.model.sketch.open() {
                start_feature(app, "feature.builtin/extrude.join");
            }
        }
        "edit.rebuild" | "edit.rebuild-all" => app.model.rebuild_shown(),
        "view.front" => app.view.look(StandardView::Front),
        "view.back" => app.view.look(StandardView::Back),
        "view.left" => app.view.look(StandardView::Left),
        "view.right" => app.view.look(StandardView::Right),
        "view.top" => app.view.look(StandardView::Top),
        "view.bottom" => app.view.look(StandardView::Bottom),
        "view.isometric" => app.view.look(StandardView::Isometric),
        "view.fit" => match &mut app.model.drawing {
            Some(drawing) => drawing.canvas.fit(),
            None => app.view.fit(),
        },
        "view.perspective" => {
            let perspective =
                app.view.camera().projection == collet_viewport::Projection::Perspective;
            app.view.set_projection(if perspective {
                collet_viewport::Projection::Orthographic
            } else {
                collet_viewport::Projection::Perspective
            });
        }
        "view.planes" => toggle_datums(app, &["XY", "XZ", "YZ"]),
        "view.origins" => toggle_datums(app, &["origin"]),
        "view.sketches" => app.settings.sketches_shown = !app.settings.sketches_shown,
        "view.agent" => app.settings.agent_panel = !app.settings.agent_panel,
        "view.normal" => app.model.sketch.look_normal(),
        // A drawing has no directions to look from.
        "view.selector" => app.views_open = !app.views_open && app.model().drawing.is_none(),
        "insert.part" => {
            if app.model.session.is_some() && app.model.editing.is_none() {
                let action = crate::tree::new_part(&app.model);
                app.model.pending.push(action);
            }
        }
        "select.faces" => app.settings.filter.faces = !app.settings.filter.faces,
        "select.edges" => app.settings.filter.edges = !app.settings.filter.edges,
        "select.vertices" => app.settings.filter.vertices = !app.settings.filter.vertices,
        "select.planes" => app.settings.filter.planes = !app.settings.filter.planes,
        "select.axes" => app.settings.filter.axes = !app.settings.filter.axes,
        "select.sketches" => app.settings.filter.sketches = !app.settings.filter.sketches,
        "select.filter-toolbar" => {
            app.settings.filter_toolbar = !app.settings.filter_toolbar;
        }
        "select.clear" => app.model.selection.items.clear(),
        "tools.measure" => app.measure.open(),
        "tools.mass" => app.mass.open(),
        "tools.requirements" => app.requirements.open(),
        "tools.print-check" => app.print_check.open(),
        "tools.theme.system" => app.settings.theme = Theme::System,
        "tools.theme.light" => app.settings.theme = Theme::Light,
        "tools.theme.dark" => app.settings.theme = Theme::Dark,
        "tools.layout.solidworks" => app.settings.layout = Layout::SolidWorks,
        "tools.layout.onshape" => app.settings.layout = Layout::Onshape,
        "tools.selection.solidworks" => app.settings.selection = SketchSelection::SolidWorks,
        "tools.selection.onshape" => app.settings.selection = SketchSelection::Onshape,
        "tools.slicer.step" => app.settings.slicer_file = SlicerFile::Step,
        "tools.slicer.3mf" => app.settings.slicer_file = SlicerFile::ThreeMf,
        "tools.plugins" => app.options.open_at(crate::options::Page::Plugins),
        "tools.packages" => app.options.open_at(crate::options::Page::Packages),
        "tools.export.draft" => app.settings.export_detail = ExportDetail::Draft,
        "tools.export.standard" => app.settings.export_detail = ExportDetail::Standard,
        "tools.export.fine" => app.settings.export_detail = ExportDetail::Fine,
        "tools.keyboard" => app.options.open_at(crate::options::Page::Keyboard),
        "tools.options" => app.options.open_dialog(),
        "nav.solidworks" => app.settings.navigation = collet_viewport::Preset::SolidWorks,
        "nav.onshape" => app.settings.navigation = collet_viewport::Preset::Onshape,
        "nav.blender" => app.settings.navigation = collet_viewport::Preset::Blender,
        "nav.reverse-wheel" => app.settings.reverse_wheel = !app.settings.reverse_wheel,
        "row.edit" => choose_row(app, "Edit feature"),
        "row.rename" => choose_row(app, "Rename"),
        "row.suppress" => choose_row_either(app, &["Suppress", "Unsuppress"]),
        "row.up" => choose_row(app, "Move up"),
        "row.down" => choose_row(app, "Move down"),
        "row.rollback" => choose_row(app, "Roll back to here"),
        "row.end" => choose_row(app, "Roll to end"),
        "row.script" => choose_row(app, "Open script in editor"),
        other if other.starts_with("feature.") => start_feature(app, other),
        _ => {}
    }
}

fn choose_row(app: &mut App, label: &str) {
    if let Some(row) = app.model.selected_row() {
        choose_label(&mut app.model, &row, label);
    }
}

fn choose_row_either(app: &mut App, labels: &[&str]) {
    let Some(row) = app.model.selected_row() else {
        return;
    };
    if let Some(item) = row
        .items()
        .into_iter()
        .find(|item| labels.contains(&item.label))
    {
        let what = item.what.clone();
        app.model.choose(&row, what);
    }
}

fn choose_label(model: &mut crate::Model, row: &crate::actions::Row, label: &str) {
    if let Some(item) = row.items().into_iter().find(|item| item.label == label) {
        model.choose(row, item.what);
    }
}

fn start_feature(app: &mut App, id: &str) {
    let Some(rest) = id.strip_prefix("feature.") else {
        return;
    };
    // The variants a tool starts with, by the input each sets.
    let variant = rest.rsplit_once('.').and_then(|(type_name, word)| {
        let key = match word {
            "join" | "cut" => "operation",
            "circular" => "kind",
            _ => return None,
        };
        Some((type_name, key, word))
    });
    let mut seed = Map::new();
    let type_name = match variant {
        Some((type_name, key, word)) => {
            seed.insert(key.to_owned(), json!(word));
            type_name
        }
        None => rest,
    };
    app.model.start_create(type_name, &seed);
}

fn cancel(app: &mut App) {
    if app.palette.is_open() {
        app.palette.close();
        return;
    }
    if sketch::on_cancel(&mut app.model) {
        return;
    }
    if app.views_open {
        app.views_open = false;
    } else if app.options.is_open() {
        app.options.close();
    } else if let Some(editing) = &mut app.model.editing {
        if editing.picking.take().is_none() {
            app.model.finish(false);
        }
    } else {
        app.model.selection.items.clear();
    }
}

/// The standard views, opened with Space.
pub fn view_selector(ctx: &egui::Context, open: &mut bool, view: &mut crate::view3d::View3d) {
    if !*open {
        return;
    }
    let mut stay = *open;
    let mut picked = None;
    egui::Window::new("Views")
        .open(&mut stay)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            for standard in StandardView::ALL {
                if ui.button(standard.name()).clicked() {
                    picked = Some(standard);
                }
            }
        });
    if let Some(standard) = picked {
        view.look(standard);
        stay = false;
    }
    *open = stay;
}

/// A key pressed while a Customize row is waiting, or `None`.
pub fn captured(ui: &egui::Ui) -> Option<Chord> {
    let event = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                repeat: false,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        })
    })?;
    ui.input_mut(|input| input.consume_key(event.1, event.0));
    Some(Chord::from_press(event.0, event.1))
}

/// True if the key has a spelling the settings file can store.
pub fn can_store(chord: Chord) -> bool {
    !key_storage(chord.key).is_empty()
}

/// True if Backspace should clear the armed shortcut rather than become one.
pub fn is_clear(chord: Chord) -> bool {
    !chord.command && !chord.shift && !chord.alt && chord.key == Key::Backspace
}

/// Escape with no modifiers, consumed so a text field does not also see it.
pub fn take_escape(ui: &egui::Ui) -> bool {
    let escape = ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    modifiers,
                    repeat: false,
                    ..
                } if !modifiers.command && !modifiers.shift && !modifiers.alt && !modifiers.ctrl
            )
        })
    });
    if escape {
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    }
    escape
}

/// True if Escape should leave the row without changing it.
pub fn is_escape(chord: Chord) -> bool {
    !chord.command && !chord.shift && !chord.alt && chord.key == Key::Escape
}

fn key_label(key: Key) -> &'static str {
    match key {
        Key::Delete => "Delete",
        Key::Escape => "Esc",
        Key::Enter => "Enter",
        Key::Tab => "Tab",
        Key::Space => "Space",
        Key::Backspace => "Backspace",
        Key::F2 => "F2",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::Num0 => "0",
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        _ => "",
    }
}

fn key_storage(key: Key) -> &'static str {
    match key {
        Key::A => "a",
        Key::B => "b",
        Key::C => "c",
        Key::D => "d",
        Key::E => "e",
        Key::F => "f",
        Key::G => "g",
        Key::H => "h",
        Key::I => "i",
        Key::J => "j",
        Key::K => "k",
        Key::L => "l",
        Key::M => "m",
        Key::N => "n",
        Key::O => "o",
        Key::P => "p",
        Key::Q => "q",
        Key::R => "r",
        Key::S => "s",
        Key::T => "t",
        Key::U => "u",
        Key::V => "v",
        Key::W => "w",
        Key::X => "x",
        Key::Y => "y",
        Key::Z => "z",
        Key::Num0 => "num0",
        Key::Num1 => "num1",
        Key::Num2 => "num2",
        Key::Num3 => "num3",
        Key::Num4 => "num4",
        Key::Num5 => "num5",
        Key::Num6 => "num6",
        Key::Num7 => "num7",
        Key::Num8 => "num8",
        Key::Num9 => "num9",
        Key::F1 => "f1",
        Key::F2 => "f2",
        Key::F3 => "f3",
        Key::F4 => "f4",
        Key::F5 => "f5",
        Key::F6 => "f6",
        Key::F7 => "f7",
        Key::F8 => "f8",
        Key::F9 => "f9",
        Key::F10 => "f10",
        Key::F11 => "f11",
        Key::F12 => "f12",
        Key::Delete => "delete",
        Key::Escape => "escape",
        Key::Enter => "enter",
        Key::Tab => "tab",
        Key::Space => "space",
        Key::Backspace => "backspace",
        _ => "",
    }
}

fn parse_key(name: &str) -> Option<Key> {
    Some(match name {
        "a" => Key::A,
        "b" => Key::B,
        "c" => Key::C,
        "d" => Key::D,
        "e" => Key::E,
        "f" => Key::F,
        "g" => Key::G,
        "h" => Key::H,
        "i" => Key::I,
        "j" => Key::J,
        "k" => Key::K,
        "l" => Key::L,
        "m" => Key::M,
        "n" => Key::N,
        "o" => Key::O,
        "p" => Key::P,
        "q" => Key::Q,
        "r" => Key::R,
        "s" => Key::S,
        "t" => Key::T,
        "u" => Key::U,
        "v" => Key::V,
        "w" => Key::W,
        "x" => Key::X,
        "y" => Key::Y,
        "z" => Key::Z,
        "num0" | "0" => Key::Num0,
        "num1" | "1" => Key::Num1,
        "num2" | "2" => Key::Num2,
        "num3" | "3" => Key::Num3,
        "num4" | "4" => Key::Num4,
        "num5" | "5" => Key::Num5,
        "num6" | "6" => Key::Num6,
        "num7" | "7" => Key::Num7,
        "num8" | "8" => Key::Num8,
        "num9" | "9" => Key::Num9,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "delete" => Key::Delete,
        "escape" | "esc" => Key::Escape,
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        _ => return None,
    })
}

/// Hides or shows the named datums of the first part. A part with no body always shows them.
pub fn toggle_datums(app: &mut App, keys: &[&str]) {
    use crate::view3d::datums::{is_shown, set_hidden};
    let part = panels::parts(&app.model).first().cloned();
    let Some(part) = part else {
        return;
    };
    if panels::list(&part["bodies"]).is_empty() {
        return;
    }
    let shown = keys.iter().all(|key| is_shown(&part, key));
    let id = panels::text(&part["id"]);
    app.model.pending.push(set_hidden(id, keys, shown));
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::sketch::edit::Edit;
    use crate::sketch::tools::Tool;

    #[test]
    fn defaults_do_not_clash() {
        let bindings = Bindings::default();
        for command in commands() {
            for chord in command.key.into_iter().chain(command.alt) {
                assert!(
                    bindings.clash(command.id, &chord).is_none(),
                    "{} shares {}",
                    command.id,
                    chord.menu_text()
                );
            }
        }
    }

    #[test]
    fn a_chord_round_trips_through_the_file_text() {
        let chord = Chord::ctrl_shift(Key::P);
        let parsed = Chord::parse(&chord.storage()).expect("parses");
        assert_eq!(parsed, chord);
        let word = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        assert_eq!(chord.menu_text(), format!("{word}+Shift+P"));
    }

    #[test]
    fn drawing_ids_match_the_table() {
        for tool in Tool::ALL {
            assert!(find(sketch::drawing_id(tool)).is_some(), "{}", tool.label());
        }
        for tool in Edit::ALL {
            assert!(find(sketch::edit_id(tool)).is_some(), "{}", tool.label());
        }
    }
}
