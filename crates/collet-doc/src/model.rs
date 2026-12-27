//! The document model as plain data.
//!
//! Every type here is a value: cloning is cheap (parts and features sit behind `Arc`) and
//! nothing is mutated in place once it is shared. Fields this version does not know are kept in
//! `extra` and written back, so an older build never drops what a newer one saved.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::{ConfigId, DocId, FeatureId, ParamId, ReqId, Unit};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::assembly::Assembly;
use crate::configuration::Configuration;
use crate::drawing::Drawing;

/// A JSON object with its keys in file order.
pub type Object = Map<String, Value>;

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// The units a project shows and accepts by default. Storage is always millimetres and radians.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Units {
    /// Unit of a plain number in a length field (`mm`, `cm`, `m`, `um`, `in`, `ft`).
    #[serde(with = "unit_symbol")]
    #[schemars(with = "String")]
    pub length: Unit,
    /// Unit of a plain number in an angle field (`deg`, `rad`).
    #[serde(with = "unit_symbol")]
    #[schemars(with = "String")]
    pub angle: Unit,
}

impl Default for Units {
    fn default() -> Self {
        Self {
            length: Unit::Mm,
            angle: Unit::Deg,
        }
    }
}

mod unit_symbol {
    use collet_core::Unit;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(unit: &Unit, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(unit.symbol())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Unit, D::Error> {
        let symbol = String::deserialize(d)?;
        Unit::from_symbol(&symbol)
            .ok_or_else(|| D::Error::custom(format!("unknown unit `{symbol}`")))
    }
}

/// A named expression: `width = 40 mm`, `pcd = flange_d - 15 mm`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Parameter {
    /// Stable identity; the name can change freely.
    #[schemars(with = "String")]
    pub id: ParamId,
    /// The name expressions use.
    pub name: String,
    /// The expression text exactly as entered. It is parsed when evaluated, so a file with a
    /// broken expression still loads and the error shows on the parameter.
    pub expr: String,
    /// A free-text note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Parameter {
    /// A new parameter with a fresh id.
    pub fn new(name: impl Into<String>, expr: impl Into<String>) -> Self {
        Self {
            id: ParamId::mint(),
            name: name.into(),
            expr: expr.into(),
            note: None,
            extra: Object::new(),
        }
    }
}

/// What a feature is: `builtin/extrude`, or `script/<package>/<name>@<version>`.
///
/// Any non-empty text is accepted, because a file may name a type this build does not have (a
/// script that is not installed). Such a feature is kept as it is and shown as unresolved.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct FeatureType(pub String);

impl FeatureType {
    /// The type of a built-in feature: `builtin/<name>`.
    pub fn builtin(name: &str) -> Self {
        Self(format!("builtin/{name}"))
    }

    /// The text form.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The short word used in the feature's file name: the last path segment without its
    /// version, reduced to `a-z`, `0-9` and `-`. `builtin/extrude` gives `extrude`.
    pub fn kind(&self) -> String {
        let last = self.0.rsplit('/').next().unwrap_or_default();
        let name = last.split('@').next().unwrap_or_default();
        let kind: String = name
            .chars()
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
            .take(32)
            .collect();
        if kind.is_empty() {
            "feature".to_owned()
        } else {
            kind
        }
    }
}

/// One step of a part's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Feature {
    /// Stable identity. Random; says nothing about order.
    #[schemars(with = "String")]
    pub id: FeatureId,
    /// What the feature is.
    #[serde(rename = "type")]
    pub feature_type: FeatureType,
    /// The label in the feature tree.
    pub name: String,
    /// A suppressed feature is skipped by the rebuild.
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppressed: bool,
    /// A free-text note (JSON has no comments).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The feature's inputs, validated by its type's schema: literals, expressions, selections.
    pub definition: Object,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Feature {
    /// A new feature with a fresh id.
    pub fn new(feature_type: FeatureType, name: impl Into<String>, definition: Object) -> Self {
        Self {
            id: FeatureId::mint(),
            feature_type,
            name: name.into(),
            suppressed: false,
            note: None,
            definition,
            extra: Object::new(),
        }
    }

    /// The feature's file name inside its part's `features` folder.
    pub fn file_name(&self) -> String {
        format!("{}.{}.json", self.id, self.feature_type.kind())
    }
}

