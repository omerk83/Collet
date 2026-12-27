//! Picking and the preview together (round 8, R8-4). As SolidWorks' PropertyManager, the
//! selection box that takes picks stays active, so there is no "Done picking": while an
//! input picks, the view keeps showing (and picking from) the model in front of the feature,
//! and the preview of the picks as they stand is drawn over it, see-through and not
//! pickable. A failed preview keeps the picks and says why in the panel.

use collet_app_core::DisplayBody;

use super::{Editing, EntityKind};
use crate::Model;

/// The words of a picking input's button: the same whether it is the active one or not;
/// the active one is drawn highlighted.
pub(super) fn words(entity: EntityKind, faces_too: bool) -> String {
    match (entity, faces_too) {
        (EntityKind::Edge, true) => "Pick edges or faces".to_owned(),
        _ => format!("Pick {}", super::plural(entity)),
    }
}

impl Editing {
    /// How many entries the picking input holds.
    pub fn picks(&self) -> usize {
        self.picking
            .and_then(|index| self.values.get(index))
            .and_then(|value| value.as_array())
            .map_or(0, Vec::len)
    }

    /// Notes that the picks changed. A pick is a decision, not typing, so nothing rests:
    /// the preview of the picks as they stand is built in the same frame, and a build on its
    /// way is cancelled by the next pick (WP2 of the tool-preview plan).
    pub(super) fn picks_changed(&mut self) {
        self.typed_at = None;
    }
}

impl Model {
    /// The feature whose faces are all of the overlay that is drawn, when it is the preview
    /// of the picks (ghosts are drawn whole).
    pub fn overlay_made(&self) -> Option<&str> {
        if self.ghosts().is_some() {
            return None;
        }
        self.editing.as_ref()?.made.as_deref()
    }

    /// The preview to draw over the model while an input picks: the last build of the picks
    /// that worked. Empty when nothing picks (the view then shows the
    /// preview itself), when Preview is off, and while the feature does not build, so that a
    /// failed preview leaves the model as it is and the panel says why.
    pub fn overlay_bodies(&self) -> &[DisplayBody] {
        if let Some(ghosts) = self.ghosts() {
            return ghosts;
        }
        let Some(editing) = &self.editing else {
            return &[];
        };
        let ready = editing.picking.is_some()
            && self.preview.on()
            && editing.problem.is_none()
            && !editing.failed;
        match &editing.good {
            Some(good) if ready => good,
            _ => &[],
        }
    }
}

impl Model {
    /// What the 3D view says about the preview, if anything: that it is being built, or why
    /// it is not there. Missing inputs are not a failure (the panel lists them); a refused
    /// command or a build that failed is.
    pub fn preview_status(&self) -> Option<crate::view3d::PreviewStatus> {
        use crate::view3d::PreviewStatus;
        let editing = self.editing.as_ref().filter(|_| self.preview.on())?;
        let refused = editing.problem.is_some() && editing.definition().is_ok();
        if editing.failed || refused {
            // In the panel's words: names, not stored ids.
            let message = editing
                .problem
                .clone()
                .or_else(|| {
                    let build = editing.build.as_deref()?;
                    Some(super::words::plain(build, &editing.kind.params))
                })
                .unwrap_or_else(|| "The feature does not build.".to_owned());
            let message = crate::names::readable(self, &message);
            // The pick the failure is most likely about: the first one still on screen.
            let anchor = editing
                .picking
                .and_then(|_| self.selection.items.first().cloned());
            return Some(PreviewStatus::Failed { message, anchor });
        }
        editing.building().then_some(PreviewStatus::Building)
    }
}
