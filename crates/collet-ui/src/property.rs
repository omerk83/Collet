//! The property panel: creating or editing a feature by hand.
//!
//! The panel is made from the feature type's declared inputs ([`collet_app_core::Param`]),
//! so a new feature type gets a panel without code here. While it is open a *preview
//! transaction* is open on the session: every change of an input runs the one command that
//! OK would run (`feature.create` or `feature.edit`) on the working copy, and the window
//! shows that. OK commits the transaction as one undo step; Cancel drops it, and the
//! document never saw it.
//!
//! The Preview switch at the top (remembered in the settings) turns that off: then nothing
//! runs until OK, and the view shows the model as it is in front of the feature. With it on,
//! the faces the feature makes are tinted (`view3d::PREVIEW_TINT`), and a feature that does
//! not build is said to have failed and the view falls back to the model in front of it.

use std::time::{Duration, Instant};

use collet_app_core::{
    Actor, Built, Delta, Display, DisplayBody, EntityKind, KindInfo, Param, ParamKind, Session,
};
use collet_viewport::{Filter, Kind};
use eframe::egui;
use serde_json::{Map, Value, json};

pub(crate) mod cues;
mod field;
pub(crate) mod handles;
mod hole_panel;
mod hole_section;
mod holes;
mod layout;
mod place;
pub(crate) mod regions;
mod sheet;

use crate::Model;
use crate::actions::{Notice, Row};
use crate::view3d::{Named, View3d};

pub(crate) mod axis;
mod direction;
mod finish;
mod pattern_cues;
mod words;

use direction::is_direction;
use field::{SketchLine, field, sketch_lines, width};
pub(crate) use place::Placing;
mod picking;
pub(crate) mod theme;
mod view_pick;
pub(crate) mod widgets;

/// The viewport's word for a kind of entity.
fn kind_of(entity: EntityKind) -> Kind {
    match entity {
        EntityKind::Face => Kind::Face,
        EntityKind::Edge => Kind::Edge,
        EntityKind::Vertex => Kind::Vertex,
    }
}

fn plural(entity: EntityKind) -> &'static str {
    match entity {
        EntityKind::Face => "faces",
        EntityKind::Edge => "edges",
        EntityKind::Vertex => "vertices",
    }
}

/// The face of an entry that stands for all the edges of a face
/// (`{"query": {"edges_of": {"face": ..}}}`), as the selection of that face.
fn edges_of_face(entry: &Value) -> Option<&Value> {
    let face = entry.get("query")?.get("edges_of")?;
    face["face"].is_string().then_some(face)
}

/// What an input that takes edges stores for something picked in the view: an edge as it
/// is, a face as the query for all its edges (so that a rebuild finds them again).
fn entry_of(named: &Named, faces_too: bool) -> Value {
    match named.kind {
        Kind::Face if faces_too => json!({"query": {"edges_of": named.reference}}),
        _ => named.reference.clone(),
    }
}

/// A selection as a line of the panel.
fn entry_text(entry: &Value) -> String {
    let names = |list: &Value| {
        let names: Vec<&str> = list
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        names.join(" | ")
    };
    if let Some(face) = entry["face"].as_str() {
        face.to_owned()
    } else if let Some(datum) = entry["datum"].as_str() {
        crate::sketch::geometry::Datum::of_key(datum)
            .map(|d| d.name().to_owned())
            .unwrap_or_else(|| datum.to_owned())
    } else if let Some(plane) = entry["plane"].as_str() {
        format!("Plane {plane}")
    } else if let Some(face) = edges_of_face(entry) {
        format!("Face {}", face["face"].as_str().unwrap_or("?"))
    } else if entry["edge"]["between"].is_array() {
        names(&entry["edge"]["between"])
    } else if entry["vertex"]["of"].is_array() {
        names(&entry["vertex"]["of"])
    } else if let Some(query) = entry.get("query") {
        format!("rule: {query}")
    } else {
        entry.to_string()
    }
}

/// A feature being created or edited.
#[derive(Debug, Clone)]
pub struct Editing {
    /// The part.
    pub part: String,
    /// The feature being edited; `None` while a new one is being made.
    pub feature: Option<String>,
    /// Its type.
    pub kind: KindInfo,
    /// The document's unit of length, in which a plain number is read.
    unit: collet_core::Unit,
    /// The panel's heading, and the label of the undo step.
    pub title: String,
    /// The value of each input, in the order of the type's inputs.
    values: Vec<Value>,
    /// Keys of the definition that are not among the inputs; kept as they are.
    rest: Map<String, Value>,
    /// The sketches a profile can be: id and name.
    sketches: Vec<(String, String)>,
    /// The reference planes in front of the feature, for a plane input to pick from.
    planes: Vec<(String, String)>,
    /// The earlier features that add or cut material, which a pattern or mirror can repeat:
    /// id and name.
    seeds: Vec<(String, String)>,
    /// The other parts of the project, by id and name.
    parts: Vec<(String, String)>,
    /// The lines of each of those sketches, for an input that takes one.
    lines: Vec<(String, Vec<SketchLine>)>,
    /// The points of each of those sketches, for the single holes of a hole feature.
    points: Vec<(String, Vec<holes::SketchPoint>)>,
    /// The point whose hole is edited on its own.
    hole: Option<String>,
    /// True while a hole panel shows its Positions tab.
    hole_positions: bool,
    /// The face last clicked for a hole was not a flat one.
    flat_needed: bool,
    /// The table size that Custom dimensions replaced, to go back to.
    table_size: Option<String>,
    /// The input that takes picks from the 3D view now.
    pub picking: Option<usize>,
    /// Picking as it was when the view was last told.
    picking_shown: Option<usize>,
    /// Entries of the picking input that are not something on screen (rules, lost names).
    others: Vec<Value>,
    /// The bodies in front of the feature: what its selections pick from.
    pub input: Vec<DisplayBody>,
    /// The bodies as they are just after the edited feature, when features follow it: the
    /// part rolled back to the feature while it is edited, as SolidWorks shows it. `None`
    /// for a new feature and for the last one, whose result is the whole build.
    pub through: Option<Vec<DisplayBody>>,
    /// The material the feature adds and removes as the inputs stand (the last build).
    delta: Option<Delta>,
    /// What was last tried on the working copy: a definition, or what was missing for one.
    attempted: Option<Result<Value, String>>,
    /// True if a command of this panel is in the working copy.
    executed: bool,
    /// Why there is no result, if there is none.
    pub problem: Option<String>,
    /// What the build says about the feature as previewed, if it did not simply build.
    pub build: Option<String>,
    /// True if the feature as previewed failed to build (`build` says why).
    pub failed: bool,
    /// Set when the bodies as previewed reach implausibly far (see `finish::far_warning`).
    pub far: Option<String>,
    /// The definition of the feature being edited as the document holds it; `None` for a
    /// new one. What is "nothing to run".
    original: Option<Value>,
    /// For an edit in a part with configurations: which of them the change is for.
    configured: Option<crate::configurations::Choice>,
    /// The inputs as the panel opened them: with configurations, only what differs from
    /// this is changed.
    opened: Map<String, Value>,
    /// The id of the feature the working copy previews: the edited one, or the new one once
    /// it was made.
    made: Option<String>,
    /// When an input was last typed into; a typed value is built after a short pause.
    typed_at: Option<Instant>,
    /// The preview job in the worker, if one is on its way.
    pending: Option<u64>,
    /// OK was pressed and the panel closes once the build it waits for is there.
    pub(crate) ok_asked: bool,
    /// The bodies of the last preview that built: what stays on screen, dimmed, while a
    /// newer one fails.
    good: Option<Vec<DisplayBody>>,
    /// The build as the document holds it, for when the working copy holds nothing.
    document: Option<Display>,
    /// The closed regions of the profile's sketch, for picking them in the view.
    contours: regions::Contours,
    /// Where the grab points of the handles over the view were last drawn (for tests and for
    /// telling the view the pointer is busy with one).
    pub handle_tips: Vec<egui::Pos2>,
    /// Where their arrows start.
    pub handle_bases: Vec<egui::Pos2>,
    /// True while the pending build is the one of the feature as the document has it.
    initial: bool,
}

