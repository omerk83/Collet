//! The sketch editor: choosing a plane, entering a sketch, drawing in it and leaving it.
//!
//! Every change goes through the sketch commands (`feature.create`, `sketch.add`,
//! `sketch.remove`) as the rest of the window does. Each drawing step is its own undo step
//! on the session, so that Ctrl+Z inside the sketch takes back one step. Entering remembers
//! how deep the undo stack was: Ctrl+Z inside the sketch stops there, and Cancel undoes back
//! to it, which leaves the document exactly as it was before entering (U1).
//!
//! What is drawn comes from the build report: the solved positions of the entities, the
//! plane, the degrees of freedom and the entities that can still move.
//!
//! - [`geometry`]: planes, entities, distances and snap points.
//! - [`tools`]: the drawing tools and the `sketch.add` each click completes.
//! - `draw`: the view while sketching (the overlay, the pointer, the confirmation corner).
//! - [`measure`]: what a dimension measures, where it is drawn, what Smart Dimension makes.
//! - [`relations`]: the relations that fit a selection, and their marks.
//! - [`drag`]: dragging geometry with no tool active.
//! - `dimension`: Smart Dimension, the value field, and dimensions drawn in the view.

pub(crate) mod dimension;
pub mod drag;
pub(crate) mod draw;
pub mod edit;
pub mod equation;
pub(crate) mod external;
pub(crate) use draw::{dash_dot, lit as draw_lit};
mod corner;
pub mod geometry;
pub mod infer;
mod marks;
pub mod measure;
mod panel;
pub mod preview;
mod reference;
pub mod relations;
mod scale;
mod snap_model;
pub mod space;
pub mod space_relations;
mod text;
mod toolbar;
pub mod tools;

pub use toolbar::ribbon;

use glam::DVec2;

use collet_app_core::Actor;
use eframe::egui;
use serde_json::{Value, json};

pub use draw::{colour, entity_state};
pub(crate) use draw::{plane_corners, plane_inside, plane_size, view};
use edit::{Edit, Editing};
pub(crate) use geometry::{Datum, Plane, Shape};
pub use marks::tied as relation_ties;
use tools::{Drawing, Tool};

use crate::Model;
use crate::actions::{Action, Notice};
use crate::icons;
use crate::view3d::datums::{self, Target};

/// The feature type of a sketch.
pub const SKETCH: &str = "builtin/sketch";

/// What the window keeps about sketching.
#[derive(Debug, Default)]
pub struct Sketching {
    /// The datum plane under the pointer in the feature tree: its part and which.
    pub hover_plane: Option<(String, Datum)>,
    /// The datum plane selected in the feature tree.
    pub selected_plane: Option<(String, Datum)>,
    /// The part whose origin is selected.
    pub selected_origin: Option<String>,
    /// What the menu opened in the view by a right click on a datum belongs to.
    pub datum_menu: Option<crate::view3d::datums::Target>,
    /// Fit the view when it is next drawn: the sketch changed size under it.
    pub(crate) fit: bool,
    /// Set while "Sketch" waits for a plane to be chosen: the part.
    pub choosing: Option<String>,
    /// The sketch being edited.
    pub editor: Option<Editor>,
    /// The 3D sketch being edited.
    pub space: Option<space::SpaceEditor>,
    /// Set when the ribbon should turn to its Sketch tab.
    show_tab: bool,
    /// "Show Relations": every relation's mark shows, not only those of what is hovered or
    /// selected.
    pub show_relations: bool,
}

impl Sketching {
    /// True while a sketch is open or a plane is being chosen for one.
    pub fn active(&self) -> bool {
        self.open() || self.choosing.is_some()
    }

    /// True while a sketch, 2D or 3D, is open.
    pub fn open(&self) -> bool {
        self.editor.is_some() || self.space.is_some()
    }

    /// Points the camera straight at the sketch plane on the next frame.
    pub(crate) fn look_normal(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.turn = true;
        }
    }

    /// Selects a plane or the origin of `part`, or, given `None`, none of them.
    pub fn select_datum(&mut self, part: &str, target: Option<crate::view3d::datums::Target>) {
        use crate::view3d::datums::Target;
        self.selected_plane = match target {
            Some(Target::Plane(datum)) => Some((part.to_owned(), datum)),
            _ => None,
        };
        self.selected_origin = (target == Some(Target::Origin)).then(|| part.to_owned());
    }

    /// True once after a sketch was entered: the ribbon turns to its Sketch tab.
    pub fn take_tab(&mut self) -> bool {
        std::mem::take(&mut self.show_tab)
    }
}

/// How well an entity, or a sketch, is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Definition {
    /// It can still move, by this many degrees of freedom (for the sketch).
    Under(usize),
    /// It cannot move.
    Fully,
    /// Its relations contradict each other.
    Over,
}

impl Definition {
    /// The words of the status line.
    pub fn words(self) -> String {
        match self {
            Definition::Under(_) => "Under Defined".to_owned(),
            Definition::Fully => "Fully Defined".to_owned(),
            Definition::Over => "Over Defined".to_owned(),
        }
    }
}

/// A sketch as the last build left it.
#[derive(Debug, Clone, PartialEq)]
pub struct Contents {
    /// Its entities: solved positions if it built, stored ones if it did not.
    pub shapes: Vec<Shape>,
    /// Where it lies, if that is known.
    pub plane: Option<Plane>,
    /// How well it is defined.
    pub definition: Definition,
    /// The entities that can still move.
    pub free: Vec<String>,
    /// Why it did not build, or what the build warned about.
    pub message: Option<String>,
    /// The reference entities whose model edge was not found at the last build.
    pub lost: Vec<String>,
    /// Its entities in the sketch definition's JSON form, at the positions of `shapes`.
    pub entities: Value,
    /// Its stored constraints (relations).
    pub constraints: Value,
    /// Its stored driving dimensions.
    pub dimensions: Value,
}

