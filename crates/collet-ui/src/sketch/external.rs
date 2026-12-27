//! The open sketch's references to neighbours in an assembly (ADR-0052): which follow, which
//! are locked or lost, and the buttons that lock, unlock and break them, as SolidWorks' List
//! External References does.

use collet_app_core::{external_planes, external_references};
use collet_core::{ComponentId, EntityId};
use eframe::egui;
use serde_json::json;

use super::contents;
use crate::Model;

enum Ask {
    Show(String),
    /// The entity, or `None` for the sketch's plane.
    Set(Option<String>, &'static str),
}

/// One row of the list.
struct Row {
    /// `None` for the plane the sketch lies on.
    id: Option<EntityId>,
    what: &'static str,
    of: String,
    locked: bool,
    lost: Option<String>,
}

fn rows(model: &Model) -> Vec<Row> {
    let Some(editor) = &model.sketch.editor else {
        return Vec::new();
    };
    let Some(session) = &model.session else {
        return Vec::new();
    };
    let snapshot = session.working_snapshot();
    let part = snapshot
        .project
        .parts()
        .find(|p| p.id.as_str() == editor.part);
    let Some(part) = part else {
        return Vec::new();
    };
    let context = model.context.as_deref();
    let name = |chain: &[ComponentId]| {
        context
            .and_then(|c| c.name_of(chain))
            .unwrap_or("a neighbour")
            .to_owned()
    };
    let plane = external_planes(part)
        .into_iter()
        .filter(|(sketch, _)| sketch.as_str() == editor.sketch)
        .map(|(sketch, reference)| Row {
            id: None,
            what: "Sketch plane on a face",
            of: name(&reference.component),
            locked: reference.locked,
            lost: context
                .and_then(|c| c.why_plane_lost(sketch.as_str()))
                .map(str::to_owned),
        });
    let entities = external_references(part)
        .into_iter()
        .filter(|(sketch, _, _)| sketch.as_str() == editor.sketch)
        .map(|(_, id, reference)| Row {
            what: if reference.element.get("vertex").is_some() {
                "Corner"
            } else {
                "Edge"
            },
            of: name(&reference.component),
            locked: reference.locked,
            lost: context.and_then(|c| c.why_lost(&id)).map(str::to_owned),
            id: Some(id),
        });
    plane.chain(entities).collect()
}

/// Under the sketch's panel: its external references, if it has any.
pub(crate) fn panel(ui: &mut egui::Ui, model: &mut Model) {
    let rows = rows(model);
    if rows.is_empty() {
        return;
    }
    let mut ask = None;
    egui::Frame::NONE.inner_margin(6.0).show(ui, |ui| {
        ui.strong("External References");
        for (number, row) in rows.iter().enumerate() {
            let id = row.id.as_ref().map(ToString::to_string);
            // The buttons go under the name: the panel is narrow.
            ui.vertical(|ui| {
                let state = match (&row.lost, row.locked) {
                    (Some(_), _) => " (lost)",
                    (None, true) => " (locked)",
                    (None, false) => "",
                };
                let text = format!("{}. {} of {}{state}", number + 1, row.what, row.of);
                let mut words = egui::RichText::new(text);
                if row.lost.is_some() {
                    words = words.color(ui.visuals().error_fg_color);
                }
                let mut label = ui.selectable_label(false, words);
                if let Some(why) = &row.lost {
                    label = label.on_hover_text(why);
                }
                if label.clicked()
                    && let Some(id) = &id
                {
                    ask = Some(Ask::Show(id.clone()));
                }
            });
            ui.horizontal(|ui| {
                let (word, action) = if row.locked {
                    ("Unlock", "unlock")
                } else {
                    ("Lock", "lock")
                };
                if ui.button(word).clicked() {
                    ask = Some(Ask::Set(id.clone(), action));
                }
                if id.is_some()
                    && ui
                        .button("Break")
                        .on_hover_text("Stops following the neighbour; this cannot be relinked.")
                        .clicked()
                {
                    ask = Some(Ask::Set(id.clone(), "break"));
                }
            });
        }
    });
    match ask {
        None => {}
        Some(Ask::Show(id)) => {
            if let Some(editor) = &mut model.sketch.editor {
                editor.selected = vec![id];
            }
        }
        Some(Ask::Set(id, action)) => set(model, id.as_deref(), action),
    }
}

fn set(model: &mut Model, id: Option<&str>, action: &str) {
    let mut params = json!({"action": action});
    if let Some(id) = id {
        params["entity"] = json!(id);
    }
    if action == "break" {
        // It keeps the shape it has on screen.
        let shape = contents(model).and_then(|c| {
            let entities = c.entities.as_array()?;
            let entity = entities.iter().find(|e| e["id"].as_str() == id)?;
            ["line", "arc", "circle", "point"]
                .into_iter()
                .find_map(|key| Some((key, entity.get(key)?.clone())))
        });
        let Some((key, shape)) = shape else {
            model.say("The reference has no shape to keep.", true);
            return;
        };
        params["shape"] = json!({ key: shape });
    }
    if model
        .sketch_command("sketch.set_external_reference", params)
        .is_some()
        && action == "unlock"
        && let Some(context) = &mut model.context
    {
        context.stale = true;
    }
}
