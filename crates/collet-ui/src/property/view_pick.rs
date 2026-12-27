//! Clicking a sketch or a plane in the 3D view while a panel is open, as in SolidWorks: a
//! plane box takes a datum, a reference plane or a sketch; a profile takes a sketch.

use serde_json::{Value, json};

use super::{Editing, ParamKind};
use crate::Model;

/// True for an input that stands for a plane and so takes datums, planes and sketches.
fn takes_planes(key: &str) -> bool {
    matches!(key, "plane" | "neutral")
}

impl Editing {
    /// The picking input, if it takes planes.
    pub(crate) fn plane_input(&self) -> Option<usize> {
        let index = self.picking?;
        let param = self.kind.params.get(index)?;
        (matches!(param.kind, ParamKind::Select { .. }) && takes_planes(&param.key))
            .then_some(index)
    }

    /// The entries of the plane input, for the view to light.
    pub(crate) fn plane_entries(&self) -> &[Value] {
        self.plane_input()
            .and_then(|i| self.values[i].as_array())
            .map_or(&[], Vec::as_slice)
    }

    /// The inputs that take a whole sketch, in the panel's order.
    fn profiles(&self) -> Vec<usize> {
        let profile = |(_, p): &(usize, &super::Param)| p.kind == ParamKind::Profile;
        self.kind
            .params
            .iter()
            .enumerate()
            .filter(profile)
            .filter(|(_, p)| self.shown(p))
            .map(|(i, _)| i)
            .collect()
    }

    /// True if a click on a sketch in the view means something to this panel.
    pub(crate) fn takes_sketches(&self) -> bool {
        match self.picking {
            Some(_) => self.plane_input().is_some(),
            None => !self.profiles().is_empty(),
        }
    }

    /// True if `sketch` is what an input already holds, so that clicks on it pick regions.
    pub(crate) fn holds_sketch(&self, sketch: &str) -> bool {
        self.picking.is_none()
            && self
                .profiles()
                .iter()
                .any(|i| self.values[*i]["sketch"] == sketch)
    }

    /// Takes a sketch clicked in the view: a plane input gets its plane; else the first
    /// empty profile input gets the sketch, or the first one when none is empty.
    fn take_sketch(&mut self, sketch: &str) {
        if let Some(index) = self.plane_input() {
            self.take_plane(index, json!({"plane": sketch}));
            return;
        }
        if !self.sketches.iter().any(|(id, _)| id == sketch) {
            return;
        }
        let profiles = self.profiles();
        let empty = profiles
            .iter()
            .find(|i| self.values[**i]["sketch"].as_str().is_none());
        if let Some(index) = empty.or(profiles.first()).copied() {
            self.set_profile(index, sketch);
            self.picks_changed();
        }
    }

    /// Puts `sketch` in the profile input at `index`. Regions belong to the sketch they
    /// were chosen in, and so do lines.
    pub(super) fn set_profile(&mut self, index: usize, sketch: &str) {
        let key = self.kind.params[index].key.clone();
        self.values[index] = json!({"sketch": sketch});
        for (at, other) in self.kind.params.clone().iter().enumerate() {
            if matches!(&other.kind, ParamKind::SketchLine { profile } if *profile == key) {
                self.values[at] = Value::Null;
            }
        }
        self.choose_only_centerline();
    }

    /// A plane input takes one plane, except a reference plane's, whose kinds take two:
    /// there a click adds the plane or takes it out again.
    fn take_plane(&mut self, index: usize, entry: Value) {
        let mut entries = self.values[index].as_array().cloned().unwrap_or_default();
        if self.kind.type_name == "builtin/plane" {
            match entries.iter().position(|e| *e == entry) {
                Some(at) => {
                    entries.remove(at);
                }
                None => entries.push(entry),
            }
        } else {
            entries = vec![entry];
        }
        self.values[index] = Value::Array(entries);
    }
}

impl Model {
    /// Gives the plane input that is picking the datum or plane clicked in the view.
    pub(crate) fn pick_panel_plane(&mut self, entry: Value) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let Some(index) = editing.plane_input() else {
            return;
        };
        editing.take_plane(index, entry);
        self.after_view_pick(index);
    }

    /// Gives the panel the sketch clicked in the view.
    pub(crate) fn pick_panel_sketch(&mut self, sketch: &str) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let plane = editing.plane_input();
        editing.take_sketch(sketch);
        if let Some(index) = plane {
            self.after_view_pick(index);
        }
    }

    /// The picks of the view and the entries of the input agree again: what is on screen
    /// stays selected only if the input still holds it.
    fn after_view_pick(&mut self, index: usize) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let entries = editing.values[index]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let kept = |named: &crate::view3d::Named| entries.contains(&named.reference);
        self.selection.items.retain(kept);
        editing.others = entries
            .iter()
            .filter(|e| !self.selection.items.iter().any(|n| n.reference == **e))
            .cloned()
            .collect();
        editing.picks_changed();
        self.revision += 1;
    }
}
