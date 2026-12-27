//! Placing holes by clicking a face, as SolidWorks' Hole Wizard does on its Positions tab:
//! the face gets a sketch with the point tool ready, and leaving that sketch opens the Hole
//! panel again, with what was chosen before and the new points.

use serde_json::{Map, Value, json};

use super::Editing;
use crate::Model;
use crate::sketch::tools::Tool;

/// The words the Positions tab shows while a click on a face places holes.
pub(super) const HINT: &str = "Click a face to place holes on it.";

/// What the Positions tab says after a click on a face that no sketch can lie on.
pub(super) const FLAT: &str = "Holes need a flat face. Click a flat one.";

/// A Hole panel that waits for its points to be drawn.
#[derive(Debug, Clone)]
pub(crate) struct Placing {
    sketch: String,
    /// The inputs as they were when the face was clicked.
    seed: Map<String, Value>,
}

impl Editing {
    /// True for a new hole whose Positions tab still has no point to drill at.
    pub(super) fn wants_face(&self) -> bool {
        self.kind.type_name == "builtin/hole"
            && self.hole_positions
            && self.original.is_none()
            && super::holes::point_count(self).is_none_or(|n| n == 0)
    }
}

impl Model {
    /// If the new hole waits for a face and one is picked: closes the panel and starts the
    /// sketch of its points on that face.
    pub(super) fn place_holes(&mut self) {
        let Some(editing) = self.editing.as_ref().filter(|e| e.wants_face()) else {
            return;
        };
        let [face] = &self.selection.items[..] else {
            return;
        };
        if face.kind != collet_viewport::Kind::Face || face.part != editing.part {
            return;
        }
        let (part, plane) = (face.part.clone(), face.reference.clone());
        let seed: Map<String, Value> = editing
            .kind
            .params
            .iter()
            .zip(&editing.values)
            .filter(|(param, _)| param.key != "points")
            .filter(|(_, value)| value.as_str().is_some_and(|text| !text.is_empty()))
            .map(|(param, value)| (param.key.clone(), value.clone()))
            .collect();
        self.finish(false);
        self.sketch_on(&part, plane);
        let Some(editor) = &mut self.sketch.editor else {
            // No sketch lies on that face: the panel comes back as it was, and says why.
            self.start_create("builtin/hole", &seed);
            if let Some(editing) = &mut self.editing {
                editing.hole_positions = true;
                editing.flat_needed = true;
            }
            return;
        };
        let sketch = editor.sketch.clone();
        crate::sketch::use_drawing(self, Tool::Point);
        self.placing = Some(Placing { sketch, seed });
    }

    /// Called when a sketch is left: if it holds the points of a waiting hole, and was kept,
    /// the Hole panel opens on them.
    pub(crate) fn finish_placing(&mut self, sketch: &str, kept: bool) {
        let Some(placing) = self.placing.take_if(|p| p.sketch == sketch) else {
            return;
        };
        if kept {
            let mut seed = placing.seed;
            seed.insert("points".to_owned(), json!({"sketch": sketch}));
            self.start_create("builtin/hole", &seed);
        }
    }
}