impl Contents {
    /// The stored relations, as a list.
    pub fn relations(&self) -> &[Value] {
        self.constraints.as_array().map_or(&[], Vec::as_slice)
    }

    /// The stored dimensions, as a list.
    pub fn dimension_list(&self) -> &[Value] {
        self.dimensions.as_array().map_or(&[], Vec::as_slice)
    }
}

/// Smart Dimension in use: what was clicked so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dimensioning {
    /// Point references and entity ids, in the order clicked.
    pub picks: Vec<String>,
    /// The type a right-click fixed for the dimension about to be placed, until the next
    /// right-click: the pointer no longer chooses it.
    pub lock: Option<measure::Orient>,
}

/// A new dimension that over-defines the sketch, while the window asks what to do with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Asking {
    /// The dimension as the sketch stores it (with its place, without its id and value).
    pub dimension: Value,
    /// Its id now.
    pub id: String,
}

/// A delete of dimensions that equations use, while the window asks what to do with the
/// equations.
#[derive(Debug, Clone, PartialEq)]
pub struct Freezing {
    /// What was to be deleted.
    pub ids: Vec<String>,
    /// What the command said: which dimension is used by what.
    pub message: String,
}

/// The menu of a dimension, opened with a right-click on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// The dimension.
    pub id: String,
    /// Where the click was, on screen.
    pub pos: egui::Pos2,
}

/// The value field of a dimension being added or changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Typing {
    /// The dimension, as the sketch definition stores it, without its value.
    pub dimension: Value,
    /// Where it is placed, relative to its anchor.
    pub offset: DVec2,
    /// What is typed.
    pub text: String,
    /// The id of the dimension being changed; `None` for a new one.
    pub edit: Option<String>,
    /// True once the field had the keyboard.
    focused: bool,
    /// True when the field should take the keyboard with the caret at the end of the text
    /// (a dimension's name was just put in it) instead of selecting all of it.
    caret_at_end: bool,
}

/// The sketch being edited.
#[derive(Debug, Clone)]
pub struct Editor {
    /// The part.
    pub part: String,
    /// The sketch feature.
    pub sketch: String,
    /// Its name.
    pub name: String,
    /// The undo depth before entering: Cancel goes back to it.
    base: usize,
    /// The undo depth after entering: Ctrl+Z in the sketch stops there.
    floor: usize,
    /// True if entering made the sketch.
    new: bool,
    /// The plane it lies on.
    pub plane: Plane,
    /// The tool in use.
    pub drawing: Option<Drawing>,
    /// What is selected: entity ids, point references (`e_a.start`, `origin`) and
    /// dimension ids, in the order clicked.
    pub selected: Vec<String>,
    /// An edit tool (trim, offset, ...), while one is in use.
    pub editing: Option<Editing>,
    /// What that tool would draw and cut at the pointer, as last drawn.
    pub ghosts: Vec<preview::Ghost>,
    /// Smart Dimension, while it is in use.
    pub dimensioning: Option<Dimensioning>,
    /// The value field of a dimension, while it is open.
    pub typing: Option<Typing>,
    /// The fields of the selected text: its id, what it was, and what is typed.
    pub text: Option<(String, collet_sketch::TextSpec, text::Fields)>,
    /// The question "Make this dimension driven?", while it is open.
    pub asking: Option<Asking>,
    /// True while "Discard changes?" is asked, after Cancel.
    pub discarding: bool,
    /// The question "Delete and keep the values?", while it is open.
    pub freezing: Option<Freezing>,
    /// The menu of a dimension, while it is open.
    pub menu: Option<Menu>,
    /// The value field of the left pane: the dimension and what is typed in it.
    pub value_edit: Option<(String, String)>,
    /// The dimension whose name is being typed in the left pane, and the text so far.
    pub name_edit: Option<(String, String)>,
    /// A drag in progress.
    pub dragging: Option<drag::Dragging>,
    /// Turn the camera normal to the plane at the next frame.
    turn: bool,
    /// The points woken by resting the pointer on them while drawing (R4-4).
    pub wake: infer::Wake,
    /// The relation selected (by its mark or in the left pane), whose entities are lit.
    pub relation: Option<String>,
    /// The thing whose marks stay shown while the pointer is on one of them.
    mark_keep: Option<String>,
    /// The relation marks of the last frame: where on screen, and whose.
    marks: Vec<(egui::Rect, String)>,
    /// The menu of a mark: its relation and where it was opened.
    mark_menu: Option<(String, egui::Pos2)>,
    /// What the view picked of the model this frame (an edge or vertex to follow), and what
    /// it hovers; see `reference.rs`.
    pub model_pick: crate::view3d::Selection,
    /// What the sketch holds, as of a build.
    pub(crate) cache: Option<(u64, Contents)>,
}

impl Editor {
    /// The tool in use, if any.
    pub fn tool(&self) -> Option<Tool> {
        self.drawing.as_ref().map(|d| d.tool)
    }

    /// The relation marks shown in the last frame: their place on screen and the relation.
    pub fn marks(&self) -> &[(egui::Rect, String)] {
        &self.marks
    }
}

/// The feature `id` of `part` in the report on screen.
fn reported<'a>(model: &'a Model, part: &str, id: &str) -> Option<&'a Value> {
    let parts = model.display.as_ref()?.report["parts"].as_array()?;
    let part = parts.iter().find(|p| p["id"] == part)?;
    let features = part["features"].as_array()?;
    features.iter().find(|f| f["id"] == id)
}

