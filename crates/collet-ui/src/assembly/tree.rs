//! The assembly's tree: its components and mates, with what can be done to each.

use crate::property::theme;
use collet_app_core::{BodyState, Component, Mate, MateOutcome, ProblemKind};
use collet_viewport::StandardView;
use eframe::egui;
use serde_json::json;

use super::{explode, mate, pattern, standard};
use crate::Model;
use crate::actions::Action;
use crate::view3d::{Named, View3d};

/// What a row's menu or button asked for.
enum Ask {
    Insert,
    Mate,
    Open(std::path::PathBuf),
    EditInContext(collet_core::ComponentId),
    Run(&'static str, serde_json::Value),
    EditMate(collet_core::MateId),
    MateWith(Named),
    Isolate(Option<collet_core::ComponentId>),
    Pattern(pattern::Kind, collet_core::ComponentId),
    Explode,
    Layout,
    PackAndGo,
    StandardPart,
    Fasten(Option<Named>),
    View(Option<collet_core::DocId>),
}

fn do_ask(model: &mut Model, ask: Ask) {
    match ask {
        Ask::Insert => model.pending.push(Action::InsertComponent),
        Ask::Mate => mate::open(model),
        Ask::Open(file) => model.pending.push(Action::OpenFile(file)),
        Ask::EditInContext(id) => model.pending.push(Action::EditInContext(id)),
        Ask::Run(command, params) => model.assembly_command(command, params),
        Ask::EditMate(id) => mate::edit(model, &id),
        Ask::MateWith(named) => mate::open_with(model, named),
        Ask::Isolate(component) => {
            if let Some(state) = &mut model.assembly {
                state.isolated = component;
            }
            model.recompose();
        }
        Ask::Pattern(kind, seed) => pattern::open(model, kind, seed),
        Ask::Explode => explode::open(model),
        Ask::Layout => model.pending.push(Action::EditLayout),
        Ask::PackAndGo => model.pending.push(Action::PackAndGo),
        Ask::StandardPart => standard::open_insert(model),
        Ask::Fasten(hole) => standard::open_fasten(model, hole),
        Ask::View(assembly) => model.open_assembly(assembly),
    }
}

/// The prefix SolidWorks puts in front of a component: (f) fixed, (-) free, (+) over-defined.
fn prefix(state: Option<BodyState>, component: &Component) -> &'static str {
    if component.fixed {
        return "(f) ";
    }
    match state {
        Some(BodyState::Under) => "(-) ",
        Some(BodyState::Over) => "(+) ",
        _ => "",
    }
}

/// Why a mate is not met, if it is not.
fn trouble(model: &Model, outcome: Option<&MateOutcome>) -> Option<String> {
    let names = |ids: &[collet_core::MateId]| {
        let assembly = model.assembly_document()?;
        let found: Vec<String> = ids
            .iter()
            .filter_map(|id| Some(assembly.mate(id)?.name.clone()))
            .collect();
        (!found.is_empty()).then(|| found.join(", "))
    };
    match outcome? {
        MateOutcome::Conflicting(with) => Some(match names(with) {
            Some(with) => format!("Cannot hold together with {with}."),
            None => "Cannot be met.".to_owned(),
        }),
        MateOutcome::Unsupported(why) | MateOutcome::Dangling(why) => Some(why.clone()),
        MateOutcome::Satisfied | MateOutcome::Redundant | MateOutcome::Suspended => None,
    }
}

