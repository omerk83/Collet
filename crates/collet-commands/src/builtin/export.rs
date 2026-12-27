//! Files out of the document: the commands that write a part's geometry to a file.
//!
//! These are effects: they change nothing in the document, so they have no undo step. The
//! registry holds what a caller needs to know (name, parameters, result); the application
//! session runs them because it has the kernel and the file system.

use collet_core::{DocId, SheetId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::registry::Command;

pub(super) fn commands() -> Vec<Command> {
    vec![
        send_command(),
        drawing_command(),
        Command::effect::<ExportParams, ExportResult>(
            "part.export",
            "Export part",
            "Writes the visible bodies of a part to a mesh file for printing or other programs. \
         `format` is `stl` (binary), `stl-ascii` or `3mf` (one object per body, named after \
         the body, in the order of the Solid Bodies folder); leave it out to take it from the \
         file's extension. Hidden bodies are left out. `tolerance` is the largest distance \
         between the mesh and the true surface in millimetres (default 0.05; smaller is finer \
         and slower). Replaces a file that is already there. Does not change the document.",
        ),
    ]
}

fn drawing_command() -> Command {
    Command::effect::<DrawingExportParams, DrawingExportResult>(
        "drawing.export",
        "Export drawing",
        "Writes a drawing to PDF or DXF, full size in millimetres. `format` is `pdf` (every \
         sheet a page) or `dxf` (a file for each sheet; with several, the sheet's name is added \
         to the file's); leave it out to take it from the file's extension. `sheet` writes one \
         sheet only. Replaces a file that is already there. Does not change the document.",
    )
}

/// The file formats `drawing.export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DrawingFormat {
    /// PDF, one page per sheet.
    Pdf,
    /// DXF (R2000), one file per sheet.
    Dxf,
}

/// Parameters of `drawing.export`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingExportParams {
    /// The file to write. A relative path is relative to the project folder.
    pub path: String,
    /// `pdf` or `dxf`. Left out: from the extension of `path`.
    #[serde(default)]
    pub format: Option<DrawingFormat>,
    /// The drawing. Left out: the project's only drawing.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub drawing: Option<DocId>,
    /// One sheet. Left out: all of them.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub sheet: Option<SheetId>,
}

/// Result of `drawing.export`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DrawingExportResult {
    /// The files written, as absolute paths.
    pub files: Vec<String>,
    /// What could not be shown, such as a component that was not found.
    pub warnings: Vec<String>,
}

fn send_command() -> Command {
    Command::effect::<SendParams, SendResult>(
        "print.send_to_slicer",
        "Send to slicer",
        "Writes the visible bodies of a part to a fixed place next to the project, \
         `.collet/slicer/<part name>.step` (`format` `step`, the default: exact geometry) or \
         `.3mf` (`format` `3mf`: one object per body, named after the body, in the order of the \
         Solid Bodies folder), replacing the file of an earlier send. The window then opens it \
         in OrcaSlicer. A body that is not a valid solid is named in the error and nothing is \
         written. `tolerance` (3mf only) as in `part.export`. Does not \
         change the document.",
    )
}

/// The file formats `part.export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum MeshFormat {
    /// Binary STL: one solid, no names.
    #[serde(rename = "stl")]
    Stl,
    /// ASCII STL.
    #[serde(rename = "stl-ascii")]
    StlAscii,
    /// 3MF: one named object per body.
    #[serde(rename = "3mf")]
    ThreeMf,
    /// Binary glTF, with colours and materials, for renderers such as Blender.
    #[serde(rename = "glb")]
    Glb,
}

impl MeshFormat {
    /// The format a file name asks for, by its extension (`.stl`, `.3mf`, `.glb`).
    pub fn from_path(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".3mf") {
            Some(Self::ThreeMf)
        } else if lower.ends_with(".glb") {
            Some(Self::Glb)
        } else if lower.ends_with(".stl") {
            Some(Self::Stl)
        } else {
            None
        }
    }
}

/// Parameters of `part.export`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportParams {
    /// The file to write. A relative path is relative to the project folder.
    pub path: String,
    /// `stl`, `stl-ascii`, `3mf` or `glb`. Left out: from the extension of `path`.
    #[serde(default)]
    pub format: Option<MeshFormat>,
    /// The part to export. Left out: the project's only part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub part: Option<DocId>,
    /// Largest distance between mesh and surface, millimetres. Left out: 0.05.
    #[serde(default)]
    pub tolerance: Option<f64>,
}

/// One body that went into the file.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportedBody {
    /// The name the body has in the file (3MF, glTF).
    pub name: String,
    /// Triangles written for it.
    pub triangles: usize,
}

/// Result of `part.export`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportResult {
    /// The file written, as an absolute path.
    pub path: String,
    /// The format written.
    pub format: MeshFormat,
    /// The bodies in the file, in order.
    pub bodies: Vec<ExportedBody>,
    /// Size of the file in bytes.
    pub bytes: u64,
    /// The tolerance used, millimetres.
    pub tolerance: f64,
}

/// The file `print.send_to_slicer` writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum SlicerFile {
    /// STEP: the exact geometry; the slicer meshes it itself (ADR-0012 amendment).
    #[default]
    #[serde(rename = "step")]
    Step,
    /// 3MF: a mesh, one named object per body.
    #[serde(rename = "3mf")]
    ThreeMf,
}

impl SlicerFile {
    /// The extension of the file, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            SlicerFile::Step => "step",
            SlicerFile::ThreeMf => "3mf",
        }
    }
}

/// Parameters of `print.send_to_slicer`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SendParams {
    /// The part to send. Left out: the project's only part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub part: Option<DocId>,
    /// `step` or `3mf`. Left out: `step`.
    #[serde(default)]
    pub format: Option<SlicerFile>,
    /// Largest distance between mesh and surface, millimetres, for `3mf`. Left out: 0.05.
    #[serde(default)]
    pub tolerance: Option<f64>,
}

/// Result of `print.send_to_slicer`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SendResult {
    /// The file written, as an absolute path.
    pub path: String,
    /// The format of the file.
    pub format: SlicerFile,
    /// True if the file was already there: this is a re-send.
    pub replaced: bool,
    /// The bodies in the file, in order.
    pub bodies: Vec<ExportedBody>,
    /// Size of the file in bytes.
    pub bytes: u64,
}
