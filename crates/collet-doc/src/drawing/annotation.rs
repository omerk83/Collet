//! Notes, datums, geometric tolerance frames, surface finish and weld symbols, and the
//! revision table of a drawing (ADR-0065).
//!
//! An annotation stores what it says and, if it points at something, that as names
//! ([`ViewAnchor`]). It follows the model; what it says does not come from it.

use collet_core::{AnnotationId, SheetId, ViewId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ViewAnchor;
use crate::model::Object;

/// The kinds of annotation.
pub const ANNOTATION_KINDS: [&str; 6] = ["note", "datum", "frame", "finish", "weld", "revisions"];

/// The characteristics of a geometric tolerance (ASME Y14.5-2018).
pub const GTOL_SYMBOLS: [&str; 12] = [
    "straightness",
    "flatness",
    "circularity",
    "cylindricity",
    "profile_line",
    "profile_surface",
    "angularity",
    "perpendicularity",
    "parallelism",
    "position",
    "circular_runout",
    "total_runout",
];

/// What a surface finish asks of how material is taken off.
pub const FINISH_REMOVAL: [&str; 3] = ["any", "machined", "none"];

/// The kinds of weld.
pub const WELD_KINDS: [&str; 5] = ["fillet", "v", "bevel", "square", "plug"];

/// Which side of the joint a weld is on.
pub const WELD_SIDES: [&str; 3] = ["arrow", "other", "both"];

/// One row of a feature control frame.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    /// One of [`GTOL_SYMBOLS`].
    pub symbol: String,
    /// The tolerance as it is written, such as `0.05`.
    pub tolerance: String,
    /// The zone is round: `⌀` before the tolerance.
    #[serde(default, skip_serializing_if = "is_false")]
    pub diameter: bool,
    /// `M` (maximum material) or `L` (least), or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub modifier: String,
    /// Datum references in order, each a letter, with `(M)` or `(L)` if it has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datums: Vec<String>,
}

/// What a surface finish symbol says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finish {
    /// One of [`FINISH_REMOVAL`]; empty is `any`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub removal: String,
    /// The roughness as written, such as `Ra 1.6`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub roughness: String,
}

/// What a weld symbol says (AWS A2.4). Text after the tail is the annotation's `text`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Weld {
    /// One of [`WELD_KINDS`].
    pub kind: String,
    /// One of [`WELD_SIDES`]; empty is `arrow`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub side: String,
    /// Written left of the symbol, such as the leg of a fillet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub size: String,
    /// Written right of the symbol.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub length: String,
    /// All round the joint.
    #[serde(default, skip_serializing_if = "is_false")]
    pub all_around: bool,
    /// Made on site.
    #[serde(default, skip_serializing_if = "is_false")]
    pub field: bool,
}

/// One row of the revision table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    /// The revision letter.
    pub rev: String,
    /// What changed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// When.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub date: String,
    /// Who approved it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved: String,
}

fn is_false(v: &bool) -> bool {
    !v
}

/// One annotation of a sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawingAnnotation {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: AnnotationId,
    /// The sheet it is on.
    #[schemars(with = "String")]
    pub sheet: SheetId,
    /// The view it belongs to and moves with, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub view: Option<ViewId>,
    /// One of [`ANNOTATION_KINDS`]. A kind from a newer version is kept.
    pub kind: String,
    /// What its leader points at, in its view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<ViewAnchor>,
    /// Where it is, millimetres: from the view's position if it has a view, else on the
    /// sheet. `None` finds a clear place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
    /// The lines of a note, the letter of a datum, or the tail of a weld symbol.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<String>,
    /// The rows of a feature control frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<Frame>,
    /// A surface finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<Finish>,
    /// A weld.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weld: Option<Weld>,
    /// The rows of the revision table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<Revision>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

// Positions are checked to be finite before they get into a document.
impl Eq for DrawingAnnotation {}