fn component_menu(model: &Model, component: &Component, ask: &mut Option<Ask>, ui: &mut egui::Ui) {
    let Some(state) = &model.assembly else {
        return;
    };
    let ids = json!([component.id]);
    let mut entry = |ui: &mut egui::Ui, label: &str, enabled: bool, chosen: Ask| {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            *ask = Some(chosen);
            ui.close();
        }
    };
    let file = state.file_of(&component.id);
    let own = component.source.file.is_none();
    entry(
        ui,
        "Open Part",
        !own && file.is_some(),
        Ask::Open(file.unwrap_or_default()),
    );
    entry(
        ui,
        "Edit in Context",
        !own && state.file_of(&component.id).is_some(),
        Ask::EditInContext(component.id.clone()),
    );
    entry(
        ui,
        if component.fixed { "Float" } else { "Fix" },
        true,
        Ask::Run(
            "component.fix",
            json!({"components": ids, "fixed": !component.fixed}),
        ),
    );
    entry(
        ui,
        if component.hidden { "Show" } else { "Hide" },
        true,
        Ask::Run(
            "component.hide",
            json!({"components": ids, "hidden": !component.hidden}),
        ),
    );
    entry(
        ui,
        if component.suppressed {
            "Unsuppress"
        } else {
            "Suppress"
        },
        true,
        Ask::Run(
            "component.suppress",
            json!({"components": ids, "suppressed": !component.suppressed}),
        ),
    );
    for (label, kind) in [
        ("Linear Pattern…", pattern::Kind::Linear),
        ("Circular Pattern…", pattern::Kind::Circular),
        ("Mirror…", pattern::Kind::Mirror),
    ] {
        // A copy is patterned through the component it copies.
        let enabled = component.pattern.is_none();
        entry(ui, label, enabled, Ask::Pattern(kind, component.id.clone()));
    }
    entry(
        ui,
        "Delete",
        true,
        Ask::Run("component.delete", json!({"components": ids})),
    );
    let configurations = state.configurations_of(&component.id);
    if !configurations.is_empty() {
        // A copy takes the configuration of the component it copies.
        ui.add_enabled_ui(component.pattern.is_none(), |ui| {
            ui.menu_button("Configuration", |ui| {
                let default = (None, "Default".to_owned());
                let others = configurations
                    .into_iter()
                    .map(|(id, name)| (Some(id), name));
                for (id, name) in std::iter::once(default).chain(others) {
                    if ui.radio(component.configuration == id, name).clicked() {
                        let mut params = json!({"components": ids});
                        if let Some(id) = id {
                            params["configuration"] = json!(id);
                        }
                        *ask = Some(Ask::Run("component.configure", params));
                        ui.close();
                    }
                }
            });
        });
    }
    let isolated = state.isolated.as_ref() == Some(&component.id);
    let label = if isolated { "Exit Isolate" } else { "Isolate" };
    if ui.button(label).clicked() {
        *ask = Some(Ask::Isolate((!isolated).then(|| component.id.clone())));
        ui.close();
    }
}

/// The menu of a right click in the view: on a component what its row offers and a mate
/// with what was clicked, elsewhere the views.
pub(super) fn view_menu(ui: &mut egui::Ui, model: &mut Model, view: &mut View3d) {
    let on = model.assembly.as_ref().and_then(|s| s.menu_on.clone());
    let component = on.as_ref().and_then(|named| {
        let id = Model::component_of_copy(&named.part)?;
        model.assembly_document()?.component(&id).cloned()
    });
    let mut ask = None;
    if let (Some(named), Some(component)) = (on, component) {
        ui.strong(&component.name);
        if ui.button("Mate…").clicked() {
            ask = Some(Ask::MateWith(named.clone()));
            ui.close();
        }
        if ui.button("Smart Fasteners…").clicked() {
            ask = Some(Ask::Fasten(Some(named)));
            ui.close();
        }
        component_menu(model, &component, &mut ask, ui);
    } else {
        if ui.button("Zoom to fit").clicked() {
            view.fit();
            ui.close();
        }
        if model
            .assembly
            .as_ref()
            .is_some_and(|s| s.isolated.is_some())
            && ui.button("Exit Isolate").clicked()
        {
            ask = Some(Ask::Isolate(None));
            ui.close();
        }
        ui.separator();
        for standard in StandardView::ALL {
            if ui.button(standard.name()).clicked() {
                view.look(standard);
                ui.close();
            }
        }
    }
    if let Some(ask) = ask {
        do_ask(model, ask);
    }
}

fn component_row(
    ui: &mut egui::Ui,
    model: &mut Model,
    component: &Component,
    ask: &mut Option<Ask>,
) {
    let Some(state) = &model.assembly else {
        return;
    };
    let problem = state
        .problems()
        .iter()
        .find(|p| p.component.first() == Some(&component.id));
    let isolated = state.isolated.as_ref() == Some(&component.id);
    let mut text = format!(
        "{}{}",
        prefix(state.freedom(&component.id), component),
        component.name
    );
    // As SolidWorks names it: the configuration in parentheses.
    let configurations = state.configurations_of(&component.id);
    if !configurations.is_empty() {
        let chosen = configurations
            .iter()
            .find(|(id, _)| Some(id) == component.configuration.as_ref());
        let name = chosen.map_or("Default", |(_, name)| name);
        text.push_str(&format!(" ({name})"));
    }
    if component.suppressed {
        text.push_str("  (suppressed)");
    } else if component.hidden {
        text.push_str("  (hidden)");
    }
    if let Some(problem) = problem {
        text.push_str(match problem.kind {
            ProblemKind::Missing => "  missing",
            ProblemKind::Changed => "  changed",
        });
    }
    if isolated {
        text.push_str("  (isolated)");
    }
    let mut words = egui::RichText::new(text);
    if component.suppressed || component.hidden {
        words = words.weak();
    }
    if problem.is_some_and(|p| p.kind == ProblemKind::Missing) {
        words = words.color(ui.visuals().error_fg_color);
    }
    let selected = state.selected.as_ref() == Some(&component.id);
    let mut row = ui.selectable_label(selected, words);
    if let Some(problem) = problem {
        row = row.on_hover_text(&problem.message);
    }
    let inside = state.copies_in(&component.id);
    // The row the keyboard is on is the selected one.
    if (row.clicked() || row.gained_focus())
        && let Some(state) = &mut model.assembly
    {
        state.selected = Some(component.id.clone());
        state.selected_mate = None;
    }
    crate::keys::context_menu(&row, |ui| component_menu(model, component, ask, ui));
    // The parts of a sub-assembly, to look at.
    if inside.iter().any(|(path, _)| path.len() > 1) {
        ui.indent(&component.id, |ui| {
            for (_, name) in inside {
                ui.weak(name);
            }
        });
    }
}

