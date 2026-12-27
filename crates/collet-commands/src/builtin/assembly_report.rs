//! Checks and reports on an assembly: interference and clearance, mass properties and the bill
//! of materials. Like the print checks they are effects: they change nothing in the document,
//! and the application session runs them because it reads the part files and has the kernel.

use std::collections::BTreeMap;

use collet_core::{ComponentId, DocId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::registry::Command;

/// The id of the interference and clearance check.
pub const INTERFERENCE: &str = "assembly.interference";
/// The id of the mass properties command.
pub const MASS: &str = "assembly.mass_properties";
/// The id of the bill of materials command.
pub const BOM: &str = "assembly.bom";
/// The id of the mate status command.
pub const MATE_STATUS: &str = "assembly.mate_status";

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<InterferenceParams, InterferenceResult>(
            INTERFERENCE,
            "Interference detection",
            "Finds components of an assembly that overlap, from their exact shapes: each pair \
             with the shared volume and where it is. With `clearance`, also each pair closer \
             than that many millimetres. With `coincidence`, also pairs that only touch. \
             `components` limits the check: several are compared among themselves, one with \
             all others. Suppressed and missing components are left out. Does not change the \
             document.",
        ),
        Command::effect::<MassParams, MassResult>(
            MASS,
            "Assembly mass properties",
            "Volume, area, mass, centre of mass and tensor of inertia of an assembly, from \
             each part's material (PLA's 1.24 g/cm3 if it has none). Components count where \
             they stand. Hidden components are left out unless `include_hidden`; suppressed \
             ones always are. Does not change the document.",
        ),
        Command::effect::<BomParams, BomResult>(
            BOM,
            "Bill of materials",
            "Lists what an assembly is made of, with quantities, part numbers (the custom \
             property `Part Number`, else the part's name), descriptions, materials and \
             masses. `type` is `top_level` (default: sub-assemblies as one line), `parts_only` \
             (parts wherever they are) or `indented` (sub-assemblies with their contents). \
             With `path`, also writes the table as a CSV file. Suppressed components are left \
             out. Does not change the document.",
        ),
        Command::effect::<MateStatusParams, MateStatusResult>(
            MATE_STATUS,
            "Mate status",
            "Says whether the mates of an assembly hold: each mate satisfied, redundant, \
             conflicting (with which), unsupported, dangling (its face is gone) or suspended; \
             the degrees of freedom left; and for each component whether it is fixed, fully \
             defined, under defined or over defined. `ok` is true if no mate conflicts, \
             dangles or is unsupported. Does not change the document.",
        ),
    ]
}

/// Parameters of `assembly.mate_status`.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateStatusParams {
    /// The assembly. Left out: the project's only assembly.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub assembly: Option<DocId>,
}

/// What one mate does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MateState {
    /// The mate's id.
    pub id: String,
    /// Its name, such as `Concentric1`.
    pub name: String,
    /// Its kind.
    pub kind: String,
    /// `satisfied`, `redundant`, `conflicting`, `unsupported`, `dangling` or `suspended`.
    pub status: String,
    /// For a conflicting mate, the names of the mates it cannot hold with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<String>,
    /// For an unsupported or dangling mate, why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How free one component is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComponentState {
    /// The component's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// `fixed`, `fully_defined`, `under_defined`, `over_defined`, `suppressed` or `missing`.
    pub state: String,
}

/// Result of `assembly.mate_status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MateStatusResult {
    /// True if no mate conflicts, dangles or is unsupported.
    pub ok: bool,
    /// The degrees of freedom left.
    pub degrees_of_freedom: usize,
    /// Every mate, in order.
    pub mates: Vec<MateState>,
    /// Every component of the assembly, in order.
    pub components: Vec<ComponentState>,
    /// Components that are not where the mates put them, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub out_of_place: Vec<String>,
}

/// Parameters of `assembly.interference`.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InterferenceParams {
    /// The assembly. Left out: the project's only assembly.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub assembly: Option<DocId>,
    /// Check only these components.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub components: Vec<ComponentId>,
    /// Also report pairs closer than this, mm.
    #[serde(default)]
    pub clearance: Option<f64>,
    /// Also report pairs that only touch.
    #[serde(default)]
    pub coincidence: bool,
}

