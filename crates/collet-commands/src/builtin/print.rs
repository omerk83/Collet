//! Print checks: the commands that tell whether a part can be 3D printed, and what the print
//! costs in time and filament. Like exports they are effects: they change nothing in the
//! document, and the application session runs them because it has the kernel.

use collet_core::DocId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::registry::Command;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<CheckParams, CheckResult>(
            "print.check",
            "Check for 3D printing",
            "Measures the visible bodies of a part for 3D printing: overhangs that need \
             support, the thinnest wall, and whether the part fits the printer. `up` is the \
             model direction that points away from the bed (default `z`). `overhang_angle` is \
             measured from vertical in degrees (default 45; a flat ceiling is 90). `min_wall` \
             is the thinnest wall that prints, in mm (default 0.8). `bed` is the printer's \
             build volume [x, y, z] in mm (default [220, 220, 250]). Measured on the display \
             mesh, at sample points: a thin spot smaller than the sample spacing can be \
             missed. Does not change the document.",
        ),
        Command::effect::<MassParams, MassResult>(
            "print.mass_estimate",
            "Estimate printed mass",
            "A quick printed mass of a part without a slicer: solid walls (`perimeters` lines \
             of `line_width` mm, default 2 of 0.45), solid tops and bottoms (`solid_layers` \
             layers of `layer_height` mm, default 4 of 0.2) and infill inside at `infill` \
             percent (default 15). The infill pattern hardly changes the mass at a given \
             percentage. `up` as in `print.check`. `density` in g/cm3 counts for every body; \
             left out, each body has its material's, else PLA's 1.24. No supports, brim or \
             purge. Measured on the display mesh. Does not change the document.",
        ),
        Command::effect::<EstimateParams, EstimateResult>(
            "print.slice_estimate",
            "Estimate print time",
            "Slices the visible bodies of a part with the OrcaSlicer installed on this \
             computer, without its window, and returns print time and filament. `machine`, \
             `process` and `filament` are paths to OrcaSlicer preset files (JSON), as saved by \
             OrcaSlicer or shipped with it; what a preset inherits is read from the installed \
             OrcaSlicer. Left out: a generic 250 mm printer, 0.2 mm layers, generic PLA. `up` as in `print.check`. The \
             slicer is stopped after `time_limit` seconds (default 300, at most 1800). Does \
             not change the document.",
        ),
    ]
}

/// The model direction that points away from the print bed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Up {
    /// +X.
    #[serde(rename = "x")]
    X,
    /// -X.
    #[serde(rename = "-x")]
    MinusX,
    /// +Y.
    #[serde(rename = "y")]
    Y,
    /// -Y.
    #[serde(rename = "-y")]
    MinusY,
    /// +Z: as modelled.
    #[default]
    #[serde(rename = "z")]
    Z,
    /// -Z: upside down.
    #[serde(rename = "-z")]
    MinusZ,
}

/// Parameters of `print.check`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    /// The part to check. Left out: the project's only part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub part: Option<DocId>,
    /// The direction away from the bed. Left out: `z`.
    #[serde(default)]
    pub up: Option<Up>,
    /// Steepest overhang that prints without support, degrees from vertical. Left out: 45.
    #[serde(default)]
    pub overhang_angle: Option<f64>,
    /// Thinnest wall that prints, mm. Left out: 0.8.
    #[serde(default)]
    pub min_wall: Option<f64>,
    /// The printer's build volume in mm. Left out: [220, 220, 250].
    #[serde(default)]
    pub bed: Option<[f64; 3]>,
}

/// A face that needs support.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OverhangFace {
    /// The body it is on.
    pub body: String,
    /// The face's name; empty if it has none.
    pub face: String,
    /// The area of it that needs support, mm².
    pub area: f64,
    /// Its steepest overhang, degrees from vertical.
    pub angle: f64,
}

/// The overhangs of a part.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Overhang {
    /// The angle used, degrees from vertical.
    pub limit: f64,
    /// Area that needs support, mm².
    pub area: f64,
    /// The faces, largest area first (at most 20).
    pub faces: Vec<OverhangFace>,
}

/// The walls of a part.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Walls {
    /// The limit used, mm.
    pub limit: f64,
    /// The thinnest wall found, mm; null if no two faces oppose each other.
    pub thinnest: Option<f64>,
    /// Where it is, on the surface, in model coordinates.
    pub at: Option<[f64; 3]>,
    /// The face it was measured from; empty if it has no name.
    pub face: String,
    /// Surface area whose wall is thinner than the limit, mm².
    pub thin_area: f64,
}

/// Whether the part fits the printer.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BedFit {
    /// The build volume used, mm.
    pub bed: [f64; 3],
    /// The size of the part as it lies on the bed, mm.
    pub size: [f64; 3],
    /// It fits as modelled.
    pub fits: bool,
    /// It fits after a quarter turn about the vertical.
    pub fits_turned: bool,
}

/// Result of `print.check`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CheckResult {
    /// Overhangs.
    pub overhang: Overhang,
    /// Wall thickness.
    pub walls: Walls,
    /// Bed fit.
    pub bed: BedFit,
}

/// Parameters of `print.mass_estimate`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MassParams {
    /// The part to estimate. Left out: the project's only part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub part: Option<DocId>,
    /// The direction away from the bed. Left out: `z`.
    #[serde(default)]
    pub up: Option<Up>,
    /// Wall lines. Left out: 2.
    #[serde(default)]
    pub perimeters: Option<u32>,
    /// Width of one wall line, mm. Left out: 0.45.
    #[serde(default)]
    pub line_width: Option<f64>,
    /// Solid layers at each top and bottom. Left out: 4.
    #[serde(default)]
    pub solid_layers: Option<u32>,
    /// Layer height, mm. Left out: 0.2.
    #[serde(default)]
    pub layer_height: Option<f64>,
    /// Infill, percent. Left out: 15.
    #[serde(default)]
    pub infill: Option<f64>,
    /// Filament density, g/cm³, for every body.
    #[serde(default)]
    pub density: Option<f64>,
}

/// Result of `print.mass_estimate`.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct MassResult {
    /// Printed mass, grams.
    pub mass_g: f64,
    /// Mass if printed solid, grams.
    pub solid_mass_g: f64,
    /// Volume of material, mm³.
    pub material_volume: f64,
    /// Volume of the walls, tops and bottoms, mm³.
    pub shell_volume: f64,
    /// Volume of the bodies, mm³.
    pub volume: f64,
}

/// Parameters of `print.slice_estimate`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EstimateParams {
    /// The part to slice. Left out: the project's only part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub part: Option<DocId>,
    /// The direction away from the bed. Left out: `z`.
    #[serde(default)]
    pub up: Option<Up>,
    /// Printer settings file.
    #[serde(default)]
    pub machine: Option<String>,
    /// Process settings file.
    #[serde(default)]
    pub process: Option<String>,
    /// Filament settings file.
    #[serde(default)]
    pub filament: Option<String>,
    /// Seconds before the slicer is stopped. Left out: 300.
    #[serde(default)]
    pub time_limit: Option<u64>,
}

/// Result of `print.slice_estimate`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EstimateResult {
    /// Print time, seconds.
    pub time_s: Option<f64>,
    /// Filament, grams.
    pub filament_g: Option<f64>,
    /// Filament, metres.
    pub filament_m: Option<f64>,
    /// Plates sliced.
    pub plates: usize,
}
