//! The drawing document (ADR-0061): sheets with a sheet format (border and title block) and
//! the views of a part or assembly on them.
//!
//! On disk:
//!
//! ```text
//! drawings/<name>/drawing.json       id, name, projection angle, order of sheets and views
//! drawings/<name>/sheets/<id>.json   one file per sheet, with its sheet format
//! drawings/<name>/views/<id>.json    one file per view
//! ```
//!
//! Lengths are millimetres on the sheet, from its lower-left corner, `x` right and `y` up.

use std::sync::Arc;

use collet_core::{ComponentId, ConfigId, DocId, FeatureId, SheetId, ViewId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::{Object, Property};

pub mod annotation;
pub mod dimension;
pub mod formats;
pub mod picture;
pub mod shape;
pub mod table;

pub use shape::{Break, BrokenOut, Outline};

/// The projection angles of a drawing; third is the default (ASME).
pub const PROJECTIONS: [&str; 2] = ["third_angle", "first_angle"];

/// The named orientations of a view.
pub const ORIENTATIONS: [&str; 7] = [
    "front",
    "back",
    "top",
    "bottom",
    "left",
    "right",
    "isometric",
];

/// Where a projected view sits from the view it comes from.
pub const DIRECTIONS: [&str; 8] = [
    "left",
    "right",
    "up",
    "down",
    "up_left",
    "up_right",
    "down_left",
    "down_right",
];

fn third_angle() -> String {
    PROJECTIONS[0].to_owned()
}

/// The general tolerances a title block states, for sizes that give none of their own: how
/// far a size may be off, by the decimals it is written with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tolerances {
    /// Millimetre drawings: for sizes written `X`, `X.X` and `X.XX`, in millimetres.
    pub mm: [f64; 3],
    /// Inch drawings: for sizes written `.X`, `.XX` and `.XXX`, in inches.
    pub inch: [f64; 3],
    /// For angles, in degrees.
    pub angle: f64,
}

// Numbers are checked to be finite before they get into a document.
impl Eq for Tolerances {}

impl Default for Tolerances {
    fn default() -> Self {
        Self {
            mm: [0.5, 0.2, 0.1],
            inch: [0.1, 0.01, 0.005],
            angle: 1.0,
        }
    }
}

impl Tolerances {
    /// Refuses a tolerance of nothing or less, and numbers no drawing uses.
    pub fn check(&self) -> Result<(), String> {
        let all = self.mm.iter().chain(&self.inch).chain([&self.angle]);
        for &v in all {
            if !(v > 0.0 && v <= 1000.0) {
                return Err(format!(
                    "`{v}` is not a tolerance; give a number above 0, at most 1000"
                ));
            }
        }
        Ok(())
    }
}

/// A drawing scale: `[1, 2]` is 1:2, half size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Scale(pub u32, pub u32);

impl Scale {
    /// Full size.
    pub const FULL: Scale = Scale(1, 1);

    /// Refuses a zero and numbers no drawing uses.
    pub fn check(self) -> Result<(), String> {
        let fine = |n| (1..=100_000).contains(&n);
        if fine(self.0) && fine(self.1) {
            Ok(())
        } else {
            Err(format!(
                "`{self}` is not a scale; give two numbers from 1 to 100000"
            ))
        }
    }
}

impl std::fmt::Display for Scale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.0, self.1)
    }
}

/// What a drawing or a view shows: a part or assembly, in this project or another file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewSource {
    /// The file, relative to the folder of the drawing, with `/`; `None` for a document of
    /// the drawing's own project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Which document of that file.
    #[schemars(with = "String")]
    pub document: DocId,
    /// The configuration shown; `None` is Default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub configuration: Option<ConfigId>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// A straight line of a sheet format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SheetLine {
    /// One end.
    pub from: [f64; 2],
    /// The other end.
    pub to: [f64; 2],
    /// Drawn thick, as the border is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub thick: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// A text of a sheet format. `text` may hold `$` references (see `collet-drawing`), such as
/// `$PRPSHEET:"Description"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SheetText {
    /// The name a title block field is edited by; empty for a fixed label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub field: String,
    /// The baseline point.
    pub at: [f64; 2],
    /// Capital height.
    pub height: f64,
    /// Centred on `at`; otherwise it starts there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub centred: bool,
    /// The width it must fit in; longer text is drawn narrower. Zero is no limit.
    #[serde(default)]
    pub width: f64,
    /// What it says.
    pub text: String,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// The border and title block of a sheet. A sheet holds its own copy, so that a drawing does
