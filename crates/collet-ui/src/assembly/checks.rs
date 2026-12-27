//! The assembly's Evaluate windows: Interference Detection (18-1), Mass Properties and Bill
//! of Materials (18-4). Each is a command of the session; the exact shapes are worked out on
//! a thread of their own, never on the window's.

use collet_app_core::session::checks::{
    BomResult, BomType, CheckedCopy, InterferenceResult, MassResult, PendingCheck,
};
use collet_core::ComponentId;
use collet_core::shown::Shown;
use eframe::egui;
use serde_json::{Value, json};

use crate::actions::{Action, Notice};
use crate::{App, Model};

const INTERFERENCE: &str = "assembly.interference";
const MASS: &str = "assembly.mass_properties";
const BOM: &str = "assembly.bom";

/// Which of the windows a check answers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Interference,
    Mass,
    Bom,
}

/// The result of one window: nothing yet, the numbers, or why there are none.
type Answer<T> = Option<Result<T, String>>;

/// What the window keeps of the checks of the assembly shown.
#[derive(Default)]
pub(crate) struct Checks {
    interference_open: bool,
    coincidence: bool,
    with_clearance: bool,
    clearance: f64,
    selected_only: bool,
    interference: Answer<InterferenceResult>,
    /// The two part copies shown alone, after a line of the results was clicked.
    focus: Option<[Vec<ComponentId>; 2]>,
    mass_open: bool,
    include_hidden: bool,
    mass: Answer<MassResult>,
    bom_open: bool,
    bom_type: BomType,
    bom: Answer<BomResult>,
    running: Option<(Which, PendingCheck)>,
    /// True once the assembly has changed since the results were worked out.
    pub(crate) outdated: bool,
}

impl Checks {
    /// True if the copy at `path` is out of the picture because a pair is looked at.
    pub(crate) fn hides(&self, path: &[ComponentId]) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|pair| !pair.iter().any(|p| p == path))
    }

    fn put(&mut self, which: Which, answer: Result<Value, String>) {
        // A macro, since each result has its own type.
        macro_rules! read {
            () => {
                Some(answer.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())))
            };
        }
        match which {
            Which::Interference => self.interference = read!(),
            Which::Mass => self.mass = read!(),
            Which::Bom => self.bom = read!(),
        }
    }
}

impl Model {
    /// Takes in a finished check; true while one still runs.
    pub(super) fn follow_checks(&mut self) -> bool {
        let Some(state) = &mut self.assembly else {
            return false;
        };
        let checks = &mut state.checks;
        let Some((which, pending)) = &mut checks.running else {
            return false;
        };
        let Some(answer) = pending.poll() else {
            return true;
        };
        let which = *which;
        checks.running = None;
        if which == Which::Bom
            && let Ok(value) = &answer
            && let Some(path) = value["csv"].as_str()
        {
            self.notice = Some(Notice {
                text: format!("Saved {path}"),
                error: false,
            });
        }
        if let Some(state) = &mut self.assembly {
            state.checks.put(which, answer);
        }
        false
    }

    fn start_check(&mut self, which: Which, mut params: Value) {
        let Some(state) = &mut self.assembly else {
            return;
        };
        // One at a time; starting another stops the one that runs.
        state.checks.running = None;
        params["assembly"] = json!(state.doc);
        let command = match which {
            Which::Interference => INTERFERENCE,
            Which::Mass => MASS,
            Which::Bom => BOM,
        };
        state.checks.outdated = false;
        let Some(session) = &mut self.session else {
            return;
        };
        let started = session.start_check(command, params.clone());
        let answer = match started {
            Ok(Some(pending)) => {
                if let Some(state) = &mut self.assembly {
                    state.checks.running = Some((which, pending));
                }
                return;
            }
            // A kernel made elsewhere has no thread to go to.
            Ok(None) => self.apply(Action::run(command, params)),
            Err(e) => Err(e.to_string()),
        };
        if let Some(state) = &mut self.assembly {
            state.checks.put(which, answer);
        }
    }
}