/// How a body looks and is called in the Solid Bodies folder (ADR-0016). Everything is
/// optional: a body without an entry has the name of the feature that made it, the default
/// colour and is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BodyLook {
    /// A name given by a person; `None` means the name of the feature that made the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The colour as `#rrggbb`; `None` means the default colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// What this body is made of; `None` means the part's material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    /// A hidden body is not drawn and cannot be picked in the view. It still exists.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl BodyLook {
    /// True if the entry says nothing and can be left out of the file.
    pub fn is_default(&self) -> bool {
        self.name.is_none()
            && self.color.is_none()
            && self.material.is_none()
            && !self.hidden
            && self.extra.is_empty()
    }
}

/// How a datum (a plane or the origin) is drawn in the view (ADR-0023). Every datum is shown
/// while the part has no body. After that a plane is hidden unless `shown`, and the origin is
/// shown unless `hidden`, as in SolidWorks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DatumLook {
    /// A plane: true if it is drawn although the part has bodies.
    #[serde(default, skip_serializing_if = "is_false")]
    pub shown: bool,
    /// The origin: true if it is not drawn once the part has bodies.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl DatumLook {
    /// True if the entry says nothing and can be left out of the file.
    pub fn is_default(&self) -> bool {
        !self.shown && !self.hidden && self.extra.is_empty()
    }
}

/// The datums whose look [`Part::datums`] keeps: the three planes (named as a sketch names
/// them) and the origin.
pub const DATUMS: [&str; 4] = ["XZ", "XY", "YZ", "origin"];

/// The key of the origin in [`DATUMS`].
pub const ORIGIN: &str = "origin";

impl DatumLook {
    /// Sets whether the datum `key` is drawn once the part has bodies.
    pub fn set_hidden(&mut self, key: &str, hidden: bool) {
        if key == ORIGIN {
            self.hidden = hidden;
            self.shown = false;
        } else {
            self.shown = !hidden;
            self.hidden = false;
        }
    }

    /// True if the datum `key` with this look is drawn once the part has bodies; `None` is a
    /// datum without an entry.
    pub fn draws(look: Option<&DatumLook>, key: &str) -> bool {
        if key == ORIGIN {
            !look.is_some_and(|l| l.hidden)
        } else {
            look.is_some_and(|l| l.shown)
        }
    }
}

/// Whether a sketch is drawn in the 3D view, when a person (or the agent) has said so
/// (ADR-0024). A sketch without an entry follows the SolidWorks rule: shown until a feature
/// uses it, hidden after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SketchLook {
    /// True to hide the sketch, false to show it. Both are written: `false` is a choice.
    pub hidden: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// The kinds of [`Requirement`] (ADR-0031).
pub const REQUIREMENT_KINDS: [&str; 13] = [
    "mass_below",
    "volume_below",
    "volume_above",
    "body_count",
    // Print numbers (ADR-0043): overhang area, thinnest wall, size on the bed, and what
    // the last slicing estimate said.
    "overhang_below",
    "wall_above",
    "footprint_below",
    "height_below",
    "print_time_below",
    "filament_below",
    // Sheet metal (task 27-d), measured on the flat pattern.
    "bend_radius_above",
    "flange_above",
    "relief_above",
];

/// A named check of a part against its rebuilt model (ADR-0031): the part's mass or volume
/// against a limit, or how many bodies it has. It is data; the check runs at every rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Requirement {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: ReqId,
    /// What a person calls it ("Fits the printer", "Light enough").
    pub name: String,
    /// One of [`REQUIREMENT_KINDS`].
    pub kind: String,
    /// The limit: grams for `mass_below` and `filament_below`, cubic millimetres for the
    /// volumes, a count for `body_count`, mm² for `overhang_below`, mm for `wall_above`,
    /// `footprint_below` and `height_below`, minutes for `print_time_below`, mm for
    /// `bend_radius_above`, `flange_above` and `relief_above`.
    pub limit: f64,
    /// Density in g/cm³ for `mass_below`; the part's materials when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

// The limit and density are finite (the commands refuse anything else), so equality is
// reflexive.
impl Eq for Requirement {}

/// What a part or body is made of (ADR-0040). The numbers are stored with the part, so a
/// later change of the built-in library never changes the mass of a saved part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Material {
    /// What a person calls it, such as `Aluminium 6061-T6`.
    pub name: String,
    /// Density in g/cm3; finite and more than zero.
    pub density: f64,
    /// The colour a body of this material is drawn in unless an appearance says otherwise,
    /// as `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Where the density comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

// The density is finite (the commands refuse anything else), so equality is reflexive.
impl Eq for Material {}

/// The density in g/cm3 of a body that has no material: PLA, the usual printing filament.
pub const DEFAULT_DENSITY: f64 = 1.24;

