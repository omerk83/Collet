//! `builtin/convert_to_sheet`: a solid that already has its bends, modelled or imported,
//! becomes a sheet metal part (SolidWorks' Convert to Sheet Metal).
//!
//! ```json
//! {"face": [{"face": "f_p03hz1vd/imported/#0"}], "radius": "1 mm", "k_factor": "0.44"}
//! ```
//!
//! - `face` is the flat face of the sheet that stays where it is when it is laid flat.
//! - `radius` is the inside bend radius of the walls added later; left out, the smallest of
//!   the body's own bends.
//! - `k_factor` places the neutral line of every bend.
//!
//! The thickness is read from the body. The body is not changed: the feature says that it is a
//! sheet, and fails with the reason if it could not be laid flat. Sharp corners are not turned
//! into bends.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    BodyRef, Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, SheetShape,
};
use serde_json::Value;

use crate::fields::{only, ordered};
use crate::sheet::{K_FACTOR, RADIUS, Sheet, or_default, positive};

/// The type's name.
pub(crate) const TYPE: &str = "builtin/convert_to_sheet";

const KEYS: [&str; 3] = ["face", "radius", "k_factor"];

/// The Convert to Sheet Metal feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertToSheet;

struct Definition {
    face: Vec<Selection>,
    radius: Option<String>,
    k_factor: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let face = match definition.get("face") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("face[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) | None => return Err("face: pick the flat face to keep".to_owned()),
        Some(_) => return Err("face: expected a list of face selections".to_owned()),
    };
    let radius = or_default(definition, "radius", "")?;
    Ok(Definition {
        face,
        radius: (!radius.is_empty()).then_some(radius),
        k_factor: or_default(definition, "k_factor", K_FACTOR)?,
    })
}

/// The one face the selections stand for now.
fn picked(
    api: &mut dyn ModelingApi,
    selections: &[Selection],
) -> Result<(BodyRef, Entity), FeatureError> {
    let mut found = Vec::new();
    for selection in selections {
        for item in api.select(selection)?.items {
            if !matches!(item.1, Entity::Face(_)) {
                return Err(FeatureError::invalid("face: pick a face"));
            }
            found.push(item);
        }
    }
    found.sort();
    found.dedup();
    match found[..] {
        [one] => Ok(one),
        [] => Err(FeatureError::lost("face: the face no longer exists")),
        _ => Err(FeatureError::invalid("face: pick one face")),
    }
}

/// The definition's K-factor, checked, and the body measured from its face.
fn measure(api: &mut dyn ModelingApi, d: &Definition) -> Result<SheetShape, FeatureError> {
    let k = api.number(&d.k_factor)?;
    if !(0.0..=1.0).contains(&k) {
        return Err(FeatureError::invalid(format!(
            "k_factor: `{}` is {k}; it must be from 0 to 1",
            d.k_factor
        )));
    }
    let face = picked(api, &d.face)?;
    api.sheet_shape(face, k)
}

/// The sheet a converted body is, for the walls added to it later.
pub(crate) fn values_of(
    api: &mut dyn ModelingApi,
    definition: &Object,
) -> Result<Sheet, FeatureError> {
    let d = read(definition).map_err(FeatureError::invalid)?;
    let shape = measure(api, &d)?;
    let radius = match &d.radius {
        Some(expr) => positive(api, "radius", expr)?,
        // A body of sharp or very tight bends, or none, takes a new base flange's radius.
        None => match shape.radius.filter(|r| *r > 0.0) {
            Some(radius) => radius,
            None => api.length(RADIUS)?,
        },
    };
    Ok(Sheet {
        thickness: shape.thickness,
        radius,
        k_factor: api.number(&d.k_factor)?,
    })
}

impl FeatureKind for ConvertToSheet {
    fn type_name(&self) -> &str {
        TYPE
    }

    fn label(&self) -> &str {
        "Convert to sheet metal"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "face",
                "Fixed face",
                "The flat face that stays where it is when the sheet is laid flat.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "radius",
                "Bend radius",
                "The inside radius of walls added later; left out, the body's smallest.",
                ParamKind::Length {
                    default: RADIUS.to_owned(),
                },
            )
            .optional(),
            Param::new(
                "k_factor",
                "K-factor",
                "Where the neutral line lies, as a part of the thickness from the inside face.",
                ParamKind::Number {
                    default: K_FACTOR.to_owned(),
                },
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        if let Some(expr) = &d.radius {
            positive(api, "radius", expr)?;
        }
        measure(api, &d).map(drop)
    }
}