/// The buttons of the ribbon.
pub(crate) fn ribbon(ui: &mut egui::Ui, model: &mut Model, large: bool) {
    let mut chosen = None;
    for (label, icon, hint, which) in [
        (
            "Interference Detection",
            "tools.measure",
            "Find components that overlap or come too close",
            Which::Interference,
        ),
        (
            "Mass Properties",
            "tools.mass",
            "What the assembly weighs, and where",
            Which::Mass,
        ),
        (
            "Bill of Materials",
            "generic",
            "The parts the assembly is made of, and how many",
            Which::Bom,
        ),
    ] {
        if crate::ribbon::tool_button(ui, label, icon, hint, false, true, large) {
            chosen = Some(which);
        }
    }
    let Some(which) = chosen else {
        return;
    };
    let Some(state) = &mut model.assembly else {
        return;
    };
    match which {
        // Waits for Calculate, as SolidWorks does.
        Which::Interference => state.checks.interference_open = true,
        Which::Mass => {
            state.checks.mass_open = true;
            let params = json!({"include_hidden": state.checks.include_hidden});
            model.start_check(Which::Mass, params);
        }
        Which::Bom => {
            state.checks.bom_open = true;
            let params = json!({"type": state.checks.bom_type});
            model.start_check(Which::Bom, params);
        }
    }
}

/// What a window asked for.
enum Ask {
    Start(Which, Value),
    SaveCsv(BomType),
    Focus(Option<[Vec<ComponentId>; 2]>),
}

/// The state of the answer above the numbers: working, out of date, or what went wrong.
fn header<'a, T>(
    ui: &mut egui::Ui,
    answer: &'a Answer<T>,
    working: bool,
    outdated: bool,
) -> Option<&'a T> {
    if working {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Calculating…");
        });
        return None;
    }
    match answer {
        None => None,
        Some(Err(why)) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            None
        }
        Some(Ok(found)) => {
            if outdated {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "The assembly has changed since this was worked out.",
                );
            }
            Some(found)
        }
    }
}

fn skipped(ui: &mut egui::Ui, lines: &[String]) {
    for line in lines {
        ui.colored_label(ui.visuals().warn_fg_color, line);
    }
}

fn pair_name(a: &CheckedCopy, b: &CheckedCopy) -> String {
    format!("{}  and  {}", a.name, b.name)
}