/// The kinds of [`Property`].
pub const PROPERTY_KINDS: [&str; 4] = ["text", "number", "yes_no", "date"];

/// A custom property of a part (ADR-0041): a named value such as a part number or a finish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Property {
    /// Stable identity.
    pub id: String,
    /// The property's name, unique in its part.
    pub name: String,
    /// The value as entered. A value starting with `=` is an expression over the part's
    /// parameters.
    pub value: String,
    /// One of [`PROPERTY_KINDS`]; text if absent.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// The key of a body in [`Part::bodies`]: the feature that added it and which of its bodies
/// it is (`f_7kq2m9xa/0`). It is the body's identity in a rebuild, never a kernel index.
pub fn body_key(feature: &FeatureId, slot: u32) -> String {
    format!("{feature}/{slot}")
}

/// A part's freeze bar (ADR-0046). The features down to `through` cannot be edited and are
/// built with the parameter values they had when the bar was set, so a later change of a
/// parameter leaves them as they were.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Freeze {
    /// The last frozen feature.
    #[schemars(with = "String")]
    pub through: FeatureId,
    /// The project's parameters when the bar was set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub project: Vec<Parameter>,
    /// The part's own parameters when the bar was set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part: Vec<Parameter>,
}

/// A part: parameters and an ordered list of features.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Stable identity.
    pub id: DocId,
    /// The label in the project tree.
    pub name: String,
    /// The part's folder inside the project, such as `parts/bracket`.
    pub path: String,
    /// Parameters visible to this part's features, in table order.
    pub parameters: Vec<Parameter>,
    /// The features in rebuild order.
    pub features: Vec<Arc<Feature>>,
    /// The freeze bar, if one is set.
    pub freeze: Option<Freeze>,
    /// Features that have a file but no place in the order (for example after a merge made
    /// with plain git). They are not rebuilt, are shown for the user to place or delete, and
    /// are never dropped silently. Sorted by id.
    pub detached: Vec<Arc<Feature>>,
    /// How bodies look and are called, by [`body_key`]. Only bodies that differ from the
    /// default have an entry.
    pub bodies: BTreeMap<String, BodyLook>,
    /// How the planes and the origin are drawn, by [`DATUMS`]. Only datums that differ from
    /// the default have an entry.
    pub datums: BTreeMap<String, DatumLook>,
    /// Whether a sketch is shown in the 3D view, by the sketch feature's id. Only sketches a
    /// person has shown or hidden have an entry (ADR-0024).
    pub sketches: BTreeMap<String, SketchLook>,
    /// The part's requirements, in the order they were added (ADR-0031).
    pub requirements: Vec<Requirement>,
    /// What the part is made of; a body can say otherwise ([`BodyLook::material`]).
    pub material: Option<Material>,
    /// The colour of the whole part as `#rrggbb`. A body, feature or face colour wins.
    pub color: Option<String>,
    /// The colour of the faces a feature made, by feature id. A face colour wins.
    pub feature_colors: BTreeMap<String, String>,
    /// The colour of single faces, by the face's persistent name.
    pub face_colors: BTreeMap<String, String>,
    /// Custom properties, in the order they were added.
    pub properties: Vec<Property>,
    /// Variants of the part (ADR-0039), in the order they were added. The part itself is the
    /// Default configuration and has no entry.
    pub configurations: Vec<Configuration>,
    /// The STEP files that `builtin/import` features read, by content hash (64 lowercase hex
    /// digits of SHA-256). On disk each is `<path>/imports/<hash>.step`, so the project stays
    /// self-contained. STEP is text; the text is kept exactly as it was imported.
    pub imports: BTreeMap<String, Arc<str>>,
    /// Keys of `part.json` this version does not know.
    pub extra: Object,
    /// Keys of this part's entry in `project.json` this version does not know.
    pub manifest_extra: Object,
}

