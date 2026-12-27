//! The Keyboard page of the Options window: a table of commands, and a key for the row you
//! click.

use eframe::egui;
use egui_extras::{Column, TableBuilder};

use crate::shortcuts::{self, Bindings, Entry};

/// The Keyboard page.
#[derive(Debug, Default)]
pub struct Keyboard {
    search: String,
    /// The command waiting for a key.
    armed: Option<String>,
    /// Why the last key was refused.
    clash: Option<String>,
}

impl Keyboard {
    /// Back to the full list.
    pub fn reset(&mut self) {
        self.search.clear();
        self.disarm();
        self.clash = None;
    }

    /// True while a row is waiting for a key, so the window does not also run that key.
    pub fn is_armed(&self) -> bool {
        self.armed.is_some()
    }

    /// Stops waiting for a key.
    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// The key pressed for the armed row, applied to `bindings`.
    pub fn take_key(&mut self, ui: &egui::Ui, bindings: &mut Bindings) {
        let Some(id) = self.armed.clone() else {
            return;
        };
        let Some(chord) = shortcuts::captured(ui) else {
            return;
        };
        if shortcuts::is_escape(chord) {
            self.armed = None;
            return;
        }
        let assigned = if shortcuts::is_clear(chord) {
            bindings.assign(&id, None)
        } else if shortcuts::can_store(chord) {
            bindings.assign(&id, Some(chord))
        } else {
            Err("That key cannot be used as a shortcut.".to_owned())
        };
        match assigned {
            Ok(()) => {
                self.armed = None;
                self.clash = None;
            }
            Err(text) => self.clash = Some(text),
        }
    }

    /// Draws the page.
    pub fn contents(&mut self, ui: &mut egui::Ui, bindings: &mut Bindings, entries: &[Entry]) {
        let armed = self.armed.clone();
        let search = self.search.to_lowercase();
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search commands")
                .desired_width(f32::INFINITY),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search shortcuts")
        });
        if field.changed() {
            self.armed = None;
            self.clash = None;
        }
        if ui.button("Reset to defaults").clicked() {
            bindings.reset();
            self.armed = None;
            self.clash = None;
        }
        if let Some(clash) = &self.clash {
            ui.label(clash);
        }
        if self.armed.is_some() {
            ui.label("Backspace clears the shortcut.");
        }
        let rows: Vec<&Entry> = entries
            .iter()
            .filter(|entry| {
                search.is_empty()
                    || entry.label.to_lowercase().contains(&search)
                    || entry.place.name().to_lowercase().contains(&search)
                    || entry.category.to_lowercase().contains(&search)
            })
            .collect();
        let mut arm = None;
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(110.0).at_least(90.0))
            .column(Column::initial(240.0).at_least(160.0))
            .column(Column::initial(110.0).at_least(80.0))
            // The last column has to be the remainder, or a resizable table
            // keeps its first-frame widths and leaves a gap at the right.
            .column(Column::remainder().at_least(180.0))
            .header(22.0, |mut header| {
                for title in ["Category", "Command", "Context", "Shortcut"] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|mut body| {
                for entry in rows {
                    let selected = armed.as_deref() == Some(entry.id.as_str());
                    let key = if selected {
                        "Press a key (Esc to cancel)".to_owned()
                    } else {
                        bindings.primary_text(&entry.id)
                    };
                    body.row(22.0, |mut row| {
                        row.col(|ui| {
                            let cell = ui.label(entry.category);
                            let name = format!("Category {}", entry.category);
                            cell.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Label, true, &name)
                            });
                        });
                        row.col(|ui| {
                            if ui.selectable_label(selected, &entry.label).clicked() {
                                arm = Some(entry.id.clone());
                            }
                        });
                        row.col(|ui| {
                            let cell = ui.label(entry.place.name());
                            let name = format!("Context {}", entry.place.name());
                            cell.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Label, true, &name)
                            });
                        });
                        row.col(|ui| {
                            let shortcut = ui.add_sized(
                                egui::vec2(ui.available_width(), 18.0),
                                egui::Button::selectable(selected, key.as_str()),
                            );
                            // An unassigned shortcut is a blank cell. It still needs a
                            // name, or the window tests reject the button.
                            if key.is_empty() {
                                let name = format!("{} shortcut", entry.label);
                                shortcut.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::Role::Button, true, &name)
                                });
                            }
                            if shortcut.clicked() {
                                arm = Some(entry.id.clone());
                            }
                        });
                    });
                }
            });
        if let Some(id) = arm {
            field.surrender_focus();
            self.clash = None;
            self.armed = Some(id);
        }
    }
}
