//! The model's edges and vertices in the sketch editor (R8-11, ADR-0025).
//!
//! While no drawing tool is in use the view also picks the model's edges and vertices. A
//! click on one that is not over a sketch entity makes a reference entity for it, silently,
//! and then does what the click was for: Convert Entities makes geometry that stays on it,
//! Smart Dimension takes it as a pick, and with nothing active it is selected, so that
//! relations and dimensions can name it. As in SolidWorks, picking an edge of the model
//! while dimensioning is how a sketch is tied to the model.

use glam::DVec2;
use serde_json::json;

use super::edit::Edit;
use super::{Editor, Shape, dimension};
use crate::Model;
use crate::view3d::Named;

/// True while the view picks the model's edges and vertices for the sketch.
pub(crate) fn picking(editor: &Editor) -> bool {
    editor.drawing.is_none()
        && editor.typing.is_none()
        && editor.dragging.is_none()
        && editor
            .editing
            .as_ref()
            .is_none_or(|editing| matches!(editing.edit, Edit::Convert | Edit::Intersect))
}

/// True while the tool in use takes faces (Intersection Curve) rather than edges.
fn takes_faces(editor: &Editor) -> bool {
    editor
        .editing
        .as_ref()
        .is_some_and(|editing| editing.edit == Edit::Intersect)
}

/// What the view may pick for the sketch: edges and vertices, or faces for Intersection
/// Curve.
pub(crate) fn filter(editor: &Editor) -> collet_viewport::Filter {
    let faces = takes_faces(editor);
    collet_viewport::Filter {
        faces,
        edges: !faces,
        vertices: !faces,
        planes: false,
        axes: false,
        sketches: false,
    }
}

/// Takes what the view picked this frame, leaving nothing behind.
pub(crate) fn take_click(editor: &mut Editor) -> Option<Named> {
    let clicked = std::mem::take(&mut editor.model_pick.items).pop();
    let faces = takes_faces(editor);
    clicked.filter(|named| (named.kind == collet_viewport::Kind::Face) == faces)
}

impl Model {
    /// A click on the model's edge or vertex `named` (which becomes a `kind`) at sketch point
    /// `at`, while `convert` (the Convert Entities tool) or `dimensioning` (Smart Dimension) is
    /// in use, or neither.
    pub fn click_on_model(
        &mut self,
        named: &Named,
        kind: Option<&'static str>,
        at: DVec2,
        shapes: &[Shape],
        ctrl: bool,
    ) {
        let Some(kind) = kind else {
            self.say(
                "A sketch can follow straight edges, arcs, circles and vertices, and the line \
                 or circle where a plane or cylinder crosses it; this is something else.",
                true,
            );
            return;
        };
        if Model::is_neighbour(named) {
            self.pick_neighbour(named, kind, at, shapes, ctrl);
            return;
        }
        let Some(done) = self.sketch_command(
            "sketch.add_reference",
            json!({"of": named.reference, "kind": kind}),
        ) else {
            return;
        };
        let Some(id) = done["entity"].as_str().map(str::to_owned) else {
            return;
        };
        self.use_reference(id, at, shapes, ctrl);
    }

    /// What the click on the model was for, once the reference entity `id` stands.
    pub(crate) fn use_reference(&mut self, id: String, at: DVec2, shapes: &[Shape], ctrl: bool) {
        let unit = self.length_unit();
        let Some(editor) = self.sketch.editor.as_mut() else {
            return;
        };
        if editor
            .editing
            .as_ref()
            .is_some_and(|e| matches!(e.edit, Edit::Convert | Edit::Intersect))
        {
            if self
                .sketch_command("sketch.convert_entities", json!({"references": [id]}))
                .is_some()
            {
                self.say("Converted: the new geometry stays on the model.", false);
            }
        } else if editor.dimensioning.is_some() {
            dimension::click(editor, Some(id), at, shapes, unit);
        } else if ctrl {
            editor.selected.push(id);
        } else {
            editor.selected = vec![id];
        }
    }
}
