//! The standard parts that come with Collet: ISO metric screws, nuts, washers, pins and
//! bearings, written as scripts (task 19-2). They are feature types `script/std/<id>@1`, built
//! into the application, so a part file that uses one opens anywhere.

use crate::{Limits, Script, ScriptError, SpecKind};

/// The package part of a standard part's type name.
pub const PACKAGE: &str = "std";

/// One standard part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    /// The id, as in the type name.
    pub id: &'static str,
    /// The standard, for file names and lists.
    pub standard: &'static str,
    /// The script.
    pub text: &'static str,
}

macro_rules! source {
    ($id:literal, $standard:literal) => {
        Source {
            id: $id,
            standard: $standard,
            text: include_str!(concat!("../library/", $id, ".ts")),
        }
    };
}

/// Every standard part, in the order lists show them.
pub const SOURCES: [Source; 7] = [
    source!("iso4762", "ISO4762"),
    source!("iso4017", "ISO4017"),
    source!("iso10642", "ISO10642"),
    source!("iso4032", "ISO4032"),
    source!("iso7089", "ISO7089"),
    source!("iso2338", "ISO2338"),
    source!("ball-bearing", "BALL"),
];

/// A standard part read from its script.
#[derive(Debug, Clone)]
pub struct StandardPart {
    /// The id, such as `iso4762`.
    pub id: &'static str,
    /// The standard, for file names.
    pub standard: &'static str,
    /// The feature type, to run the rebuild with.
    pub script: Script,
}

impl StandardPart {
    /// The feature type, `script/std/<id>@1`.
    pub fn script_type(&self) -> &str {
        collet_rebuild::FeatureKind::type_name(&self.script)
    }

    /// The name for people.
    pub fn name(&self) -> &str {
        &self.script.definition().name
    }

    /// The sizes it comes in, and the one it starts with.
    pub fn sizes(&self) -> (&[String], &str) {
        for spec in &self.script.definition().params {
            if let (true, SpecKind::Choice { options, default }) = (spec.key == "size", &spec.kind)
            {
                return (options, default);
            }
        }
        (&[], "")
    }

    /// The length it starts with, if it has one.
    pub fn default_length(&self) -> Option<&str> {
        self.script
            .definition()
            .params
            .iter()
            .find_map(|spec| match &spec.kind {
                SpecKind::Length { default } if spec.key == "length" => Some(default.as_str()),
                _ => None,
            })
    }
}

/// Reads every standard part.
pub fn load() -> Result<Vec<StandardPart>, ScriptError> {
    SOURCES
        .iter()
        .map(|source| {
            let file = format!("library/{}.ts", source.id);
            let script = Script::load(PACKAGE, &file, source.text, Limits::default())?;
            Ok(StandardPart {
                id: source.id,
                standard: source.standard,
                script,
            })
        })
        .collect()
}
