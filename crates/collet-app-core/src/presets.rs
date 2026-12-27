//! What a person's new drawings start from: paper, projection, general tolerances and a
//! saved sheet format. Kept in their configuration folder (`drawing.json`), not in any
//! project; the sheet formats they save are in its `sheet-formats` folder.
//!
//! A drawing takes a copy of all of it when it is made, so changing a preset never changes a
//! drawing.

use std::path::{Path, PathBuf};

use collet_commands::builtin::drawing::{DEFAULT_PAPER, SET};
use collet_commands::{Actor, BusError};
use collet_core::DocId;
use collet_doc::drawing::formats;
use collet_doc::{PROJECTIONS, SheetFormat, Tolerances};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::session::Session;

/// The extension of a saved sheet format.
pub const FORMAT_EXTENSION: &str = "colletfmt";

/// What new drawings start from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawingPresets {
    /// A paper size, such as `asme-a`.
    pub paper: String,
    /// The paper is taller than it is wide.
    pub portrait: bool,
    /// `third_angle` or `first_angle`.
    pub projection: String,
    /// The general tolerances.
    pub tolerances: Tolerances,
    /// The name of a saved sheet format; empty for the built-in one of the paper. A saved
    /// format brings its own paper.
    pub sheet_format: String,
}

impl Default for DrawingPresets {
    fn default() -> Self {
        Self {
            paper: DEFAULT_PAPER.to_owned(),
            portrait: false,
            projection: PROJECTIONS[0].to_owned(),
            tolerances: Tolerances::default(),
            sheet_format: String::new(),
        }
    }
}

/// A sheet format as it is saved: the border and title block, and the paper they fit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatFile {
    /// The version of this file's layout.
    pub collet_sheet_format: u32,
    /// The paper it was drawn on.
    pub paper: String,
    /// The paper is taller than it is wide.
    #[serde(default)]
    pub portrait: bool,
    /// The border and title block.
    pub sheet_format: SheetFormat,
}

/// The unit systems a person picks from, as SolidWorks names them: the length unit and the
/// name shown. Angles are in degrees in all of them.
pub const UNIT_SYSTEMS: [(&str, &str); 4] = [
    ("mm", "MMGS (millimetre)"),
    ("in", "IPS (inch)"),
    ("cm", "CGS (centimetre)"),
    ("m", "MKS (metre)"),
];

fn units_file(folder: &Path) -> PathBuf {
    folder.join("units.json")
}

/// The length unit new documents start with, from `folder`; millimetres if none is kept.
pub fn new_units(folder: &Path) -> String {
    std::fs::read(units_file(folder))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<String>(&bytes).ok())
        .filter(|u| UNIT_SYSTEMS.iter().any(|(symbol, _)| symbol == u))
        .unwrap_or_else(|| "mm".to_owned())
}

/// Keeps the length unit new documents start with in `folder`.
pub fn save_new_units(folder: &Path, length: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let text = serde_json::to_string(length)?;
    std::fs::write(units_file(folder), text + "\n")
}

fn presets_file(folder: &Path) -> PathBuf {
    folder.join("drawing.json")
}

/// The folder the saved sheet formats are in.
pub fn format_folder(folder: &Path) -> PathBuf {
    folder.join("sheet-formats")
}

impl DrawingPresets {
    /// The presets kept in `folder`; the defaults if there are none, or they cannot be read
    /// or hold something a drawing would refuse.
    pub fn load(folder: &Path) -> Self {
        let mut read: Self = std::fs::read(presets_file(folder))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let default = Self::default();
        if formats::paper_named(&read.paper).is_none() {
            read.paper = default.paper;
        }
        if !PROJECTIONS.contains(&read.projection.as_str()) {
            read.projection = default.projection;
        }
        if read.tolerances.check().is_err() {
            read.tolerances = default.tolerances;
        }
        read
    }

    /// Keeps these presets in `folder`.
    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(presets_file(folder), text + "\n")
    }

    /// The `template` of `drawing.create` these presets stand for. The saved sheet format,
    /// if it is still there, brings its own paper.
    fn template(&self, folder: &Path) -> Map<String, Value> {
        let saved = (!self.sheet_format.is_empty())
            .then(|| load_format(folder, &self.sheet_format).ok())
            .flatten();
        let (paper, portrait) = saved
            .as_ref()
            .map_or((&self.paper, self.portrait), |f| (&f.paper, f.portrait));
        let way = if portrait { "portrait" } else { "landscape" };
        let mut out = Map::new();
        out.insert("paper".to_owned(), json!(paper));
        out.insert("orientation".to_owned(), json!(way));
        out.insert("projection".to_owned(), json!(self.projection));
        out.insert("tolerances".to_owned(), json!(self.tolerances));
        if let Some(saved) = saved {
            out.insert("sheet_format".to_owned(), json!(saved.sheet_format));
        }
        out
    }
}

/// Fills in the parameters of `drawing.create` from the presets in `folder`. What the caller
/// gave wins; a caller that gave a whole `template` gets nothing added.
pub(crate) fn fill_create(folder: &Path, params: &mut Value) {
    let Some(params) = params.as_object_mut() else {
        return;
    };
    if params.contains_key("template") {
        return;
    }
    let mut template = DrawingPresets::load(folder).template(folder);
    let other = |key: &str| {
        params
            .get(key)
            .is_some_and(|v| !v.is_null() && Some(v) != template.get(key))
    };
    // A saved format fits the paper it was drawn on only.
    if other("paper") || other("orientation") {
        template.remove("sheet_format");
    }
    params.insert("template".to_owned(), Value::Object(template));
}