/// not change when the built-in formats do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SheetFormat {
    /// A built-in name such as `asme-b`, or the person's own.
    pub name: String,
    /// Border and title block lines.
    #[serde(default)]
    pub lines: Vec<SheetLine>,
    /// Labels and fields.
    #[serde(default)]
    pub texts: Vec<SheetText>,
    /// Pictures such as a logo, drawn under the lines and texts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<picture::SheetPicture>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// One sheet of paper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sheet {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: SheetId,
    /// The tab's label.
    pub name: String,
    /// The paper: a name in [`formats::PAPERS`], or `custom`.
    pub paper: String,
    /// Width in millimetres.
    pub width: f64,
    /// Height in millimetres.
    pub height: f64,
    /// The scale of views that have none of their own.
    pub scale: Scale,
    /// Border and title block.
    pub sheet_format: SheetFormat,
    /// The view whose model fills the title block; `None` is the sheet's first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub properties_view: Option<ViewId>,
    /// `third_angle` or `first_angle`; `None` follows the drawing's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Sheet {
    /// The box `[left, bottom, right, top]` around the title block and notes: every line of
    /// the sheet format but the border. `None` for a format with a border only.
    #[must_use]
    pub fn title_area(&self) -> Option<[f64; 4]> {
        let mut area: Option<[f64; 4]> = None;
        for line in &self.sheet_format.lines {
            let long = (line.to[0] - line.from[0]).abs() > 0.8 * self.width
                || (line.to[1] - line.from[1]).abs() > 0.8 * self.height;
            if long {
                continue;
            }
            for p in [line.from, line.to] {
                let a = area.get_or_insert([p[0], p[1], p[0], p[1]]);
                *a = [
                    a[0].min(p[0]),
                    a[1].min(p[1]),
                    a[2].max(p[0]),
                    a[3].max(p[1]),
                ];
            }
        }
        area
    }
}

// Numbers are checked to be finite before they get into a document.
impl Eq for Sheet {}