/// The plane and the shapes of sketch `id` of `part` as the last build solved them; `None`
/// if it did not build (what a feature's panel shows of a sketch in the view).
pub(crate) fn solved(model: &Model, part: &str, id: &str) -> Option<(Plane, Vec<Shape>)> {
    let sketch = reported(model, part, id)?.get("sketch")?;
    let plane = Plane::from_json(&sketch["plane"])?;
    let shapes = sketch["entities"]
        .as_array()?
        .iter()
        .filter_map(Shape::from_json)
        .collect();
    Some((plane, shapes))
}

/// What sketch `id` of `part` holds, from the last build; the stored definition if it
/// did not build.
fn read(model: &mut Model, part: &str, id: &str) -> Option<Contents> {
    let feature = reported(model, part, id)?.clone();
    let shapes = |list: &Value| -> Vec<Shape> {
        let list = list.as_array().map_or(&[][..], Vec::as_slice);
        list.iter().filter_map(Shape::from_json).collect()
    };
    let warnings: Vec<&str> = feature["warnings"]
        .as_array()
        .map(|w| w.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    // The relations and dimensions are not in the report: they are read from the document.
    let params = crate::configurations::get_params(model, part, id);
    let stored = model
        .session
        .as_mut()
        .and_then(|session| session.run(Actor::User, "feature.get", params).ok());
    let definition = stored
        .map(|s| s["definition"].clone())
        .unwrap_or(Value::Null);
    if let Some(sketch) = feature.get("sketch") {
        let dof = sketch["degrees_of_freedom"].as_u64().unwrap_or(0) as usize;
        return Some(Contents {
            shapes: shapes(&sketch["entities"]),
            plane: Plane::from_json(&sketch["plane"]),
            definition: if dof == 0 {
                Definition::Fully
            } else {
                Definition::Under(dof)
            },
            free: sketch["free"]
                .as_array()
                .map(|f| {
                    f.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            message: (!warnings.is_empty()).then(|| warnings.join("\n")),
            lost: sketch["lost"]
                .as_array()
                .map(|l| {
                    l.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            entities: sketch["entities"].clone(),
            constraints: definition["constraints"].clone(),
            dimensions: definition["dimensions"].clone(),
        });
    }
    // Not built: draw what is stored, all of it in the colour of a sketch in error.
    let plane = definition["plane"]["datum"]
        .as_str()
        .and_then(Datum::of_key)
        .map(Datum::plane);
    Some(Contents {
        shapes: shapes(&definition["entities"]),
        plane,
        definition: if feature["status"] == "error" {
            Definition::Over
        } else {
            Definition::Under(0)
        },
        free: Vec::new(),
        message: feature["message"].as_str().map(str::to_owned),
        lost: Vec::new(),
        entities: definition["entities"].clone(),
        constraints: definition["constraints"].clone(),
        dimensions: definition["dimensions"].clone(),
    })
}

/// What the open sketch holds, as of the build on screen.
pub fn contents(model: &mut Model) -> Option<Contents> {
    let editor = model.sketch.editor.as_ref()?;
    if let Some((revision, contents)) = &editor.cache
        && *revision == model.revision
    {
        return Some(contents.clone());
    }
    let (part, sketch) = (editor.part.clone(), editor.sketch.clone());
    let read = read(model, &part, &sketch)?;
    let revision = model.revision;
    if let Some(editor) = &mut model.sketch.editor {
        editor.cache = Some((revision, read.clone()));
    }
    Some(read)
}

impl Model {
    /// The label of the last step on the undo stack.
    pub fn sketch_undo_label(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        session.bus().undo_stack().last().map(|e| e.label.clone())
    }

    fn undo_depth(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.bus().undo_stack().len())
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            error,
        });
    }

    /// The part a new sketch goes to: the selected feature's, or the first.
    fn sketch_part(&self) -> Option<String> {
        let selected = self.selected_row().map(|row| row.part);
        selected.or_else(|| {
            let parts = self.display.as_ref()?.report["parts"].as_array()?;
            Some(parts.first()?["id"].as_str()?.to_owned())
        })
    }

    /// "Sketch" on the ribbon: on the selected plane or planar face, or, with neither
    /// selected, ask for a plane.
    pub fn start_sketch(&mut self) {
        if self.session.is_none() || self.editing.is_some() || self.sketch.open() {
            return;
        }
        if let Some((part, datum)) = self.sketch.selected_plane.clone() {
            self.sketch_on(&part, json!({"datum": datum.key()}));
            return;
        }
        if let Some(row) = self.selected_row()
            && matches!(row.feature_type.as_str(), "builtin/plane" | "builtin/csys")
        {
            self.sketch_on(&row.part, json!({"plane": row.id}));
            return;
        }
        if let [face] = &self.selection.items[..]
            && face.kind == collet_viewport::Kind::Face
        {
            let (part, plane) = (face.part.clone(), face.reference.clone());
            self.sketch_on(&part, plane);
            return;
        }
        match self.sketch_part() {
            Some(part) => self.sketch.choosing = Some(part),
            None => self.say("There is no part to sketch in.", true),
        }
    }

    /// Makes a new sketch on `plane` (a sketch definition's `plane`) and enters it.
    pub fn sketch_on(&mut self, part: &str, plane: Value) {
        self.sketch.choosing = None;
        let base = self.undo_depth();
        let created = self.apply(Action::run(
            "feature.create",
            json!({"part": part, "type": SKETCH, "definition": {"plane": plane.clone()}}),
        ));
        let Ok(created) = created else {
            return;
        };
        let (Some(id), Some(name)) = (created["id"].as_str(), created["name"].as_str()) else {
            return;
        };
        let (id, name) = (id.to_owned(), name.to_owned());
        let lies = read(self, part, &id).and_then(|c| c.plane.filter(|_| c.message.is_none()));
        let plane = lies.or_else(|| {
            let datum = Datum::of_key(plane["datum"].as_str()?)?;
            // A datum sketch that did not build still lies on its datum.
            reported(self, part, &id)
                .is_some_and(|f| f["status"] != "error")
                .then(|| datum.plane())
        });
        let Some(plane) = plane else {
            let why = reported(self, part, &id)
                .and_then(|f| f["message"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let _ = self.apply(Action::Undo);
            self.say(format!("A sketch cannot be made there: {why}"), true);
            return;
        };
        self.enter(part, &id, &name, plane, base, true);
    }

    /// Enters the existing sketch `id` of `part` ("Edit Sketch").
    pub fn edit_sketch(&mut self, part: &str, id: &str) {
        if self.session.is_none() || self.editing.is_some() {
            return;
        }
        if self.sketch.open() {
            self.exit_sketch(true);
        }
        let name = reported(self, part, id)
            .and_then(|f| f["name"].as_str().map(str::to_owned))
            .unwrap_or_default();
        if reported(self, part, id).is_some_and(|f| f["type"] == space::SKETCH3D) {
            let depth = self.undo_depth();
            self.enter_3d(part, id, &name, depth, false);
            return;
        }
        let Some(plane) = read(self, part, id).and_then(|c| c.plane) else {
            self.say(
                format!(
                    "{name} does not build, so where it lies is not known; fix its plane first."
                ),
                true,
            );
            return;
        };
        let depth = self.undo_depth();
        self.enter(part, id, &name, plane, depth, false);
    }

    fn enter(&mut self, part: &str, id: &str, name: &str, plane: Plane, base: usize, new: bool) {
        self.sketch.choosing = None;
        self.sketch.selected_plane = None;
        self.sketch.show_tab = true;
        self.selection.items.clear();
        self.selected = Some(id.to_owned());
        self.sketch.editor = Some(Editor {
            part: part.to_owned(),
            sketch: id.to_owned(),
            name: name.to_owned(),
            base,
            floor: self.undo_depth(),
            new,
            plane,
            drawing: None,
            editing: None,
            ghosts: Vec::new(),
            selected: Vec::new(),
            dimensioning: None,
            typing: None,
            text: None,
            asking: None,
            freezing: None,
            menu: None,
            value_edit: None,
            name_edit: None,
            dragging: None,
            relation: None,
            mark_keep: None,
            marks: Vec::new(),
            mark_menu: None,
            discarding: false,
            turn: true,
            wake: infer::Wake::default(),
            cache: None,
            model_pick: crate::view3d::Selection::default(),
        });
        self.follow_sketch_view();
        self.say(format!("Editing {name}"), false);
    }

    /// Cancel: asks first if anything was done since entering the sketch.
    pub fn cancel_sketch(&mut self) {
        if self.sketch.space.is_some() {
            self.cancel_3d();
            return;
        }
        let depth = self.undo_depth();
        match &mut self.sketch.editor {
            Some(editor) if depth > editor.base => editor.discarding = true,
            _ => self.exit_sketch(false),
        }
    }

    /// The question Cancel asks, as SolidWorks words it.
    pub(crate) fn discard_question(&mut self, ctx: &egui::Context) {
        if !self.sketch.editor.as_ref().is_some_and(|e| e.discarding) {
            return;
        }
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("collet discard sketch")).show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            if crate::shortcuts::take_escape(ui) {
                answer = Some(false);
            }
            ui.heading("Discard changes?");
            ui.label("Everything done since entering the sketch will be lost.");
            ui.horizontal(|ui| {
                if ui.button("Discard changes").clicked() {
                    answer = Some(true);
                }
                if ui.button("Keep editing").clicked() {
                    answer = Some(false);
                }
            });
        });
        match answer {
            Some(true) => self.exit_sketch(false),
            Some(false) => {
                if let Some(editor) = &mut self.sketch.editor {
                    editor.discarding = false;
                }
            }
            None => {}
        }
    }

    /// Leaves the sketch. `keep` keeps what was drawn (Exit Sketch); otherwise everything
    /// since entering is undone (Cancel). A new sketch left with nothing drawn is dropped.
    pub fn exit_sketch(&mut self, keep: bool) {
        if self.sketch.space.is_some() {
            self.exit_3d(keep);
            return;
        }
        let Some(editor) = self.sketch.editor.clone() else {
            return;
        };
        let empty = contents(self).is_none_or(|c| c.shapes.is_empty());
        let keep = keep && !(editor.new && empty);
        self.sketch.editor = None;
        if keep {
            self.selected = Some(editor.sketch.clone());
            self.revision += 1;
            let steps = self.undo_depth().saturating_sub(editor.base);
            let label = if editor.new {
                editor.name.clone()
            } else {
                format!("Edit {}", editor.name)
            };
            if let Some(session) = self.session.as_mut() {
                // The drawing steps become one step; if that fails they simply stay separate.
                let _ = session.fold(steps, &label);
            }
            self.follow_sketch_view();
            self.say(format!("Exited {}", editor.name), false);
            self.finish_placing(&editor.sketch, true);
            return;
        }
        while self.undo_depth() > editor.base {
            if self.apply(Action::Undo).is_err() {
                break;
            }
        }
        self.follow_sketch_view();
        if self.selected_row().is_none() {
            self.selected = None;
        }
        self.say(format!("Cancelled: {}", editor.name), false);
        self.finish_placing(&editor.sketch, false);
    }

    /// Adds to the open sketch: `params` is a `sketch.add` without its part and sketch.
    fn add_to_sketch(&mut self, params: Value) -> bool {
        self.sketch_command("sketch.add", params).is_some()
    }

    /// Runs sketch command `command` on the open sketch (`params` without its part and
    /// sketch). If the sketch is over defined afterwards, the status line says so and how
    /// to take it back.
    pub fn sketch_command(&mut self, command: &str, mut params: Value) -> Option<Value> {
        if matches!(
            command,
            "sketch.trim" | "sketch.extend" | "sketch.offset" | "sketch.mirror" | "sketch.fillet"
        ) {
            self.place_as_built();
        }
        let editor = self.sketch.editor.as_ref()?;
        params["part"] = json!(editor.part);
        params["sketch"] = json!(editor.sketch);
        let done = self.apply(Action::run(command, params)).ok()?;
        if let Some(contents) = contents(self)
            && contents.definition == Definition::Over
        {
            let why = contents.message.unwrap_or_default();
            self.say(
                format!(
                    "Over defined: {}. Ctrl+Z takes the last step back.",
                    why.trim_end_matches('.')
                ),
                true,
            );
        }
        Some(done)
    }

    /// Writes where the last build put the entities into the file, where they differ from
    /// what is stored. The edit tools read the stored positions; an entity that follows the
    /// model (Convert Entities, a reference) is stored at a stand-in until it is moved, so a
    /// tool run on it would work from the wrong place (bug report #11).
    fn place_as_built(&mut self) {
        let Some(built) = contents(self).map(|c| c.entities) else {
            return;
        };
        let Some(editor) = &self.sketch.editor else {
            return;
        };
        let (part, sketch) = (editor.part.clone(), editor.sketch.clone());
        let stored = self.session.as_mut().and_then(|session| {
            session
                .run(
                    Actor::User,
                    "feature.get",
                    json!({"part": part, "id": sketch}),
                )
                .ok()
        });
        let stored = stored.map(|s| s["definition"]["entities"].clone());
        let moved = moved_entities(&built, stored.as_ref().unwrap_or(&Value::Null));
        if !moved.is_empty() {
            let _ = self.sketch_command("sketch.move", json!({ "entities": moved }));
        }
    }

    /// Removes the selected entities, relations and dimensions from the open sketch.
    fn remove_selected(&mut self) {
        let Some(editor) = &mut self.sketch.editor else {
            return;
        };
        // A selected relation goes alone.
        if let Some(relation) = editor.relation.take() {
            self.remove_item(&relation);
            return;
        }
        // Points are parts of entities; they go only with their entity.
        let ids: Vec<String> = std::mem::take(&mut editor.selected)
            .into_iter()
            .filter(|id| !id.contains('.') && id != "origin")
            .collect();
        if ids.is_empty() {
            return;
        }
        self.remove_ids(ids);
    }

    /// Removes `ids`. A dimension that equations use is not removed without asking: the
    /// window asks whether the equations may keep its value as a number.
    fn remove_ids(&mut self, ids: Vec<String>) {
        if self
            .sketch_command("sketch.remove", json!({ "ids": ids }))
            .is_some()
        {
            return;
        }
        let blocked = self
            .notice
            .as_ref()
            .filter(|n| n.error && n.text.contains("value kept"))
            .map(|n| n.text.clone());
        if let Some(message) = blocked {
            self.notice = None;
            if let Some(editor) = &mut self.sketch.editor {
                editor.freezing = Some(Freezing { ids, message });
            }
        }
    }

    /// Marks the selected entities as construction geometry (`true`) or ordinary geometry.
    fn set_construction(&mut self, construction: bool) {
        let Some(editor) = &self.sketch.editor else {
            return;
        };
        let ids = entities_of(&editor.selected);
        if ids.is_empty() {
            self.say("Select the entities to change first.", false);
            return;
        }
        let params = json!({"ids": ids, "construction": construction});
        let _ = self.sketch_command("sketch.set_construction", params);
    }

    /// Removes one relation or dimension from the open sketch.
    fn remove_item(&mut self, id: &str) {
        if let Some(editor) = &mut self.sketch.editor {
            editor.selected.retain(|s| s != id);
        }
        self.remove_ids(vec![id.to_owned()]);
    }
}

/// The entities of `built` that lie elsewhere than where `stored` has them, as `sketch.move`
/// takes them: the id and the shape.
fn moved_entities(built: &Value, stored: &Value) -> Vec<Value> {
    fn near(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => {
                (x.as_f64().unwrap_or(0.0) - y.as_f64().unwrap_or(0.0)).abs() < 1e-9
            }
            (Value::Array(x), Value::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(p, q)| near(p, q))
            }
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len() && x.iter().all(|(k, p)| y.get(k).is_some_and(|q| near(p, q)))
            }
            _ => a == b,
        }
    }
    let (Some(built), Some(stored)) = (built.as_array(), stored.as_array()) else {
        return Vec::new();
    };
    let mut moved = Vec::new();
    for item in built {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let Some(old) = stored.iter().find(|e| e["id"] == id) else {
            continue;
        };
        for key in ["line", "arc", "circle", "point"] {
            if let (Some(new), Some(was)) = (item.get(key), old.get(key))
                && !near(new, was)
            {
                moved.push(json!({"id": id, key: new}));
            }
        }
    }
    moved
}