fn mate_row(ui: &mut egui::Ui, model: &mut Model, found: &Mate, ask: &mut Option<Ask>) {
    let Some(state) = &model.assembly else {
        return;
    };
    let problem = trouble(model, state.outcome(&found.id));
    let selected = state.selected_mate.as_ref() == Some(&found.id);
    let mut text = found.name.clone();
    if let Some(value) = &found.value {
        text.push_str(&format!("  {}", mate::unflipped(value).0));
    }
    if found.suppressed {
        text.push_str("  (suppressed)");
    }
    let mut words = egui::RichText::new(text);
    if found.suppressed {
        words = words.weak();
    }
    if problem.is_some() {
        words = words.color(ui.visuals().error_fg_color);
    }
    let mut row = ui
        .selectable_label(selected, words)
        .on_hover_text(mate::kind_name(&found.kind));
    if let Some(problem) = &problem {
        row = row.on_hover_text(problem);
    }
    if (row.clicked() || row.gained_focus())
        && let Some(state) = &mut model.assembly
    {
        state.selected_mate = Some(found.id.clone());
        state.selected = None;
    }
    if row.double_clicked() {
        *ask = Some(Ask::EditMate(found.id.clone()));
    }
    crate::keys::context_menu(&row, |ui| {
        let ids = json!([found.id]);
        let suppress = if found.suppressed {
            "Unsuppress"
        } else {
            "Suppress"
        };
        for (label, chosen) in [
            ("Edit", Ask::EditMate(found.id.clone())),
            (
                suppress,
                Ask::Run(
                    "mate.suppress",
                    json!({"mates": ids, "suppressed": !found.suppressed}),
                ),
            ),
            ("Delete", Ask::Run("mate.delete", json!({"mates": ids}))),
        ] {
            if ui.button(label).clicked() {
                *ask = Some(chosen);
                ui.close();
            }
        }
    });
}

/// The Delete key on what is selected in the tree.
pub(crate) fn delete_selected(model: &mut Model) {
    let Some(state) = &model.assembly else {
        return;
    };
    if let Some(id) = state.selected_mate.clone() {
        model.assembly_command("mate.delete", json!({"mates": [id]}));
    } else if let Some(id) = state.selected.clone() {
        model.assembly_command("component.delete", json!({"components": [id]}));
    }
}

/// The panel that takes the feature tree's place: the mate panel while it is open.
pub(crate) fn panel(ui: &mut egui::Ui, model: &mut Model) {
    if model.assembly.as_ref().is_some_and(|s| s.mate.is_some()) {
        egui::ScrollArea::vertical().show(ui, |ui| theme::pane(ui, |ui| mate::show(ui, model)));
        return;
    }
    if model.assembly.as_ref().is_some_and(|s| s.pattern.is_some()) {
        egui::ScrollArea::vertical().show(ui, |ui| theme::pane(ui, |ui| pattern::show(ui, model)));
        return;
    }
    if model.assembly.as_ref().is_some_and(|s| s.explode.is_some()) {
        egui::ScrollArea::vertical().show(ui, |ui| theme::pane(ui, |ui| explode::show(ui, model)));
        return;
    }
    if model
        .assembly
        .as_ref()
        .is_some_and(|s| s.standard.is_some())
    {
        egui::ScrollArea::vertical().show(ui, |ui| theme::pane(ui, |ui| standard::show(ui, model)));
        return;
    }
    let Some(assembly) = model.assembly_document() else {
        return;
    };
    let mut ask = None;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.strong(&assembly.name);
            others(ui, model, &mut ask);
            match model.assembly.as_ref().and_then(|s| s.dof()) {
                _ if assembly.components.is_empty() => {
                    ui.weak("Empty. Insert a part to start.");
                    if ui.button("Insert Component…").clicked() {
                        ask = Some(Ask::Insert);
                    }
                }
                Some(1) => {
                    ui.weak("1 degree of freedom");
                }
                Some(dof) => {
                    ui.weak(format!("{dof} degrees of freedom"));
                }
                None => {}
            }
            ui.separator();
            for component in &assembly.components {
                component_row(ui, model, component, &mut ask);
            }
            for found in &assembly.patterns {
                pattern::row(ui, model, found);
            }
            if !assembly.mates.is_empty() {
                ui.add_space(4.0);
                egui::CollapsingHeader::new("Mates")
                    .default_open(true)
                    .show(ui, |ui| {
                        for found in &assembly.mates {
                            mate_row(ui, model, found, &mut ask);
                        }
                    });
            }
        });
    if let Some(ask) = ask {
        do_ask(model, ask);
    }
}

