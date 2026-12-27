//! The Material and Appearance menus (ADR-0040), used by the tree and the view. Each choice
//! is one command, so it is one undo step and it is saved in the part file.

use collet_app_core::materials::{CATEGORIES, LIBRARY};
use eframe::egui;

use crate::bodies::SWATCHES;

/// The material library by category, then "no material". Returns `Some(None)` to remove the
/// material, `Some(Some(name))` to set one.
pub(crate) fn material_menu(
    ui: &mut egui::Ui,
    current: Option<&str>,
) -> Option<Option<&'static str>> {
    let mut picked = None;
    for category in CATEGORIES {
        ui.menu_button(category, |ui| {
            for material in LIBRARY.iter().filter(|m| m.category == category) {
                let on = current == Some(material.name);
                if ui
                    .add(egui::Button::selectable(on, material.name))
                    .clicked()
                {
                    picked = Some(Some(material.name));
                    ui.close();
                }
            }
        });
    }
    ui.separator();
    if ui
        .add_enabled(current.is_some(), egui::Button::new("Remove material"))
        .clicked()
    {
        picked = Some(None);
        ui.close();
    }
    picked
}

/// The colour swatches, then "default colour" (enabled when `has` a colour to remove).
/// Returns `Some(None)` to remove the colour, `Some(Some("#rrggbb"))` to set one.
pub(crate) fn colour_menu(ui: &mut egui::Ui, has: bool) -> Option<Option<&'static str>> {
    let mut picked = None;
    for (name, colour) in SWATCHES {
        let [r, g, b] = collet_app_core::parse_colour(colour).unwrap_or_default();
        let fill = egui::Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8);
        if ui.add(egui::Button::new(name).fill(fill)).clicked() {
            picked = Some(Some(colour));
            ui.close();
        }
    }
    ui.separator();
    if ui
        .add_enabled(has, egui::Button::new("Default colour"))
        .clicked()
    {
        picked = Some(None);
        ui.close();
    }
    picked
}