/// Keeps the sketching state in line with the project: a sketch that is gone (undone, or
/// the project changed) is left, and opening a property panel leaves the sketch, keeping it.
fn sync(model: &mut Model) {
    let Some(editor) = &model.sketch.editor else {
        return;
    };
    if model.editing.is_some() {
        model.sketch.editor = None;
        return;
    }
    let (part, sketch) = (editor.part.clone(), editor.sketch.clone());
    if reported(model, &part, &sketch).is_none() || model.undo_depth() < editor.base {
        model.sketch.editor = None;
        return;
    }
    let depth = model.undo_depth();
    if let Some(editor) = &mut model.sketch.editor
        && depth < editor.floor
    {
        // Undone below the entry from elsewhere (the ribbon): the floor follows.
        editor.floor = depth;
    }
}

/// One step of Escape while choosing a plane or editing a sketch. False if no sketch is
/// involved, so the window can use Escape for its own panels.
pub(crate) fn on_cancel(model: &mut Model) -> bool {
    if model.sketch.choosing.is_some() {
        model.sketch.choosing = None;
        return true;
    }
    if model.sketch.space.is_some() {
        space::on_cancel(model);
        return true;
    }
    let Some(editor) = &mut model.sketch.editor else {
        return false;
    };
    // Out of the value field, the shape, the tool; never out of the sketch.
    if editor.typing.take().is_some() || editor.asking.take().is_some() {
        return true;
    }
    if editor.menu.take().is_some() {
        return true;
    }
    if let Some(editing) = &mut editor.editing {
        if editing.busy() {
            editing.finish();
        } else {
            editor.editing = None;
        }
        return true;
    }
    if let Some(dimensioning) = &mut editor.dimensioning {
        if dimensioning.picks.is_empty() {
            editor.dimensioning = None;
        } else {
            dimensioning.picks.clear();
        }
        return true;
    }
    // Escape keeps a spline that has enough points, as SolidWorks does.
    if let Some(params) = editor.drawing.as_mut().and_then(Drawing::finish) {
        model.add_to_sketch(params);
        return true;
    }
    match &mut editor.drawing {
        Some(drawing) if drawing.busy() => drawing.stop(),
        Some(_) => editor.drawing = None,
        None => {
            editor.selected.clear();
            editor.relation = None;
        }
    }
    true
}

