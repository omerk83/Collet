//! `builtin/edge_flange`: a wall bent up from a straight edge of a sheet (SolidWorks' Edge
//! Flange).
//!
//! ```json
//! {"edge": [{"edge": ["f_b/cap-end", "f_b/side/e_a1"]}], "length": "20 mm", "angle": "90 deg"}
//! ```
//!
//! - `edge` is one straight edge between a face of the sheet and its cut side. The flange
//!   bends towards the face the edge belongs to: an edge of the top face bends up, the edge
//!   below it bends down. `reverse: yes` bends the other way.
//! - `angle` is how far the wall turns from flat, more than 0 and less than 180 degrees.
//! - `length` is measured along the flange from where the outer faces would meet
//!   (`length_from: inner_sharp` from where the inner faces would).
//! - `position`: `material_inside` (the default: nothing sticks out past the edge),
//!   `material_outside` (the flange's inner face starts at the edge) or `bend_outside` (the
//!   bend starts at the edge). The first two trim the sheet back along the edge.
//! - `radius` overrides the sheet's inside bend radius.
//!
//! The flange runs the whole length of the edge.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::edge_wall::{Shape, across, attach, drawn, picked, sides};
use crate::fields::{choice, expression, only, ordered};
use crate::sheet::{of_part, or_default, positive};

const KEYS: [&str; 7] = [
    "edge",
    "length",
    "angle",
    "radius",
    "position",
    "length_from",
    "reverse",
];
const POSITIONS: [&str; 3] = ["material_inside", "material_outside", "bend_outside"];
const FROM: [&str; 2] = ["outer_sharp", "inner_sharp"];
const YES_NO: [&str; 2] = ["no", "yes"];

/// The type's name.
pub(crate) const TYPE: &str = "builtin/edge_flange";

/// The edge flange feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct EdgeFlange;

pub(crate) struct Definition {
    edge: Vec<Selection>,
    pub(crate) length: String,
    pub(crate) angle: String,
    pub(crate) radius: Option<String>,
    pub(crate) position: String,
    pub(crate) from_outer: bool,
    pub(crate) reverse: bool,
}

pub(crate) fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let edge = match definition.get("edge") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("edge[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) | None => return Err("edge: pick an edge".to_owned()),
        Some(_) => return Err("edge: expected a list of edge selections".to_owned()),
    };
    let radius = or_default(definition, "radius", "")?;
    Ok(Definition {
        edge,
        length: expression(definition, "length")?,
        angle: or_default(definition, "angle", "90 deg")?,
        radius: (!radius.is_empty()).then_some(radius),
        position: choice(definition, "position", &POSITIONS, POSITIONS[0])?.to_owned(),
        from_outer: choice(definition, "length_from", &FROM, FROM[0])? == FROM[0],
        reverse: choice(definition, "reverse", &YES_NO, "no")? == "yes",
    })
}

impl FeatureKind for EdgeFlange {
    fn type_name(&self) -> &str {
        "builtin/edge_flange"
    }

    fn label(&self) -> &str {
        "Edge flange"
    }

    fn params(&self) -> Vec<Param> {
        let choice = |key: &str, label: &str, help: &str, list: &[&str]| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Choice {
                    options: list.iter().map(|w| (*w).to_owned()).collect(),
                    default: list[0].to_owned(),
                },
            )
            .optional()
        };
        vec![
            Param::new(
                "edge",
                "Edge",
                "A straight edge of the sheet. The flange bends towards the face it is picked on.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            ),
            Param::new(
                "length",
                "Flange length",
                "Measured along the flange from the virtual sharp.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            ),
            Param::new(
                "angle",
                "Flange angle",
                "How far the flange turns from flat.",
                ParamKind::Angle {
                    default: "90 deg".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "radius",
                "Bend radius",
                "Inside radius. Empty: the sheet's.",
                ParamKind::Length {
                    default: String::new(),
                },
            )
            .optional(),
            choice(
                "position",
                "Flange position",
                "Material inside the edge, material outside it, or the bend starting at it.",
                &POSITIONS,
            ),
            choice(
                "length_from",
                "Length from",
                "The outer or the inner virtual sharp.",
                &FROM,
            ),
            choice(
                "reverse",
                "Reverse direction",
                "Bend the other way.",
                &YES_NO,
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let Some(mut sheet) = of_part(api)? else {
            return Err(FeatureError::invalid(
                "an edge flange needs a base flange before it",
            ));
        };
        if let Some(radius) = &d.radius {
            sheet.radius = positive(api, "radius", radius)?;
        }
        let angle = api.angle(&d.angle)?;
        if !(angle > 1e-6 && angle < std::f64::consts::PI - 1e-6) {
            return Err(FeatureError::invalid(format!(
                "angle: `{}` must be more than 0 deg and less than 180 deg",
                d.angle
            )));
        }
        let length = positive(api, "length", &d.length)?;

        let item = picked(api, &d.edge)?;
        let edge = api.flat_edge(item)?;
        let (face, cut) = sides(&edge, sheet.thickness)?;
        let (plane, run) = across(&edge, cut.normal, face.normal)?;

        // From the start of the bend to the virtual sharps, measured along the outer and
        // the inner face.
        let half = (angle / 2.0).tan();
        let (outer, inner) = ((sheet.radius + sheet.thickness) * half, sheet.radius * half);
        // Reversed, the outer and inner faces are the other way up from the picked face,
        // but outer is still the larger radius.
        let straight = length - if d.from_outer { outer } else { inner };
        if straight <= 1e-9 {
            return Err(FeatureError::invalid(format!(
                "length: the bend alone takes {:.3} mm; make the flange longer",
                if d.from_outer { outer } else { inner }
            )));
        }
        let shape = Shape {
            sheet,
            angle,
            start: match d.position.as_str() {
                "material_inside" => -outer,
                "material_outside" => -inner,
                _ => 0.0,
            },
            straight,
            reverse: d.reverse,
        };
        let sketch = drawn(feature, plane);
        attach(api, &sketch, &shape, edge.body, run)
    }
}
