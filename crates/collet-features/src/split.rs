//! `builtin/split`: cut the part's body in two along a plane.
//!
//! ```json
//! {"plane": {"datum": "XY"}}
//! ```
//!
//! `plane` is a datum, a reference plane or sketch (`{"plane": <id>}`) or a planar face
//! selection, as for a mirror. The part must have one body. The pieces are bodies of the part
//! and the new cut faces are named `cap-end` of this feature.
//!
//! With `"by": "sketch"`, the outline of the closed regions of a sketch cuts instead, through
//! the whole body square to the sketch, as SolidWorks' Split with a sketch as the trim tool:
//!
//! ```json
//! {"by": "sketch", "profile": {"sketch": "f_x1"}}
//! ```
//!
//! The cut faces are then named `side` of this feature's sketch entities.

use collet_doc::{EntityKind, Feature, Object};
use collet_rebuild::{Extent, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::extrude::{ProfileChoice, profile, read_profile, through};
use crate::fields::{choice, only, ordered};
use crate::plane::{Base, base, base_plane};

const BY: [&str; 2] = ["plane", "sketch"];
const KEYS: [&str; 3] = ["by", "plane", "profile"];

/// The split feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Split;

enum Cut {
    Plane(Base),
    Sketch(ProfileChoice),
}

fn read(definition: &Object) -> Result<Cut, String> {
    only(definition, &KEYS, "")?;
    if choice(definition, "by", &BY, "plane")? == "sketch" {
        return read_profile(definition).map(Cut::Sketch);
    }
    read_plane(definition).map(Cut::Plane)
}

fn read_plane(definition: &Object) -> Result<Base, String> {
    match definition.get("plane") {
        Some(Value::Array(list)) => match list.as_slice() {
            [item] => base(item, "plane[0]: "),
            [] => Err("plane: pick a plane or planar face".to_owned()),
            _ => Err("plane: expected one plane or planar face".to_owned()),
        },
        Some(item @ Value::Object(_)) => base(item, "plane: "),
        Some(_) => Err("plane: expected a plane or planar face".to_owned()),
        None => Err("plane: missing".to_owned()),
    }
}

impl FeatureKind for Split {
    fn type_name(&self) -> &str {
        "builtin/split"
    }

    fn label(&self) -> &str {
        "Split"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "by",
                "Cut along",
                "A plane, or the outline of a sketch drawn through the body.",
                ParamKind::Choice {
                    options: BY.iter().map(|w| (*w).to_owned()).collect(),
                    default: "plane".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "plane",
                "Split plane",
                "The plane or planar face to cut the body along.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            )
            .when("by", &["plane"]),
            Param::new(
                "profile",
                "Sketch",
                "The sketch whose closed outlines cut the body.",
                ParamKind::Profile,
            )
            .when("by", &["sketch"]),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let cut = read(&feature.definition).map_err(FeatureError::invalid)?;
        let bodies = api.bodies();
        let [target] = bodies[..] else {
            return Err(FeatureError::invalid(if bodies.is_empty() {
                "there is no body to split"
            } else {
                "split works with one body in the part"
            }));
        };
        match cut {
            Cut::Plane(base) => {
                let plane = base_plane(&base, api)?;
                api.split(target, plane).map(|_| ())
            }
            Cut::Sketch(chosen) => {
                let (sketch, regions) = profile(&chosen, api)?;
                if regions.is_empty() {
                    return Err(FeatureError::invalid(
                        "profile: the sketch has no closed outline to cut with",
                    ));
                }
                // Through the whole body on both sides of the sketch.
                let ahead = through(api, &sketch, 1.0, "profile").unwrap_or(1.0);
                let behind = through(api, &sketch, -1.0, "profile").unwrap_or(1.0);
                let extent = Extent {
                    from: -behind,
                    to: ahead,
                };
                let tools = api.extrude(&sketch, &regions, extent)?;
                api.split_with(target, &tools).map(|_| ())
            }
        }
    }
}
