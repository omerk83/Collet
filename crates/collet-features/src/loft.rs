//! `builtin/loft`: a solid through two to four profiles.
//!
//! ```json
//! {"profile": {"sketch": "f_a"}, "profile2": {"sketch": "f_b"}, "ruled": "no"}
//! ```
//!
//! Each profile is a sketch with exactly one closed region (or `regions` naming one). They are
//! joined in the order `profile`, `profile2`, `profile3`, `profile4`. `ruled` `yes` joins them
//! with straight lines, `no` (default) smoothly. `centreline` (`{"sketch": "f_c"}`, a chain of
//! lines and arcs as for a sweep's path) makes the smooth surface follow that curve; it starts in
//! the first profile's plane and passes through the others in order. Sides are named after the first profile's
//! sketch entities; `cap-start` and `cap-end` are the first and last profiles.

use collet_core::FeatureId;
use collet_doc::{Feature, Object};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::extrude::{OPERATIONS, combine, profile, read_profile};
use crate::fields::{choice, only, ordered};
use crate::sweep::{chain, sketch_at};

/// The loft feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Loft;

const KEYS: [&str; 7] = [
    "profile",
    "profile2",
    "profile3",
    "profile4",
    "centreline",
    "ruled",
    "operation",
];
const SECTIONS: [&str; 4] = ["profile", "profile2", "profile3", "profile4"];
const RULED: [&str; 2] = ["no", "yes"];

impl FeatureKind for Loft {
    fn type_name(&self) -> &str {
        "builtin/loft"
    }

    fn label(&self) -> &str {
        "Loft"
    }

    fn params(&self) -> Vec<Param> {
        let mut params = vec![
            Param::new(
                "profile",
                "First profile",
                "The sketch the loft starts from (one closed region).",
                ParamKind::Profile,
            ),
            Param::new(
                "profile2",
                "Second profile",
                "The next sketch (one closed region).",
                ParamKind::Profile,
            ),
        ];
        for (key, label) in [
            ("profile3", "Third profile"),
            ("profile4", "Fourth profile"),
        ] {
            params.push(
                Param::new(
                    key,
                    label,
                    "Another sketch to pass through, if any.",
                    ParamKind::Profile,
                )
                .optional(),
            );
        }
        params.push(
            Param::new(
                "centreline",
                "Centreline",
                "A sketch of lines and arcs from the first profile through the others, if any.",
                ParamKind::Profile,
            )
            .optional(),
        );
        params.push(
            Param::new(
                "ruled",
                "Ruled",
                "Straight lines between profiles (yes) or a smooth surface (no).",
                ParamKind::Choice {
                    options: RULED.iter().map(|w| (*w).to_owned()).collect(),
                    default: RULED[0].to_owned(),
                },
            )
            .optional(),
        );
        params.push(
            Param::new(
                "operation",
                "Operation",
                "A new body, or added to, cut from or intersected with the bodies there are.",
                ParamKind::Choice {
                    options: OPERATIONS.iter().map(|w| (*w).to_owned()).collect(),
                    default: OPERATIONS[0].to_owned(),
                },
            )
            .optional(),
        );
        params
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        for key in &SECTIONS[..2] {
            if !definition.contains_key(*key) {
                return Err(format!(
                    "{key}: missing; a loft needs at least two profiles"
                ));
            }
        }
        for key in SECTIONS {
            if definition.contains_key(key) {
                read_section(&definition, key)?;
            }
        }
        if centreline(&definition)?.is_some()
            && choice(&definition, "ruled", &RULED, "no")? == "yes"
        {
            return Err("ruled: a loft along a centreline is smooth".to_owned());
        }
        choice(&definition, "ruled", &RULED, "no")?;
        choice(&definition, "operation", &OPERATIONS, "new")?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = &feature.definition;
        let mut sections = Vec::new();
        for key in SECTIONS {
            if !d.contains_key(key) {
                continue;
            }
            let pick = read_section(d, key).map_err(FeatureError::invalid)?;
            let (sketch, mut found) = profile(&pick, api)?;
            if found.len() != 1 {
                return Err(FeatureError::invalid(format!(
                    "{key}: a loft section needs exactly one closed region, this sketch has {}",
                    found.len()
                )));
            }
            sections.push((sketch, found.remove(0)));
        }
        let ruled = choice(d, "ruled", &RULED, "no").map_err(FeatureError::invalid)? == "yes";
        let operation = choice(d, "operation", &OPERATIONS, "new")
            .map_err(FeatureError::invalid)?
            .to_owned();
        let targets = api.bodies();
        let pairs: Vec<_> = sections.iter().map(|(s, r)| (&**s, r)).collect();
        let lofted = match centreline(d).map_err(FeatureError::invalid)? {
            None => api.loft(&pairs, ruled)?,
            Some(id) => {
                let drawn = api.sketch(&id)?;
                let path = chain(&drawn.entities, "centreline")?;
                api.loft_along(&pairs, &path, drawn.plane)?
            }
        };
        combine(api, &operation, targets, lofted)
    }
}

/// The centreline's sketch, if one is chosen.
fn centreline(definition: &Object) -> Result<Option<FeatureId>, String> {
    match definition.get("centreline") {
        None | Some(Value::Null) => Ok(None),
        Some(_) => sketch_at(definition, "centreline").map(Some),
    }
}

/// A section is read like an extrude's `profile`, from the key `key`.
fn read_section(definition: &Object, key: &str) -> Result<crate::extrude::ProfileChoice, String> {
    let mut one = Object::new();
    if let Some(value) = definition.get(key) {
        one.insert("profile".to_owned(), value.clone());
    }
    read_profile(&one).map_err(|e| e.replace("profile", key))
}
