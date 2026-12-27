//! `builtin/combine`: add, subtract or intersect whole bodies of the part (12-5a).
//!
//! ```json
//! {"operation": "add", "bodies": [{"face": "f_x1/cap-end"}, {"face": "f_x2/cap-end"}]}
//! {"operation": "subtract", "main": [{"face": "f_x1/cap-end"}], "bodies": [{"face": "f_x2/cap-end"}]}
//! ```
//!
//! As in SolidWorks' Combine, `operation` is `add` (the default), `subtract` or `common`. A
//! body is picked by any of its faces, tagged with its body when the part has several
//! (ADR-0022). `add` and `common` work on `bodies` (two or more); `subtract` takes `bodies`
//! away from the one body in `main`, which `add` and `common` ignore. The result takes the
//! place and the looks of `main`, or of the first body picked; the other bodies are used up.

use crate::bodies::{self, picks};
use crate::fields::{choice, only, ordered};
use collet_doc::{Feature, Object, Selection};
use collet_rebuild::{BoolOp, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};

/// The combine feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Combine;

const KEYS: [&str; 3] = ["operation", "main", "bodies"];
const OPERATIONS: [&str; 3] = ["add", "subtract", "common"];

struct Definition {
    op: BoolOp,
    main: Vec<Selection>,
    bodies: Vec<Selection>,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let op = match choice(definition, "operation", &OPERATIONS, "add")? {
        "subtract" => BoolOp::Subtract,
        "common" => BoolOp::Intersect,
        _ => BoolOp::Union,
    };
    let main = if op == BoolOp::Subtract {
        picks(definition, "main")?
    } else {
        Vec::new()
    };
    Ok(Definition {
        op,
        main,
        bodies: picks(definition, "bodies")?,
    })
}

impl FeatureKind for Combine {
    fn type_name(&self) -> &str {
        "builtin/combine"
    }

    fn label(&self) -> &str {
        "Combine"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "operation",
                "Operation",
                "Add the bodies together, subtract them from a main body, or keep what they \
                 have in common.",
                ParamKind::Choice {
                    options: OPERATIONS.map(str::to_owned).to_vec(),
                    default: "add".to_owned(),
                },
            )
            .optional(),
            bodies::param(
                "main",
                "Main body",
                "A face of the body to take the others away from.",
            )
            .when("operation", &["subtract"]),
            bodies::param(
                "bodies",
                "Bodies",
                "A face of each body to add, take away or intersect.",
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let mut tools = bodies::resolve(api, "bodies", &d.bodies)?;
        let target = if d.op == BoolOp::Subtract {
            let main = bodies::resolve(api, "main", &d.main)?;
            let [main] = main[..] else {
                return Err(FeatureError::invalid("main: pick one body"));
            };
            if tools.contains(&main) {
                return Err(FeatureError::invalid(
                    "bodies: the main body cannot be subtracted from itself",
                ));
            }
            main
        } else {
            if tools.len() < 2 {
                return Err(FeatureError::invalid("bodies: pick two or more bodies"));
            }
            tools.remove(0)
        };
        match d.op {
            BoolOp::Union => {
                if api.boolean(d.op, target, &tools)?.len() != 1 {
                    return Err(FeatureError::invalid(
                        "the bodies do not all touch, so they cannot be added into one",
                    ));
                }
            }
            BoolOp::Subtract => {
                if api.boolean(d.op, target, &tools)?.is_empty() {
                    return Err(FeatureError::invalid(
                        "nothing would be left of the main body",
                    ));
                }
            }
            // The kernel's intersect with several tools keeps what is in any of them, so
            // what all the bodies share is found one body at a time.
            BoolOp::Intersect => {
                let mut left = vec![target];
                for tool in tools {
                    let [one] = left[..] else {
                        return Err(FeatureError::invalid(
                            "the first bodies share several separate pieces; combine two at \
                             a time",
                        ));
                    };
                    left = api.boolean(d.op, one, &[tool])?;
                    if left.is_empty() {
                        return Err(FeatureError::invalid("the bodies do not overlap"));
                    }
                }
            }
        }
        Ok(())
    }
}
