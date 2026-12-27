//! `builtin/base_flange`: the first wall of a sheet metal part, or a tab on it (SolidWorks'
//! Base Flange/Tab).
//!
//! ```json
//! {
//!   "profile": {"sketch": "f_7kq2m9xa"},
//!   "thickness": "1 mm",
//!   "radius": "1 mm",
//!   "k_factor": "0.44",
//!   "depth": "30 mm"
//! }
//! ```
//!
//! - A closed profile makes a flat plate of the thickness, from the sketch plane along its
//!   normal (`direction: reverse` the other way). A sketch with inner outlines makes holes.
//! - An open profile (lines and arcs, all of them in the sketch, or `profile.chains` with one
//!   chain) makes a bent wall `depth` long, with a bend of inside `radius` in every corner.
//!   The wall stands to the left of the path as it is drawn; `flip: yes` puts it on the right.
//! - A second base flange of a part is a tab: a closed profile, joined to the sheet, with the
//!   sheet's thickness, grown into the material of the face it is drawn on.
//!
//! `thickness`, `radius` and `k_factor` are the sheet's: later sheet metal features and the
//! flat pattern take them from here.

use collet_doc::{Feature, Object};
use collet_rebuild::{
    BoolOp, Extent, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Sketch,
};
use collet_sketch::{ProfileError, Region, regions};

use crate::extrude::{ProfileChoice, profile, read_profile};
use crate::fields::{choice, only, ordered};
use crate::sheet::{
    K_FACTOR, RADIUS, Sheet, THICKNESS, bend_corners, chain, of_part, or_default, positive,
    values_of,
};

/// The type's name.
pub(crate) const TYPE: &str = "builtin/base_flange";

const KEYS: [&str; 8] = [
    "profile",
    "thickness",
    "radius",
    "k_factor",
    "depth",
    "end",
    "direction",
    "flip",
];
const ENDS: [&str; 2] = ["blind", "mid_plane"];
const DIRECTIONS: [&str; 2] = ["forward", "reverse"];
const FLIP: [&str; 2] = ["no", "yes"];

/// The base flange feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct BaseFlange;

struct Definition {
    profile: ProfileChoice,
    depth: String,
    mid_plane: bool,
    reverse: bool,
    given_direction: bool,
    flip: bool,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    for (key, default) in [
        ("thickness", THICKNESS),
        ("radius", RADIUS),
        ("k_factor", K_FACTOR),
    ] {
        or_default(definition, key, default)?;
    }
    Ok(Definition {
        profile: read_profile(definition)?,
        depth: or_default(definition, "depth", "20 mm")?,
        mid_plane: choice(definition, "end", &ENDS, "blind")? == "mid_plane",
        reverse: choice(definition, "direction", &DIRECTIONS, "forward")? == "reverse",
        given_direction: definition.contains_key("direction"),
        flip: choice(definition, "flip", &FLIP, "no")? == "yes",
    })
}

fn extent(length: f64, mid_plane: bool, reverse: bool) -> Extent {
    let (from, to) = match (mid_plane, reverse) {
        (true, _) => (-length / 2.0, length / 2.0),
        (false, false) => (0.0, length),
        (false, true) => (-length, 0.0),
    };
    Extent { from, to }
}

/// True if the sketch has no closed region among what is chosen: it is a path to follow.
fn is_open(choice: &ProfileChoice, sketch: &Sketch) -> bool {
    if choice.chains().is_some() {
        return true;
    }
    choice.all_regions()
        && match regions(&sketch.entities, 1e-7) {
            Ok(found) => found.is_empty(),
            Err(e) => matches!(e, ProfileError::Open { .. }),
        }
}

