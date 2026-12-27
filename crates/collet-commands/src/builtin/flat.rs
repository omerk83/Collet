//! `part.export_flat`: a sheet metal body laid flat and written to DXF.
//!
//! An effect, like the other exports: the session runs it, because it has the kernel.

use collet_core::DocId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::Command;

/// The name of the command.
pub const EXPORT_FLAT: &str = "part.export_flat";

pub(super) fn commands() -> Vec<Command> {
    vec![Command::effect::<ExportFlat, ExportedFlat>(
        EXPORT_FLAT,
        "Export flat pattern",
        "Unfolds a sheet metal body and writes the flat pattern to a DXF file in the \
         project's length unit: the outline and holes on layer `OUTLINE`, bend lines on \
         `BEND_UP` and `BEND_DOWN`. `face` is the flat face that stays where it is and is \
         seen from, as a selection such as a feature definition holds; left out, the largest \
         flat face of the sheet body. Give at most one bend rule: `k_factor`, `allowance`, \
         `deduction` or `table`; left out, the base flange's K-factor. Parameters and results are in \
         millimetres and degrees. Fails, with the reason, on a body that cannot unfold. \
         Replaces a file that is already there. Does not change the document.",
    )]
}

/// One line of a bend table.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BendTableRow {
    /// Material thickness, millimetres.
    pub thickness: f64,
    /// Inside radius, millimetres.
    pub radius: f64,
    /// Bend angle, degrees.
    pub angle: f64,
    /// Bend allowance, millimetres.
    pub allowance: f64,
}

/// Parameters of `part.export_flat`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportFlat {
    /// The DXF file to write. A relative path is relative to the project folder.
    pub path: String,
    /// The part. Left out: the project's only part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub part: Option<DocId>,
    /// The fixed face: a selection of one flat face. Left out: the largest flat face.
    #[serde(default)]
    pub face: Option<Value>,
    /// The neutral line lies this share of the thickness from the inside face, 0 to 1.
    #[serde(default)]
    pub k_factor: Option<f64>,
    /// Flat length of every bend, millimetres.
    #[serde(default)]
    pub allowance: Option<f64>,
    /// Bend deduction from the outside flange lengths, millimetres.
    #[serde(default)]
    pub deduction: Option<f64>,
    /// A bend table; a bend that is not in it is refused.
    #[serde(default)]
    pub table: Option<Vec<BendTableRow>>,
}

/// One bend of the flat pattern.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportedBend {
    /// Angle turned through, degrees.
    pub angle: f64,
    /// Folds towards the side the pattern is seen from.
    pub up: bool,
    /// Inside radius, millimetres.
    pub radius: f64,
    /// Flat length taken by the bend, millimetres.
    pub allowance: f64,
}

/// Result of `part.export_flat`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ExportedFlat {
    /// The file written, as an absolute path.
    pub path: String,
    /// The unit of the lengths in the file.
    pub units: String,
    /// Material thickness, millimetres.
    pub thickness: f64,
    /// Width of the blank, millimetres.
    pub width: f64,
    /// Height of the blank, millimetres.
    pub height: f64,
    /// The bends.
    pub bends: Vec<ExportedBend>,
    /// Size of the file in bytes.
    pub bytes: u64,
}
