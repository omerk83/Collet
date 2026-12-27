//! The pattern's inputs that the plain fields do not cover (block 5, task 11-2): a direction
//! or axis picked from the model, and the list of skipped instances.

use eframe::egui;
use serde_json::{Value, json};

use super::Editing;
use crate::Model;

/// True for an input that takes one direction or axis picked from the model.
pub(super) fn is_direction(key: &str) -> bool {
    matches!(key, "reference" | "reference2")
}

impl Model {
    /// Gives the direction input that is picking the reference axis `id`, clicked in the
    /// view. False if no direction is being picked.
    pub(crate) fn pick_direction_axis(&mut self, id: &str) -> bool {
        let Some(editing) = &mut self.editing else {
            return false;
        };
        let Some(index) = editing.picking else {
            return false;
        };
        if !is_direction(&editing.kind.params[index].key) {
            return false;
        }
        let entry = json!({"plane": id});
        editing.others = vec![entry.clone()];
        editing.values[index] = Value::Array(vec![entry]);
        editing.picks_changed();
        self.selection.items.clear();
        self.revision += 1;
        true
    }
}

/// The skipped instances, each with a button that brings it back.
pub(super) fn skip_list(ui: &mut egui::Ui, editing: &mut Editing, index: usize) {
    ui.vertical(|ui| {
        let mut entries = editing.values[index]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if entries.is_empty() {
            ui.weak("None: click a dot in the view");
        }
        let mut remove = None;
        for (position, entry) in entries.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("Remove").clicked() {
                    remove = Some(position);
                }
                ui.label(instance_text(entry));
            });
        }
        if let Some(position) = remove {
            entries.remove(position);
            editing.values[index] = Value::Array(entries);
            editing.picks_changed();
        }
    });
}

/// The words for one skipped copy: `Instance 3`, or `Instance 2, 1` in a grid.
fn instance_text(entry: &Value) -> String {
    match entry.as_array().map(Vec::as_slice) {
        Some([i, j]) => format!("Instance {i}, {j}"),
        _ => format!("Instance {entry}"),
    }
}

/// Whether the panel shows input `key`: a pattern shows only what its kind uses, and the
/// second direction's inputs once it has a second instance.
pub(super) fn shown(editing: &Editing, key: &str) -> bool {
    if editing.kind.type_name != "builtin/pattern" {
        return true;
    }
    let value = |key: &str| {
        let at = editing.kind.params.iter().position(|p| p.key == key)?;
        editing.values[at].as_str()
    };
    let circular = value("kind") == Some("circular");
    match key {
        // Linear and circular are two tools, as in SolidWorks: the one chosen stays.
        "kind" => false,
        "axis" | "angle" | "per_instance" => circular,
        "direction" | "spacing" | "flip" | "equal" | "count2" => !circular,
        "reference2" | "direction2" | "flip2" | "spacing2" => {
            !circular && value("count2").is_none_or(|n| n.trim() != "1")
        }
        _ => true,
    }
}