fn interference_window(
    ctx: &egui::Context,
    shown: Shown,
    checks: &mut Checks,
    selected: Option<&ComponentId>,
    ask: &mut Option<Ask>,
) {
    if !checks.interference_open {
        return;
    }
    let mut open = true;
    let working = matches!(checks.running, Some((Which::Interference, _)));
    egui::Window::new("Interference Detection")
        .id(egui::Id::unique("collet interference"))
        .open(&mut open)
        .default_width(340.0)
        .default_pos(egui::pos2(300.0, 200.0))
        .vscroll(true)
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            ui.checkbox(&mut checks.coincidence, "Treat coincidence as interference");
            ui.horizontal(|ui| {
                ui.checkbox(&mut checks.with_clearance, "Clearance of");
                if checks.clearance <= 0.0 {
                    checks.clearance = 1.0;
                }
                ui.add_enabled(
                    checks.with_clearance,
                    crate::lengths::drag(&mut checks.clearance, shown)
                        .range(0.001..=1000.0)
                        .speed(0.1),
                );
            });
            ui.add_enabled(
                selected.is_some(),
                egui::Checkbox::new(&mut checks.selected_only, "Selected component only"),
            );
            if ui.button("Calculate").clicked() {
                let mut params = json!({"coincidence": checks.coincidence});
                if checks.with_clearance {
                    params["clearance"] = json!(checks.clearance);
                }
                if let Some(id) = selected.filter(|_| checks.selected_only) {
                    params["components"] = json!([id]);
                }
                *ask = Some(Ask::Start(Which::Interference, params));
            }
            ui.separator();
            let Some(found) = header(ui, &checks.interference, working, checks.outdated) else {
                return;
            };
            let count = found.interferences.len() + found.coincidences.len();
            ui.strong(match count {
                0 => format!("No interference among {} parts.", found.checked),
                1 => "1 interference".to_owned(),
                n => format!("{n} interferences"),
            });
            let mut line = |ui: &mut egui::Ui, a: &CheckedCopy, b: &CheckedCopy, text: String| {
                let pair = [a.component.clone(), b.component.clone()];
                let on = checks.focus.as_ref() == Some(&pair);
                if ui.selectable_label(on, text).clicked() {
                    *ask = Some(Ask::Focus((!on).then_some(pair)));
                }
            };
            for o in &found.interferences {
                let text = format!("{}: {}", pair_name(&o.a, &o.b), shown.volume(o.volume, 3));
                line(ui, &o.a, &o.b, text);
            }
            for n in &found.coincidences {
                let text = format!("{}: touching", pair_name(&n.a, &n.b));
                line(ui, &n.a, &n.b, text);
            }
            if !found.clearances.is_empty() {
                ui.add_space(4.0);
                ui.strong("Closer than the clearance");
                for n in &found.clearances {
                    let text =
                        format!("{}: {}", pair_name(&n.a, &n.b), shown.length(n.distance, 3));
                    line(ui, &n.a, &n.b, text);
                }
            }
            skipped(ui, &found.skipped);
        });
    if !open {
        checks.interference_open = false;
        *ask = Some(Ask::Focus(None));
    }
}

fn mass_window(ctx: &egui::Context, shown: Shown, checks: &mut Checks, ask: &mut Option<Ask>) {
    if !checks.mass_open {
        return;
    }
    let mut open = true;
    let working = matches!(checks.running, Some((Which::Mass, _)));
    egui::Window::new("Assembly Mass Properties")
        .id(egui::Id::unique("collet assembly mass"))
        .open(&mut open)
        .default_width(340.0)
        .default_pos(egui::pos2(320.0, 200.0))
        .default_height(420.0)
        .vscroll(true)
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            let hidden = ui
                .checkbox(&mut checks.include_hidden, "Include hidden components")
                .changed();
            if hidden || ui.button("Recalculate").clicked() {
                let params = json!({"include_hidden": checks.include_hidden});
                *ask = Some(Ask::Start(Which::Mass, params));
            }
            ui.separator();
            let Some(m) = header(ui, &checks.mass, working, checks.outdated) else {
                return;
            };
            if m.materials.is_empty() {
                ui.label("No material: PLA assumed.");
            } else {
                ui.label(format!("Material: {}", m.materials.join(", ")));
            }
            ui.strong(format!("Mass: {}", shown.mass(m.mass, 4)));
            ui.label(format!("Volume: {}", shown.volume(m.volume, 4)));
            ui.label(format!("Surface area: {}", shown.area(m.area, 4)));
            let [x, y, z] = m.centre_of_mass.map(|v| shown.length_number(v, 4));
            ui.label(format!(
                "Centre of mass: X {x}, Y {y}, Z {z} {}",
                shown.symbol()
            ));
            for (title, tensor) in [
                (
                    "Moments of inertia at the centre of mass",
                    m.inertia_at_centre,
                ),
                ("Moments of inertia at the origin", m.inertia_at_origin),
            ] {
                ui.separator();
                ui.label(format!("{title} ({})", shown.inertia_unit()));
                for (name, value) in ["Ixx", "Iyy", "Izz", "Ixy", "Ixz", "Iyz"]
                    .iter()
                    .zip(tensor)
                {
                    ui.monospace(format!("{name} {:>14}", shown.inertia_number(value, 3)));
                }
            }
            skipped(ui, &m.skipped);
        });
    checks.mass_open = open;
}