/// The ways to what else the project holds: its parts, and its other assemblies.
fn others(ui: &mut egui::Ui, model: &Model, ask: &mut Option<Ask>) {
    let Some(session) = &model.session else {
        return;
    };
    let shown = session.assembly_document();
    let project = session.working_snapshot().project;
    if session.own_assembly().is_none() && ui.button("Back to Parts").clicked() {
        *ask = Some(Ask::View(None));
    }
    for other in project.assemblies() {
        if Some(&other.id) != shown.as_ref() && ui.button(format!("Open {}", other.name)).clicked()
        {
            *ask = Some(Ask::View(Some(other.id.clone())));
        }
    }
}

/// The Details panel on an assembly: what is wrong, if anything.
pub(crate) fn details(ui: &mut egui::Ui, model: &Model) {
    let Some(state) = &model.assembly else {
        return;
    };
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.strong("Assembly");
        if state.problems().is_empty() {
            ui.weak("No problems with the linked files.");
        }
        for problem in state.problems() {
            ui.label(&problem.message);
        }
    });
}

/// The Assembly tools of the ribbon.
pub(crate) fn ribbon(ui: &mut egui::Ui, model: &mut Model, large: bool) {
    let free = model.assembly.as_ref().is_some_and(|s| s.mate.is_none());
    let mut ask = None;
    for (label, icon, hint, chosen) in [
        (
            "Insert Component",
            "insert_part",
            "Place a part or sub-assembly file",
            Ask::Insert,
        ),
        (
            "Standard Part",
            "generic",
            "Place an ISO screw, nut, washer, pin or bearing",
            Ask::StandardPart,
        ),
        (
            "Smart Fasteners",
            "generic",
            "Fill holes with screws, washers and nuts",
            Ask::Fasten(None),
        ),
        (
            "Mate",
            "generic",
            "Join two faces, edges or vertices",
            Ask::Mate,
        ),
        (
            "Layout",
            "generic",
            "Sketch lines that parts are designed around",
            Ask::Layout,
        ),
        (
            "Exploded View",
            "generic",
            "Draw components apart, without moving them",
            Ask::Explode,
        ),
        (
            "Pack and Go",
            "generic",
            "Copy the assembly and every file it links into a folder",
            Ask::PackAndGo,
        ),
    ] {
        if crate::ribbon::tool_button(ui, label, icon, hint, false, free, large) {
            ask = Some(chosen);
        }
    }
    if let Some(ask) = ask {
        do_ask(model, ask);
    }
    let stopping = model.assembly.as_ref().is_some_and(|s| s.stop_at_collision);
    let hint = "While dragging, stop where components meet";
    if crate::ribbon::tool_button(
        ui,
        "Stop at Collision",
        "generic",
        hint,
        stopping,
        free,
        large,
    ) && let Some(state) = &mut model.assembly
    {
        state.stop_at_collision = !stopping;
    }
    ui.separator();
    super::checks::ribbon(ui, model, large);
}

/// The assembly entries of the Insert menu.
pub(crate) fn insert_menu(ui: &mut egui::Ui, model: &mut Model) {
    let mut ask = None;
    for (label, chosen) in [
        ("Component…", Ask::Insert),
        ("Standard Part…", Ask::StandardPart),
        ("Smart Fasteners…", Ask::Fasten(None)),
        ("Mate…", Ask::Mate),
        ("Exploded View…", Ask::Explode),
    ] {
        if ui.button(label).clicked() {
            ask = Some(chosen);
            ui.close();
        }
    }
    if let Some(ask) = ask {
        do_ask(model, ask);
    }
}
