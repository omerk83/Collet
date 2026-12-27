//! The Units page of the Options window: what new parts, assemblies and drawings start in
//! ([`collet_app_core::presets`]). An open document's units are changed in the status bar.

use std::path::Path;

use collet_app_core::presets;
use eframe::egui;

pub(super) fn contents(ui: &mut egui::Ui, folder: Option<&Path>) {
    let Some(folder) = folder else {
        ui.label("This window keeps no settings.");
        return;
    };
    let now = presets::new_units(folder);
    let mut next = now.clone();
    ui.label("New parts, assemblies and drawings start in these units.");
    ui.label("For the open document, use Units in the status bar.");
    ui.add_space(6.0);
    for (symbol, name) in presets::UNIT_SYSTEMS {
        ui.radio_value(&mut next, symbol.to_owned(), name);
    }
    if next != now
        && let Err(e) = presets::save_new_units(folder, &next)
    {
        ui.colored_label(ui.visuals().error_fg_color, format!("Not saved: {e}"));
    }
}