/// One copy of a part in a result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Copy {
    /// The chain of component ids from the assembly down.
    #[schemars(with = "Vec<String>")]
    pub component: Vec<ComponentId>,
    /// The components' names, joined with `/`.
    pub name: String,
}

/// Two copies that share volume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Overlap {
    /// The first.
    pub a: Copy,
    /// The second.
    pub b: Copy,
    /// The shared volume, mm3.
    pub volume: f64,
    /// Its centre.
    pub centre: [f64; 3],
    /// The corners of a box around the shared material.
    pub min: [f64; 3],
    /// See `min`.
    pub max: [f64; 3],
}

/// Two copies that are close but do not share volume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Near {
    /// The first.
    pub a: Copy,
    /// The second.
    pub b: Copy,
    /// The least distance, mm; 0 where they touch.
    pub distance: f64,
    /// The closest point on the first.
    pub point_a: [f64; 3],
    /// The closest point on the second.
    pub point_b: [f64; 3],
}

/// Result of `assembly.interference`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InterferenceResult {
    /// The part copies compared.
    pub checked: usize,
    /// Pairs that overlap.
    pub interferences: Vec<Overlap>,
    /// Pairs that touch without overlapping (with `coincidence`).
    pub coincidences: Vec<Near>,
    /// Pairs closer than `clearance`.
    pub clearances: Vec<Near>,
    /// What could not be checked, and why.
    pub skipped: Vec<String>,
}

/// Parameters of `assembly.mass_properties`.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MassParams {
    /// The assembly. Left out: the project's only assembly.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub assembly: Option<DocId>,
    /// Count hidden components too.
    #[serde(default)]
    pub include_hidden: bool,
}

/// Result of `assembly.mass_properties`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MassResult {
    /// mm3.
    pub volume: f64,
    /// Surface area, mm2.
    pub area: f64,
    /// g.
    pub mass: f64,
    /// Mass over volume, g/cm3.
    pub density: f64,
    /// Centre of mass, mm.
    pub centre_of_mass: [f64; 3],
    /// Tensor of inertia at the centre of mass, g mm2, as `inertia_terms`.
    pub inertia_at_centre: [f64; 6],
    /// Tensor of inertia at the assembly's origin, g mm2.
    pub inertia_at_origin: [f64; 6],
    /// `xx, yy, zz, xy, xz, yz`.
    pub inertia_terms: Vec<String>,
    /// What the parts are made of.
    pub materials: Vec<String>,
    /// The part copies counted.
    pub parts: usize,
    /// What is not counted, and why.
    pub skipped: Vec<String>,
}

/// How a bill of materials lists sub-assemblies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BomType {
    /// The assembly's own components; a sub-assembly is one line.
    #[default]
    TopLevel,
    /// Every part, wherever it is; no sub-assembly lines.
    PartsOnly,
    /// Sub-assemblies with their contents below them.
    Indented,
}

/// Parameters of `assembly.bom`.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BomParams {
    /// The assembly. Left out: the project's only assembly.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub assembly: Option<DocId>,
    /// How sub-assemblies are listed.
    #[serde(default, rename = "type")]
    pub kind: BomType,
    /// Also write a CSV file here (relative to the project folder).
    #[serde(default)]
    pub path: Option<String>,
}

/// One line of a bill of materials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BomRow {
    /// `1`, `2`, or `1.2` inside sub-assembly 1.
    pub item: String,
    /// How deep in an indented list, from 0.
    pub level: usize,
    /// The part number.
    pub part_number: String,
    /// The part's or sub-assembly's name.
    pub name: String,
    /// The custom property `Description`, if any.
    pub description: String,
    /// The configuration, empty for Default.
    pub configuration: String,
    /// The material, empty if none or several.
    pub material: String,
    /// How many. In an indented list, per one parent.
    pub quantity: usize,
    /// Mass of one, g; absent if it cannot be measured.
    pub unit_mass: Option<f64>,
    /// `quantity` times `unit_mass`.
    pub total_mass: Option<f64>,
    /// True for a sub-assembly.
    pub assembly: bool,
    /// The custom properties, by name, as shown.
    pub properties: BTreeMap<String, String>,
}

/// Result of `assembly.bom`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BomResult {
    /// The lines, in the order of the assembly tree.
    pub rows: Vec<BomRow>,
    /// What is not listed, and why.
    pub skipped: Vec<String>,
    /// The CSV file written, if `path` was given.
    pub csv: Option<String>,
}