/// Whether `hash` is spelled as a key of [`Part::imports`].
pub fn is_import_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Part {
    /// An empty part with a fresh id.
    pub fn new(name: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: DocId::mint(),
            name: name.into(),
            path: path.into(),
            parameters: Vec::new(),
            features: Vec::new(),
            detached: Vec::new(),
            bodies: BTreeMap::new(),
            datums: BTreeMap::new(),
            requirements: Vec::new(),
            material: None,
            color: None,
            feature_colors: BTreeMap::new(),
            freeze: None,
            face_colors: BTreeMap::new(),
            properties: Vec::new(),
            configurations: Vec::new(),
            sketches: BTreeMap::new(),
            imports: BTreeMap::new(),
            extra: Object::new(),
            manifest_extra: Object::new(),
        }
    }

    /// What the body `key` ([`body_key`]) is made of: its own material, else the part's.
    pub fn material_of(&self, key: &str) -> Option<&Material> {
        self.bodies
            .get(key)
            .and_then(|b| b.material.as_ref())
            .or(self.material.as_ref())
    }

    /// The density in g/cm3 of the body `key`.
    pub fn density_of(&self, key: &str) -> f64 {
        self.material_of(key).map_or(DEFAULT_DENSITY, |m| m.density)
    }

    /// The configuration with this id.
    pub fn configuration(&self, id: &ConfigId) -> Option<&Configuration> {
        self.configurations.iter().find(|c| &c.id == id)
    }

    /// The feature with this id, if it is in the order.
    pub fn feature(&self, id: &FeatureId) -> Option<&Arc<Feature>> {
        self.features.iter().find(|f| &f.id == id)
    }

    /// The position of a feature in the order.
    pub fn position(&self, id: &FeatureId) -> Option<usize> {
        self.features.iter().position(|f| &f.id == id)
    }
}

/// A document entry of the manifest; also how a document of a kind this version does not open
/// is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DocEntry {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: DocId,
    /// `part`, `assembly`, `drawing`, or a kind this version does not know.
    pub kind: String,
    /// The document's folder inside the project.
    pub path: String,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

/// One document of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Document {
    /// A part.
    Part(Arc<Part>),
    /// An assembly.
    Assembly(Arc<Assembly>),
    /// A drawing.
    Drawing(Arc<Drawing>),
    /// A document of a kind this version does not open.
    Other(DocEntry),
}

impl Document {
    /// The document's id.
    pub fn id(&self) -> &DocId {
        match self {
            Document::Part(part) => &part.id,
            Document::Assembly(assembly) => &assembly.id,
            Document::Drawing(drawing) => &drawing.id,
            Document::Other(entry) => &entry.id,
        }
    }

    /// The document's folder inside the project.
    pub fn path(&self) -> &str {
        match self {
            Document::Part(part) => &part.path,
            Document::Assembly(assembly) => &assembly.path,
            Document::Drawing(drawing) => &drawing.path,
            Document::Other(entry) => &entry.path,
        }
    }

    /// The label in the project tree; a document of an unknown kind has none.
    pub fn name(&self) -> Option<&str> {
        match self {
            Document::Part(part) => Some(&part.name),
            Document::Assembly(assembly) => Some(&assembly.name),
            Document::Drawing(drawing) => Some(&drawing.name),
            Document::Other(_) => None,
        }
    }
}

/// A whole project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// The project's name.
    pub name: String,
    /// Default units.
    pub units: Units,
    /// Parameters visible to every part.
    pub parameters: Vec<Parameter>,
    /// The documents, in the order of the project tree.
    pub documents: Vec<Document>,
    /// Keys of `project.json` this version does not know.
    pub extra: Object,
}

impl Project {
    /// An empty project.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            units: Units::default(),
            parameters: Vec::new(),
            documents: Vec::new(),
            extra: Object::new(),
        }
    }

    /// The parts, in tree order.
    pub fn parts(&self) -> impl Iterator<Item = &Arc<Part>> {
        self.documents.iter().filter_map(|d| match d {
            Document::Part(part) => Some(part),
            Document::Assembly(_) | Document::Drawing(_) | Document::Other(_) => None,
        })
    }

    /// The part with this id.
    pub fn part(&self, id: &DocId) -> Option<&Arc<Part>> {
        self.parts().find(|p| &p.id == id)
    }

    /// The assemblies, in tree order.
    pub fn assemblies(&self) -> impl Iterator<Item = &Arc<Assembly>> {
        self.documents.iter().filter_map(|d| match d {
            Document::Assembly(assembly) => Some(assembly),
            Document::Part(_) | Document::Drawing(_) | Document::Other(_) => None,
        })
    }

    /// The drawings, in tree order.
    pub fn drawings(&self) -> impl Iterator<Item = &Arc<Drawing>> {
        self.documents.iter().filter_map(|d| match d {
            Document::Drawing(drawing) => Some(drawing),
            Document::Part(_) | Document::Assembly(_) | Document::Other(_) => None,
        })
    }

    /// The drawing with this id.
    pub fn drawing(&self, id: &DocId) -> Option<&Arc<Drawing>> {
        self.drawings().find(|d| &d.id == id)
    }

    /// The assembly with this id.
    pub fn assembly(&self, id: &DocId) -> Option<&Arc<Assembly>> {
        self.assemblies().find(|a| &a.id == id)
    }
}
