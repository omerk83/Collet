//! `builtin/mirror`: repeat an earlier extrude, revolve, sweep, loft, coil, hole or
//! rib as its mirror image
//! (R10-5), the same way a pattern repeats it (ADR-0030).
//!
//! ```json
//! {"seed": "f_x1", "plane": {"datum": "YZ"}}
//! ```
//!
//! `seed` is an earlier feature that adds or cuts material. `plane` is a datum
//! (`{"datum": "XY"}`), a reference plane or sketch (`{"plane": <id>}`), or a planar face
//! selection, given as one entry or a one-element list. The mirror image is instance 1 of the
//! seed's faces (ADR-0028), so a feature on it survives an edit of the seed.
//!
//! With `"repeat": "bodies"`, `bodies` (a face of each body) takes the place of `seed`, as
//! SolidWorks' "Bodies to Mirror": each picked body gets a mirror image. With `merge` `yes`
//! (the default, SolidWorks' "Merge solids") an image that touches its body is added to it;
//! otherwise every image is a body of its own.

use collet_core::FeatureId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{BoolOp, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Transform};
use serde_json::Value;

use crate::bodies;
use crate::fields::{choice, only, ordered, string};
use crate::plane::{Base, base, base_plane};

/// The mirror feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mirror;

const KEYS: [&str; 5] = ["repeat", "seed", "bodies", "plane", "merge"];
const REPEAT: [&str; 2] = ["feature", "bodies"];
const YES_NO: [&str; 2] = ["yes", "no"];

struct Definition {
    /// The feature to mirror; `None` when whole bodies are.
    seed: Option<String>,
    bodies: Vec<Selection>,
    merge: bool,
    plane: Base,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let whole = choice(definition, "repeat", &REPEAT, "feature")? == "bodies";
    // Checked even where it does not apply, so a misspelt value is never kept.
    let merge = choice(definition, "merge", &YES_NO, "yes")? == "yes";
    let (seed, bodies) = if whole {
        (None, bodies::picks(definition, "bodies")?)
    } else {
        let seed = string(definition, "seed")?.to_owned();
        if seed.is_empty() {
            return Err("seed: choose the feature to mirror".to_owned());
        }
        (Some(seed), Vec::new())
    };
    let plane = match definition.get("plane") {
        Some(Value::Array(list)) => match list.as_slice() {
            [item] => base(item, "plane[0]: ")?,
            [] => return Err("plane: pick a mirror plane or planar face".to_owned()),
            _ => return Err("plane: expected one mirror plane or planar face".to_owned()),
        },
        Some(item @ Value::Object(_)) => base(item, "plane: ")?,
        Some(_) => return Err("plane: expected a mirror plane or planar face".to_owned()),
        None => return Err("plane: missing".to_owned()),
    };
    Ok(Definition {
        seed,
        bodies,
        merge,
        plane,
    })
}

impl FeatureKind for Mirror {
    fn type_name(&self) -> &str {
        "builtin/mirror"
    }

    fn label(&self) -> &str {
        "Mirror"
    }

    fn params(&self) -> Vec<Param> {
        let choices = |words: [&str; 2]| ParamKind::Choice {
            options: words.map(str::to_owned).to_vec(),
            default: words[0].to_owned(),
        };
        vec![
            Param::new(
                "repeat",
                "Mirror",
                "A feature, or whole bodies.",
                choices(REPEAT),
            )
            .optional(),
            Param::new(
                "seed",
                "Feature to mirror",
                "The id of an earlier extrude, revolve, sweep, loft, coil, hole or rib.",
                ParamKind::Feature,
            )
            .when("repeat", &["feature"]),
            bodies::param("bodies", "Bodies", "A face of each body to mirror.")
                .when("repeat", &["bodies"]),
            Param::new(
                "plane",
                "Mirror plane",
                "The plane or planar face to mirror about.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "merge",
                "Merge solids",
                "Add each mirror image to its body where the two touch.",
                choices(YES_NO),
            )
            .optional()
            .when("repeat", &["bodies"]),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let plane = base_plane(&d.plane, api)?;
        let motion = Transform::mirror(plane.origin, plane.normal)
            .ok_or_else(|| FeatureError::invalid("the mirror plane has no normal"))?;
        if let Some(seed) = &d.seed {
            let seed = FeatureId::parse(seed).map_err(|_| {
                FeatureError::invalid(format!("seed: `{seed}` is not a feature id"))
            })?;
            return api.replay(&seed, &motion, [1, 0]);
        }
        for body in bodies::resolve(api, "bodies", &d.bodies)? {
            let image = api.copy_body(body, &motion, [1, 0])?;
            // Where the two do not touch, both come back as bodies of their own.
            if d.merge {
                api.boolean(BoolOp::Union, body, &[image])?;
            }
        }
        Ok(())
    }
}