/// When a panel builds its preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewTiming {
    /// How long a typed value rests before it is built. Picks and choices are built at once.
    pub debounce: Duration,
    /// Wait for the worker in the same frame. For tests that read the result right away.
    pub wait: bool,
}

impl Default for PreviewTiming {
    fn default() -> Self {
        PreviewTiming {
            debounce: Duration::from_millis(300),
            wait: false,
        }
    }
}

/// What running the inputs on the working copy came to.
#[allow(clippy::large_enum_variant)] // one lives at a time
enum Step {
    /// The inputs are what was run last.
    Nothing,
    /// The command ran and the build is on its way.
    Waiting,
    /// The command ran and this is the build.
    Built(Built),
    /// The command did not run, or ran and was not built: the working copy is the document.
    Refused,
}

impl Editing {
    /// What input `key` holds now; `None` if the type has no such input.
    pub fn value(&self, key: &str) -> Option<&Value> {
        let at = self.kind.params.iter().position(|p| p.key == key)?;
        self.values.get(at)
    }

    fn start(
        model: &Model,
        part: &str,
        feature: Option<&Row>,
        kind: KindInfo,
        definition: &Map<String, Value>,
    ) -> Editing {
        let rows = model.rows();
        // A profile is a sketch in front of the feature (or anywhere in a part's built
        // features, for a new one, which goes to the end).
        let sketches: Vec<(String, String)> = rows
            .iter()
            .filter(|row| row.part == part)
            .take_while(|row| feature.is_none_or(|f| row.id != f.id))
            .filter(|row| {
                // Members run along the lines of either kind of sketch; profiles are flat.
                let flat = row.feature_type == "builtin/sketch";
                let space = row.feature_type == crate::sketch::space::SKETCH3D
                    && kind.type_name == "builtin/structural_member";
                (flat || space) && row.status != "rolled_back"
            })
            .map(|row| (row.id.clone(), row.name.clone()))
            .collect();
        let planes: Vec<(String, String)> = rows
            .iter()
            .filter(|row| row.part == part)
            .take_while(|row| feature.is_none_or(|f| row.id != f.id))
            .filter(|row| row.feature_type == "builtin/plane" && row.status != "rolled_back")
            .map(|row| (row.id.clone(), row.name.clone()))
            .collect();
        let seeds: Vec<(String, String)> = rows
            .iter()
            .filter(|row| row.part == part)
            .take_while(|row| feature.is_none_or(|f| row.id != f.id))
            .filter(|row| {
                matches!(
                    row.feature_type.as_str(),
                    "builtin/extrude"
                        | "builtin/revolve"
                        | "builtin/sweep"
                        | "builtin/loft"
                        | "builtin/coil"
                        | "builtin/hole"
                        | "builtin/rib"
                ) && row.status != "rolled_back"
            })
            .map(|row| (row.id.clone(), row.name.clone()))
            .collect();
        let parts: Vec<(String, String)> = model
            .display
            .as_ref()
            .and_then(|display| display.report["parts"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?)))
            .filter(|(id, _)| *id != part)
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .collect();
        let lines = sketches
            .iter()
            .map(|(id, _)| (id.clone(), sketch_lines(model, part, id)))
            .collect();
        let points = if kind.type_name == "builtin/hole" {
            sketches
                .iter()
                .map(|(id, _)| (id.clone(), holes::sketch_points(model, part, id)))
                .collect()
        } else {
            Vec::new()
        };
        let values = kind
            .params
            .iter()
            .map(|param| match (&param.kind, definition.get(&param.key)) {
                (
                    ParamKind::Length { .. } | ParamKind::Angle { .. } | ParamKind::Number { .. },
                    Some(Value::Number(n)),
                ) => {
                    json!(n.to_string())
                }
                (_, Some(value)) => value.clone(),
                // An existing feature that leaves an optional length out does not use it:
                // a default here would change the feature by opening it.
                (ParamKind::Length { .. } | ParamKind::Angle { .. }, None)
                    if feature.is_some() && !param.required =>
                {
                    json!("")
                }
                (ParamKind::Length { default }, None) => {
                    json!(handles::default_in(default, model.length_unit()))
                }
                (ParamKind::Angle { default } | ParamKind::Number { default }, None) => {
                    json!(default)
                }
                (ParamKind::Feature | ParamKind::Part, None) => json!(""),
                (ParamKind::SketchLine { .. }, None) => Value::Null,
                (ParamKind::Choice { default, .. }, None) => json!(default),
                (ParamKind::Profile, None) => Value::Null,
                (ParamKind::Select { .. } | ParamKind::Instances, None) => json!([]),
            })
            .collect();
        let rest = definition
            .iter()
            .filter(|(key, _)| !kind.params.iter().any(|param| param.key == **key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let title = match feature {
            Some(row) => format!("Edit {}", row.name),
            None if kind.type_name == "builtin/pattern" => {
                match definition.get("kind").and_then(Value::as_str) {
                    Some("circular") => "New Circular Pattern".to_owned(),
                    _ => "New Linear Pattern".to_owned(),
                }
            }
            None => format!("New {}", kind.label),
        };
        Editing {
            part: part.to_owned(),
            feature: feature.map(|row| row.id.clone()),
            kind,
            unit: model.length_unit(),
            title,
            values,
            rest,
            sketches,
            planes,
            seeds,
            parts,
            lines,
            points,
            hole: None,
            hole_positions: false,
            flat_needed: false,
            table_size: None,
            picking: None,
            picking_shown: None,
            others: Vec::new(),
            input: Vec::new(),
            through: None,
            delta: None,
            attempted: None,
            executed: false,
            problem: None,
            build: None,
            failed: false,
            far: None,
            original: None,
            configured: None,
            opened: Map::new(),
            made: feature.map(|row| row.id.clone()),
            typed_at: None,
            pending: None,
            ok_asked: false,
            good: None,
            document: None,
            contours: regions::Contours::default(),
            handle_tips: Vec::new(),
            handle_bases: Vec::new(),
            initial: false,
        }
    }

    /// Runs the one command OK would run on a fresh working copy, if the inputs changed
    /// since the last run. With `build` the result is built as a preview: in the worker,
    /// and `wait` waits for it here.
    fn run(&mut self, session: &mut Session, build: bool, wait: bool) -> Step {
        let wanted = self.definition();
        if self.attempted.as_ref() == Some(&wanted) {
            self.typed_at = None;
            return Step::Nothing;
        }
        // Start again from the document, so that the working copy never holds more than
        // the one command.
        session.cancel_preview();
        let fresh = session
            .abort()
            .and_then(|()| session.begin(Actor::User, &self.title));
        self.executed = false;
        self.pending = None;
        self.ok_asked = false;
        self.initial = false;
        self.far = None;
        self.typed_at = None;
        let missing = wanted.is_err();
        let outcome = match (&wanted, fresh) {
            (_, Err(e)) => Err(e.to_string()),
            (Err(missing), Ok(())) => Err(missing.clone()),
            (Ok(definition), Ok(())) => {
                let ran = match &self.feature {
                    Some(id) => {
                        let mut params = json!({"part": self.part, "id": id});
                        match &self.configured {
                            Some(choice) => {
                                choice.write(&mut params);
                                params["set"] = changes(&self.opened, definition);
                            }
                            None => params["definition"] = definition.clone(),
                        }
                        session.execute("feature.edit", params)
                    }
                    None => session.execute(
                        "feature.create",
                        json!({"part": self.part, "type": self.kind.type_name,
                               "definition": definition}),
                    ),
                };
                ran.map(|result| {
                    let made = result["id"].as_str().map(str::to_owned);
                    self.feature.clone().or(made)
                })
                .map_err(|e| words::problem(&e.to_string(), &self.kind.params))
            }
        };
        self.executed = outcome.is_ok();
        self.attempted = Some(wanted);
        let made = match outcome {
            Ok(made) => made,
            Err(problem) => {
                self.problem = Some(problem);
                self.build = None;
                self.failed = false;
                self.made = self.feature.clone();
                // With nothing to build there is no last preview to keep.
                if missing {
                    self.good = None;
                }
                return Step::Refused;
            }
        };
        self.problem = None;
        self.made = made.or_else(|| self.feature.clone());
        if !build {
            return Step::Nothing;
        }
        let after = self.made.clone().map(|id| (self.part.clone(), id));
        match session.submit_preview(after.clone()) {
            Some(job) if wait => match session.wait_preview(job) {
                Some(built) => Step::Built(built),
                None => Step::Refused,
            },
            Some(job) => {
                self.pending = Some(job);
                Step::Waiting
            }
            None => Step::Built(session.preview_now(after)),
        }
    }

    /// What the panel's feature works on, and what is just after it.
    pub(crate) fn opened_with(
        &mut self,
        before: Option<Vec<DisplayBody>>,
        through: Option<Vec<DisplayBody>>,
    ) {
        self.input = before.unwrap_or_default();
        if self.through.is_none() {
            self.through = through;
        }
    }

    /// Takes in the build of the inputs as they stood.
    fn take(&mut self, built: &Built) {
        self.pending = None;
        self.through = built.through.clone();
        self.delta = built.delta.clone();
        let display = &built.display;
        let feature = self.made.as_ref().and_then(|id| {
            let parts = display.report["parts"].as_array()?;
            let features = parts.iter().filter_map(|part| part["features"].as_array());
            features.flatten().find(|f| f["id"] == id.as_str())
        });
        // The command can succeed and the feature still fail to build; say so.
        self.build = feature.and_then(|feature| {
            let mut lines: Vec<String> = Vec::new();
            lines.extend(feature["message"].as_str().map(str::to_owned));
            for warning in feature["warnings"].as_array().into_iter().flatten() {
                lines.extend(warning.as_str().map(str::to_owned));
            }
            (!lines.is_empty()).then(|| lines.join("\n"))
        });
        self.failed = feature.is_some_and(|feature| feature["status"] == "error");
        self.far = finish::far_warning(&display.bodies);
        if !self.failed {
            self.good = Some(
                built
                    .through
                    .clone()
                    .unwrap_or_else(|| display.bodies.clone()),
            );
        }
    }

    /// True if the view shows the last preview that built, dimmed, because the inputs as
    /// they stand give none.
    fn shows_last(&self, preview: bool) -> bool {
        preview
            && self.picking.is_none()
            && self.good.is_some()
            && (self.failed || self.problem.is_some())
    }

    /// True while the preview of the inputs is not on screen yet: a typed value rests, or
    /// its build is on its way.
    pub fn building(&self) -> bool {
        self.pending.is_some() || self.typed_at.is_some()
    }

    /// True if the view shows the result of the inputs as they stand.
    fn shows_result(&self, preview: bool) -> bool {
        preview && self.picking.is_none() && self.problem.is_none() && !self.failed
    }

    /// True if the document holds input `param` and every choice that decides whether it
    /// is shown stands as it does in the document.
    fn held(&self, param: &Param) -> bool {
        let Some(original) = &self.original else {
            return false;
        };
        original.get(&param.key).is_some()
            && param.when.iter().all(|(key, _)| {
                let was = original.get(key).and_then(Value::as_str);
                let now = self.value(key).and_then(Value::as_str);
                was.map_or_else(
                    || {
                        self.kind.params.iter().any(|p| {
                            &p.key == key
                                && matches!(&p.kind, ParamKind::Choice { default, .. }
                                            if now == Some(default))
                        })
                    },
                    |was| now == Some(was),
                )
            })
    }

    /// The definition as the inputs stand, or what is still missing.
    fn definition(&self) -> Result<Value, String> {
        let mut definition = Map::new();
        for (param, value) in self.kind.params.iter().zip(&self.values) {
            // A hidden input is not written, unless the document already holds it and the
            // choices that hide it are the document's: after a change of style, a value of
            // the old style would be refused.
            if !self.shown(param) && !self.held(param) {
                continue;
            }
            let missing = match &param.kind {
                ParamKind::Length { .. }
                | ParamKind::Angle { .. }
                | ParamKind::Number { .. }
                | ParamKind::Feature
                | ParamKind::Part => value.as_str().is_none_or(|t| t.trim().is_empty()),
                ParamKind::SketchLine { .. } => value["line"].as_str().is_none(),
                // The default is what leaving the key out means.
                ParamKind::Choice { default, .. } => {
                    !param.required && value.as_str() == Some(default.as_str())
                }
                ParamKind::Profile => value.is_null(),
                ParamKind::Select { .. } | ParamKind::Instances => {
                    value.as_array().is_none_or(Vec::is_empty)
                }
            };
            match (&param.kind, missing, param.required) {
                (_, true, false) => continue,
                (ParamKind::Select { entity, .. }, true, true) => {
                    return Err(format!(
                        "{}: pick at least one of the {} in the 3D view.",
                        param.label,
                        // A body is picked by one of its faces, and is still a body.
                        if param.key == "bodies" {
                            "bodies"
                        } else {
                            plural(*entity)
                        }
                    ));
                }
                (ParamKind::Profile, true, true) => {
                    return Err(format!("{}: choose a sketch.", param.label));
                }
                (ParamKind::SketchLine { .. }, true, true) => {
                    return Err(format!("{}: choose a line of the sketch.", param.label));
                }
                (_, true, true) => return Err(format!("{} is needed.", param.label)),
                (_, false, _) => {}
            }
            definition.insert(param.key.clone(), value.clone());
        }
        definition.extend(self.rest.clone());
        Ok(Value::Object(definition))
    }

    /// As SolidWorks does for a revolve's axis: an empty line input whose sketch has exactly
    /// one centerline takes it.
    fn choose_only_centerline(&mut self) {
        for (index, param) in self.kind.params.iter().enumerate() {
            let ParamKind::SketchLine { profile } = &param.kind else {
                continue;
            };
            if !self.values[index].is_null() {
                continue;
            }
            let sketch = self
                .kind
                .params
                .iter()
                .position(|p| &p.key == profile)
                .and_then(|at| self.values[at]["sketch"].as_str());
            let Some((_, lines)) = self
                .lines
                .iter()
                .find(|(id, _)| Some(id.as_str()) == sketch)
            else {
                continue;
            };
            if let [only] = lines
                .iter()
                .filter(|line| line.construction)
                .collect::<Vec<_>>()[..]
            {
                self.values[index] = json!({"line": only.id});
            }
        }
    }

    /// True while the input that picks takes faces for all their edges.
    pub fn picking_faces(&self) -> bool {
        self.picking
            .and_then(|index| self.kind.params.get(index))
            .is_some_and(|param| {
                matches!(
                    param.kind,
                    ParamKind::Select {
                        faces_too: true,
                        ..
                    }
                )
            })
    }

    /// What the 3D view may pick while an input collects picks.
    pub fn filter(&self) -> Option<Filter> {
        let Some(picking) = self.picking else {
            return regions::filter(self);
        };
        let param = self.kind.params.get(picking)?;
        let ParamKind::Select { entity, faces_too } = param.kind else {
            return None;
        };
        // A direction is an edge, a flat face or a reference axis.
        let direction = is_direction(&param.key);
        let plane = self.plane_input().is_some();
        Some(Filter {
            faces: entity == EntityKind::Face || faces_too || direction,
            edges: entity == EntityKind::Edge,
            vertices: entity == EntityKind::Vertex,
            planes: plane,
            axes: direction,
            sketches: false,
        })
    }
}

impl Model {
    /// The part a new feature goes to: the selected feature's, or the first.
    pub(crate) fn target_part(&self) -> Option<String> {
        let selected = self.selected_row().map(|row| row.part);
        selected.or_else(|| {
            let parts = self.display.as_ref()?.report["parts"].as_array()?;
            Some(parts.first()?["id"].as_str()?.to_owned())
        })
    }

