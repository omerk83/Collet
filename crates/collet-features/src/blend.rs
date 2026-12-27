//! `builtin/fillet` and `builtin/chamfer`: round or bevel edges.
//!
//! ```json
//! {"edges": [{"edge": {"between": ["f_p03hz1vd/side/e_a1", "f_p03hz1vd/side/e_a2"]}}],
//!  "radius": "2 mm"}
//! {"edges": [{"query": {"edges_of": {"face": "f_p03hz1vd/cap-end"}}}], "distance": "1 mm"}
//! ```
//!
//! `edges` is a list of selections; each may be one edge or a query that yields edges. A
//! picked face stands for all its edges. An edge that no longer exists is reported on the
//! feature; the feature still builds with the edges that are left, and fails only when none
//! is.
//!
//! A fillet may round a second set of edges to a different radius (`edges2` and `radius2`):
//! SolidWorks' multiple radius fillet. A chamfer is equal-distance (`style` `equal`, the
//! default and what older files are), two distances (`two_distances` with `distance2`), or
//! a distance and an angle (`distance_angle` with `angle`).

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    BodyRef, ChamferSpec, Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind,
};
use serde_json::Value;

use crate::fields::{choice, expression, only, ordered};

/// The fillet feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fillet;

/// The chamfer feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Chamfer;

const FILLET_KEYS: [&str; 4] = ["edges", "radius", "edges2", "radius2"];
const CHAMFER_KEYS: [&str; 5] = ["edges", "style", "distance", "distance2", "angle"];
const STYLES: [&str; 3] = ["equal", "two_distances", "distance_angle"];

