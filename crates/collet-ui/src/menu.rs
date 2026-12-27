//! The menu bar.

use collet_core::shown::Shown;
use collet_viewport::{Projection, StandardView};
use eframe::egui;

use crate::actions::Action;
use crate::options::Page;
use crate::{App, Pane, panels};

impl App {
    /// View > Hide/Show: the planes and the origin of the first part, as SolidWorks has it.
    /// A part with no body always shows them, so the entries wait for its first body.
    fn hide_show_menu(&mut self, ui: &mut egui::Ui) {
        use crate::view3d::datums::{is_shown, set_hidden};
        let part = panels::parts(&self.model).first().cloned();
        let bare = part
            .as_ref()
            .is_none_or(|part| panels::list(&part["bodies"]).is_empty());
        let shown = |keys: &[&str]| {
            part.as_ref()
                .is_none_or(|part| keys.iter().all(|key| is_shown(part, key)))
        };
        let entries: [(&str, &[&str]); 2] =
            [("Planes", &["XY", "XZ", "YZ"]), ("Origins", &["origin"])];
        for (label, keys) in entries {
            let mut on = shown(keys);
            let was = on;
            let response = ui.add_enabled(!bare, egui::Checkbox::new(&mut on, label));
            if let (true, Some(part)) = (response.changed() && on != was, &part) {
                let id = panels::text(&part["id"]);
                self.model.pending.push(set_hidden(id, keys, !on));
            }
        }
    }

    /// Insert > Boss/Base, Cut, Features, ...: every feature the ribbon has, in
    /// SolidWorks' sections. Sketching takes the ribbon over, so it takes these too.
    fn insert_features(&mut self, ui: &mut egui::Ui, open: bool) {
        let open = open && !self.model.sketch.open();
        let kinds = self
            .model
            .session
            .as_ref()
            .map_or_else(Vec::new, |s| s.kinds());
        let sections = crate::feature_menu::insert_menu(&kinds);
        if sections.is_empty() {
            return;
        }
        ui.separator();
        let mut start = None;
        for (section, tools) in sections {
            ui.add_enabled_ui(open, |ui| {
                ui.menu_button(section.name(), |ui| {
                    if let Some(tool) = crate::ribbon::menu_entries(ui, &tools, &self.bindings) {
                        start = Some(tool);
                    }
                });
            });
        }
        if let Some(tool) = start {
            self.model.start_create(&tool.type_name, &tool.seed);
        }
    }

