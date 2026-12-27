//! Dimensions on drawing views (ADR-0062).
//!
//! A dimension stores what it is attached to as names ([`ViewAnchor`]), where its text sits
//! and how it is written. Its value is never stored: it is read from the model.

use collet_core::{DimensionId, ViewId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ViewAnchor;
use crate::model::Object;

/// What a dimension measures, and the number of anchors each takes.
pub const DIMENSION_KINDS: [(&str, usize); 11] = [
    // The length of one straight line.
    ("length", 1),
    // Between two lines, points or centres: straight across, level or upright.
    ("distance", 2),
    ("horizontal", 2),
    ("vertical", 2),
    // Between two straight lines.
    ("angle", 2),
    // Of a circle, or of a cylinder seen from the side.
    ("diameter", 1),
    ("radius", 1),
    // A chamfer: the slanted line, then the line its angle is read from.
    ("chamfer", 2),
    // How far the second anchor is from the first, across or up.
    ("ordinate_x", 2),
    ("ordinate_y", 2),
    // The note of a hole, on one of its circles.
    ("hole_callout", 1),
];

/// The number of anchors a dimension of this kind takes; `None` for a kind this version does
/// not know.
pub fn anchor_count(kind: &str) -> Option<usize> {
    DIMENSION_KINDS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, n)| *n)
}

/// How a tolerance is given.
pub const TOLERANCE_KINDS: [&str; 7] = [
    "symmetric",
    "deviation",
    "limits",
    "fit",
    "basic",
    "min",
    "max",
];

/// What a fit tolerance writes after the size.
pub const FIT_SHOWS: [&str; 3] = ["class", "limits", "both"];

/// The tolerance of a dimension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tolerance {
    /// One of [`TOLERANCE_KINDS`].
    pub kind: String,
    /// How far above the size (`symmetric`, `deviation`, `limits`), millimetres or degrees.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub upper: f64,
    /// How far the lower limit is from the size, with its sign (`deviation`, `limits`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lower: f64,
    /// An ISO 286 class (`fit`), such as `H7`, `g6` or `H7/g6`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    /// One of [`FIT_SHOWS`] (`fit`); empty is `class`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub show: String,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

// Numbers are checked to be finite before they get into a document.
impl Eq for Tolerance {}

/// How the text of a dimension is written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DimensionText {
    /// Decimal places; `None` follows the units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<u8>,
    /// Written before the value, such as `4X `.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// Written after it, such as ` TYP`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    /// In parentheses: for reference only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference: bool,
    /// Its tolerance or fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<Tolerance>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// One dimension on a view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawingDimension {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: DimensionId,
    /// The view it is on.
    #[schemars(with = "String")]
    pub view: ViewId,
    /// What it measures: one of [`DIMENSION_KINDS`]. A kind from a newer version is kept.
    pub kind: String,
    /// What it is attached to.
    pub anchors: Vec<ViewAnchor>,
    /// Where its text is, millimetres on the sheet from the view's position, so that it moves
    /// with the view. `None` finds a clear place each time it is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
    /// The box round what was measured when `position` was given, from the view's position
    /// (low corner, high corner). The text keeps its place beside it when the model changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<[[f64; 2]; 2]>,
    /// How it is written.
    #[serde(default)]
    pub text: DimensionText,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Eq for DrawingDimension {}