    fn open_panel(&mut self, editing: Editing) {
        if let Some(why) = self.agent_holds() {
            self.notice = Some(Notice {
                text: why.to_owned(),
                error: true,
            });
            return;
        }
        let session = self.session.as_mut().expect("a project is open");
        let mut editing = editing;
        editing.document = self.display.clone();
        self.preview_ms = None;
        match session.begin(Actor::User, &editing.title) {
            Ok(()) => {
                // The last result ("New Full round") is not about what is edited now.
                self.notice = None;
                self.editing = Some(editing);
            }
            Err(e) => {
                self.notice = Some(Notice {
                    text: e.to_string(),
                    error: true,
                });
            }
        }
    }

    /// Opens the panel for a new feature of type `type_name`, whose definition starts from
    /// `seed` and the type's defaults. Edges (or whatever the type's
    /// first selection takes) that are selected in the view are taken over.
    pub fn start_create(&mut self, type_name: &str, seed: &Map<String, Value>) {
        let (Some(session), None) = (&self.session, &self.editing) else {
            return;
        };
        self.repeat_asked = Some(crate::shortcuts::feature_id(type_name, seed));
        let Some(kind) = session
            .kinds()
            .into_iter()
            .find(|k| k.type_name == type_name)
        else {
            return;
        };
        let Some(part) = self.target_part() else {
            self.notice = Some(Notice {
                text: "There is no part to add a feature to.".to_owned(),
                error: true,
            });
            return;
        };
        let mut seed = seed.clone();
        if type_name == "builtin/hole" {
            // As SolidWorks: a new blind hole ends in a drill point. A definition that says
            // nothing means flat, so that older files build as they did.
            seed.entry("point").or_insert_with(|| json!("118"));
        }
        let mut editing = Editing::start(self, &part, None, kind, &seed);
        // What a new feature works on is what is on screen now.
        editing.input = self
            .display
            .as_ref()
            .map(|display| display.bodies.clone())
            .unwrap_or_default();
        // A feature with a profile picks its regions in the view first; its other picks
        // (an extrude's surface to stop at) wait until their box is pressed.
        let has_profile = editing
            .kind
            .params
            .iter()
            .any(|param| param.kind == ParamKind::Profile && editing.shown(param));
        let select = editing
            .kind
            .params
            .iter()
            .position(|param| {
                matches!(param.kind, ParamKind::Select { .. })
                    // A reference plane starts from a plane, as in SolidWorks, although
                    // some of its types use other references.
                    && (param.required
                        || (type_name == "builtin/plane" && param.key == "plane"))
                    && editing.shown(param)
            })
            .filter(|_| !has_profile);
        // A selected feature in the tree is the one to repeat; with none chosen, the view's
        // clicks wait until the box is pressed instead of all landing in the plane's box.
        let seed_at = editing
            .kind
            .params
            .iter()
            .position(|param| param.kind == ParamKind::Feature);
        let mut seed_missing = false;
        if let Some(at) = seed_at.filter(|at| editing.shown(&editing.kind.params[*at])) {
            let row = self.selected_row().filter(|row| {
                row.part == part && editing.seeds.iter().any(|(id, _)| *id == row.id)
            });
            if let Some(id) = row.map(|row| row.id.clone()) {
                editing.values[at] = json!(id);
            }
            seed_missing = editing.values[at].as_str().is_none_or(str::is_empty);
        }
        // Faces or edges that the caller's seed already names stay as they are.
        if let Some(index) = select.filter(|&at| !seed.contains_key(&editing.kind.params[at].key)) {
            let ParamKind::Select { entity, faces_too } = editing.kind.params[index].kind else {
                unreachable!("found as a selection");
            };
            let mut taken: Vec<Value> = self
                .selection
                .items
                .iter()
                .filter(|named| {
                    (named.kind == kind_of(entity) || (faces_too && named.kind == Kind::Face))
                        && named.part == part
                })
                .map(|named| entry_of(named, faces_too))
                .collect();
            if taken.is_empty() && editing.kind.params[index].key == "plane" {
                if let Some((selected_part, datum)) = &self.sketch.selected_plane
                    && selected_part == &part
                {
                    taken.push(json!({"datum": datum.key()}));
                } else if let Some(row) = self.selected_row()
                    && row.part == part
                    && matches!(
                        row.feature_type.as_str(),
                        "builtin/plane" | "builtin/csys" | "builtin/sketch"
                    )
                {
                    taken.push(json!({"plane": row.id}));
                }
            }
            if taken.is_empty() && !seed_missing {
                editing.picking = Some(index);
            }
            editing.values[index] = Value::Array(taken);
        }
        let only = match editing.sketches.as_slice() {
            // A hole drills at points: a sketch without any, or one that another feature is
            // built from, is not its positions.
            _ if type_name == "builtin/hole" => editing.free_sketch(self),
            [(id, _)] => Some(id.clone()),
            _ => None,
        };
        if let Some(only) = only
            && let Some(index) = editing
                .kind
                .params
                .iter()
                .position(|param| param.kind == ParamKind::Profile)
        {
            editing.values[index] = json!({"sketch": only});
        }
        // A selected sketch is the profile.
        if let Some(row) = self.selected_row()
            && (row.feature_type == "builtin/sketch"
                || (row.feature_type == crate::sketch::space::SKETCH3D
                    && type_name == "builtin/structural_member"))
            // A sketch another feature was built from is not a new hole's positions, even
            // if it is still selected.
            && !(type_name == "builtin/hole" && holes::used(self, &part, &row.id))
            && let Some(index) = editing
                .kind
                .params
                .iter()
                .position(|param| param.kind == ParamKind::Profile)
        {
            editing.values[index] = json!({"sketch": row.id});
        }
        // A sweep of a part with two sketches: the one that is not the profile is the path
        // (the optional guide curve comes after both and stays empty).
        if type_name == "builtin/sweep"
            && let [first, second, ..] = editing
                .kind
                .params
                .iter()
                .enumerate()
                .filter(|(_, param)| param.kind == ParamKind::Profile)
                .map(|(index, _)| index)
                .collect::<Vec<_>>()[..]
            && let [(a, _), (b, _)] = &editing.sketches[..]
        {
            let (a, b) = (a.clone(), b.clone());
            match editing.values[first]["sketch"].as_str() {
                None => {
                    editing.values[first] = json!({"sketch": a});
                    editing.values[second] = json!({"sketch": b});
                }
                Some(chosen) if chosen == a => editing.values[second] = json!({"sketch": b}),
                Some(chosen) if chosen == b => editing.values[second] = json!({"sketch": a}),
                Some(_) => {}
            }
        }
        // Only a closed sketch can be a sweep's profile: if the two came out the other
        // way round, they change places.
        if type_name == "builtin/sweep" {
            self.put_closed_first(&part, &mut editing);
        }
        editing.choose_only_centerline();
        self.selection.items.clear();
        self.open_panel(editing);
    }