/// Delete removes the sketch selection, never the sketch feature selected in the tree.
pub(crate) fn on_delete(model: &mut Model) {
    if model.sketch.space.is_some() {
        space::on_delete(model);
    }
    if model.sketch.editor.is_some() {
        model.remove_selected();
    }
}

/// Ctrl+Z while sketching undoes only what was drawn in this sketch. False if no sketch
/// is open, so the window undoes the part.
pub(crate) fn on_undo(model: &mut Model) -> bool {
    if model.sketch.space.is_some() {
        space::on_undo(model);
        return true;
    }
    let Some(editor) = &model.sketch.editor else {
        return false;
    };
    let floor = editor.floor;
    if let Some(drawing) = model
        .sketch
        .editor
        .as_mut()
        .and_then(|editor| editor.drawing.as_mut())
    {
        drawing.stop();
    }
    if model.undo_depth() > floor {
        model.pending.push(Action::Undo);
    } else {
        model.say("Nothing drawn in this sketch to undo.", false);
    }
    true
}

/// The id of a drawing tool's shortcut.
pub(crate) fn drawing_id(tool: Tool) -> &'static str {
    match tool {
        Tool::Line => "sketch.line",
        Tool::Rectangle => "sketch.rectangle",
        Tool::CenterRectangle => "sketch.center_rectangle",
        Tool::Circle => "sketch.circle",
        Tool::Arc => "sketch.arc",
        Tool::Ellipse => "sketch.ellipse",
        Tool::Spline => "sketch.spline",
        Tool::Point => "sketch.point",
        Tool::Text => "sketch.text",
    }
}

