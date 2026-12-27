//! Tables and balloons on a drawing (ADR-0064).
//!
//! Neither stores what it says. A parts list is read from the assembly of its view, a hole
//! table from the holes of its view, a bend table from the bends of its flat pattern view, a cut list from the structural members of its view's part, and a balloon's number from the parts list, so that all
//! three follow the model.

use collet_core::{BalloonId, SheetId, TableId, ViewId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ViewAnchor;
use crate::model::Object;

/// The kinds of table.
pub const TABLE_KINDS: [&str; 4] = ["bom", "hole", "bend", "cut_list"];

/// How a parts list shows sub-assemblies, as `assembly.bom`.
pub const LIST_TYPES: [&str; 3] = ["top_level", "parts_only", "indented"];

/// One table on a sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DrawingTable {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: TableId,
    /// The sheet it is on.
    #[schemars(with = "String")]
    pub sheet: SheetId,
    /// One of [`TABLE_KINDS`]. A kind from a newer version is kept.
    pub kind: String,
    /// The view it lists: of an assembly for a parts list, of the holes for a hole table, a
    /// flat pattern view for a bend table, of a part with structural members for a cut list.
    #[schemars(with = "String")]
    pub view: ViewId,
    /// Where its top left corner is, millimetres on the sheet.
    pub position: [f64; 2],
    /// A parts list's [`LIST_TYPES`]; empty is `top_level`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// What a hole table measures from: a corner or a centre of its view. `None` is the
    /// lower left corner of the view's outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ViewAnchor>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

// Numbers are checked to be finite before they get into a document.
impl Eq for DrawingTable {}

/// A numbered circle with a leader to a component of an assembly view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Balloon {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: BalloonId,
    /// The view it is on.
    #[schemars(with = "String")]
    pub view: ViewId,
    /// What its leader touches; its component chain says which item it numbers.
    pub anchor: ViewAnchor,
    /// Where its circle is, millimetres on the sheet from the view's position.
    pub position: [f64; 2],
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Eq for Balloon {}
