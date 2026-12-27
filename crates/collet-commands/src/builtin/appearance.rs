//! Commands on materials and appearances (ADR-0040): what a part or body is made of, and the
//! colour of a part, of a feature's faces or of one face. A body's colour is `body.*`.

use std::collections::BTreeMap;

use collet_core::{ConfigId, DocId, FeatureId};
use collet_doc::{AnyName, Material, Part, Selection, body_key, materials};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    body::colour, configuration::configuration_mut, edit_part, no_feature, non_empty, rejected,
};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "material.set",
            "Set material",
            "Sets what a part is made of, or one body of it when `feature` (and `slot`) name \
             the body. `name` alone takes a library material (see `material.list`); a \
             `density` in g/cm3 makes a custom material. Leave `name` out to remove the \
             material. With `configuration` it is set for that configuration only, and removing \
             it goes back to Default's. Mass properties and mass requirements follow it.",
            set_material,
        ),
        Command::query(
            "material.list",
            "List materials",
            "The built-in material library: name, category, density in g/cm3 and colour.",
            list,
        ),
        Command::mutation(
            "appearance.set",
            "Set appearance",
            "Sets a colour as `#rrggbb` on the whole part, on the faces a feature made \
             (`feature`) or on one face (`face`, its name). Leave `color` out to remove it. A \
             face colour wins over a feature colour, then the body's (`body.set_appearance`), \
             then the part's. With `configuration` it is set for that configuration only.",
            set_appearance,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetMaterial {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature that added the body; leave out for the whole part.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    feature: Option<FeatureId>,
    /// Which of the feature's bodies, counted from 0.
    #[serde(default)]
    slot: u32,
    /// The material's name. Leave out to remove the material.
    #[serde(default)]
    name: Option<String>,
    /// Density in g/cm3, for a material that is not in the library (or to override it).
    #[serde(default)]
    density: Option<f64>,
    /// Colour of a custom material, `#rrggbb`.
    #[serde(default)]
    color: Option<String>,
    /// Set it for this configuration only.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

/// The material `params` asks for; `None` removes it.
fn wanted(params: &SetMaterial) -> Result<Option<Material>, CommandError> {
    let Some(name) = &params.name else {
        if params.density.is_some() || params.color.is_some() {
            return Err(rejected("a material needs a name"));
        }
        return Ok(None);
    };
    let name = non_empty(name, "a material name")?;
    let library = materials::find(&name).map(materials::LibraryMaterial::material);
    let mut material = match (library, params.density) {
        (Some(library), None) => library,
        // A density of one's own: the library's source no longer applies.
        (library, Some(density)) => {
            if !(density.is_finite() && density > 0.0) {
                return Err(rejected("the density must be more than zero"));
            }
            Material {
                name: library.as_ref().map_or(name, |m| m.name.clone()),
                density,
                color: library.and_then(|m| m.color),
                source: None,
                extra: Default::default(),
            }
        }
        (None, None) => {
            return Err(rejected(format!(
                "`{name}` is not in the library (see material.list); give its density"
            )));
        }
    };
    if let Some(color) = &params.color {
        material.color = Some(colour(color)?);
    }
    Ok(Some(material))
}

fn set_material(
    snapshot: &Snapshot,
    params: SetMaterial,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let material = wanted(&params)?;
    edit_part(snapshot, &params.part, |part: &mut Part| {
        if let Some(id) = &params.configuration {
            let key = match &params.feature {
                Some(feature) => {
                    if material.is_some() && part.feature(feature).is_none() {
                        return Err(no_feature(feature));
                    }
                    Some(body_key(feature, params.slot))
                }
                None => None,
            };
            let configuration = configuration_mut(part, id)?;
            match key {
                Some(key) => {
                    let mut entry = configuration.bodies.remove(&key).unwrap_or_default();
                    entry.material = material;
                    if !entry.is_default() {
                        configuration.bodies.insert(key, entry);
                    }
                }
                None => configuration.material = material,
            }
            return Ok(Done {});
        }
        let Some(feature) = &params.feature else {
            part.material = material;
            return Ok(Done {});
        };
        if part.feature(feature).is_none() {
            return Err(no_feature(feature));
        }
        let key = body_key(feature, params.slot);
        let mut entry = part.bodies.remove(&key).unwrap_or_default();
        entry.material = material;
        if !entry.is_default() {
            part.bodies.insert(key, entry);
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoParams {}

fn list(
    _snapshot: &Snapshot,
    _params: NoParams,
) -> Result<serde_json::Map<String, serde_json::Value>, CommandError> {
    let rows: Vec<_> = materials::LIBRARY
        .iter()
        .map(|m| {
            json!({"name": m.name, "category": m.category, "density": m.density,
                   "color": m.color})
        })
        .collect();
    let mut out = serde_json::Map::new();
    out.insert("materials".to_owned(), rows.into());
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAppearance {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// Colour the faces this feature made.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    feature: Option<FeatureId>,
    /// Colour this one face, by its name.
    #[serde(default)]
    face: Option<String>,
    /// The colour as `#rrggbb`. Leave out to remove it.
    #[serde(default)]
    color: Option<String>,
    /// Set it for this configuration only.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

fn put(map: &mut BTreeMap<String, String>, key: String, color: Option<String>) {
    match color {
        Some(color) => {
            map.insert(key, color);
        }
        None => {
            map.remove(&key);
        }
    }
}

fn set_appearance(
    snapshot: &Snapshot,
    params: SetAppearance,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let color = params.color.as_deref().map(colour).transpose()?;
    if params.feature.is_some() && params.face.is_some() {
        return Err(rejected("give a feature or a face, not both"));
    }
    let face = params
        .face
        .as_deref()
        .map(|text| match Selection::from_json(&json!({"face": text})) {
            Ok(Selection::Ref {
                name: AnyName::Face(name),
                ..
            }) => Ok(name.to_string()),
            _ => Err(rejected(format!("`{text}` is not a face name"))),
        })
        .transpose()?;
    edit_part(snapshot, &params.part, |part: &mut Part| {
        // Removing a colour left behind by a deleted feature is allowed.
        if let Some(feature) = &params.feature
            && color.is_some()
            && part.feature(feature).is_none()
        {
            return Err(no_feature(feature));
        }
        let (part_color, feature_colors, face_colors) = match &params.configuration {
            Some(id) => {
                let c = configuration_mut(part, id)?;
                (&mut c.color, &mut c.feature_colors, &mut c.face_colors)
            }
            None => (
                &mut part.color,
                &mut part.feature_colors,
                &mut part.face_colors,
            ),
        };
        if let Some(face) = face {
            put(face_colors, face, color);
        } else if let Some(feature) = &params.feature {
            put(feature_colors, feature.to_string(), color);
        } else {
            *part_color = color;
        }
        Ok(Done {})
    })
}