/// The id of an edit tool's shortcut.
pub(crate) fn edit_id(tool: Edit) -> &'static str {
    match tool {
        Edit::Trim => "sketch.trim",
        Edit::Extend => "sketch.extend",
        Edit::Offset => "sketch.offset",
        Edit::Mirror => "sketch.mirror",
        Edit::Fillet => "sketch.fillet",
        Edit::Slot => "sketch.slot",
        Edit::CenterSlot => "sketch.center_slot",
        Edit::ArcSlot => "sketch.arc_slot",
        Edit::Polygon => "sketch.polygon",
        Edit::Convert => "sketch.convert",
        Edit::Intersect => "sketch.intersection",
    }
}

pub(crate) fn use_drawing(model: &mut Model, tool: Tool) {
    let Some(editor) = &mut model.sketch.editor else {
        return;
    };
    let on = editor.tool() == Some(tool);
    editor.drawing = (!on).then(|| Drawing::new(tool));
    editor.editing = None;
    editor.dimensioning = None;
    editor.selected.clear();
}

fn use_edit(model: &mut Model, tool: Edit) {
    model.place_as_built();
    let Some(editor) = &mut model.sketch.editor else {
        return;
    };
    let on = editor.editing.as_ref().map(|editing| editing.edit) == Some(tool);
    let selected = editor.selected.clone();
    editor.editing = (!on).then(|| Editing::new(tool, &selected));
    editor.drawing = None;
    editor.dimensioning = None;
    editor.selected.clear();
}