    /// Swaps a sweep's open profile with its closed path.
    fn put_closed_first(&self, part: &str, editing: &mut Editing) {
        let mut at = editing
            .kind
            .params
            .iter()
            .enumerate()
            .filter(|(_, param)| param.kind == ParamKind::Profile)
            .map(|(index, _)| index);
        let (Some(profile), Some(path)) = (at.next(), at.next()) else {
            return;
        };
        let closed = |index: usize| {
            let sketch = editing.values[index]["sketch"].as_str()?;
            Some(regions::is_closed(self, part, sketch))
        };
        if (closed(profile), closed(path)) == (Some(false), Some(true)) {
            editing.values.swap(profile, path);
        }
    }

    /// Finds out what feature `id` works on and what is just after it. Until the answer is
    /// there the panel picks from what is on screen.
    fn ask_about(&mut self, editing: &mut Editing, part: &str, id: &str) {
        let limit = self.patience();
        let Some(session) = &mut self.session else {
            return;
        };
        let feature = (part.to_owned(), id.to_owned());
        let Some(job) = session.submit_question(Some(feature), None) else {
            editing.input = session.display_before(part, id);
            return;
        };
        match session.wait_answer(job, limit) {
            Some(built) => {
                self.opening = None;
                editing.opened_with(built.before, built.through);
            }
            None => {
                self.opening = Some(job);
                editing.input = self
                    .display
                    .as_ref()
                    .map(|display| display.bodies.clone())
                    .unwrap_or_default();
            }
        }
    }

