//! Text that can be copied: an error or a reply can be selected, and its menu has Copy.
//! The text goes to the system clipboard through egui (`arboard`, eframe's `clipboard`).

use eframe::egui;

/// Gives `response`'s label a right-click menu with Copy for `text`.
pub(crate) fn selectable(response: egui::Response, text: &str) -> egui::Response {
    crate::keys::context_menu(&response, |ui| {
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.close();
        }
    });
    response
}

/// [`error`], on as many lines as it needs: for a narrow panel.
pub(crate) fn error_wrapped(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let label = ui
        .add(egui::Label::new(egui::RichText::new(text).color(ui.visuals().error_fg_color)).wrap());
    selectable(label, text)
}

/// An error in the error colour, selectable, with Copy in its menu.
pub(crate) fn error(ui: &mut egui::Ui, text: &str) -> egui::Response {
    // Cut with an ellipsis where there is no room; resting the pointer shows it all.
    let label = ui.add(
        egui::Label::new(egui::RichText::new(text).color(ui.visuals().error_fg_color)).truncate(),
    );
    selectable(label.on_hover_text(text), text)
}
