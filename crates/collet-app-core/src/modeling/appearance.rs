//! Which colour each body and face is drawn in (ADR-0040). A face's own colour wins over the
//! colour of the feature that made it, then the body's, the part's and the material's.
//! Also the values of the custom properties, for the report.

use collet_core::Scope as _;
use collet_core::shown::Shown;
use collet_doc::{AnyName, ParameterValues, Part, Project, TopoName, parameter_values};
use serde_json::{Value, json};

use super::{DisplayBody, parse_colour};

/// Gives `body`, the body `key` of `part`, its colours and visibility.
pub(super) fn apply(body: &mut DisplayBody, part: &Part, key: &str) {
    body.hidden = part.bodies.get(key).is_some_and(|l| l.hidden);
    body.colour = body_colour(part, key);
    body.face_colours = Vec::new();
    if part.face_colors.is_empty() && part.feature_colors.is_empty() {
        return;
    }
    let colours: Vec<Option<[f32; 3]>> = body
        .faces
        .iter()
        .map(|face| face_colour(part, face_name(&face.reference)?.as_ref()))
        .collect();
    if colours.iter().any(Option::is_some) {
        body.face_colours = colours;
    }
}

/// The colour of the body `key` as a whole: its own, else the part's, else its material's.
pub(crate) fn body_colour(part: &Part, key: &str) -> Option<[f32; 3]> {
    part.bodies
        .get(key)
        .and_then(|l| l.color.as_deref())
        .or(part.color.as_deref())
        .or_else(|| part.material_of(key)?.color.as_deref())
        .and_then(parse_colour)
}

fn face_name(reference: &serde_json::Value) -> Option<Box<TopoName>> {
    match collet_doc::Selection::from_json(reference).ok()? {
        collet_doc::Selection::Ref {
            name: AnyName::Face(name),
            ..
        } => Some(Box::new(name)),
        _ => None,
    }
}

/// The colour of the face called `name`: its own, or the one it had before it was split into
/// pieces, else its feature's.
pub(crate) fn face_colour(part: &Part, name: &TopoName) -> Option<[f32; 3]> {
    let whole = || {
        let mut whole = name.clone();
        whole.piece.take()?;
        part.face_colors.get(&whole.to_string())
    };
    part.face_colors
        .get(&name.to_string())
        .or_else(whole)
        .or_else(|| part.feature_colors.get(&name.feature.to_string()))
        .and_then(|c| parse_colour(c))
}

/// The custom properties of `part`, each with what it `shown`s: the value itself, or what its
/// expression (`=...`) comes to, or why it has no value (`error`).
pub(crate) fn properties(project: &Project, part: &Part) -> Vec<Value> {
    let values = parameter_values(project, Some(part));
    part.properties
        .iter()
        .map(|p| {
            let mut row = json!({"name": p.name, "value": p.value,
                                 "type": p.kind.as_deref().unwrap_or("text")});
            match p.value.strip_prefix('=') {
                None => row["shown"] = json!(p.value),
                Some(expr) => match evaluate(expr, &values, Shown(project.units.length)) {
                    Ok(text) => row["shown"] = json!(text),
                    Err(why) => row["error"] = json!(why),
                },
            }
            row
        })
        .collect()
}

/// `expr` over the part's parameters as text: lengths in the document's unit, angles in
/// degrees.
fn evaluate(expr: &str, values: &ParameterValues, shown: Shown) -> Result<String, String> {
    let scope = |name: &str| values.get(name);
    let expr = collet_core::Expr::parse(expr).map_err(|e| e.to_string())?;
    let q = expr.eval(&scope).map_err(|e| e.to_string())?;
    let stored = match q.dim.to_string().as_str() {
        "length" => "mm",
        "area" => "mm²",
        "volume" => "mm³",
        _ => "",
    };
    let (value, unit) = if q.dim.to_string() == "angle" {
        (q.value.to_degrees(), " deg".to_owned())
    } else {
        let (factor, symbol) = shown.factor(stored);
        let space = if symbol.is_empty() { "" } else { " " };
        (q.value / factor, format!("{space}{symbol}"))
    };
    let rounded = (value * 1e6).round() / 1e6;
    Ok(format!("{rounded}{unit}"))
}
