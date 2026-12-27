//! Standard parts and smart fasteners (task 19-2). Both commands write part files and read
//! built parts, so the application session runs them: it turns them into `component.insert`
//! and `mate.add`, which are what the document records.

use collet_core::{ComponentId, DocId, MateId};
use collet_doc::{Element, Pose};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::registry::Command;

/// Puts one standard part into an assembly.
pub const INSERT_STANDARD: &str = "component.insert_standard";
/// Fills holes with screws, washers and nuts.
pub const FASTEN: &str = "component.fasten";

/// Parameters of [`INSERT_STANDARD`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertStandard {
    /// The assembly.
    #[schemars(with = "String")]
    pub assembly: DocId,
    /// Which part: `iso4762`, `iso4017`, `iso10642`, `iso4032`, `iso7089`, `iso2338` or
    /// `ball-bearing`.
    pub part: String,
    /// The size, such as `M6` (screws, nuts, washers), `6` (pins) or `6204` (bearings).
    #[serde(default)]
    pub size: Option<String>,
    /// The length of a screw or pin, such as `20 mm`.
    #[serde(default)]
    pub length: Option<String>,
    /// Where to put it.
    #[serde(default)]
    pub pose: Option<Pose>,
    /// Fixed; left out, only the first component of the assembly is.
    #[serde(default)]
    pub fixed: Option<bool>,
}

/// Parameters of [`FASTEN`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fasten {
    /// The assembly.
    #[schemars(with = "String")]
    pub assembly: DocId,
    /// One hole: the component chain with the `face` (its cylinder) or `edge` (the circle
    /// where the screw goes in) of a mate element.
    pub hole: Element,
    /// The screw: `iso4762` (default), `iso4017` or `iso10642` (countersunk).
    #[serde(default)]
    pub screw: Option<String>,
    /// The size; chosen from the hole's diameter if left out.
    #[serde(default)]
    pub size: Option<String>,
    /// The screw length, such as `20 mm` (the default).
    #[serde(default)]
    pub length: Option<String>,
    /// A plain washer under the head (and under the nut).
    #[serde(default)]
    pub washer: bool,
    /// A hex nut at the far end of the stack of holes.
    #[serde(default)]
    pub nut: bool,
    /// Also fill every other hole of the same size whose entry is in the same plane
    /// (default true).
    #[serde(default)]
    pub all: Option<bool>,
    /// Start from the other end of the hole.
    #[serde(default)]
    pub flip: bool,
}

/// What [`FASTEN`] added.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct Fastened {
    /// The size used.
    pub size: String,
    /// How many holes were filled.
    pub holes: usize,
    /// The new components.
    #[schemars(with = "Vec<String>")]
    pub components: Vec<ComponentId>,
    /// The new mates.
    #[schemars(with = "Vec<String>")]
    pub mates: Vec<MateId>,
}

/// What [`INSERT_STANDARD`] added.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct InsertedStandard {
    /// The new component's id.
    #[schemars(with = "String")]
    pub id: ComponentId,
    /// Its name.
    pub name: String,
}

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<InsertStandard, InsertedStandard>(
            INSERT_STANDARD,
            "Insert standard part",
            "Adds an ISO metric screw, nut, washer, pin or ball bearing to an assembly. Its part \
             file is written to `standard-parts/` beside the assembly (once per size) and linked \
             like any part. Screws and nuts seat at z = 0; screws point to -Z.",
        ),
        Command::effect::<Fasten, Fastened>(
            FASTEN,
            "Smart fasteners",
            "Puts a screw (with washer and nut if asked) into a hole and into every other hole \
             like it on the same component, mated concentric and coincident, as one undo step.",
        ),
    ]
}
