//! Feature types.

use collet_core::DocId;
use std::collections::BTreeMap;
use std::sync::Arc;

use collet_doc::{EntityKind, Feature, FeatureType, Object};

use crate::api::{FeatureError, ModelingApi};

/// One input of a feature type, as a person fills it in: the declaration from which the
/// property panel is made (ADR-0015). `key` is the key in the feature's definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// The key in the definition.
    pub key: String,
    /// The words in front of the field.
    pub label: String,
    /// A sentence of help.
    pub help: String,
    /// False if the definition may leave it out.
    pub required: bool,
    /// What is entered.
    pub kind: ParamKind,
    /// When the input matters: each named choice input must hold one of its words. Empty:
    /// always. A panel hides an input that does not matter.
    pub when: Vec<(String, Vec<String>)>,
}

/// What a [`Param`] holds.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamKind {
    /// A length expression such as `10 mm` or `width / 2`.
    Length {
        /// What a new feature starts with.
        default: String,
    },
    /// An angle expression such as `360 deg` or `turn / 2`.
    Angle {
        /// What a new feature starts with.
        default: String,
    },
    /// A plain number expression without units, such as `6` or `n + 1`.
    Number {
        /// What a new feature starts with.
        default: String,
    },
    /// A feature of the same part, by id: the seed of a pattern.
    Feature,
    /// Another part of the project, by id: the source of an Insert Part.
    Part,
    /// One of a few words.
    Choice {
        /// The words, as the definition spells them.
        options: Vec<String>,
        /// The one meant when the key is left out.
        default: String,
    },
    /// A sketch of the same part: `{"sketch": <feature id>}`, with optional `regions`.
    Profile,
    /// A line of the sketch chosen in the [`ParamKind::Profile`] input named `profile`:
    /// `{"line": <entity id>}`. An axis of revolution, for example.
    SketchLine {
        /// The key of the profile input whose sketch the line belongs to.
        profile: String,
    },
    /// Copies of a pattern that are left out, by their place in its grid: a list whose
    /// entries are `i` (the first row) or `[i, j]`.
    Instances,
    /// A list of selections of one kind of entity.
    Select {
        /// Faces, edges or vertices.
        entity: EntityKind,
        /// True if a picked face is accepted too and stands for all its edges
        /// (`{"query": {"edges_of": {"face": ..}}}`). Only for inputs that take edges.
        faces_too: bool,
    },
}

impl Param {
    /// A required input.
    pub fn new(key: &str, label: &str, help: &str, kind: ParamKind) -> Param {
        Param {
            key: key.to_owned(),
            label: label.to_owned(),
            help: help.to_owned(),
            required: true,
            when: Vec::new(),
            kind,
        }
    }

    /// The same, shown only while the choice input `key` holds one of `words`.
    pub fn when(mut self, key: &str, words: &[&str]) -> Param {
        let words = words.iter().map(|w| (*w).to_owned()).collect();
        self.when.push((key.to_owned(), words));
        self
    }

    /// True if the input matters when `value` gives the word of each choice input.
    pub fn shown<'a>(&self, value: impl Fn(&str) -> Option<&'a str>) -> bool {
        self.when
            .iter()
            .all(|(key, words)| value(key).is_some_and(|v| words.iter().any(|w| w == v)))
    }

    /// The same, but the definition may leave it out.
    pub fn optional(mut self) -> Param {
        self.required = false;
        self
    }
}

/// One type of feature: `builtin/extrude`, or a script.
pub trait FeatureKind: Send + Sync {
    /// The type's name as it appears in files, such as `builtin/extrude`.
    fn type_name(&self) -> &str;

    /// The copies (`[i, j]`) this definition leaves out of a pattern. A reference to one of
    /// them waits, as for a suppressed feature, instead of being lost (ADR-0028).
    fn skipped(&self, _definition: &Object) -> Vec<[u32; 2]> {
        Vec::new()
    }

    /// The other parts of the project this feature builds from (Insert Part). The engine
    /// builds them first, up to their own rollback bars, and
    /// [`crate::ModelingApi::insert_part`] hands out their bodies.
    fn source_parts(&self, _feature: &Feature) -> Vec<DocId> {
        Vec::new()
    }

    /// The type's name for people, such as `Extrude`.
    fn label(&self) -> &str {
        self.type_name()
    }

    /// Text that changes whenever the type's behaviour does without its name changing (a
    /// script's source). The rebuild cache includes it, so an edited script is built again.
    fn revision(&self) -> &str {
        ""
    }

    /// The inputs a person fills in, in the order a panel shows them. Empty for a type that
    /// has no panel of this kind (a sketch has its own editor).
    fn params(&self) -> Vec<Param> {
        Vec::new()
    }

    /// Checks a definition without building it: required fields, their JSON types, known
    /// keys. Returns it in normal form, or says what is wrong and where.
    fn check(&self, definition: Object) -> Result<Object, String>;

    /// Builds the feature. It may only act through `api`.
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError>;
}

/// The feature types that exist.
#[derive(Clone, Default)]
pub struct FeatureSet {
    kinds: BTreeMap<String, Arc<dyn FeatureKind>>,
}

impl FeatureSet {
    /// No types.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a type, replacing one of the same name.
    pub fn with(mut self, kind: Arc<dyn FeatureKind>) -> Self {
        self.kinds.insert(kind.type_name().to_owned(), kind);
        self
    }

    /// The type named `feature_type`, if it is installed.
    pub fn get(&self, feature_type: &FeatureType) -> Option<&Arc<dyn FeatureKind>> {
        self.kinds.get(feature_type.as_str())
    }

    /// All types, sorted by name.
    pub fn kinds(&self) -> impl Iterator<Item = &Arc<dyn FeatureKind>> {
        self.kinds.values()
    }

    /// The names of all types, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    /// Checks a definition for a type. A type that is not installed is accepted as it is:
    /// a file may use a script this build does not have, and must survive unchanged.
    pub fn check(&self, feature_type: &FeatureType, definition: Object) -> Result<Object, String> {
        match self.get(feature_type) {
            Some(kind) => kind.check(definition),
            None => Ok(definition),
        }
    }
}

impl std::fmt::Debug for FeatureSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.kinds.keys()).finish()
    }
}
