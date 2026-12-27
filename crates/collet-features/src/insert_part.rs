//! `builtin/insert_part`: the bodies of another part of the project, as SolidWorks'
//! Insert > Part. The link is live (ADR-0036): an edit of the source part rebuilds this one.
//!
//! ```json
//! {"part": "d_x1", "dx": "50 mm"}
//! ```
//!
//! `mirror` (`XY`, `XZ` or `YZ`) first reflects them in that plane of this part, which makes
//! the opposite-hand part; the link stays live.
//!
//! `part` is the id of another part of the project. Its bodies are added as that part is
//! built up to its rollback bar, moved by `dx`, `dy`, `dz` (0 when left out); Move/Copy Body
//! turns them. Sketches, planes and parameters of the source are not brought in.

use collet_core::DocId;
use collet_doc::{Feature, Object};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Transform};

use crate::fields::{choice, expression, only, ordered, string};

/// The insert part feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct InsertPart;

const KEYS: [&str; 5] = ["part", "dx", "dy", "dz", "mirror"];
const MIRRORS: [&str; 4] = ["none", "XY", "XZ", "YZ"];

/// The part, how far to move it, and the normal of the plane to reflect it in.
type Definition = (DocId, [String; 3], Option<[f64; 3]>);

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let text = string(definition, "part")?;
    let part = text
        .parse()
        .map_err(|_| format!("part: `{text}` is not a part id"))?;
    let by = |key: &str| {
        if definition.contains_key(key) {
            expression(definition, key)
        } else {
            Ok("0".to_owned())
        }
    };
    let normal = match choice(definition, "mirror", &MIRRORS, "none")? {
        "XY" => Some([0.0, 0.0, 1.0]),
        "XZ" => Some([0.0, 1.0, 0.0]),
        "YZ" => Some([1.0, 0.0, 0.0]),
        _ => None,
    };
    Ok((part, [by("dx")?, by("dy")?, by("dz")?], normal))
}

impl FeatureKind for InsertPart {
    fn type_name(&self) -> &str {
        "builtin/insert_part"
    }

    fn label(&self) -> &str {
        "Insert Part"
    }

    fn source_parts(&self, feature: &Feature) -> Vec<DocId> {
        read(&feature.definition)
            .map(|(part, _, _)| vec![part])
            .unwrap_or_default()
    }

    fn params(&self) -> Vec<Param> {
        let length = |key: &str, label: &str| {
            Param::new(
                key,
                label,
                "How far to move the inserted bodies.",
                ParamKind::Length {
                    default: "0".to_owned(),
                },
            )
            .optional()
        };
        vec![
            Param::new(
                "part",
                "Part",
                "The part of this project whose bodies are inserted.",
                ParamKind::Part,
            ),
            length("dx", "ΔX"),
            length("dy", "ΔY"),
            length("dz", "ΔZ"),
            Param::new(
                "mirror",
                "Opposite hand",
                "Reflect the inserted bodies in this plane, before moving them.",
                ParamKind::Choice {
                    options: MIRRORS.iter().map(|m| (*m).to_owned()).collect(),
                    default: MIRRORS[0].to_owned(),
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
        let (part, by, mirror) = read(&feature.definition).map_err(FeatureError::invalid)?;
        let mut shift = [0.0; 3];
        for (length, expr) in shift.iter_mut().zip(&by) {
            *length = api.length(expr)?;
        }
        let bodies = api.insert_part(&part)?;
        if bodies.is_empty() {
            return Err(FeatureError::invalid("the inserted part has no bodies"));
        }
        for mut body in bodies {
            api.add_body(body)?;
            if let Some(normal) = mirror {
                let reflect = Transform::mirror([0.0; 3], normal)
                    .ok_or_else(|| FeatureError::invalid("mirror: no plane"))?;
                body = api.move_body(body, &reflect)?;
            }
            if shift != [0.0; 3] {
                api.move_body(body, &Transform::translation(shift))?;
            }
        }
        Ok(())
    }
}