impl Session {
    /// Gives the first sheet of a new, empty drawing what the presets in `folder` say.
    pub fn apply_presets(&mut self, drawing: &DocId, folder: &Path) -> Result<(), BusError> {
        let template = DrawingPresets::load(folder).template(folder);
        let Some(sheet) = self
            .working_snapshot()
            .project
            .drawing(drawing)
            .and_then(|d| d.sheets.first())
            .map(|s| s.id.clone())
        else {
            return Ok(());
        };
        let set = json!({"drawing": drawing, "projection": template["projection"],
                         "tolerances": template["tolerances"]});
        self.run(Actor::User, SET, set)?;
        let mut format = json!({"drawing": drawing, "sheet": sheet, "paper": template["paper"],
                                "orientation": template["orientation"]});
        if let Some(saved) = template.get("sheet_format") {
            format["sheet_format"] = saved.clone();
        }
        self.run(Actor::User, "sheet.set_format", format)?;
        Ok(())
    }
}

/// The names of the saved sheet formats, sorted.
pub fn saved_formats(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(format_folder(folder))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension()?.to_str()? == FORMAT_EXTENSION)
                .then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .collect();
    names.sort();
    names
}

/// Whether `name` can be a format's name, and its file's on every platform.
pub fn good_format_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("give the format a name".to_owned());
    }
    let fine = !name.is_empty()
        && name.chars().count() <= 60
        && name == name.trim()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if !fine {
        return Err("use letters, digits, spaces, - _ . in the name".to_owned());
    }
    // A paper's name marks a built-in format, which is redrawn when the paper changes.
    if formats::paper_named(name).is_some() {
        return Err(format!(
            "`{name}` is a built-in format; choose another name"
        ));
    }
    Ok(())
}

/// Saves `file` as the format `name`, replacing one of that name.
pub fn save_format(folder: &Path, name: &str, file: &FormatFile) -> Result<(), String> {
    good_format_name(name)?;
    let mut file = file.clone();
    file.sheet_format.name = name.to_owned();
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    let to = format_folder(folder);
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    std::fs::write(to.join(format!("{name}.{FORMAT_EXTENSION}")), text + "\n")
        .map_err(|e| e.to_string())
}

/// Reads the saved format `name`.
pub fn load_format(folder: &Path, name: &str) -> Result<FormatFile, String> {
    good_format_name(name)?;
    read_format(&format_folder(folder).join(format!("{name}.{FORMAT_EXTENSION}")))
}

/// Reads a sheet format file, from anywhere.
pub fn read_format(path: &Path) -> Result<FormatFile, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: FormatFile = serde_json::from_slice(&bytes)
        .map_err(|e| format!("{} is not a sheet format: {e}", path.display()))?;
    if file.collet_sheet_format != 1 {
        return Err(format!(
            "{} was saved by a newer version of Collet",
            path.display()
        ));
    }
    if formats::paper_named(&file.paper).is_none() {
        return Err(format!("`{}` is not a paper size", file.paper));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_formats_come_back_and_fill_a_new_drawing() {
        let dir = std::env::temp_dir().join(format!("collet-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.as_path();
        assert_eq!(DrawingPresets::load(folder), DrawingPresets::default());
        let mut format = formats::built_in("iso-a3", 420.0, 297.0);
        format.texts.clear();
        let file = FormatFile {
            collet_sheet_format: 1,
            paper: "iso-a3".to_owned(),
            portrait: false,
            sheet_format: format,
        };
        assert!(save_format(folder, "asme-a", &file).is_err());
        assert!(save_format(folder, "a/b", &file).is_err());
        save_format(folder, "Shop A3", &file).expect("works");
        assert_eq!(saved_formats(folder), ["Shop A3"]);

        let mut presets = DrawingPresets {
            sheet_format: "Shop A3".to_owned(),
            ..DrawingPresets::default()
        };
        presets.tolerances.mm = [0.3, 0.1, 0.05];
        presets.save(folder).expect("works");
        assert_eq!(DrawingPresets::load(folder), presets);

        let mut params = json!({"name": "a"});
        fill_create(folder, &mut params);
        assert_eq!(params["template"]["paper"], "iso-a3");
        assert_eq!(params["template"]["sheet_format"]["name"], "Shop A3");
        assert_eq!(params["template"]["tolerances"]["mm"][0], 0.3);
        // Another paper asked for: the saved format does not fit it.
        let mut params = json!({"name": "a", "paper": "asme-b"});
        fill_create(folder, &mut params);
        assert!(params["template"].get("sheet_format").is_none());
        // A whole template is left alone.
        let mut params = json!({"name": "a", "template": {}});
        fill_create(folder, &mut params);
        assert_eq!(params["template"], json!({}));
        // A new drawing file, which starts with a plain sheet, takes them too.
        let file = folder.join("new.colletdrw");
        let mut session = Session::create(&file, "New").expect("works");
        let drawing = session.drawing_document().expect("works");
        session.apply_presets(&drawing, folder).expect("works");
        let made = session
            .working_snapshot()
            .project
            .drawing(&drawing)
            .cloned();
        let made = made.expect("works");
        assert_eq!(made.tolerances, Some(presets.tolerances));
        assert_eq!(made.sheets[0].paper, "iso-a3");
        assert_eq!(made.sheets[0].sheet_format.name, "Shop A3");
        drop(session);
        let _ = std::fs::remove_dir_all(folder);
    }
}
