//! `builtin/hem`: the edge of a sheet folded back on itself (SolidWorks' Hem).
//!
//! ```json
//! {"edge": [{"edge": {"between": ["f_b/cap-end", "f_b/side/e_a1"]}}], "type": "open",
//!  "length": "8 mm", "gap": "1 mm"}
//! ```
//!
//! - `edge` is one straight edge of the sheet; the hem folds over towards the face the edge is
//!   on (`reverse: yes` the other way).
//! - `type`: `closed` (folded flat, a gap of 0.1 mm), `open` (with `gap` between the faces) or
//!   `rolled` (a curl of inside `radius` turning `angle`, from 180 to 300 degrees).
//! - `length` (closed and open) is measured from the outermost point of the fold.
//! - `position`: `material_inside` (the default: nothing sticks out past the edge) or
//!   `bend_outside` (the fold starts at the edge).

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::edge_wall::{Shape, across, attach, drawn, picked, sides};
use crate::fields::{choice, only, ordered};
use crate::sheet::{of_part, or_default, positive};

const KEYS: [&str; 8] = [
    "edge", "type", "length", "gap", "radius", "angle", "position", "reverse",
];
const TYPES: [&str; 3] = ["closed", "open", "rolled"];
const POSITIONS: [&str; 2] = ["material_inside", "bend_outside"];
const YES_NO: [&str; 2] = ["no", "yes"];
/// A closed hem keeps this much air, so that both faces stay faces of one solid.
const CLOSED_GAP: f64 = 0.1;

/// The hem feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hem;

struct Definition {
    edge: Vec<Selection>,
    kind: String,
    length: String,
    gap: String,
    radius: String,
    angle: String,
    outside: bool,
    reverse: bool,
}

fn read(definition: &Object) -> Result<Definition, String> {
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
    Ok(Definition {
        edge,
        kind: choice(definition, "type", &TYPES, "open")?.to_owned(),
        length: or_default(definition, "length", "8 mm")?,
        gap: or_default(definition, "gap", "1 mm")?,
        radius: or_default(definition, "radius", "2 mm")?,
        angle: or_default(definition, "angle", "270 deg")?,
        outside: choice(definition, "position", &POSITIONS, POSITIONS[0])? == POSITIONS[1],
        reverse: choice(definition, "reverse", &YES_NO, "no")? == "yes",
    })
}

impl FeatureKind for Hem {
    fn type_name(&self) -> &str {
        "builtin/hem"
    }

    fn label(&self) -> &str {
        "Hem"
    }

    fn params(&self) -> Vec<Param> {
        let choice = |key: &str, label: &str, help: &str, list: &[&str], default: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Choice {
                    options: list.iter().map(|w| (*w).to_owned()).collect(),
                    default: default.to_owned(),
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
            .optional()
        };
        vec![
            Param::new(
                "edge",
                "Edge",
                "A straight edge of the sheet. The hem folds towards the face it is picked on.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            ),
            choice(
                "type",
                "Hem type",
                "Closed, open or rolled.",
                &TYPES,
                "open",
            ),
            length(
                "length",
                "Length",
                "From the outermost point of the fold.",
                "8 mm",
            )
            .when("type", &["closed", "open"]),
            length("gap", "Gap", "Air between the two faces.", "1 mm").when("type", &["open"]),
            length("radius", "Radius", "Inside radius of the curl.", "2 mm")
                .when("type", &["rolled"]),
            Param::new(
                "angle",
                "Angle",
                "How far the curl turns, 180 to 300 degrees.",
                ParamKind::Angle {
                    default: "270 deg".to_owned(),
                },
            )
            .optional()
            .when("type", &["rolled"]),
            choice(
                "position",
                "Hem position",
                "Material inside the edge, or the fold starting at it.",
                &POSITIONS,
                POSITIONS[0],
            ),
            choice(
                "reverse",
                "Reverse direction",
                "Fold the other way.",
                &YES_NO,
                "no",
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
            return Err(FeatureError::invalid("a hem needs a base flange before it"));
        };
        let rolled = d.kind == "rolled";
        let angle = if rolled {
            sheet.radius = positive(api, "radius", &d.radius)?;
            let angle = api.angle(&d.angle)?;
            let (low, high) = (std::f64::consts::PI, 300.0_f64.to_radians());
            if !(angle >= low - 1e-9 && angle <= high + 1e-9) {
                return Err(FeatureError::invalid(format!(
                    "angle: `{}` must be from 180 deg to 300 deg",
                    d.angle
                )));
            }
            angle
        } else {
            let gap = if d.kind == "closed" {
                CLOSED_GAP
            } else {
                positive(api, "gap", &d.gap)?
            };
            sheet.radius = gap / 2.0;
            std::f64::consts::PI
        };
        let fold = sheet.radius + sheet.thickness;
        let straight = if rolled {
            0.0
        } else {
            let length = positive(api, "length", &d.length)?;
            if length <= fold {
                return Err(FeatureError::invalid(format!(
                    "length: the fold alone takes {fold:.3} mm; make the hem longer"
                )));
            }
            length - fold
        };

        let item = picked(api, &d.edge)?;
        let edge = api.flat_edge(item)?;
        let (face, cut) = sides(&edge, sheet.thickness)?;
        let (plane, run) = across(&edge, cut.normal, face.normal)?;
        let shape = Shape {
            sheet,
            angle,
            start: if d.outside { 0.0 } else { -fold },
            straight,
            reverse: d.reverse,
        };
        let sketch = drawn(feature, plane);
        attach(api, &sketch, &shape, edge.body, run)
    }
}
