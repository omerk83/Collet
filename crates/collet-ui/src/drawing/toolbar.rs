//! The toolbar of a drawing, as the owner's design has it: four tabs, and under each a row of
//! large buttons in groups. The tool in use is lit.

use collet_app_core::ORIENTATIONS;
use eframe::egui;

use super::Picked;
use super::tools::{Tool, Turn};
use super::tree::field_label;
use super::views::Mode;
use crate::actions::Action;
use crate::{Model, icons, ribbon};

/// A tab of the toolbar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    ViewLayout,
    Annotation,
    Tables,
    Sheet,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::ViewLayout, Tab::Annotation, Tab::Tables, Tab::Sheet];

    fn words(self) -> &'static str {
        match self {
            Tab::ViewLayout => "View Layout",
            Tab::Annotation => "Annotation",
            Tab::Tables => "Tables",
            Tab::Sheet => "Sheet",
        }
    }
}

/// What a button says and shows.
struct Face {
    label: &'static str,
    icon: &'static str,
    hint: &'static str,
}

const fn face(label: &'static str, icon: &'static str, hint: &'static str) -> Face {
    Face { label, icon, hint }
}

/// A button of the toolbar: large, with the picture over the words, or in the Onshape
/// layout a small one with both side by side. `why` is the tooltip of a greyed one.
pub(super) fn button(
    ui: &mut egui::Ui,
    large: bool,
    (label, icon): (&str, &str),
    on: bool,
    enabled: bool,
    (hint, why): (&str, &str),
) -> egui::Response {
    let response = if large {
        ribbon::large_button_as(ui, label, label, icon, on, enabled)
    } else {
        let image = icons::of(icon, ui).fit_to_exact_size(egui::Vec2::splat(icons::SMALL));
        ui.add_enabled(
            enabled,
            egui::Button::image_and_text(image, label).selected(on),
        )
    };
    let words = if enabled { hint } else { why };
    if words.is_empty() {
        response
    } else if enabled || large {
        response.on_hover_text(words)
    } else {
        response.on_disabled_hover_text(words)
    }
}

/// The row of tabs, as the ribbon's; returns the one shown.
fn tabs(ui: &mut egui::Ui, mut current: Tab) -> Tab {
    ui.horizontal(|ui| {
        for tab in Tab::ALL {
            let on = tab == current;
            let response = ribbon::tab_button(ui, tab.words(), on);
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, tab.words()));
            if response.clicked() {
                current = tab;
            }
        }
    });
    current
}

/// What the toolbar needs to know of the drawing.
struct Now {
    large: bool,
    /// The drawing has a model to make views of.
    of_something: bool,
    picked: Option<collet_core::ViewId>,
    mode: Mode,
}

const FIRST: &str = "Choose the model first";

impl Now {
    /// A button that needs the model only.
    fn model_button(&self, ui: &mut egui::Ui, face: &Face, on: bool) -> bool {
        let on_off = (face.hint, FIRST);
        let named = (face.label, face.icon);
        button(ui, self.large, named, on, self.of_something, on_off).clicked()
    }

    /// A button that works on the view picked.
    fn view_button(&self, ui: &mut egui::Ui, face: &Face, on: bool) -> Option<collet_core::ViewId> {
        let why = if self.of_something {
            "Pick a view first"
        } else {
            FIRST
        };
        let named = (face.label, face.icon);
        let enabled = self.picked.is_some();
        button(ui, self.large, named, on, enabled, (face.hint, why))
            .clicked()
            .then(|| self.picked.clone())
            .flatten()
    }

    /// A button that opens a menu.
    fn menu_button(
        &self,
        ui: &mut egui::Ui,
        face: &Face,
        on: bool,
        content: impl FnOnce(&mut egui::Ui),
    ) {
        let named = (face.label, face.icon);
        let response = button(
            ui,
            self.large,
            named,
            on,
            self.of_something,
            (face.hint, FIRST),
        );
        egui::Popup::menu(&response).show(content);
    }

    /// Whether the tool in use is one that `is` says.
    fn using(&self, is: impl Fn(&Tool) -> bool) -> bool {
        matches!(&self.mode, Mode::Tool(tool) if is(tool))
    }
}

/// The toolbar of a drawing; `large` in the SolidWorks layout.
pub(crate) fn ribbon(ui: &mut egui::Ui, model: &mut Model, large: bool) {
    if model.drawing.as_ref().is_some_and(|s| s.format.is_some()) {
        ui.horizontal_wrapped(|ui| super::format_edit::ribbon(ui, model, large));
        return;
    }
    let Some(state) = &mut model.drawing else {
        return;
    };
    state.tab = tabs(ui, state.tab);
    let tab = state.tab;
    let picked = match &state.picked {
        Picked::View(id) => Some(id.clone()),
        _ => None,
    };
    let mode = state.views.mode.clone();
    let drawing = model.drawing_document();
    let now = Now {
        large,
        of_something: drawing.as_ref().is_some_and(|d| d.model.is_some()),
        picked,
        mode,
    };
    // A button that does not fit goes to the next row whole (#673).
    ui.horizontal_wrapped(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        match tab {
            Tab::ViewLayout => view_layout(ui, model, &now),
            Tab::Annotation => annotation(ui, model, &now),
            Tab::Tables => tables(ui, model, &now),
            Tab::Sheet => sheet(ui, model, &now),
        }
    });
}