pub(crate) fn selections(definition: &Object, key: &str) -> Result<Vec<Selection>, String> {
    match definition.get(key) {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("{key}[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>(),
        Some(_) => Err(format!("{key}: expected a list of at least one selection")),
        None => Err(format!("{key}: missing")),
    }
}

fn optional_selections(definition: &Object, key: &str) -> Result<Option<Vec<Selection>>, String> {
    if definition.contains_key(key) {
        selections(definition, key).map(Some)
    } else {
        Ok(None)
    }
}

fn optional_expression(definition: &Object, key: &str) -> Result<Option<String>, String> {
    if definition.contains_key(key) {
        expression(definition, key).map(Some)
    } else {
        Ok(None)
    }
}

pub(crate) fn positive(
    api: &mut dyn ModelingApi,
    key: &str,
    expr: &str,
) -> Result<f64, FeatureError> {
    let value = api.length(expr)?;
    if value <= 0.0 {
        return Err(FeatureError::invalid(format!(
            "{key}: `{expr}` is {value} mm; it must be more than zero"
        )));
    }
    Ok(value)
}

/// The edges the selections stand for now.
pub(crate) fn resolve_edges(
    api: &mut dyn ModelingApi,
    key: &str,
    selections: &[Selection],
) -> Result<Vec<(BodyRef, Entity)>, FeatureError> {
    let mut edges = Vec::new();
    let mut lost = 0;
    for (i, selection) in selections.iter().enumerate() {
        let selected = api.select(selection)?;
        lost += selected.lost;
        for item in selected.items {
            if !matches!(item.1, Entity::Edge(_)) {
                return Err(FeatureError::invalid(format!(
                    "{key}[{i}]: this selects something that is not an edge"
                )));
            }
            edges.push(item);
        }
    }
    edges.sort();
    edges.dedup();
    if edges.is_empty() {
        return Err(FeatureError::lost(format!(
            "{key}: none of the selected edges exists any more"
        )));
    }
    if lost > 0 {
        api.warn(format!(
            "{key}: {lost} selected edge(s) no longer exist and were left out"
        ));
    }
    Ok(edges)
}

fn edge_params() -> Param {
    Param::new(
        "edges",
        "Edges",
        "The edges to work on. A picked face stands for all its edges.",
        ParamKind::Select {
            entity: EntityKind::Edge,
            faces_too: true,
        },
    )
}

fn read_fillet(definition: &Object) -> Result<FilletDef, String> {
    only(definition, &FILLET_KEYS, "")?;
    let edges = selections(definition, "edges")?;
    let radius = expression(definition, "radius")?;
    let edges2 = optional_selections(definition, "edges2")?;
    let radius2 = optional_expression(definition, "radius2")?;
    // The panel writes the default radius 2 even when there is no second set, the same
    // way it writes thickness on a solid extrude. Ignore it until edges2 is set.
    if edges2.is_some() && radius2.is_none() {
        return Err("radius2: missing (edges2 is set)".to_owned());
    }
    Ok(FilletDef {
        edges,
        radius,
        edges2,
        radius2,
    })
}

struct FilletDef {
    edges: Vec<Selection>,
    radius: String,
    edges2: Option<Vec<Selection>>,
    radius2: Option<String>,
}

impl FeatureKind for Fillet {
    fn type_name(&self) -> &str {
        "builtin/fillet"
    }

    fn label(&self) -> &str {
        "Fillet"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            edge_params(),
            Param::new(
                "radius",
                "Radius",
                "The radius of the rounding.",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            ),
            Param::new(
                "edges2",
                "Edges 2",
                "A second set of edges, rounded to radius 2 (SolidWorks' multiple radius).",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: true,
                },
            )
            .optional(),
            Param::new(
                "radius2",
                "Radius 2",
                "The radius of the second set of edges.",
                ParamKind::Length {
                    default: "1 mm".to_owned(),
                },
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read_fillet(&definition)?;
        Ok(ordered(definition, &FILLET_KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read_fillet(&feature.definition).map_err(FeatureError::invalid)?;
        let first = resolve_edges(api, "edges", &d.edges)?;
        let radius = positive(api, "radius", &d.radius)?;
        let Some(edges2) = d.edges2.as_ref() else {
            return api.fillet(&first, radius);
        };
        let second = resolve_edges(api, "edges2", edges2)?;
        let radius2 = positive(
            api,
            "radius2",
            d.radius2
                .as_deref()
                .ok_or_else(|| FeatureError::invalid("radius2: missing"))?,
        )?;
        let mut each = Vec::with_capacity(first.len() + second.len());
        each.extend(first.into_iter().map(|e| (e, radius)));
        each.extend(second.into_iter().map(|e| (e, radius2)));
        api.fillet_each(&each)
    }
}

fn read_chamfer(definition: &Object) -> Result<ChamferDef, String> {
    only(definition, &CHAMFER_KEYS, "")?;
    let edges = selections(definition, "edges")?;
    let distance = expression(definition, "distance")?;
    let distance2 = optional_expression(definition, "distance2")?;
    let angle = optional_expression(definition, "angle")?;
    // The panel writes distance 2 and angle at their defaults on a new equal chamfer.
    // Style is what chooses; extra keys are ignored until then.
    let style = choice(definition, "style", &STYLES, "equal")?.to_owned();
    match style.as_str() {
        "equal" => {}
        "two_distances" => {
            if distance2.is_none() {
                return Err("distance2: missing (style is two_distances)".to_owned());
            }
            if angle.is_some() {
                return Err("angle: not used when style is two_distances".to_owned());
            }
        }
        "distance_angle" => {
            if angle.is_none() {
                return Err("angle: missing (style is distance_angle)".to_owned());
            }
            if distance2.is_some() {
                return Err("distance2: not used when style is distance_angle".to_owned());
            }
        }
        _ => unreachable!("choice already checked style"),
    }
    Ok(ChamferDef {
        edges,
        style,
        distance,
        distance2,
        angle,
    })
}

struct ChamferDef {
    edges: Vec<Selection>,
    style: String,
    distance: String,
    distance2: Option<String>,
    angle: Option<String>,
}

impl FeatureKind for Chamfer {
    fn type_name(&self) -> &str {
        "builtin/chamfer"
    }

    fn label(&self) -> &str {
        "Chamfer"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        vec![
            edge_params(),
            Param::new(
                "style",
                "Style",
                "Equal distance on both faces, two distances, or a distance and an angle.",
                ParamKind::Choice {
                    options: words(&STYLES),
                    default: STYLES[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "distance",
                "Distance",
                "How far the bevel reaches from the edge. Equal: on both faces. Two distances: \
                 the first face of the edge. Distance and angle: the face the angle is measured \
                 from.",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            ),
            Param::new(
                "distance2",
                "Distance 2",
                "Two distances: how far the bevel reaches on the other face of the edge.",
                ParamKind::Length {
                    default: "1 mm".to_owned(),
                },
            )
            .optional()
            .when("style", &["two_distances"]),
            Param::new(
                "angle",
                "Angle",
                "Distance and angle: the angle from the first face, less than 90 degrees.",
                ParamKind::Angle {
                    default: "45 deg".to_owned(),
                },
            )
            .optional()
            .when("style", &["distance_angle"]),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read_chamfer(&definition)?;
        Ok(ordered(definition, &CHAMFER_KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read_chamfer(&feature.definition).map_err(FeatureError::invalid)?;
        let edges = resolve_edges(api, "edges", &d.edges)?;
        let distance = positive(api, "distance", &d.distance)?;
        match d.style.as_str() {
            "equal" => api.chamfer(&edges, distance),
            "two_distances" => {
                let second = positive(
                    api,
                    "distance2",
                    d.distance2
                        .as_deref()
                        .ok_or_else(|| FeatureError::invalid("distance2: missing"))?,
                )?;
                let spec = ChamferSpec::TwoDistances(distance, second);
                let each: Vec<_> = edges.into_iter().map(|e| (e, spec)).collect();
                api.chamfer_each(&each)
            }
            "distance_angle" => {
                let angle = api.angle(
                    d.angle
                        .as_deref()
                        .ok_or_else(|| FeatureError::invalid("angle: missing"))?,
                )?;
                if !(angle > 0.0 && angle < std::f64::consts::FRAC_PI_2) {
                    return Err(FeatureError::invalid(
                        "angle: must be more than 0 and less than 90 degrees",
                    ));
                }
                let spec = ChamferSpec::DistanceAngle(distance, angle);
                let each: Vec<_> = edges.into_iter().map(|e| (e, spec)).collect();
                api.chamfer_each(&each)
            }
            _ => unreachable!("check already accepted the style"),
        }
    }
}
