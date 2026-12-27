//! What a sketch edit tool would do, drawn before the click (WP7 of the tool-previews plan):
//! Offset shows the copy and its side, Mirror the mirrored copy, Trim the piece that goes
//! (red) and what stays, Fillet the arc.
//!
//! The preview is the real command run on a copy of the working document and read back:
//! there is no second implementation of the tools to keep in step. Nothing is recorded and
//! no id is taken from the document's source.

use collet_app_core::Session;
use eframe::egui;
use serde_json::{Value, json};

use super::edit::{Edit, Editing};
use super::entities_of;
use super::geometry::{Geom, Shape};

/// How a drawn piece is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// New: yellow, as added material is in the 3D preview.
    Added,
    /// Going: red.
    Cut,
    /// Staying, changed by the tool: drawn over the red.
    Kept,
}

/// A piece of the preview.
#[derive(Debug, Clone, PartialEq)]
pub struct Ghost {
    /// Where it is.
    pub geom: Geom,
    /// How it is shown.
    pub mark: Mark,
}

/// The command the tool would run now, if it has what it needs.
fn command(
    editing: &Editing,
    hovered: Option<&str>,
    raw: Option<glam::DVec2>,
    shapes: &[Shape],
) -> Option<(&'static str, Value)> {
    let over = hovered
        .and_then(|h| entities_of(&[h.to_owned()]).pop())
        .filter(|id| shapes.iter().any(|s| s.id == *id));
    match editing.edit {
        Edit::Offset if !editing.picks.is_empty() => Some((
            "sketch.offset",
            json!({"entities": editing.picks, "distance": editing.amount.trim(),
                   "reverse": editing.reverse}),
        )),
        Edit::Mirror if editing.line_next => {
            let line = over.filter(|id| !editing.picks.contains(id))?;
            let is_line = shapes
                .iter()
                .any(|s| s.id == line && matches!(s.geom, Geom::Line(..)));
            is_line.then(|| {
                (
                    "sketch.mirror",
                    json!({"entities": editing.picks, "about": line}),
                )
            })
        }
        Edit::Trim => {
            let (entity, at) = (over?, raw?);
            Some(("sketch.trim", json!({"entity": entity, "at": [at.x, at.y]})))
        }
        Edit::Fillet if editing.picks.len() == 1 => {
            let second = over.filter(|id| !editing.picks.contains(id))?;
            Some((
                "sketch.fillet",
                json!({"entities": [editing.picks[0], second],
                       "radius": editing.amount.trim()}),
            ))
        }
        _ => None,
    }
}

/// The sketch `sketch` of part `part` in `snapshot`, as shapes.
fn shapes_in(snapshot: &collet_app_core::Snapshot, part: &str, sketch: &str) -> Option<Vec<Shape>> {
    let feature = snapshot
        .project
        .parts()
        .filter(|p| p.id.as_str() == part)
        .flat_map(|p| p.features.iter())
        .find(|f| f.id.as_str() == sketch)?;
    let entities = feature.definition.get("entities")?.as_array()?;
    Some(entities.iter().filter_map(Shape::from_json).collect())
}

/// What the tool in use would draw and cut, from the shapes as they are now.
pub(crate) fn ghosts(
    session: Option<&Session>,
    part: &str,
    sketch: &str,
    editing: &Editing,
    hovered: Option<&str>,
    raw: Option<glam::DVec2>,
    shapes: &[Shape],
) -> Vec<Ghost> {
    let (Some(session), Some((name, mut params))) =
        (session, command(editing, hovered, raw, shapes))
    else {
        return Vec::new();
    };
    params["part"] = json!(part);
    params["sketch"] = json!(sketch);
    let Some(after) = session
        .preview_command(name, params)
        .and_then(|snapshot| shapes_in(&snapshot, part, sketch))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for old in shapes {
        match after.iter().find(|s| s.id == old.id) {
            None => found.push(Ghost {
                geom: old.geom.clone(),
                mark: Mark::Cut,
            }),
            Some(new) if new.geom != old.geom => {
                found.push(Ghost {
                    geom: old.geom.clone(),
                    mark: Mark::Cut,
                });
                found.push(Ghost {
                    geom: new.geom.clone(),
                    mark: Mark::Kept,
                });
            }
            Some(_) => {}
        }
    }
    for new in &after {
        if !shapes.iter().any(|s| s.id == new.id) {
            found.push(Ghost {
                geom: new.geom.clone(),
                mark: if editing.edit == Edit::Trim {
                    Mark::Kept
                } else {
                    Mark::Added
                },
            });
        }
    }
    found
}

/// The colour of a mark: yellow and red as the 3D preview has them.
pub(crate) fn colour(mark: Mark, dark: bool, weak: egui::Color32) -> egui::Color32 {
    let rgb = |table: [[f32; 3]; 2]| {
        let [r, g, b] = table[usize::from(dark)].map(|c| (c * 255.0).round() as u8);
        egui::Color32::from_rgb(r, g, b)
    };
    match mark {
        Mark::Added => rgb(crate::view3d::ADDED_TINT),
        Mark::Cut => rgb(crate::view3d::REMOVED_TINT),
        Mark::Kept => weak,
    }
}