fn view_layout(ui: &mut egui::Ui, model: &mut Model, now: &Now) {
    let standard = face(
        "Standard 3 View",
        "standard-views",
        "Front, top and right views",
    );
    if now.model_button(ui, &standard, now.mode == Mode::Standard) {
        model.place_views(Mode::Standard);
    }
    let named = face("Model View", "model-view", "A view from a named side");
    let on = matches!(now.mode, Mode::Named(_));
    now.menu_button(ui, &named, on, |ui| {
        for orientation in ORIENTATIONS {
            if ui.button(field_label(orientation)).clicked() {
                model.place_views(Mode::Named(orientation));
                ui.close();
            }
        }
    });
    let from = "From the view picked";
    let projected = face("Projected View", "projected-view", from);
    let on = matches!(now.mode, Mode::Projected(_));
    if let Some(id) = now.view_button(ui, &projected, on) {
        model.place_views(Mode::Projected(id));
    }
    let auxiliary = face("Auxiliary View", "auxiliary-view", from);
    let on = matches!(now.mode, Mode::Edge(_) | Mode::Auxiliary(..));
    if let Some(id) = now.view_button(ui, &auxiliary, on) {
        model.place_views(Mode::Edge(id));
    }
    let flat = face(
        "Flat Pattern",
        "flat-pattern",
        "A sheet metal part laid flat, with its bend notes",
    );
    if now.model_button(ui, &flat, now.mode == Mode::FlatPattern) {
        model.place_views(Mode::FlatPattern);
    }
    ui.separator();
    for (face, turn) in [
        (
            face("Section View", "section-view", "Cut a view along a line"),
            Turn::Straight,
        ),
        (
            face("Half Section", "half-section", "Cut a quarter away"),
            Turn::Square,
        ),
        (
            face(
                "Aligned Section",
                "aligned-section",
                "Cut along two legs, turned into one plane",
            ),
            Turn::Angled,
        ),
    ] {
        let on = now.using(|t| match t {
            Tool::Cut { turn: now, .. } => *now == turn,
            // Once the line is drawn, its two points say it went straight.
            Tool::Section { line, .. } => turn == Turn::Straight && line.len() == 2,
            _ => false,
        });
        if now.model_button(ui, &face, on) {
            model.place_views(Mode::Tool(Tool::Cut {
                turn,
                on: None,
                points: Vec::new(),
            }));
        }
    }
    let detail = face("Detail View", "detail-view", "A circle of a view, larger");
    let on = now.using(|t| matches!(t, Tool::Circle { crop: false, .. } | Tool::Detail { .. }));
    if now.model_button(ui, &detail, on) {
        model.place_views(Mode::Tool(Tool::Circle {
            crop: false,
            on: None,
        }));
    }
    let broken = face(
        "Broken-out Section",
        "broken-out",
        "Cut into a view to a depth",
    );
    let on = now.using(|t| matches!(t, Tool::Pocket { .. }));
    if now.model_button(ui, &broken, on) {
        model.place_views(Mode::Tool(Tool::Pocket {
            on: None,
            points: Vec::new(),
        }));
    }
    ui.separator();
    let breaks = face(
        "Break View",
        "break-view",
        "Cut out the middle of a long view",
    );
    let on = now.using(|t| matches!(t, Tool::Break { .. }));
    now.menu_button(ui, &breaks, on, |ui| {
        for (label, upright) in [
            ("Vertical break lines", true),
            ("Horizontal break lines", false),
        ] {
            if ui.button(label).clicked() {
                model.place_views(Mode::Tool(Tool::Break { upright, on: None }));
                ui.close();
            }
        }
    });
    let crop = face("Crop View", "crop-view", "Keep only a circle of a view");
    let on = now.using(|t| matches!(t, Tool::Circle { crop: true, .. }));
    if now.model_button(ui, &crop, on) {
        model.place_views(Mode::Tool(Tool::Circle {
            crop: true,
            on: None,
        }));
    }
    // Until the drawing has a model, choosing one is what there is to do. Last, so that
    // nothing moves when it goes.
    if !now.of_something {
        ui.separator();
        choose_model(ui, model, now.large);
    }
}

fn dimension_tool(kind: Option<&'static str>) -> Mode {
    Mode::Tool(Tool::Dimension {
        kind,
        view: None,
        picks: Vec::new(),
    })
}