/// Adds the relation called `rule` (`horizontal`, `tangent`...) to what is selected, if
/// the selection takes it: the keyboard form of the Add Relations buttons.
fn add_relation(model: &mut Model, rule: &str) {
    let Some(contents) = contents(model) else {
        return;
    };
    let Some(editor) = model.sketch.editor.as_ref() else {
        return;
    };
    let selected = editor.selected.clone();
    let offer = relations::offers(&selected, &contents.shapes, contents.relations())
        .into_iter()
        .find(|offer| offer.name.eq_ignore_ascii_case(rule));
    if let Some(offer) = offer {
        model.add_to_sketch(json!({ "constraints": offer.constraints }));
    }
}

/// Runs a sketch shortcut. False if `id` is not one of them.
pub(crate) fn command(model: &mut Model, id: &str) -> bool {
    if model.sketch.space.is_some() && space::command(model, id) {
        return true;
    }
    match id {
        "sketch.start" => model.start_sketch(),
        "sketch.start3d" => model.start_sketch_3d(),
        "sketch.exit" => model.exit_sketch(true),
        "sketch.dimension" => {
            let Some(editor) = &mut model.sketch.editor else {
                return true;
            };
            let on = editor.dimensioning.is_some();
            editor.dimensioning = (!on).then(Dimensioning::default);
            editor.drawing = None;
            editor.editing = None;
            editor.typing = None;
            editor.selected.clear();
        }
        "sketch.relations" => model.sketch.show_relations = !model.sketch.show_relations,
        _ if id.starts_with("sketch.relation.") => {
            add_relation(model, &id["sketch.relation.".len()..]);
        }
        "sketch.construction" => {
            let contents = contents(model);
            let selected = model
                .sketch
                .editor
                .as_ref()
                .map(|editor| entities_of(&editor.selected))
                .unwrap_or_default();
            let all = contents.is_some_and(|contents| {
                selected
                    .iter()
                    .filter_map(|id| contents.shapes.iter().find(|shape| shape.id == *id))
                    .all(|shape| shape.construction)
            });
            model.set_construction(!all);
        }
        "sketch.line" => use_drawing(model, Tool::Line),
        "sketch.rectangle" => use_drawing(model, Tool::Rectangle),
        "sketch.center_rectangle" => use_drawing(model, Tool::CenterRectangle),
        "sketch.circle" => use_drawing(model, Tool::Circle),
        "sketch.arc" => use_drawing(model, Tool::Arc),
        "sketch.ellipse" => use_drawing(model, Tool::Ellipse),
        "sketch.spline" => use_drawing(model, Tool::Spline),
        "sketch.point" => use_drawing(model, Tool::Point),
        "sketch.text" => use_drawing(model, Tool::Text),
        "sketch.trim" => use_edit(model, Edit::Trim),
        "sketch.extend" => use_edit(model, Edit::Extend),
        "sketch.offset" => use_edit(model, Edit::Offset),
        "sketch.mirror" => use_edit(model, Edit::Mirror),
        "sketch.fillet" => use_edit(model, Edit::Fillet),
        "sketch.slot" => use_edit(model, Edit::Slot),
        "sketch.center_slot" => use_edit(model, Edit::CenterSlot),
        "sketch.arc_slot" => use_edit(model, Edit::ArcSlot),
        "sketch.polygon" => use_edit(model, Edit::Polygon),
        "sketch.convert" => use_edit(model, Edit::Convert),
        "sketch.intersection" => use_edit(model, Edit::Intersect),
        _ => return false,
    }
    true
}

/// The left pane while sketching: what is open, what the tool wants, how defined it is.
/// While a plane is being chosen: the planes to choose from.
pub fn panel(ui: &mut egui::Ui, model: &mut Model) {
    crate::property::theme::pane(ui, |ui| {
        if let Some(part) = model.sketch.choosing.clone() {
            ui.strong("Sketch");
            ui.add_space(4.0);
            ui.label("Select a plane for the sketch: click one in the 3D view or here.");
            ui.weak("A flat face in the 3D view works too.");
            ui.add_space(4.0);
            let mut chosen = None;
            for choice in datums::sketch_planes(model, &part) {
                if ui.button(&choice.name).clicked() {
                    chosen = Some(choice.definition);
                }
            }
            ui.add_space(6.0);
            if ui.button("Cancel").clicked() {
                model.sketch.choosing = None;
            }
            if let Some(plane) = chosen {
                model.sketch_on(&part, plane);
            }
            return;
        }
        if model.sketch.space.is_some() {
            space::panel(ui, model);
            return;
        }
        let Some(contents) = contents(model) else {
            return;
        };
        panel::show(ui, model, &contents);
    });
}

/// What a selected reference is called in the left pane.
fn describe(contents: &Contents, reference: &str) -> String {
    use geometry::Geom;
    if reference == "origin" {
        return "Origin".to_owned();
    }
    if let Some((_, which)) = reference.split_once('.') {
        return format!("Point ({which})");
    }
    if let Some(dimension) = contents
        .dimension_list()
        .iter()
        .find(|d| d["id"] == reference)
    {
        return match dimension["value"].as_str() {
            Some(value) if dimension.get("driven").is_none() => format!("Dimension {value}"),
            _ => "Driven dimension".to_owned(),
        };
    }
    match contents.shapes.iter().find(|s| s.id == reference) {
        Some(shape) => match shape.geom {
            Geom::Point(_) => "Point",
            Geom::Line(..) => "Line",
            Geom::Arc { .. } => "Arc",
            Geom::Circle { .. } => "Circle",
            Geom::Ellipse { .. } => "Ellipse",
            Geom::Spline(..) => "Spline",
            Geom::Text { .. } => "Text",
        }
        .to_owned(),
        None => reference.to_owned(),
    }
}