/// A name of something of a model that a view or dimension holds on to (ADR-0058).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewAnchor {
    /// The chain of component ids down to the part; empty when the view shows a part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    pub component: Vec<ComponentId>,
    /// The body.
    pub body: AnchorBody,
    /// The text form of a `collet_drawing::Anchor`, such as `edge (…)`.
    pub anchor: String,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// A body, by the feature that added it and which of its bodies it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AnchorBody {
    /// The feature.
    #[schemars(with = "String")]
    pub feature: FeatureId,
    /// Which of its bodies.
    pub slot: u32,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// How a view is derived.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ViewProjection {
    /// Looking at the model from a named side.
    Named {
        /// One of [`ORIENTATIONS`].
        orientation: String,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
    /// Folded out of another view.
    Projected {
        /// The view it comes from.
        #[schemars(with = "String")]
        from: ViewId,
        /// One of [`DIRECTIONS`].
        direction: String,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
    /// Looking square at an edge of another view.
    Auxiliary {
        /// The view it comes from.
        #[schemars(with = "String")]
        from: ViewId,
        /// The edge it folds about.
        edge: Box<ViewAnchor>,
        /// Looking from the other side.
        #[serde(default)]
        flip: bool,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
    /// Another view cut along a line and seen square to it.
    Section {
        /// The view the cutting line is drawn on.
        #[schemars(with = "String")]
        from: ViewId,
        /// The cutting line, in that view's coordinates (see [`shape`]): two points for a
        /// full section, three for a half or an aligned one.
        line: Vec<[f64; 2]>,
        /// Looking from the other side.
        #[serde(default)]
        flip: bool,
        /// The letter it is labelled with, such as `A` for `SECTION A-A`.
        label: String,
        /// Components the cut leaves whole, such as shafts, each the chain of component ids
        /// to it. Standard fasteners are left whole without being listed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(with = "Vec<Vec<String>>")]
        uncut: Vec<Vec<ComponentId>>,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
    /// A sheet metal part laid flat (a flat pattern view).
    FlatPattern {
        /// Seen from the other side, so that bends up are bends down.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        flip: bool,
        /// Each bend line says which way, how far and at what radius.
        #[serde(default = "yes")]
        notes: bool,
        /// The K-factor to unfold by; left out, the part's own (its base flange's).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        k_factor: Option<f64>,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
    /// A circle of another view, drawn larger.
    Detail {
        /// The view it is taken from.
        #[schemars(with = "String")]
        from: ViewId,
        /// The centre of the circle, in that view's coordinates (see [`shape`]).
        centre: [f64; 2],
        /// The radius of the circle, millimetres of the model.
        radius: f64,
        /// The letter it is labelled with.
        label: String,
        /// Keys this version does not know.
        #[serde(flatten)]
        extra: Object,
    },
}

// Numbers are checked to be finite before they get into a document.
impl Eq for ViewProjection {}

/// How a view is derived, or what a newer version wrote, kept as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ViewKind {
    /// A kind this version draws.
    Known(ViewProjection),
    /// A kind it does not.
    Other(Object),
}

impl Eq for ViewKind {}

fn removed() -> String {
    "removed".to_owned()
}

fn visible() -> String {
    "visible".to_owned()
}

fn yes() -> bool {
    true
}

/// Which lines a view draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewDisplay {
    /// Hidden edges: `removed` or `shown`.
    #[serde(default = "removed")]
    pub hidden: String,
    /// Tangent edges: `visible`, `phantom` or `removed`.
    #[serde(default = "visible")]
    pub tangent: String,
    /// Centre marks on circles.
    #[serde(default = "yes")]
    pub centre_marks: bool,
    /// Centre lines on cylinders and cones.
    #[serde(default = "yes")]
    pub centre_lines: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Default for ViewDisplay {
    fn default() -> Self {
        Self {
            hidden: removed(),
            tangent: visible(),
            centre_marks: true,
            centre_lines: true,
            extra: Object::new(),
        }
    }
}

/// One view of a model on a sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct View {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: ViewId,
    /// The label in the tree, such as `Drawing View1`.
    pub name: String,
    /// The sheet it is on.
    #[schemars(with = "String")]
    pub sheet: SheetId,
    /// What it shows.
    pub source: ViewSource,
    /// Where the centre of its outline sits on the sheet.
    pub position: [f64; 2],
    /// Its own scale; `None` follows the sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale>,
    /// How it is derived.
    pub view: ViewKind,
    /// Which lines it draws.
    #[serde(default)]
    pub display: ViewDisplay,
    /// Only what is inside this is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Outline>,
    /// Spans left out to shorten a long part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breaks: Vec<Break>,
    /// Pockets cut into it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broken_out: Vec<BrokenOut>,
    /// An assembly drawn with its components moved apart, as its exploded view has them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exploded: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Eq for View {}

/// A drawing document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    /// Stable identity.
    pub id: DocId,
    /// The label in the project tree.
    pub name: String,
    /// The drawing's folder inside the project, such as `drawings/bracket`.
    pub path: String,
    /// One of [`PROJECTIONS`].
    pub projection: String,
    /// The part or assembly the drawing is of, until a sheet has a view of its own.
    pub model: Option<ViewSource>,
    /// The drawing's own custom properties (`$PRP:"name"`), such as who drew it.
    pub properties: Vec<Property>,
    /// The general tolerances; `None` is the built-in ones.
    pub tolerances: Option<Tolerances>,
    /// The sheets, in tab order.
    pub sheets: Vec<Arc<Sheet>>,
    /// The views, in tree order.
    pub views: Vec<Arc<View>>,
    /// The dimensions on the views, in the order they were added.
    pub dimensions: Vec<Arc<dimension::DrawingDimension>>,
    /// The tables on the sheets, in the order they were added.
    pub tables: Vec<Arc<table::DrawingTable>>,
    /// The balloons on the views, in the order they were added.
    pub balloons: Vec<Arc<table::Balloon>>,
    /// The notes, symbols and revision tables, in the order they were added.
    pub annotations: Vec<Arc<annotation::DrawingAnnotation>>,
    /// Keys of `drawing.json` this version does not know.
    pub extra: Object,
    /// Keys of this drawing's entry in `project.json` this version does not know.
    pub manifest_extra: Object,
}

impl Drawing {
    /// A drawing with no sheets and a fresh id.
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: DocId::mint(),
            name: name.into(),
            path: path.into(),
            projection: third_angle(),
            model: None,
            properties: Vec::new(),
            tolerances: None,
            sheets: Vec::new(),
            views: Vec::new(),
            dimensions: Vec::new(),
            tables: Vec::new(),
            balloons: Vec::new(),
            annotations: Vec::new(),
            extra: Object::new(),
            manifest_extra: Object::new(),
        }
    }

    /// The sheet with this id.
    pub fn sheet(&self, id: &SheetId) -> Option<&Arc<Sheet>> {
        self.sheets.iter().find(|s| &s.id == id)
    }

    /// The projection angle of `sheet`: its own, else the drawing's.
    pub fn projection_on(&self, sheet: &SheetId) -> &str {
        self.sheet(sheet)
            .and_then(|s| s.projection.as_deref())
            .unwrap_or(&self.projection)
    }

    /// The view with this id.
    pub fn view(&self, id: &ViewId) -> Option<&Arc<View>> {
        self.views.iter().find(|v| &v.id == id)
    }

    /// The views on `sheet`, in tree order.
    pub fn views_on<'a>(&'a self, sheet: &'a SheetId) -> impl Iterator<Item = &'a Arc<View>> {
        self.views.iter().filter(move |v| &v.sheet == sheet)
    }

    /// Drops the dimensions, tables and balloons whose view or sheet is gone.
    pub fn prune(&mut self) {
        let views = &self.views;
        let has = |id: &ViewId| views.iter().any(|v| &v.id == id);
        self.dimensions.retain(|x| has(&x.view));
        self.balloons.retain(|x| has(&x.view));
        let sheets = &self.sheets;
        self.tables
            .retain(|t| has(&t.view) && sheets.iter().any(|s| s.id == t.sheet));
        self.annotations
            .retain(|a| sheets.iter().any(|s| s.id == a.sheet) && a.view.as_ref().is_none_or(&has));
    }

    /// The model that fills the title block of `sheet`: that of its chosen view, else of its
    /// first view, else the drawing's.
    pub fn sheet_model(&self, sheet: &Sheet) -> Option<&ViewSource> {
        sheet
            .properties_view
            .as_ref()
            .and_then(|id| self.view(id))
            .filter(|v| v.sheet == sheet.id)
            .or_else(|| self.views.iter().find(|v| v.sheet == sheet.id))
            .map(|v| &v.source)
            .or(self.model.as_ref())
    }
}
