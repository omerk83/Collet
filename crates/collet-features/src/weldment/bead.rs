//! `builtin/weld_bead`: a cosmetic weld bead (SolidWorks' Weld Bead): where a joint is welded
//! and how big the weld is. It adds no geometry; the window marks its edges.
//!
//! ```json
//! {"edges": [<edge selection>], "weld_size": "3 mm"}
//! ```
//!
//! - `edges`: the edges that are welded, by name.
//! - `weld_size`: the leg of the weld.

use collet_doc::{EntityKind, Feature, Object};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};

use crate::blend::{positive, resolve_edges, selections};
use crate::fields::{expression, only, ordered};

/// The weld bead feature's type.
pub const BEAD_TYPE: &str = "builtin/weld_bead";

/// The cosmetic weld bead feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct WeldBead;

const KEYS: [&str; 2] = ["edges", "weld_size"];

fn read(definition: &Object) -> Result<(Vec<collet_doc::Selection>, String), String> {
    only(definition, &KEYS, "")?;
    Ok((
        selections(definition, "edges")?,
        expression(definition, "weld_size")?,
    ))
}

impl FeatureKind for WeldBead {
    fn type_name(&self) -> &str {
        BEAD_TYPE
    }

    fn label(&self) -> &str {
        "Weld bead"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "edges",
                "Edges",
                "The edges that are welded.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            ),
            Param::new(
                "weld_size",
                "Weld size",
                "The leg of the weld. Recorded only: no material is added.",
                ParamKind::Length {
                    default: "3 mm".to_owned(),
                },
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (edges, size) = read(&feature.definition).map_err(FeatureError::invalid)?;
        positive(api, "weld_size", &size)?;
        resolve_edges(api, "edges", &edges)?;
        Ok(())
    }
}
