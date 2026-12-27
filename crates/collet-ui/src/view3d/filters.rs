//! The selection filter toolbar (R10-7).
//!
//! SolidWorks' F5 strip: which kinds of things a click may pick. The same flags live on
//! [`crate::Settings::filter`] and in the Select menu; this window is a short way to flip
//! them while looking at the model.

use collet_viewport::Filter;
use eframe::egui;

use crate::Settings;

/// Draws the filter toolbar when it is open, and returns whether it stayed open.
pub fn show(ctx: &egui::Context, settings: &mut Settings) -> bool {
    if !settings.filter_toolbar {
        return false;
    }
    let mut open = true;
    egui::Window::new("Selection Filters")
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.set_min_width(280.0);
            // Named for the layout test and for screen readers.
            ui.label("selection filters");
            strip(ui, &mut settings.filter);
        });
    settings.filter_toolbar = open;
    open
}

/// The row of filter toggles: faces, edges, vertices, planes, axes, sketch entities.
pub fn strip(ui: &mut egui::Ui, filter: &mut Filter) {
    ui.horizontal_wrapped(|ui| {
        toggle(ui, &mut filter.faces, "Faces", "Pick faces");
        toggle(ui, &mut filter.edges, "Edges", "Pick edges");
        toggle(ui, &mut filter.vertices, "Vertices", "Pick vertices");
        toggle(ui, &mut filter.planes, "Planes", "Pick planes");
        toggle(ui, &mut filter.axes, "Axes", "Pick axes");
        toggle(
            ui,
            &mut filter.sketches,
            "Sketch entities",
            "Pick sketch entities",
        );
    });
    ui.horizontal(|ui| {
        if ui.button("All").on_hover_text("Allow every kind").clicked() {
            *filter = Filter::default();
        }
        if ui
            .button("Clear")
            .on_hover_text("Allow nothing until a kind is turned on")
            .clicked()
        {
            *filter = Filter {
                faces: false,
                edges: false,
                vertices: false,
                planes: false,
                axes: false,
                sketches: false,
            };
        }
    });
}

fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str, hint: &str) {
    ui.toggle_value(on, label).on_hover_text(hint);
}