fn annotation(ui: &mut egui::Ui, model: &mut Model, now: &Now) {
    let smart = face(
        "Smart Dimension",
        "dimension",
        "Click things on a view, then where the text goes",
    );
    let on = now.using(|t| matches!(t, Tool::Dimension { kind: None, .. }));
    if now.model_button(ui, &smart, on) {
        model.place_views(dimension_tool(None));
    }
    let more = face(
        "More Dimensions",
        "more-dimensions",
        "Dimensions of one kind, chamfers, hole callouts and ordinates",
    );
    let on = now.using(|t| matches!(t, Tool::Dimension { kind: Some(_), .. }));
    now.menu_button(ui, &more, on, |ui| {
        for (label, kind) in [
            ("Horizontal", "horizontal"),
            ("Vertical", "vertical"),
            ("Angle", "angle"),
            ("Chamfer", "chamfer"),
            ("Hole Callout", "hole_callout"),
            ("Horizontal Ordinate", "ordinate_x"),
            ("Vertical Ordinate", "ordinate_y"),
        ] {
            if ui.button(label).clicked() {
                model.place_views(dimension_tool(Some(kind)));
                ui.close();
            }
        }
    });
    let items = face(
        "Model Items",
        "model-items",
        "The model's own dimensions: into the view picked, or into all views",
    );
    if now.model_button(ui, &items, false) {
        model.model_items(now.picked.clone());
    }
    ui.separator();
    for (face, kind) in [
        (
            face("Note", "note", "A note, with or without a leader"),
            "note",
        ),
        (face("Datum", "datum", "A datum feature letter"), "datum"),
        (
            face("Geometric Tolerance", "gtol", "A feature control frame"),
            "frame",
        ),
        (
            face(
                "Surface Finish",
                "surface-finish",
                "A surface finish symbol",
            ),
            "finish",
        ),
        (face("Weld Symbol", "weld-symbol", "A weld symbol"), "weld"),
    ] {
        let on = now.using(|t| matches!(t, Tool::Mark { kind: k, .. } if *k == kind));
        if now.model_button(ui, &face, on) {
            model.place_views(Mode::Tool(Tool::Mark { kind, on: None }));
        }
    }
    ui.separator();
    let balloon = face(
        "Balloon",
        "balloon",
        "Point at a component, then place its number",
    );
    let on = now.using(|t| matches!(t, Tool::Balloon { .. }));
    if now.model_button(ui, &balloon, on) {
        model.place_views(Mode::Tool(Tool::Balloon { on: None }));
    }
    let auto = face(
        "Auto Balloon",
        "auto-balloon",
        "A balloon for every component of the view picked",
    );
    if let Some(id) = now.view_button(ui, &auto, false) {
        model.auto_balloon(id);
    }
}

fn tables(ui: &mut egui::Ui, model: &mut Model, now: &Now) {
    let revisions = face(
        "Revision Table",
        "revision-table",
        "The revisions of this sheet",
    );
    if now.model_button(ui, &revisions, false) {
        model.revision_table();
    }
    for (face, kind) in [
        (
            face("Parts List", "parts-list", "The parts of the view picked"),
            "bom",
        ),
        (
            face("Hole Table", "hole-table", "The holes of the view picked"),
            "hole",
        ),
        (
            face("Bend Table", "bend-table", "The bends of the view picked"),
            "bend",
        ),
        (
            face("Cut List", "cut-list", "The members of the view picked"),
            "cut_list",
        ),
    ] {
        let on = now.using(|t| matches!(t, Tool::Table { kind: k, .. } if *k == kind));
        if let Some(view) = now.view_button(ui, &face, on) {
            model.place_views(Mode::Tool(Tool::Table { kind, view }));
        }
    }
}

fn sheet(ui: &mut egui::Ui, model: &mut Model, now: &Now) {
    let large = now.large;
    let add = ("Add sheet", "add-sheet");
    if button(ui, large, add, false, true, ("Another sheet", "")).clicked() {
        model.add_sheet();
    }
    choose_model(ui, model, large);
    ui.separator();
    for (label, icon, format) in [
        ("Export PDF…", "export-pdf", "pdf"),
        ("Export DXF…", "export-dxf", "dxf"),
    ] {
        let free = !model.exporting();
        let why = "An export is under way";
        if button(ui, large, (label, icon), false, free, ("", why)).clicked() {
            model.pending.push(Action::ExportDrawing(format));
        }
    }
}

fn choose_model(ui: &mut egui::Ui, model: &mut Model, large: bool) {
    let choose = ("Model…", "choose-model");
    let hint = "Choose the part or assembly this drawing is of";
    if button(ui, large, choose, false, true, (hint, "")).clicked() {
        model.pending.push(Action::ChooseDrawingModel);
    }
}
