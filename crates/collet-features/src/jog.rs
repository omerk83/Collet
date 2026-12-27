//! `builtin/jog`: a step in a sheet, two bends along a line drawn on it (SolidWorks' Jog).
//!
//! ```json
//! {"profile": {"sketch": "f_7kq2m9xa"}, "offset": "10 mm"}
//! ```
//!
//! - The sketch is one straight line across the sheet, drawn on a face of it; the jog is
//!   centred on it and steps towards that face (`reverse: yes` the other way). The side to
//!   the right of the line, seen from the face, moves (`move: left` the other).
//! - `offset` is how far the face moves. `angle` (90 degrees) is that of both bends;
//!   `radius` overrides the sheet's inside bend radius.
//!
//! The flat pattern is the sheet as it was before the jog, so the far end comes closer.

use collet_doc::{Feature, Object};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Transform};
use collet_sketch::Segment;

use crate::fields::{choice, only, ordered};
use crate::sheet::{Sheet, arc, line, of_part, or_default, positive};
use crate::sheet_line::{frame, read_line, replace_strip};

const KEYS: [&str; 6] = ["profile", "offset", "angle", "radius", "move", "reverse"];
const SIDES: [&str; 2] = ["right", "left"];
const YES_NO: [&str; 2] = ["no", "yes"];

/// The jog feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Jog;

struct Definition {
    line: collet_core::FeatureId,
    offset: String,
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
        offset: or_default(definition, "offset", "10 mm")?,
        angle: or_default(definition, "angle", "90 deg")?,
        radius: (!radius.is_empty()).then_some(radius),
        left: choice(definition, "move", &SIDES, SIDES[0])? == SIDES[1],
        reverse: choice(definition, "reverse", &YES_NO, "no")? == "yes",
    })
}

/// The two bends and the straight between them, drawn across the line.
struct Step {
    sheet: Sheet,
    angle: f64,
    straight: f64,
    /// Where the first bend starts.
    start: f64,
    reverse: bool,
}

impl Step {
    /// The outline: the face the line is on is `y = 0`, the material `-t <= y <= 0`.
    fn outline(&self) -> Result<Vec<Segment>, FeatureError> {
        let Sheet {
            thickness: t,
            radius: r,
            ..
        } = self.sheet;
        let (sin, cos) = self.angle.sin_cos();
        let (s, x0, outer) = (self.straight, self.start, r + t);
        // Reversed, the picture is mirrored about the middle of the sheet.
        let at = |p: (f64, f64)| {
            if self.reverse {
                [p.0, -t - p.1]
            } else {
                [p.0, p.1]
            }
        };
        let ccw = !self.reverse;
        let first = (x0, r);
        let around = |radius: f64| (x0 + radius * sin, r - radius * cos);
        let along = |p: (f64, f64)| (p.0 + s * cos, p.1 + s * sin);
        let (in1, out1) = (around(r), around(outer));
        let (in2, out2) = (along(in1), along(out1));
        // The second bend's axis is below the face; the face turns about it at `r + t`.
        let second = (in2.0 + outer * sin, in2.1 - outer * cos);
        let in3 = (second.0, second.1 + outer);
        let out3 = (second.0, second.1 + r);
        let mut segments = vec![
            arc("e_inbend", at(first), at((x0, 0.0)), at(in1), ccw)?,
            line("e_in", at(in1), at(in2))?,
            arc("e_inbend2", at(second), at(in2), at(in3), !ccw)?,
            line("e_end", at(in3), at(out3))?,
            arc("e_outbend2", at(second), at(out3), at(out2), ccw)?,
            line("e_out", at(out2), at(out1))?,
            arc("e_outbend", at(first), at(out1), at((x0, -t)), !ccw)?,
            line("e_root", at((x0, -t)), at((x0, 0.0)))?,
        ];
        if s <= 1e-9 {
            segments.retain(|seg| !["e_in", "e_out"].contains(&seg.entity.as_str()));
        }
        Ok(segments)
    }
}

impl FeatureKind for Jog {
    fn type_name(&self) -> &str {
        "builtin/jog"
    }

    fn label(&self) -> &str {
        "Jog"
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
                "Jog line",
                "A sketch of one line across the sheet, drawn on a face of it.",
                ParamKind::Profile,
            ),
            Param::new(
                "offset",
                "Offset distance",
                "How far the face steps.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            ),
            Param::new(
                "angle",
                "Jog angle",
                "The angle of both bends, up to 90 degrees.",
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
                "Step the other way.",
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
            return Err(FeatureError::invalid("a jog needs a base flange before it"));
        };
        if let Some(radius) = &d.radius {
            sheet.radius = positive(api, "radius", radius)?;
        }
        let angle = api.angle(&d.angle)?;
        if !(angle > 1e-6 && angle <= std::f64::consts::FRAC_PI_2 + 1e-9) {
            return Err(FeatureError::invalid(format!(
                "angle: `{}` must be more than 0 deg and no more than 90 deg",
                d.angle
            )));
        }
        let offset = positive(api, "offset", &d.offset)?;
        let (sin, cos) = angle.sin_cos();
        let both = (2.0 * sheet.radius + sheet.thickness) * (1.0 - cos);
        if offset < both - 1e-9 {
            return Err(FeatureError::invalid(format!(
                "offset: two bends alone step {both:.3} mm; make the offset larger"
            )));
        }
        let straight = ((offset - both) / sin).max(0.0);
        let frame = frame(api, &d.line, d.left)?;
        // The flat length the jog takes, centred on the line.
        let width = 2.0 * angle * (sheet.radius + sheet.k_factor * sheet.thickness) + straight;
        let step = Step {
            sheet,
            angle,
            straight,
            start: -width / 2.0,
            reverse: d.reverse,
        };
        let advance = (2.0 * sheet.radius + sheet.thickness) * sin + straight * cos;
        let up = if d.reverse { -offset } else { offset };
        let (x, y) = (frame.plane.x, frame.plane.y());
        let shift = advance - width;
        let motion = Transform {
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            translation: std::array::from_fn(|k| shift * x[k] + up * y[k]),
        };
        replace_strip(api, feature, &frame, sheet, width, step.outline()?, &motion)
    }
}