/// The outline of the bent wall an open profile makes.
fn wall(
    choice: &ProfileChoice,
    sketch: &Sketch,
    sheet: Sheet,
    flip: bool,
) -> Result<Vec<Region>, FeatureError> {
    let ids = match choice.chains() {
        Some([one]) => Some(one.as_slice()),
        Some(_) => {
            return Err(FeatureError::invalid(
                "profile.chains: a base flange follows one chain",
            ));
        }
        None => None,
    };
    let path = bend_corners(chain(sketch, ids)?, sheet, flip)?;
    let sides = crate::thin::Sides::of(
        if flip { 0.0 } else { sheet.thickness },
        if flip { sheet.thickness } else { 0.0 },
    );
    crate::thin::walls_along(&[path], &sides)
}

impl FeatureKind for BaseFlange {
    fn type_name(&self) -> &str {
        TYPE
    }

    fn label(&self) -> &str {
        "Base flange"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let choice = |key: &str, label: &str, help: &str, list: &[&str]| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Choice {
                    options: words(list),
                    default: list[0].to_owned(),
                },
            )
            .optional()
        };
        let length = |key: &str, label: &str, help: &str, default: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Length {
                    default: default.to_owned(),
                },
            )
        };
        vec![
            Param::new(
                "profile",
                "Sketch",
                "A closed sketch for a flat plate or tab, an open one for a bent wall.",
                ParamKind::Profile,
            ),
            length(
                "thickness",
                "Thickness",
                "The material thickness. A tab takes the sheet's.",
                THICKNESS,
            ),
            length(
                "radius",
                "Bend radius",
                "The inside radius of every bend.",
                RADIUS,
            ),
            Param::new(
                "k_factor",
                "K-factor",
                "Where the neutral line lies, as a part of the thickness from the inside face.",
                ParamKind::Number {
                    default: K_FACTOR.to_owned(),
                },
            )
            .optional(),
            length(
                "depth",
                "Depth",
                "Open sketch: how long the bent wall is.",
                "20 mm",
            )
            .optional(),
            choice(
                "end",
                "End condition",
                "Open sketch: from the sketch plane, or half each side.",
                &ENDS,
            ),
            choice(
                "direction",
                "Direction",
                "Along the sketch plane's normal or against it.",
                &DIRECTIONS,
            ),
            choice(
                "flip",
                "Reverse thickness",
                "Open sketch: put the material on the other side of the lines.",
                &FLIP,
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let base = of_part(api)?;
        let sheet = match base {
            Some(sheet) => sheet,
            None => values_of(api, &feature.definition)?,
        };
        let sketch = api.sketch(d.profile.sketch_id())?;
        let open = is_open(&d.profile, &sketch);
        if open && base.is_some() {
            return Err(FeatureError::invalid(
                "profile: the part has its base flange; a tab needs a closed sketch",
            ));
        }
        let (found, span) = if open {
            let depth = positive(api, "depth", &d.depth)?;
            (
                wall(&d.profile, &sketch, sheet, d.flip)?,
                extent(depth, d.mid_plane, d.reverse),
            )
        } else {
            let found = profile(&d.profile, api)?.1;
            if found.is_empty() {
                return Err(FeatureError::invalid("profile: nothing is closed"));
            }
            // A tab drawn on a face of the sheet grows into it unless told otherwise.
            let reverse = if base.is_some() && !d.given_direction {
                api.material_behind(&sketch.plane)
            } else {
                d.reverse
            };
            (found, extent(sheet.thickness, false, reverse))
        };
        let targets = api.bodies();
        let made = api.extrude(&sketch, &found, span)?;
        if base.is_none() {
            return made.into_iter().try_for_each(|body| api.add_body(body));
        }
        let [target] = targets[..] else {
            return Err(FeatureError::invalid(
                "a tab needs the part to have one body, the sheet",
            ));
        };
        let joined = api.boolean(BoolOp::Union, target, &made)?;
        if joined.len() != 1 {
            return Err(FeatureError::invalid(
                "profile: the tab does not touch the sheet",
            ));
        }
        Ok(())
    }
}