    /// Shows the menu bar.
    pub(crate) fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| self.file_menu(ui));
            ui.menu_button("Edit", |ui| {
                let mut entry = |ui: &mut egui::Ui, label: &str, id: &str, action: Action| {
                    let mut button = egui::Button::new(label);
                    let keys = self.bindings.primary_text(id);
                    if !keys.is_empty() {
                        button = button.shortcut_text(keys);
                    }
                    if ui.add(button).clicked() {
                        self.model.pending.push(action);
                    }
                };
                entry(ui, "Undo", "edit.undo", Action::Undo);
                entry(ui, "Redo", "edit.redo", Action::Redo);
                ui.separator();
                self.clipboard_menu(ui);
                ui.separator();
                let mut commands = egui::Button::new("Commands…");
                let keys = self.bindings.primary_text("edit.commands");
                if !keys.is_empty() {
                    commands = commands.shortcut_text(keys);
                }
                if ui.add(commands).clicked() {
                    self.palette.open();
                }
            });
            ui.menu_button("View", |ui| {
                let views = [
                    (StandardView::Front, "view.front"),
                    (StandardView::Back, "view.back"),
                    (StandardView::Left, "view.left"),
                    (StandardView::Right, "view.right"),
                    (StandardView::Top, "view.top"),
                    (StandardView::Bottom, "view.bottom"),
                    (StandardView::Isometric, "view.isometric"),
                ];
                for (view, id) in views {
                    let mut button = egui::Button::new(view.name());
                    let keys = self.bindings.primary_text(id);
                    if !keys.is_empty() {
                        button = button.shortcut_text(keys);
                    }
                    if ui.add(button).clicked() {
                        self.view.look(view);
                    }
                }
                ui.separator();
                let mut fit = egui::Button::new("Zoom to fit");
                let keys = self.bindings.primary_text("view.fit");
                if !keys.is_empty() {
                    fit = fit.shortcut_text(keys);
                }
                if ui.add(fit).clicked() {
                    self.view.fit();
                }
                let mut perspective = self.view.camera().projection == Projection::Perspective;
                if ui.checkbox(&mut perspective, "Perspective").changed() {
                    self.view.set_projection(if perspective {
                        Projection::Perspective
                    } else {
                        Projection::Orthographic
                    });
                }
                ui.separator();
                // It stays open while its values are tried out, so that the offset can be
                // typed: only a click outside closes it.
                let stays = egui::containers::menu::MenuConfig::new()
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
                let section = egui::containers::menu::SubMenuButton::new("Section View");
                section.config(stays).ui(ui, |ui| {
                    let shown = Shown(self.model.length_unit());
                    let section = &mut self.view.section;
                    ui.checkbox(&mut section.on, "Section on");
                    ui.add_enabled_ui(section.on, |ui| {
                        for (i, name) in ["XY plane (top)", "XZ plane (front)", "YZ plane (right)"]
                            .iter()
                            .enumerate()
                        {
                            ui.radio_value(&mut section.plane, i, *name);
                        }
                        ui.horizontal(|ui| {
                            ui.label("Offset");
                            ui.add(crate::lengths::drag(&mut section.offset, shown));
                        });
                        ui.checkbox(&mut section.flip, "Flip side");
                    });
                });
                ui.separator();
                ui.menu_button("Hide/Show", |ui| {
                    self.hide_show_menu(ui);
                    ui.checkbox(&mut self.settings.sketches_shown, "Sketches");
                });
                ui.separator();
                ui.checkbox(&mut self.settings.agent_panel, "Agent panel");
                ui.menu_button("Panels", |ui| {
                    for pane in [Pane::Details, Pane::Parameters, Pane::Versions] {
                        let mut shown = !self.hidden.contains(&pane);
                        if ui.checkbox(&mut shown, pane.title()).changed() {
                            self.hidden.retain(|p| *p != pane);
                            if !shown {
                                self.hidden.push(pane);
                            }
                        }
                    }
                });
            });
            ui.menu_button("Insert", |ui| {
                let open = self.model.session.is_some() && self.model.editing.is_none();
                if self.model.is_drawing() {
                    if ui.button("Sheet").clicked() {
                        self.model.add_sheet();
                    }
                    if ui.button("Model…").clicked() {
                        self.model.pending.push(Action::ChooseDrawingModel);
                    }
                    return;
                }
                if self.model.is_assembly() {
                    crate::assembly::insert_menu(ui, &mut self.model);
                    return;
                }
                if ui
                    .add_enabled(open, egui::Button::new("New part"))
                    .clicked()
                {
                    self.model.pending.push(crate::tree::new_part(&self.model));
                }
                self.insert_features(ui, open);
                ui.separator();
                if ui
                    .add_enabled(open, egui::Button::new("Design Table…"))
                    .clicked()
                {
                    if let Some(part) = self.model.target_part() {
                        self.model.configurations.open_table(part);
                    }
                    ui.close();
                }
            });
            ui.menu_button("Select", |ui| {
                let filter = &mut self.settings.filter;
                ui.checkbox(&mut filter.faces, "Faces");
                ui.checkbox(&mut filter.edges, "Edges");
                ui.checkbox(&mut filter.vertices, "Vertices");
                ui.checkbox(&mut filter.planes, "Planes");
                ui.checkbox(&mut filter.axes, "Axes");
                ui.checkbox(&mut filter.sketches, "Sketch entities");
                ui.separator();
                ui.checkbox(&mut self.settings.filter_toolbar, "Filter toolbar")
                    .on_hover_text("Show or hide the selection filter strip (F5)");
                if ui.button("Clear selection").clicked() {
                    self.model.selection.items.clear();
                }
            });
            ui.menu_button("Tools", |ui| {
                ui.menu_button("Evaluate", |ui| {
                    let open = self.model.session.is_some();
                    if ui
                        .add_enabled(open, egui::Button::new("Measure…"))
                        .clicked()
                    {
                        self.measure.open();
                        ui.close();
                    }
                    if ui
                        .add_enabled(open, egui::Button::new("Mass Properties…"))
                        .clicked()
                    {
                        self.mass.open();
                        ui.close();
                    }
                    if ui
                        .add_enabled(open, egui::Button::new("Check for 3D Printing…"))
                        .clicked()
                    {
                        self.print_check.open();
                        ui.close();
                    }
                    if ui
                        .add_enabled(open, egui::Button::new("Requirements…"))
                        .clicked()
                    {
                        self.requirements.open();
                        ui.close();
                    }
                });
                let open = self.model.session.is_some();
                if ui
                    .add_enabled(open, egui::Button::new("Flatten…"))
                    .clicked()
                {
                    self.flatten.open();
                    ui.close();
                }
                if ui
                    .add_enabled(open, egui::Button::new("Equations…"))
                    .clicked()
                {
                    self.model.equations.open = true;
                    ui.close();
                }
                ui.separator();
                if ui.button("Options…").clicked() {
                    self.options.open_dialog();
                    ui.close();
                }
                ui.menu_button("Customize", |ui| {
                    if ui.button("Keyboard…").clicked() {
                        self.options.open_at(Page::Keyboard);
                        ui.close();
                    }
                });
                if ui.button("Plugins…").clicked() {
                    self.options.open_at(Page::Plugins);
                    ui.close();
                }
                if ui.button("Packages…").clicked() {
                    self.options.open_at(Page::Packages);
                    ui.close();
                }
            });
            ui.menu_button("Window", |ui| self.window_menu(ui));
            ui.menu_button("Help", |ui| {
                let mut report = egui::Button::new("Report a problem…");
                let keys = self.bindings.primary_text("help.report");
                if !keys.is_empty() {
                    report = report.shortcut_text(keys);
                }
                if ui.add(report).clicked() {
                    self.report_tool.open(ui.ctx(), None);
                    ui.close();
                }
                let waiting = self.report_tool.waiting().len();
                let label = if waiting == 0 {
                    "Waiting reports…".to_owned()
                } else {
                    format!("Waiting reports ({waiting})…")
                };
                if ui.button(label).clicked() {
                    self.report_tool.open_waiting();
                    ui.close();
                }
            });
            // A reminder that stays in sight until the reports are sent.
            let waiting = self.report_tool.waiting().len();
            if waiting > 0 {
                let label = match waiting {
                    1 => "1 report waiting".to_owned(),
                    n => format!("{n} reports waiting"),
                };
                if ui.button(label).clicked() {
                    self.report_tool.open_waiting();
                }
            }
        });
    }
}
