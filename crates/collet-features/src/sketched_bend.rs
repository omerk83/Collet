//! `builtin/sketched_bend`: a flat sheet bent along a line drawn on it (SolidWorks' Sketched
//! Bend).
//!
//! ```json
//! {"profile": {"sketch": "f_7kq2m9xa"}, "angle": "90 deg"}
//! ```
//!
//! - The sketch is one straight line across the sheet, drawn on a face of it. The bend is
//!   centred on the line and goes towards that face (`reverse: yes` the other way). The
//!   side to the right of the line, seen from the face, moves (`move: left` the other).
//! - `radius` overrides the sheet's inside bend radius.
//!
//! The flat pattern is the sheet as it was before the bend.

use collet_doc::{Feature, Object};
use collet_rebuild::{Axis, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Transform};

use crate::edge_wall::Shape;
use crate::fields::{choice, only, ordered};
use crate::sheet::{of_part, or_default, positive};
use crate::sheet_line::{frame, read_line, replace_strip};

const KEYS: [&str; 5] = ["profile", "angle", "radius", "move", "reverse"];
const SIDES: [&str; 2] = ["right", "left"];
const YES_NO: [&str; 2] = ["no", "yes"];

/// The sketched bend feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct SketchedBend;

struct Definition {
    line: collet_core::FeatureId,
    angle: String,
    radius: Option<String>,
    left: bool,
    reverse: bool,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let radius = or_default(definition, "radius", "")?;
    Ok(Definition {
        line: read_line(definition)?,
        angle: or_default(definition, "angle", "90 deg")?,
        radius: (!radius.is_empty()).then_some(radius),
        left: choice(definition, "move", &SIDES, SIDES[0])? == SIDES[1],
        reverse: choice(definition, "reverse", &YES_NO, "no")? == "yes",
    })
}

impl FeatureKind for SketchedBend {
    fn type_name(&self) -> &str {
        "builtin/sketched_bend"
    }

    fn label(&self) -> &str {
        "Sketched bend"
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
                "profile",
                "Bend line",
                "A sketch of one line across the sheet, drawn on a face of it.",
                ParamKind::Profile,
            ),
            Param::new(
                "angle",
                "Bend angle",
                "How far the moving side turns.",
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
                "move",
                "Side that moves",
                "Seen along the line from the face it is drawn on.",
                &SIDES,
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
                "a sketched bend needs a base flange before it",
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
        let frame = frame(api, &d.line, d.left)?;
        // The flat length the bend takes, centred on the line.
        let width = angle * (sheet.radius + sheet.k_factor * sheet.thickness);
        let shape = Shape {
            sheet,
            angle,
            start: -width / 2.0,
            straight: 0.0,
            reverse: d.reverse,
        };
        // The moving side turns about the bend's axis: first back to where the bend starts.
        let axis_height = if d.reverse {
            -sheet.thickness - sheet.radius
        } else {
            sheet.radius
        };
        let plane = frame.plane;
        let turn = if d.reverse { -angle } else { angle };
        let axis = Axis {
            origin: plane.point([-width / 2.0, axis_height], 0.0),
            dir: plane.normal,
        };
        let spin = Transform::rotation(&axis, turn)
            .ok_or_else(|| FeatureError::kernel("a bend without an axis"))?;
        let back = [
            -width * plane.x[0],
            -width * plane.x[1],
            -width * plane.x[2],
        ];
        let shifted = spin.direction(back);
        let motion = Transform {
            rotation: spin.rotation,
            translation: std::array::from_fn(|k| spin.translation[k] + shifted[k]),
        };
        replace_strip(
            api,
            feature,
            &frame,
            sheet,
            width,
            shape.outline()?,
            &motion,
        )
    }
}
