//! The Solid Bodies folder of a part's tree: one row per body, with a menu to hide or show
//! it, give it a colour and rename it (R5-5). Each choice is one command (`body.*`), so it is
//! one undo step and it is saved in the part file (ADR-0016).

use eframe::egui;
use serde_json::{Value, json};

use crate::actions::Action;
use crate::icons;
use crate::panels::{list, text};

/// The colours the Appearance menu offers, as `(name, #rrggbb)`. A body can have any other
/// colour through the command; the menu is a short list, as SolidWorks's own favourites are.
pub const SWATCHES: [(&str, &str); 8] = [
    ("Steel blue", "#5f87b4"),
    ("Red", "#c0392b"),
    ("Orange", "#e67e22"),
    ("Yellow", "#f1c40f"),
    ("Green", "#2e9d5b"),
    ("Teal", "#1aa6a6"),
    ("Purple", "#8e5bb5"),
    ("Dark grey", "#4a4f57"),
];

/// A body being renamed in the tree, and the name as typed so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Renaming {
    /// The part's id.
    pub part: String,
    /// The feature that added the body.
    pub feature: String,
    /// Which of the feature's bodies.
    pub slot: u64,
    /// The name as typed.
    pub name: String,
}

/// The parameters that name a body in a `body.*` command.
fn target(part: &Value, body: &Value) -> Value {
    json!({"part": text(&part["id"]), "feature": text(&body["feature"]), "slot": body["slot"]})
}

fn with(mut base: Value, extra: Value) -> Value {
    if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        base.extend(extra.clone());
    }
    base
}

/// The folder, drawn after a part's name. Returns what its menus asked for.
pub fn folder(
    ui: &mut egui::Ui,
    renaming: &mut Option<Renaming>,
    part: &Value,
    picked: &mut Option<(String, String, u32)>,
    hover: &mut Option<crate::view3d::Light>,
) -> Vec<Action> {
    let bodies = list(&part["bodies"]);
    let mut actions = Vec::new();
    let mut started = None;
    let title = format!("Solid Bodies ({})", bodies.len());
    egui::CollapsingHeader::new(title)
        .id_salt(("solid bodies", text(&part["id"])))
        .default_open(true)
        .show(ui, |ui| {
            for body in bodies {
                let slot = body["slot"].as_u64().unwrap_or(0);
                let mine = |r: &Renaming| {
                    r.part == text(&part["id"])
                        && r.feature == text(&body["feature"])
                        && r.slot == slot
                };
                if let Some(typing) = renaming.as_mut().filter(|r| mine(r)) {
                    let mut edit = egui::TextEdit::singleline(&mut typing.name).show(ui);
                    let field = edit.response.clone();
                    field.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, "New body name")
                    });
                    if field.lost_focus() {
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        let name = typing.name.trim().to_owned();
                        if enter && !name.is_empty() && name != text(&body["name"]) {
                            actions.push(Action::run(
                                "body.rename",
                                with(target(part, body), json!({"name": name})),
                            ));
                        }
                        *renaming = None;
                    } else if !field.has_focus() {
                        use egui::text::{CCursor, CCursorRange};
                        let all = CCursorRange::two(
                            CCursor::new(0),
                            CCursor::new(typing.name.chars().count()),
                        );
                        edit.state.cursor.set_char_range(Some(all));
                        edit.state.store(ui.ctx(), field.id);
                        field.request_focus();
                    }
                    continue;
                }
                let hidden = body["hidden"] == true;
                let mut label = text(&body["name"]).to_owned();
                if hidden {
                    label.push_str(" (hidden)");
                }
                let mut shown = egui::RichText::new(label);
                if hidden {
                    shown = shown.weak();
                }
                let key = (
                    text(&part["id"]).to_owned(),
                    text(&body["feature"]).to_owned(),
                    slot as u32,
                );
                let is_picked = picked.as_ref() == Some(&key);
                let response = ui
                    .horizontal(|ui| {
                        let icon = icons::of("part", ui)
                            .fit_to_exact_size(egui::Vec2::splat(icons::SMALL))
                            .tint(if hidden {
                                egui::Color32::WHITE.gamma_multiply(0.45)
                            } else {
                                egui::Color32::WHITE
                            });
                        ui.add(icon);
                        swatch(ui, body["color"].as_str());
                        {
                            if is_picked {
                                shown = shown.background_color(ui.visuals().selection.bg_fill);
                            }
                            ui.add(egui::Label::new(shown).sense(egui::Sense::click()))
                        }
                    })
                    .inner;
                if response.clicked() {
                    *picked = Some(key.clone());
                }
                if response.hovered() && !hidden {
                    *hover = Some(crate::view3d::Light::Body {
                        part: key.0.clone(),
                        feature: key.1.clone(),
                        slot: key.2,
                    });
                }
                crate::keys::context_menu(&response, |ui| {
                    let toggle = if hidden { "Show" } else { "Hide" };
                    if ui.button(toggle).clicked() {
                        actions.push(Action::run(
                            "body.set_hidden",
                            with(target(part, body), json!({"hidden": !hidden})),
                        ));
                        ui.close();
                    }
                    ui.menu_button("Appearance", |ui| {
                        let has = body["color"].is_string();
                        if let Some(colour) = crate::appearance::colour_menu(ui, has) {
                            let mut params = target(part, body);
                            if let Some(colour) = colour {
                                params = with(params, json!({"color": colour}));
                            }
                            actions.push(Action::run("body.set_appearance", params));
                        }
                    });
                    ui.menu_button("Material", |ui| {
                        let current = body["material"].as_str();
                        if let Some(name) = crate::appearance::material_menu(ui, current) {
                            let mut params = target(part, body);
                            if let Some(name) = name {
                                params = with(params, json!({"name": name}));
                            }
                            actions.push(Action::run("material.set", params));
                        }
                    });
                    if ui.button("Rename").clicked() {
                        started = Some(Renaming {
                            part: text(&part["id"]).to_owned(),
                            feature: text(&body["feature"]).to_owned(),
                            slot,
                            name: text(&body["name"]).to_owned(),
                        });
                        ui.close();
                    }
                });
            }
        });
    if started.is_some() {
        *renaming = started;
    }
    actions
}

/// A small square in the body's colour, or an empty frame for the default colour.
fn swatch(ui: &mut egui::Ui, colour: Option<&str>) {
    let size = egui::Vec2::splat(icons::SMALL * 0.6);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let fill = colour
        .and_then(collet_app_core::parse_colour)
        .map(|[r, g, b]| {
            egui::Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
        });
    let stroke = ui.visuals().widgets.noninteractive.fg_stroke;
    match fill {
        Some(fill) => ui.painter().rect_filled(rect, 2.0, fill),
        None => ui.painter().rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.0, stroke.color),
            egui::StrokeKind::Inside,
        ),
    };
}

/// The edges of the weld beads of the parts, as selections, for the 3D view to mark.
pub(crate) fn weld_beads(model: &crate::Model) -> Vec<serde_json::Value> {
    let session = model.session.as_ref();
    session.map_or_else(Vec::new, |s| {
        collet_app_core::weld_bead_edges(&s.working_snapshot())
    })
}