    /// Opens the panel on an existing feature, if its type has one.
    pub fn start_edit(&mut self, row: &Row) {
        let (Some(session), None) = (&mut self.session, &self.editing) else {
            return;
        };
        let kinds = session.kinds();
        let Some(kind) = kinds
            .into_iter()
            .find(|k| k.type_name == row.feature_type && !k.params.is_empty())
        else {
            return;
        };
        let configured = crate::configurations::choice(self, &row.part);
        let got_params = crate::configurations::get_params(self, &row.part, &row.id);
        let Some(session) = &mut self.session else {
            return;
        };
        let got = session.run(Actor::User, "feature.get", got_params);
        let definition = match got {
            Ok(feature) => feature["definition"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
            Err(e) => {
                self.notice = Some(Notice {
                    text: e.to_string(),
                    error: true,
                });
                return;
            }
        };
        let mut editing = Editing::start(self, &row.part, Some(row), kind, &definition);
        self.ask_about(&mut editing, &row.part, &row.id);
        // As it stands it is what the document holds: nothing to run yet.
        editing.original = Some(Value::Object(definition));
        editing.configured = configured;
        editing.opened = editing
            .definition()
            .ok()
            .and_then(|d| d.as_object().cloned())
            .unwrap_or_default();
        editing.attempted = editing.original.clone().map(Ok);
        self.selected = Some(row.id.clone());
        self.selection.items.clear();
        self.open_panel(editing);
        self.build_as_it_stands();
    }

    /// Builds the open panel's feature as the document has it, so that the material it added
    /// and removed is on screen before any input changes (WP6). Nothing is run on the working
    /// copy; the result is taken in like any other preview, but it is not "a preview that was
    /// built in so many ms".
    fn build_as_it_stands(&mut self) {
        let (Some(session), Some(editing)) = (&mut self.session, &mut self.editing) else {
            return;
        };
        let Some(id) = editing.feature.clone() else {
            return;
        };
        if !self.preview.material() {
            return;
        }
        session.set_preview_material(true);
        if let Some(job) = session.submit_preview(Some((editing.part.clone(), id))) {
            editing.pending = Some(job);
            editing.initial = true;
        }
    }

    /// Brings the working copy, the picture and the picks in line with the panel. Called
    /// once a frame, after the panels were drawn.
    ///
    /// Returns when to look again if something is waiting: a typed value to build, or a
    /// build to pick up.
    pub fn follow_panel(&mut self) -> Option<Duration> {
        let (Some(session), Some(editing)) = (&mut self.session, &mut self.editing) else {
            return None;
        };
        session.set_preview_material(self.preview.material());
        // The picks of the view are the entries of the input that is picking.
        if let Some(index) = editing.picking {
            let ParamKind::Select { entity, faces_too } = editing.kind.params[index].kind else {
                editing.picking = None;
                return None;
            };
            if editing.picking_shown == editing.picking {
                let mut entries = editing.others.clone();
                entries.extend(self.selection.items.iter().map(|n| entry_of(n, faces_too)));
                // One direction: the last pick replaces the one before.
                let key = &editing.kind.params[index].key;
                let one = is_direction(key)
                    || (matches!(key.as_str(), "plane" | "neutral")
                        && editing.kind.type_name != "builtin/plane");
                if one && entries.len() > 1 {
                    entries = entries.split_off(entries.len() - 1);
                    editing.others.clear();
                    self.selection
                        .items
                        .retain(|n| entries[0] == entry_of(n, faces_too));
                    self.revision += 1;
                }
                let entries = Value::Array(entries);
                if editing.values[index] != entries {
                    editing.values[index] = entries;
                    editing.picks_changed();
                }
            } else {
                // Picking starts: the view shows what the feature works on. It does so from
                // the next frame; the entries become its selection then.
                editing.picking_shown = editing.picking;
                editing.others.clear();
                self.selection.items.clear();
                self.selection.additive = true;
                self.revision += 1;
                self.adopt = Some(kind_of(entity));
            }
        } else if editing.picking_shown.is_some() {
            editing.picking_shown = None;
            self.selection.items.clear();
            self.selection.additive = false;
            self.revision += 1;
        }

        if !self.preview.on() {
            // Nothing is built while typing; only what is missing is said. What OK was
            // refused for stays until an input changes.
            let wanted = editing.definition();
            if editing.attempted.as_ref() != Some(&wanted) {
                let problem = wanted.err();
                let changed = problem != editing.problem || editing.failed;
                editing.problem = problem;
                (editing.build, editing.failed, editing.far) = (None, false, None);
                // The panel was drawn before this: draw it again.
                return changed.then_some(Duration::ZERO);
            }
            return None;
        }
        // The working copy holds the one command OK would run, or nothing.
        let timing = self.preview_timing;
        let mut again = None;
        let wanted = editing.definition();
        let rested = editing.typed_at.map(|at| at + timing.debounce);
        let step = match rested {
            Some(due) if editing.attempted.as_ref() != Some(&wanted) && Instant::now() < due => {
                again = Some(due - Instant::now());
                Step::Nothing
            }
            _ => editing.run(session, true, timing.wait),
        };
        // The panel was drawn before this ran, so what it says is out of date until the
        // next frame; without asking for one it stays so until the mouse moves.
        if matches!(step, Step::Built(_) | Step::Refused) {
            again = Some(Duration::ZERO);
        }
        let built = match step {
            Step::Built(built) => Some(built),
            Step::Waiting => None,
            Step::Refused => {
                // The document stands, as far as the tree and the report go.
                self.display = editing.document.clone().or_else(|| self.display.take());
                self.revision += 1;
                None
            }
            Step::Nothing => {
                let got = editing.pending.and_then(|_| session.poll_preview());
                got.filter(|built| Some(built.job) == editing.pending)
            }
        };
        if let Some(built) = built {
            again = Some(Duration::ZERO);
            editing.take(&built);
            // The build of what the document holds is not a preview of anything yet.
            if !std::mem::take(&mut editing.initial) {
                self.preview_ms = Some(built.millis);
            }
            self.display = Some(built.display);
            self.revision += 1;
        }
        if editing.pending.is_some() {
            again = Some(Duration::from_millis(16));
        } else if editing.ok_asked {
            // OK was pressed while this was still building.
            self.finish(true);
            again = Some(Duration::ZERO);
        }
        again
    }

    /// Turns the Preview switch on or off. Off drops what the working copy previews, so
    /// that the view and the tree show the document.
    pub fn set_preview(&mut self, on: bool) {
        self.set_preview_detail(crate::settings::Preview::of(on));
    }

    /// Sets how much the preview works out: full, partial (no material) or off.
    pub fn set_preview_detail(&mut self, detail: crate::settings::Preview) {
        let on = detail.on();
        self.preview = detail;
        if let Some(session) = &mut self.session {
            session.set_preview_material(detail.material());
        }
        let (Some(session), Some(editing)) = (&mut self.session, &mut self.editing) else {
            return;
        };
        session.cancel_preview();
        editing.pending = None;
        editing.typed_at = None;
        self.preview_ms = None;
        if !on {
            editing.good = None;
        }
        if !on && editing.executed {
            let fresh = session
                .abort()
                .and_then(|()| session.begin(Actor::User, &editing.title));
            if let Err(e) = fresh {
                editing.problem = Some(e.to_string());
            }
            editing.executed = false;
            self.display = editing.document.clone().or_else(|| self.display.take());
        }
        // Turned on again, the inputs as they stand are run unless they are the document's.
        editing.attempted = editing.original.clone().map(Ok);
        editing.build = None;
        editing.failed = false;
        editing.far = None;
        editing.made = editing.feature.clone();
        self.revision += 1;
    }

    /// The feature whose faces the view tints as a preview, if it shows one.
    pub fn previewed(&self) -> Option<String> {
        let editing = self.editing.as_ref()?;
        let on = self.preview.on();
        (editing.shows_result(on) || editing.shows_last(on))
            .then(|| editing.made.clone())
            .flatten()
    }

    /// The material the preview adds and removes, while the view shows the result of the
    /// inputs as they stand (not the dimmed last good one, which is not what they make).
    pub fn preview_delta(&self) -> Option<&Delta> {
        let editing = self.editing.as_ref()?;
        let delta = editing.delta.as_ref()?;
        (self.preview.material() && editing.shows_result(self.preview.on()) && !delta.is_empty())
            .then_some(delta)
    }

    /// True if the preview on screen is the last one that built, drawn dimmed, because the
    /// inputs as they stand give none.
    pub fn preview_dimmed(&self) -> bool {
        let on = self.preview.on();
        self.editing.as_ref().is_some_and(|e| e.shows_last(on))
    }

    /// The bodies the 3D view shows: the build, or what the feature works on while an input
    /// picks, while the preview is off, and while the feature as it stands does not build.
    pub fn view_bodies(&self) -> &[DisplayBody] {
        // A comparison of two versions replaces the build while it is open.
        if self.editing.is_none()
            && let Some(compare) = &self.compare
        {
            return &compare.bodies;
        }
        // A sketch of a part edited in an assembly picks from its neighbours too.
        if self.sketch.active()
            && let Some(context) = &self.context
            && !context.combined.is_empty()
        {
            return &context.combined;
        }
        match &self.editing {
            Some(editing) if editing.shows_last(self.preview.on()) => {
                editing.good.as_deref().unwrap_or_default()
            }
            Some(editing) if !editing.shows_result(self.preview.on()) => &editing.input,
            Some(Editing {
                through: Some(through),
                ..
            }) => through,
            _ => self.display.as_ref().map_or(&[], |d| &d.bodies),
        }
    }

    /// After the view took the bodies to pick from: the entries of the picking input that
    /// are on screen become the view's selection; the others are kept aside.
    pub fn adopt_entries(&mut self, view: &View3d) {
        let (Some(kind), Some(editing)) = (self.adopt.take(), &mut self.editing) else {
            return;
        };
        let Some(index) = editing.picking else {
            return;
        };
        let entries = editing.values[index]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut items: Vec<Named> = Vec::new();
        for entry in entries {
            // A hint is a note about where the pick was, not part of the reference.
            let mut bare = entry.clone();
            if let Some(map) = bare.as_object_mut() {
                map.remove("hint");
            }
            // A face picked for all its edges is shown as the face.
            let found = match edges_of_face(&bare) {
                Some(face) => view.resolve(Kind::Face, face),
                None => view.resolve(kind, &bare).or_else(|| {
                    let direction = is_direction(&editing.kind.params[index].key);
                    direction.then(|| view.resolve(Kind::Face, &bare)).flatten()
                }),
            };
            match found {
                Some(named) if !items.contains(&named) => items.push(named),
                Some(_) => {}
                None => editing.others.push(entry),
            }
        }
        self.selection.items = items;
    }
}

/// The keys in which `now` differs from `was`, `null` for one that is gone.
fn changes(was: &Map<String, Value>, now: &Value) -> Value {
    let empty = Map::new();
    let now = now.as_object().unwrap_or(&empty);
    let mut set = Map::new();
    for (key, value) in now {
        if was.get(key) != Some(value) {
            set.insert(key.clone(), value.clone());
        }
    }
    for key in was.keys().filter(|key| !now.contains_key(*key)) {
        set.insert(key.clone(), Value::Null);
    }
    Value::Object(set)
}

/// The longest label that still leaves room for its field beside it.
const SIDE_BY_SIDE: usize = 18;

/// The inputs of a type with no layout of its own (a script's): beside their labels, or
/// under them when a label is too long for that in a narrow panel.
fn script_rows(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    names: &crate::names::Names,
    display: Option<&Display>,
    revision: u64,
) {
    let params = editing.kind.params.clone();
    let stacked = params
        .iter()
        .any(|p| p.label.chars().count() > SIDE_BY_SIDE);
    // A short list of choices is a row of buttons, as in the built-in panels; the fields
    // between two of those share a grid.
    widgets::group(ui, "Parameters", |ui| {
        let mut rest = params.as_slice();
        let mut index = 0;
        while let Some(param) = rest.first() {
            if layout::few(param) {
                if editing.shown(param) && direction::shown(editing, &param.key) {
                    layout::choice_buttons(ui, editing, index, param);
                }
                rest = &rest[1..];
                index += 1;
                continue;
            }
            let run = rest.iter().position(layout::few).unwrap_or(rest.len());
            let mut rows = |ui: &mut egui::Ui| {
                for (at, param) in (index..).zip(&rest[..run]) {
                    if !editing.shown(param) || !direction::shown(editing, &param.key) {
                        continue;
                    }
                    field(ui, editing, at, param, names);
                    // A path or guide is followed, not filled: it has no contours to choose.
                    if matches!(param.kind, ParamKind::Profile)
                        && !["path", "guide"].contains(&param.key.as_str())
                    {
                        regions::rows(ui, editing, display, revision, at);
                    }
                }
            };
            if stacked {
                rows(ui);
            } else {
                egui::Grid::new(("property panel", index))
                    .num_columns(2)
                    .show(ui, rows);
            }
            rest = &rest[run..];
            index += run;
        }
    });
}

/// The panel. Shown in place of the feature tree while a feature is created or edited.
pub fn panel(ui: &mut egui::Ui, model: &mut Model) {
    let names = crate::names::Names::of(model);
    let unused = sheet::unused(model);
    let Some(editing) = &mut model.editing else {
        return;
    };
    let mut done = None;
    let mut ask = None;
    let mut limit = None;
    let mut preview = model.preview.on();
    let was_on = preview;
    let (display, revision) = (model.display.as_ref(), model.revision);
    // A long panel scrolls, and everything wraps inside the column it has.
    let scroll = egui::ScrollArea::vertical().auto_shrink(false);
    theme::set(ui, true);
    let tint = theme::tokens(ui).panel;
    ui.painter().rect_filled(ui.max_rect(), 0.0, tint);
    theme::apply(ui);
    // The name, OK and Cancel stay in sight while the inputs below scroll, as in SolidWorks.
    let pinned = egui::Frame::NONE.inner_margin(egui::Margin {
        left: 8,
        right: 8,
        top: 8,
        bottom: 0,
    });
    pinned.show(ui, |ui| {
        // While a typed value is still being built, what was said about the one before does
        // not hold; OK builds and checks it.
        let ready = editing.building() || !editing.refuses_ok();
        done = widgets::header(ui, &editing.title, ready, &mut preview);
    });
    scroll.show(ui, |ui| {
        theme::apply(ui);
        egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
            // Fields stay together on a wide screen.
            let room = ui.clip_rect().right() - ui.cursor().left() - 8.0;
            ui.set_max_width(room.min(360.0));
            if editing.kind.type_name == "builtin/hole" {
                hole_panel::show(ui, editing, &names);
            } else if !layout::show(ui, editing, &names, display, revision, unused) {
                script_rows(ui, editing, &names, display, revision);
            }
            if let Some(choice) = &mut editing.configured {
                ui.add_space(6.0);
                let before = choice.scope;
                ui.horizontal_wrapped(|ui| choice.show(ui));
                // Build again: what the command does depends on the choice.
                if choice.scope != before {
                    editing.attempted = None;
                }
            }
            ui.add_space(6.0);
            if let Some(problem) = &editing.problem {
                widgets::banner(ui, &names.readable(problem));
            }
            if let Some(build) = &editing.build {
                if editing.failed {
                    let text = if was_on {
                        format!(
                            "The preview failed: {}",
                            words::plain(build, &editing.kind.params)
                        )
                    } else {
                        format!(
                            "It cannot be built: {}",
                            words::plain(build, &editing.kind.params)
                        )
                    };
                    widgets::banner(ui, &names.readable(&text));
                    if let Some(feature) = &editing.feature
                        && ui.button("Ask the agent").clicked()
                    {
                        ask = Some((editing.part.clone(), feature.clone()));
                    }
                    if crate::limits::is_kernel_limit(build)
                        && ui.button("Report kernel limit").clicked()
                    {
                        let kind = &editing.kind.type_name;
                        limit = Some(crate::limits::report(&editing.kind.label, kind, build));
                    }
                } else {
                    ui.colored_label(ui.visuals().warn_fg_color, names.readable(build));
                }
            }
            if let Some(far) = &editing.far {
                ui.colored_label(ui.visuals().warn_fg_color, far);
            }
        })
    });
    // The rest of the window keeps its look.
    theme::set(ui, false);
    if preview != model.preview.on() {
        model.set_preview(preview);
    }
    if ask.is_some() {
        model.repair = ask;
    }
    if limit.is_some() {
        model.limit = limit;
    }
    if let Some(keep) = done {
        model.finish(keep);
    }
    model.place_holes();
}