/// The entities a selection touches: a point (`e_3.start`) stands for its entity, and each
/// entity counts once, in the order selected. Construction applies to these.
pub(crate) fn entities_of(selected: &[String]) -> Vec<String> {
    let mut entities: Vec<String> = Vec::new();
    for id in selected {
        let entity = id.split_once('.').map_or(id.as_str(), |(e, _)| e);
        if entity.starts_with("e_") && !entities.iter().any(|e| e == entity) {
            entities.push(entity.to_owned());
        }
    }
    entities
}

/// The open sketch's state on the status line (as of the last frame the view drew).
pub fn status(ui: &mut egui::Ui, model: &Model) {
    let flat = model.sketch.editor.as_ref().and_then(|e| e.cache.as_ref());
    let state = match &model.sketch.space {
        Some(editor) => editor.cached().and_then(|held| held.definition),
        None => flat.map(|(_, contents)| contents.definition),
    };
    let Some(state) = state else {
        return;
    };
    ui.separator();
    // In the colour the sketch is drawn in.
    let shown = ui.colored_label(draw::colour(state, ui.visuals().dark_mode), state.words());
    if let Definition::Under(n) = state {
        shown.on_hover_text(format!(
            "{n} degree{} of freedom left: add dimensions or relations",
            if n == 1 { "" } else { "s" }
        ));
    }
}

/// What the feature tree's plane rows and sketch rows asked for during a frame.
#[derive(Debug, Default)]
pub struct Planes {
    /// The plane under the pointer.
    hover: Option<(String, Datum)>,
    /// A plane clicked: selected, or unselected if it was.
    select: Option<(String, Datum)>,
    /// The origin clicked: its part.
    select_origin: Option<String>,
    /// "Sketch" chosen in a plane's menu.
    sketch_on: Option<(String, Datum)>,
    /// Hide or Show chosen in a menu: the part, the datum (`XY`, ..., `origin`) and whether
    /// it is to be hidden.
    hide: Option<(String, &'static str, bool)>,
    /// A sketch to enter: its part and id.
    pub edit: Option<(String, String)>,
}

impl Planes {
    /// Does what the rows asked for.
    pub fn apply(self, model: &mut Model) {
        model.sketch.hover_plane = self.hover;
        if let Some(clicked) = self.select {
            let again = model.sketch.selected_plane.as_ref() == Some(&clicked);
            let target = (!again).then_some(Target::Plane(clicked.1));
            model.sketch.select_datum(&clicked.0, target);
            model.selected = None;
        } else if let Some(part) = self.select_origin {
            let again = model.sketch.selected_origin.as_ref() == Some(&part);
            model
                .sketch
                .select_datum(&part, (!again).then_some(Target::Origin));
            model.selected = None;
        }
        if let Some((part, key, hidden)) = self.hide {
            model
                .pending
                .push(datums::set_hidden(&part, &[key], hidden));
        }
        if let Some((part, datum)) = self.sketch_on {
            model.sketch_on(&part, json!({"datum": datum.key()}));
        } else if let Some((part, id)) = self.edit {
            model.edit_sketch(&part, &id);
        }
    }
}

/// The datum planes and the origin of `part` at the top of its list in the feature tree:
/// hovering shows one in the view, a click selects it, and its menu starts a sketch on it or
/// hides it. A hidden one is greyed, as a hidden body is.
pub fn plane_rows(ui: &mut egui::Ui, sketching: &Sketching, part: &Value, planes: &mut Planes) {
    let part_id = part["id"].as_str().unwrap_or_default();
    let bare = crate::panels::list(&part["bodies"]).is_empty();
    let targets = Datum::ALL
        .into_iter()
        .map(Target::Plane)
        .chain([Target::Origin]);
    for target in targets {
        let shown = target.key().is_some_and(|key| datums::is_shown(part, key));
        let (name, icon) = match &target {
            Target::Plane(datum) => (datum.name(), "plane"),
            Target::Origin => ("Origin", "point"),
            Target::RefPlane(_) => continue,
        };
        let selected = match &target {
            Target::Plane(datum) => {
                sketching.selected_plane.as_ref() == Some(&(part_id.to_owned(), *datum))
            }
            Target::Origin => sketching.selected_origin.as_deref() == Some(part_id),
            Target::RefPlane(_) => false,
        };
        let mut label = egui::RichText::new(name);
        if !shown {
            label = label.weak();
        }
        let response = ui
            .horizontal(|ui| {
                let icon = icons::of(icon, ui)
                    .fit_to_exact_size(egui::Vec2::splat(icons::SMALL))
                    .tint(if shown {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::WHITE.gamma_multiply(0.45)
                    });
                ui.add(icon);
                ui.selectable_label(selected, label)
            })
            .inner;
        if let Target::Plane(datum) = target
            && response.hovered()
        {
            planes.hover = Some((part_id.to_owned(), datum));
        }
        if response.clicked() || response.secondary_clicked() && !selected {
            match &target {
                Target::Plane(datum) => planes.select = Some((part_id.to_owned(), *datum)),
                Target::Origin => planes.select_origin = Some(part_id.to_owned()),
                Target::RefPlane(_) => {}
            }
        }
        response.context_menu(|ui| {
            if let Target::Plane(datum) = target
                && ui.button("Sketch").clicked()
            {
                planes.sketch_on = Some((part_id.to_owned(), datum));
                ui.close();
            }
            let label = if shown { "Hide" } else { "Show" };
            let button = ui
                .add_enabled(!bare, egui::Button::new(label))
                .on_disabled_hover_text("A part with no body always shows its planes.");
            if button.clicked()
                && let Some(key) = target.key()
            {
                planes.hide = Some((part_id.to_owned(), key, shown));
                ui.close();
            }
        });
    }
}
