//! `dimension_part`: every size of a drawing's part dimensioned in one call. A slow model
//! spends its whole time placing them one at a time, and misses the positions of holes.
//! What it adds are ordinary dimensions (`dimension.add_many`), one undo step.

use collet_app_core::Session;
use serde_json::{Value, json};

use crate::Tool;
use crate::drawing::{Read, Size, Tabled, coverage, drawing_of, sizes, tabled, tables_of};

/// The tool.
pub(crate) fn tool() -> Tool {
    Tool {
        name: "dimension_part".into(),
        description: "Dimensions the drawing's part in one step: every named size and hole \
                      position the views show, each once. Call it after the views are placed, \
                      then drawing_check."
            .into(),
        input_schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "drawing": {"type": "string", "description": "The drawing, by id or name, if there are several."},
            },
        }),
        mutating: true,
    }
}

/// What the drawing's dimensions read, with the ids of those in `of`.
fn reads(session: &mut Session, drawing: &str) -> Result<Vec<(String, Read)>, String> {
    let found = drawing_of(session, Some(drawing))?;
    let read = session.dimensions(&found.id)?;
    Ok(read
        .iter()
        .map(|r| {
            let record = found.dimensions.iter().find(|d| d.id == r.id);
            let read = Read {
                kind: r.kind.clone(),
                value: r.value,
                reference: record.is_some_and(|d| d.text.reference),
                anchors: record
                    .map(|d| d.anchors.iter().map(|a| a.anchor.clone()).collect())
                    .unwrap_or_default(),
            };
            (r.id.to_string(), read)
        })
        .collect())
}

fn add(session: &mut Session, drawing: &str, many: Vec<Value>) -> Result<Vec<String>, String> {
    if many.is_empty() {
        return Ok(Vec::new());
    }
    let done = session
        .execute(
            "dimension.add_many",
            json!({"drawing": drawing, "dimensions": many}),
        )
        .map_err(|e| e.to_string())?;
    Ok(done["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect())
}

/// Keeps those of `added` that `wanted` says yes to, given what is kept so far and the
/// new one, and deletes the rest.
fn prune(
    session: &mut Session,
    drawing: &str,
    added: &[String],
    mut wanted: impl FnMut(&[&Read], &Read) -> bool,
) -> Result<usize, String> {
    let all = reads(session, drawing)?;
    let mut kept: Vec<&Read> = all
        .iter()
        .filter(|(id, _)| !added.contains(id))
        .map(|(_, r)| r)
        .collect();
    let mut count = 0;
    let mut gone = Vec::new();
    for (id, read) in all.iter().filter(|(id, _)| added.contains(id)) {
        if read.value.is_some() && wanted(&kept, read) {
            kept.push(read);
            count += 1;
        } else {
            gone.push(id);
        }
    }
    for id in gone {
        session
            .execute(
                "dimension.delete",
                json!({"drawing": drawing, "dimension": id}),
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(count)
}

fn covered(
    (sizes, table): (&[Size], &Tabled),
    reads: &[&Read],
    more: Option<&Read>,
) -> (Vec<String>, Vec<String>) {
    let copy = |r: &Read| Read {
        kind: r.kind.clone(),
        value: r.value,
        reference: r.reference,
        anchors: r.anchors.clone(),
    };
    let all: Vec<Read> = reads.iter().copied().chain(more).map(copy).collect();
    let (_, missing, doubled) = coverage(sizes, &all, table);
    (missing, doubled)
}

/// From each straight edge to each circle's centre of every view: across from an upright
/// edge, up from a level one. Where a named size is a hole's position, one of these says it.
fn positions(session: &mut Session, drawing: &str) -> Result<Vec<Value>, String> {
    let found = drawing_of(session, Some(drawing))?;
    let mut out = Vec::new();
    for view in &found.views {
        let targets = session.view_targets(&found.id, &view.id)?;
        let centres = targets
            .iter()
            .filter(|t| t.anchor.anchor.starts_with("centre "));
        for centre in centres {
            let edges = targets
                .iter()
                .filter(|t| t.shape == "line" && t.anchor.anchor.starts_with("edge "));
            for edge in edges {
                let [a, b] = edge.points[..] else { continue };
                let kind = if (a[0] - b[0]).abs() < 1e-6 {
                    "horizontal"
                } else if (a[1] - b[1]).abs() < 1e-6 {
                    "vertical"
                } else {
                    continue;
                };
                out.push(json!({"view": view.id, "kind": kind,
                    "anchors": [&edge.anchor, &centre.anchor]}));
            }
        }
    }
    Ok(out)
}

/// Runs the tool inside the transaction open on `session`.
pub(crate) fn run(session: &mut Session, arguments: &Value) -> Result<Value, String> {
    let drawing = drawing_of(session, arguments["drawing"].as_str())?;
    if drawing.views.is_empty() {
        return Err("the drawing has no views yet: view_add_standard first".to_owned());
    }
    let mut of_parts: Vec<Size> = Vec::new();
    let mut seen = Vec::new();
    for view in &drawing.views {
        let shown = session.sheet_part(&view.source)?;
        for (components, project, id) in &shown.parts {
            if !components.is_empty() {
                return Err("dimension_part is for the drawing of one part".to_owned());
            }
            if let Some(part) = project.part(id)
                && !seen.contains(&part.name)
            {
                seen.push(part.name.clone());
                of_parts.extend(sizes(project, part));
            }
        }
    }
    let id = drawing.id.to_string();
    // What a hole table already says needs no dimension.
    let table = tabled(&tables_of(session, &drawing)?);
    let of = (of_parts.as_slice(), &table);

    // The model's own dimensions, without those that say a size a second time.
    let own = session.model_dimensions(&drawing.id, None)?;
    let own = own
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let added = add(session, &id, own)?;
    let mut count = prune(session, &id, &added, |kept, new| {
        covered(of, kept, Some(new)).1 == covered(of, kept, None).1
    })?;

    // Then the sizes still missing, where a hole's position says one.
    let have = reads(session, &id)?;
    let have: Vec<&Read> = have.iter().map(|(_, r)| r).collect();
    if !covered(of, &have, None).0.is_empty() {
        let candidates = positions(session, &id)?;
        let added = add(session, &id, candidates)?;
        count += prune(session, &id, &added, |kept, new| {
            let before = covered(of, kept, None);
            let after = covered(of, kept, Some(new));
            after.0 != before.0 && after.1 == before.1
        })?;
    }
    let left = reads(session, &id)?;
    let left: Vec<&Read> = left.iter().map(|(_, r)| r).collect();
    Ok(json!({"added": count, "still_missing": covered(of, &left, None).0}))
}