fn bom_window(ctx: &egui::Context, shown: Shown, checks: &mut Checks, ask: &mut Option<Ask>) {
    if !checks.bom_open {
        return;
    }
    let mut open = true;
    let working = matches!(checks.running, Some((Which::Bom, _)));
    egui::Window::new("Bill of Materials")
        .id(egui::Id::unique("collet bill of materials"))
        .open(&mut open)
        .default_width(560.0)
        .default_pos(egui::pos2(300.0, 180.0))
        .scroll([true, true])
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            let before = checks.bom_type;
            let label = |kind| match kind {
                BomType::TopLevel => "Top-level only",
                BomType::PartsOnly => "Parts only",
                BomType::Indented => "Indented",
            };
            ui.horizontal(|ui| {
                egui::ComboBox::from_label("List")
                    .selected_text(label(before))
                    .show_ui(ui, |ui| {
                        for kind in [BomType::TopLevel, BomType::PartsOnly, BomType::Indented] {
                            ui.selectable_value(&mut checks.bom_type, kind, label(kind));
                        }
                    });
                if checks.bom_type != before || ui.button("Refresh").clicked() {
                    let params = json!({"type": checks.bom_type});
                    *ask = Some(Ask::Start(Which::Bom, params));
                }
                if ui.button("Save as CSV…").clicked() {
                    *ask = Some(Ask::SaveCsv(checks.bom_type));
                }
            });
            ui.separator();
            let Some(found) = header(ui, &checks.bom, working, checks.outdated) else {
                return;
            };
            egui::Grid::new("bom-rows").striped(true).show(ui, |ui| {
                for title in [
                    "Item",
                    "Part number",
                    "Description",
                    "Qty",
                    "Configuration",
                    "Material",
                ] {
                    ui.strong(title);
                }
                ui.strong(format!("Mass ({})", shown.mass_symbol()));
                ui.end_row();
                for row in &found.rows {
                    ui.label(&row.item);
                    ui.label(format!("{}{}", "    ".repeat(row.level), row.part_number));
                    ui.label(&row.description);
                    ui.label(row.quantity.to_string());
                    ui.label(&row.configuration);
                    ui.label(&row.material);
                    ui.label(
                        row.total_mass
                            .map_or_else(|| "-".to_owned(), |m| shown.mass_number(m, 3)),
                    );
                    ui.end_row();
                }
            });
            skipped(ui, &found.skipped);
        });
    checks.bom_open = open;
}

impl App {
    /// The open Evaluate windows of the assembly shown.
    pub(crate) fn assembly_checks(&mut self, ctx: &egui::Context) {
        let shown = Shown(self.model.length_unit());
        let Some(state) = &mut self.model.assembly else {
            return;
        };
        let mut ask = None;
        let selected = state.selected.clone();
        interference_window(ctx, shown, &mut state.checks, selected.as_ref(), &mut ask);
        mass_window(ctx, shown, &mut state.checks, &mut ask);
        bom_window(ctx, shown, &mut state.checks, &mut ask);
        match ask {
            None => {}
            Some(Ask::Start(which, params)) => {
                if which == Which::Interference {
                    state.checks.focus = None;
                    self.model.recompose();
                }
                self.model.start_check(which, params);
                ctx.request_repaint();
            }
            Some(Ask::Focus(pair)) => {
                if state.checks.focus != pair {
                    state.checks.focus = pair;
                    self.model.recompose();
                }
                ctx.request_repaint();
            }
            Some(Ask::SaveCsv(kind)) => {
                let name = self
                    .model
                    .assembly_document()
                    .map_or_else(|| "bom".to_owned(), |a| format!("{} BOM", a.name));
                let folder = self.model.folder.clone();
                let picked = self.files.folders().pick_export(
                    "Save the bill of materials",
                    folder.as_deref(),
                    &name,
                    "csv",
                );
                if let Some(path) = picked {
                    let params = json!({"type": kind, "path": path.display().to_string()});
                    self.model.start_check(Which::Bom, params);
                    ctx.request_repaint();
                }
            }
        }
    }
}
