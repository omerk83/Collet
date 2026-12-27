//! `builtin/move_body`: move or copy whole bodies, as SolidWorks' Move/Copy Body.
//!
//! ```json
//! {"bodies": [{"face": "f_x1/cap-end"}], "dx": "30 mm", "rz": "90 deg"}
//! {"bodies": [{"face": "f_x1/cap-end"}], "copy": "yes", "count": "3", "dx": "30 mm"}
//! ```
//!
//! A body is picked by any of its faces (ADR-0022). The body is turned by `rx`, then `ry`,
//! then `rz` about axes parallel to X, Y and Z through the point `cx`, `cy`, `cz`, and then
//! moved by `dx`, `dy`, `dz`; all are 0 when left out. With `copy` = `yes` the bodies stay
//! and `count` copies are added, copy number `i` moved `i` times over.

use collet_doc::{Feature, Object, Selection};
use collet_rebuild::{
    Axis, BodyRef, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Transform,
};

use crate::bodies::{self, picks};
use crate::fields::{choice, expression, only, ordered};

/// The move/copy body feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveBody;

const KEYS: [&str; 12] = [
    "bodies", "copy", "count", "dx", "dy", "dz", "rx", "ry", "rz", "cx", "cy", "cz",
];
const YES_NO: [&str; 2] = ["no", "yes"];
/// The most copies of one body.
const MOST_COPIES: f64 = 200.0;

struct Definition {
    bodies: Vec<Selection>,
    copy: bool,
    count: String,
    by: [String; 3],
    turn: [String; 3],
    about: [String; 3],
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let copy = choice(definition, "copy", &YES_NO, "no")? == "yes";
    let or = |key: &str, default: &str| {
        if definition.contains_key(key) {
            expression(definition, key)
        } else {
            Ok(default.to_owned())
        }
    };
    let three = |keys: [&str; 3]| -> Result<[String; 3], String> {
        Ok([or(keys[0], "0")?, or(keys[1], "0")?, or(keys[2], "0")?])
    };
    Ok(Definition {
        bodies: picks(definition, "bodies")?,
        copy,
        count: or("count", "1")?,
        by: three(["dx", "dy", "dz"])?,
        turn: three(["rx", "ry", "rz"])?,
        about: three(["cx", "cy", "cz"])?,
    })
}

/// The motion `first` followed by `then`.
fn after(first: &Transform, then: &Transform) -> Transform {
    let mut rotation = [[0.0; 3]; 3];
    for (i, row) in rotation.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3)
                .map(|k| then.rotation[i][k] * first.rotation[k][j])
                .sum();
        }
    }
    Transform {
        rotation,
        translation: then.point(first.translation),
    }
}

fn motion(d: &Definition, api: &mut dyn ModelingApi) -> Result<Transform, FeatureError> {
    let mut by = [0.0; 3];
    let mut about = [0.0; 3];
    for i in 0..3 {
        by[i] = api.length(&d.by[i])?;
        about[i] = api.length(&d.about[i])?;
    }
    let mut all = Transform::IDENTITY;
    for (i, expr) in d.turn.iter().enumerate() {
        let angle = api.angle(expr)?;
        if angle == 0.0 {
            continue;
        }
        let mut dir = [0.0; 3];
        dir[i] = 1.0;
        let axis = Axis { origin: about, dir };
        let turn = Transform::rotation(&axis, angle)
            .ok_or_else(|| FeatureError::invalid("the axis has no length"))?;
        all = after(&all, &turn);
    }
    Ok(after(&all, &Transform::translation(by)))
}

impl FeatureKind for MoveBody {
    fn type_name(&self) -> &str {
        "builtin/move_body"
    }

    fn label(&self) -> &str {
        "Move/Copy Body"
    }

    fn params(&self) -> Vec<Param> {
        let length = |key: &str, label: &str, help: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Length {
                    default: "0".to_owned(),
                },
            )
            .optional()
        };
        let angle = |key: &str, label: &str| {
            Param::new(
                key,
                label,
                "A turn about an axis parallel to this one, through the rotation origin.",
                ParamKind::Angle {
                    default: "0".to_owned(),
                },
            )
            .optional()
        };
        vec![
            bodies::param("bodies", "Bodies", "A face of each body to move or copy."),
            Param::new(
                "copy",
                "Copy",
                "Keep the picked bodies and add moved copies.",
                ParamKind::Choice {
                    options: YES_NO.map(str::to_owned).to_vec(),
                    default: "no".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "count",
                "Number of copies",
                "Each copy is moved once more than the one before.",
                ParamKind::Number {
                    default: "1".to_owned(),
                },
            )
            .optional()
            .when("copy", &["yes"]),
            length("dx", "ΔX", "How far to move along X."),
            length("dy", "ΔY", "How far to move along Y."),
            length("dz", "ΔZ", "How far to move along Z."),
            angle("rx", "Turn about X"),
            angle("ry", "Turn about Y"),
            angle("rz", "Turn about Z"),
            length("cx", "Origin X", "The point the turns are about."),
            length("cy", "Origin Y", "The point the turns are about."),
            length("cz", "Origin Z", "The point the turns are about."),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let step = motion(&d, api)?;
        let picked: Vec<BodyRef> = bodies::resolve(api, "bodies", &d.bodies)?;
        if !d.copy {
            for body in picked {
                api.move_body(body, &step)?;
            }
            return Ok(());
        }
        let count = api.number(&d.count)?;
        if !(1.0..=MOST_COPIES).contains(&count) || count.fract() != 0.0 {
            return Err(FeatureError::invalid(format!(
                "count: expected a whole number from 1 to {MOST_COPIES}"
            )));
        }
        for body in picked {
            let mut moved = step;
            for i in 1..=count as u32 {
                api.copy_body(body, &moved, [i, 0])?;
                moved = after(&moved, &step);
            }
        }
        Ok(())
    }
}
