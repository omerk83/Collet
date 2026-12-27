//! The 3D sketch editor (ADR-0072): drawing lines and points in space, selecting them and
//! dragging them. It shares the 2D editor's ways: every step is a sketch command and its own
//! undo step, Exit folds the steps into one, Cancel undoes them.
//!
//! A click lands, in this order, on a point of the sketch or its origin, along X, Y or Z from
//! where the line starts (which adds that relation, as SolidWorks does), or on the drawing
//! plane (XY, YZ or ZX through that start; Tab turns to the next). Ctrl turns snapping off.

use collet_app_core::Actor;
use collet_core::{ConstraintId, EntityId};
use collet_sketch::Ref;
use collet_sketch::space::{
    Constraint3, Entity3, Geom3, P3, constraints_from_json, drag, entities_from_json,
    entities_to_json, point_of,
};
use eframe::egui;
use glam::DVec3;
use serde_json::{Value, json};

use super::{Definition, colour, dash_dot, draw_lit, reported};
use crate::Model;
use crate::Settings;
use crate::actions::Action;
use crate::view3d::{Selection, View3d};

/// The feature type of a 3D sketch.
pub const SKETCH3D: &str = "builtin/sketch3d";

/// How close, in points, the pointer snaps to a point or an axis, and picks a curve.
const SNAP: f32 = 8.0;
const REACH: f32 = 6.0;

/// A drawing tool of the 3D sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceTool {
    /// Lines, each starting where the last ended.
    Line,
    /// Single points.
    Point,
}

/// The plane free clicks land on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkPlane {
    /// Parallel to XY.
    Xy,
    /// Parallel to YZ.
    Yz,
    /// Parallel to ZX.
    Zx,
}

impl WorkPlane {
    const ALL: [WorkPlane; 3] = [WorkPlane::Xy, WorkPlane::Yz, WorkPlane::Zx];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            WorkPlane::Xy => "XY",
            WorkPlane::Yz => "YZ",
            WorkPlane::Zx => "ZX",
        }
    }

    fn normal(self) -> usize {
        match self {
            WorkPlane::Xy => 2,
            WorkPlane::Yz => 0,
            WorkPlane::Zx => 1,
        }
    }

    pub(crate) fn next(self) -> WorkPlane {
        match self {
            WorkPlane::Xy => WorkPlane::Yz,
            WorkPlane::Yz => WorkPlane::Zx,
            WorkPlane::Zx => WorkPlane::Xy,
        }
    }
}

/// Where a line about to be drawn starts.
#[derive(Debug, Clone, PartialEq)]
struct Anchor {
    at: DVec3,
    /// The point of the sketch it is on, to be joined to.
    on: Option<String>,
}

/// Where the pointer lands.
#[derive(Debug, Clone, PartialEq)]
struct Snap {
    at: DVec3,
    on: Option<String>,
    /// The axis (0, 1, 2) from the anchor it lies along.
    axis: Option<usize>,
}

#[derive(Debug, Clone)]
struct Dragging {
    /// The points held, and where each was.
    grabbed: Vec<(Ref, P3)>,
    /// Where the pointer took hold, and the plane it moves in.
    from: DVec3,
    normal: DVec3,
    /// The sketch as the pointer has it now.
    preview: Vec<Entity3>,
}

/// What the open 3D sketch holds, as of a build.
#[derive(Debug, Clone, Default)]
pub struct Held {
    /// Its entities, solved if it built.
    pub entities: Vec<Entity3>,
    constraints: Vec<Constraint3>,
    /// The stored relations, then the stored dimensions.
    pub(crate) stored: Vec<Value>,
    free: Vec<String>,
    /// How well it is defined.
    pub definition: Option<Definition>,
    /// Why it did not build, or what the build warned about.
    pub message: Option<String>,
}

/// The 3D sketch being edited.
#[derive(Debug, Clone)]
pub struct SpaceEditor {
    /// Its part.
    pub part: String,
    /// The feature.
    pub sketch: String,
    /// Its name in the tree.
    pub name: String,
    base: usize,
    floor: usize,
    new: bool,
    /// The drawing tool in use.
    pub tool: Option<SpaceTool>,
    /// The plane free clicks land on.
    pub plane: WorkPlane,
    chain: Option<Anchor>,
    /// The selected entities and points (`e_a1`, `e_a1.end`).
    pub selected: Vec<String>,
    dragging: Option<Dragging>,
    /// The dimension whose value is being typed, and the text so far.
    pub(super) typing: Option<(String, String)>,
    discarding: bool,
    cache: Option<(u64, Held)>,
}

impl SpaceEditor {
    pub(super) fn cached(&self) -> Option<&Held> {
        self.cache.as_ref().map(|(_, held)| held)
    }
}

fn v(p: P3) -> DVec3 {
    DVec3::from_array(p)
}

fn triple(p: DVec3) -> Value {
    // A click is not meant to a millionth of a micrometre.
    let tidy = |x: f64| (x * 1e6).round() / 1e6;
    json!([tidy(p.x), tidy(p.y), tidy(p.z)])
}

/// The points of an entity that can be snapped to and grabbed.
fn points(entity: &Entity3) -> Vec<(String, DVec3)> {
    let id = &entity.id;
    match entity.geom {
        Geom3::Point { at } => vec![(id.to_string(), v(at))],
        Geom3::Line { from, to } => vec![
            (format!("{id}.start"), v(from)),
            (format!("{id}.end"), v(to)),
        ],
        Geom3::Arc {
            center, from, to, ..
        } => vec![
            (format!("{id}.start"), v(from)),
            (format!("{id}.end"), v(to)),
            (format!("{id}.center"), v(center)),
        ],
    }
}

/// The curve of an entity as straight runs; nothing for a point.
pub(crate) fn run(geom: &Geom3) -> Vec<DVec3> {
    match *geom {
        Geom3::Point { .. } => Vec::new(),
        Geom3::Line { from, to } => vec![v(from), v(to)],
        Geom3::Arc {
            center,
            from,
            to,
            normal,
        } => {
            let (c, n) = (v(center), v(normal).normalize_or_zero());
            let x = v(from) - c;
            let y = n.cross(x);
            let end = v(to) - c;
            let mut sweep = end.dot(y).atan2(end.dot(x));
            if sweep <= 0.0 {
                sweep += std::f64::consts::TAU;
            }
            (0..=32)
                .map(|i| {
                    let t = sweep * f64::from(i) / 32.0;
                    c + x * t.cos() + y * t.sin()
                })
                .collect()
        }
    }
}

fn read(model: &mut Model, part: &str, id: &str) -> Option<Held> {
    let feature = reported(model, part, id)?.clone();
    let params = crate::configurations::get_params(model, part, id);
    let definition = model
        .session
        .as_mut()
        .and_then(|session| session.run(Actor::User, "feature.get", params).ok())
        .map(|s| s["definition"].clone())
        .unwrap_or(Value::Null);
    let mut constraints = Vec::new();
    let mut stored = Vec::new();
    for key in ["constraints", "dimensions"] {
        stored.extend(definition[key].as_array().into_iter().flatten().cloned());
        if !definition[key].is_null() {
            constraints.extend(constraints_from_json(&definition[key], key).ok()?);
        }
    }
    let built = feature.get("sketch");
    let entities = built.map_or(&definition["entities"], |s| &s["entities"]);
    let entities = entities_from_json(entities).unwrap_or_default();
    let free = built
        .and_then(|s| s["free"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let dof = built.and_then(|s| s["degrees_of_freedom"].as_u64());
    let warnings: Vec<&str> = feature["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    Some(Held {
        entities,
        constraints,
        stored,
        free,
        definition: Some(match dof {
            Some(0) => Definition::Fully,
            Some(n) => Definition::Under(n as usize),
            None => Definition::Over,
        }),
        message: feature["message"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| (!warnings.is_empty()).then(|| warnings.join("\n"))),
    })
}

impl SpaceEditor {
    /// The sketch as last read.
    pub(crate) fn held(&self) -> Option<&Held> {
        self.cache.as_ref().map(|(_, held)| held)
    }
}

/// What the open 3D sketch holds, as of the build on screen.
pub fn held(model: &mut Model) -> Option<Held> {
    let editor = model.sketch.space.as_ref()?;
    if let Some((revision, held)) = &editor.cache
        && *revision == model.revision
    {
        return Some(held.clone());
    }
    let (part, sketch) = (editor.part.clone(), editor.sketch.clone());
    let read = read(model, &part, &sketch)?;
    let revision = model.revision;
    if let Some(editor) = &mut model.sketch.space {
        editor.cache = Some((revision, read.clone()));
    }
    Some(read)
}

impl Model {
    /// "3D Sketch": makes a new one in the part being worked on and enters it.
    pub fn start_sketch_3d(&mut self) {
        if self.session.is_none() || self.editing.is_some() || self.sketch.open() {
            return;
        }
        let Some(part) = self.sketch_part() else {
            self.say("There is no part to sketch in.", true);
            return;
        };
        let base = self.undo_depth();
        let created = self.apply(Action::run(
            "feature.create",
            json!({"part": part, "type": SKETCH3D, "definition": {}}),
        ));
        let Ok(created) = created else {
            return;
        };
        let (Some(id), Some(name)) = (created["id"].as_str(), created["name"].as_str()) else {
            return;
        };
        let (id, name) = (id.to_owned(), name.to_owned());
        self.enter_3d(&part, &id, &name, base, true);
    }

    pub(super) fn enter_3d(&mut self, part: &str, id: &str, name: &str, base: usize, new: bool) {
        self.sketch.choosing = None;
        self.sketch.selected_plane = None;
        self.sketch.show_tab = true;
        self.selection.items.clear();
        self.selected = Some(id.to_owned());
        self.sketch.space = Some(SpaceEditor {
            part: part.to_owned(),
            sketch: id.to_owned(),
            name: name.to_owned(),
            base,
            floor: self.undo_depth(),
            new,
            tool: new.then_some(SpaceTool::Line),
            plane: WorkPlane::Xy,
            chain: None,
            selected: Vec::new(),
            dragging: None,
            typing: None,
            discarding: false,
            cache: None,
        });
        self.follow_sketch_view();
        self.say(format!("Editing {name}"), false);
    }

    /// Leaves the open 3D sketch, as [`Model::exit_sketch`] leaves a 2D one.
    pub(super) fn exit_3d(&mut self, keep: bool) {
        if self.sketch.space.is_none() {
            return;
        }
        let empty = held(self).is_none_or(|h| h.entities.is_empty());
        let Some(editor) = self.sketch.space.take() else {
            return;
        };
        if keep && !(editor.new && empty) {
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

    pub(super) fn cancel_3d(&mut self) {
        let depth = self.undo_depth();
        match &mut self.sketch.space {
            Some(editor) if depth > editor.base => editor.discarding = true,
            _ => self.exit_3d(false),
        }
    }

    /// Says so if the last step left the sketch over defined.
    pub(super) fn warn_over_defined_3d(&mut self) {
        if let Some(held) = held(self)
            && held.definition == Some(Definition::Over)
        {
            let why = held.message.unwrap_or_default();
            self.say(
                format!(
                    "Over defined: {}. Ctrl+Z takes the last step back.",
                    why.trim_end_matches('.')
                ),
                true,
            );
        }
    }

    pub(super) fn command_3d(&mut self, command: &str, mut params: Value) -> Option<Value> {
        let editor = self.sketch.space.as_ref()?;
        params["part"] = json!(editor.part);
        params["sketch"] = json!(editor.sketch);
        self.apply(Action::run(command, params)).ok()
    }

    fn remove_3d(&mut self) {
        let Some(editor) = &mut self.sketch.space else {
            return;
        };
        // Points are parts of entities; they go only with their entity.
        let ids: Vec<String> = std::mem::take(&mut editor.selected)
            .into_iter()
            .filter(|id| !id.contains('.'))
            .collect();
        if !ids.is_empty() {
            let _ = self.command_3d("sketch.remove", json!({ "ids": ids }));
        }
    }

    fn toggle_construction_3d(&mut self) {
        let Some(held) = held(self) else {
            return;
        };
        let Some(editor) = &self.sketch.space else {
            return;
        };
        let ids = super::entities_of(&editor.selected);
        if ids.is_empty() {
            self.say("Select the entities to change first.", false);
            return;
        }
        let all = held
            .entities
            .iter()
            .filter(|e| ids.iter().any(|id| *id == e.id.to_string()))
            .all(|e| e.construction);
        let params = json!({"ids": ids, "construction": !all});
        let _ = self.command_3d("sketch.set_construction", params);
    }
}

/// A sketch shortcut while a 3D sketch is open: those it has no use for do nothing.
pub(super) fn command(model: &mut Model, id: &str) -> bool {
    match id {
        "sketch.exit" => model.exit_3d(true),
        "sketch.line" => use_tool(model, SpaceTool::Line),
        "sketch.point" => use_tool(model, SpaceTool::Point),
        "sketch.construction" => model.toggle_construction_3d(),
        _ => return id.starts_with("sketch.") && id != "sketch.extrude",
    }
    true
}

fn use_tool(model: &mut Model, tool: SpaceTool) {
    if let Some(editor) = &mut model.sketch.space {
        editor.tool = (editor.tool != Some(tool)).then_some(tool);
        editor.chain = None;
        editor.selected.clear();
    }
}

/// One step of Escape: the line being drawn, the tool, the selection.
pub(super) fn on_cancel(model: &mut Model) {
    if let Some(editor) = &mut model.sketch.space
        && editor.chain.take().is_none()
        && editor.tool.take().is_none()
    {
        editor.selected.clear();
    }
}

pub(super) fn on_delete(model: &mut Model) {
    model.remove_3d();
}

pub(super) fn on_undo(model: &mut Model) {
    let depth = model.undo_depth();
    let Some(editor) = &mut model.sketch.space else {
        return;
    };
    editor.chain = None;
    if depth > editor.floor {
        model.pending.push(Action::Undo);
    } else {
        model.say("Nothing drawn in this sketch to undo.", false);
    }
}

/// Leaves the editor if its sketch is gone or a property panel opened.
fn sync(model: &mut Model) {
    let Some(editor) = &model.sketch.space else {
        return;
    };
    let gone =
        reported(model, &editor.part, &editor.sketch).is_none() || model.undo_depth() < editor.base;
    if model.editing.is_some() || gone {
        model.sketch.space = None;
        return;
    }
    let depth = model.undo_depth();
    if let Some(editor) = &mut model.sketch.space {
        editor.floor = editor.floor.min(depth);
        // Names a step took away are not selected, or drawn from.
        if let Some((_, held)) = &editor.cache {
            let there = |name: &str| {
                let id = name.split_once('.').map_or(name, |(id, _)| id);
                held.entities.iter().any(|e| e.id.to_string() == id)
            };
            editor.selected.retain(|s| there(s));
            if let Some(chain) = &mut editor.chain
                && chain
                    .on
                    .as_deref()
                    .is_some_and(|on| on != "origin" && !there(on))
            {
                editor.chain = None;
            }
        }
    }
}

/// Where the ray meets the plane through `through` with normal `normal`.
fn meet(ray: (DVec3, DVec3), through: DVec3, normal: DVec3) -> Option<DVec3> {
    let along = ray.1.dot(normal);
    (along.abs() > 1e-9).then(|| ray.0 + ray.1 * ((through - ray.0).dot(normal) / along))
}

/// The normal of `plane`, or, seen nearly edge on, of the plane most face on.
fn facing(plane: WorkPlane, ray: DVec3) -> DVec3 {
    let axes = [DVec3::X, DVec3::Y, DVec3::Z];
    let normal = axes[plane.normal()];
    if ray.dot(normal).abs() > 0.15 {
        return normal;
    }
    axes.into_iter()
        .max_by(|a, b| ray.dot(*a).abs().total_cmp(&ray.dot(*b).abs()))
        .unwrap_or(normal)
}

#[allow(clippy::too_many_arguments)]
fn snap(
    view: &View3d,
    rect: egui::Rect,
    pointer: egui::Pos2,
    held: &Held,
    anchor: Option<&Anchor>,
    plane: WorkPlane,
    snapping: bool,
) -> Option<Snap> {
    let screen = |p: DVec3| view.on_screen(rect, p);
    if snapping {
        let origin = std::iter::once(("origin".to_owned(), DVec3::ZERO));
        let near = origin
            .chain(held.entities.iter().flat_map(points))
            .map(|(name, at)| (screen(at).distance(pointer), name, at))
            .filter(|(d, ..)| *d <= SNAP)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, name, at)) = near {
            return Some(Snap {
                at,
                on: Some(name),
                axis: None,
            });
        }
    }
    let ray = view.ray_at(rect, pointer);
    if snapping && let Some(anchor) = anchor {
        let along = [DVec3::X, DVec3::Y, DVec3::Z]
            .into_iter()
            .enumerate()
            .filter_map(|(i, axis)| {
                // The point of the axis through the anchor nearest the line of sight.
                let b = axis.dot(ray.1);
                if b.abs() > 0.97 {
                    return None;
                }
                let w = anchor.at - ray.0;
                let t = (b * ray.1.dot(w) - axis.dot(w)) / (1.0 - b * b);
                let at = anchor.at + axis * t;
                let d = screen(at).distance(pointer);
                (d <= SNAP && screen(at).distance(screen(anchor.at)) > SNAP).then_some((d, i, at))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, axis, at)) = along {
            return Some(Snap {
                at,
                on: None,
                axis: Some(axis),
            });
        }
    }
    let through = anchor.map_or(DVec3::ZERO, |a| a.at);
    let at = meet(ray, through, facing(plane, ray.1))?;
    Some(Snap {
        at,
        on: None,
        axis: None,
    })
}

/// The point or entity under `pointer`, a point winning over a curve.
fn hit(
    view: &View3d,
    rect: egui::Rect,
    pointer: egui::Pos2,
    entities: &[Entity3],
) -> Option<String> {
    let screen = |p: DVec3| view.on_screen(rect, p);
    let point = entities
        .iter()
        .flat_map(points)
        .map(|(name, at)| (screen(at).distance(pointer), name))
        .filter(|(d, _)| *d <= SNAP)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, name)) = point {
        return Some(name);
    }
    entities
        .iter()
        .filter_map(|e| {
            let run: Vec<egui::Pos2> = run(&e.geom).into_iter().map(screen).collect();
            let d = run
                .windows(2)
                .map(|w| {
                    let ab = w[1] - w[0];
                    let t = ((pointer - w[0]).dot(ab) / ab.length_sq().max(1e-8)).clamp(0.0, 1.0);
                    (w[0] + ab * t).distance(pointer)
                })
                .min_by(f32::total_cmp)?;
            (d <= REACH).then_some((d, e.id.to_string()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// Puts the line or point a click completes into the sketch.
fn click_tool(model: &mut Model, tool: SpaceTool, snap: Snap) {
    let id = EntityId::mint().to_string();
    let joined = |mine: String, theirs: &str| json!({"id": ConstraintId::mint().to_string(), "coincident": [mine, theirs]});
    let Some(editor) = &mut model.sketch.space else {
        return;
    };
    if tool == SpaceTool::Point {
        let constraints: Vec<Value> = snap.on.iter().map(|on| joined(id.clone(), on)).collect();
        let entity = json!({"id": id, "point": {"at": triple(snap.at)}});
        let params = json!({"entities": [entity], "constraints": constraints});
        let _ = model.command_3d("sketch.add", params);
        return;
    }
    let Some(start) = editor.chain.take() else {
        editor.chain = Some(Anchor {
            at: snap.at,
            on: snap.on,
        });
        return;
    };
    if start.at.distance(snap.at) < 1e-6 {
        return;
    }
    let mut constraints = Vec::new();
    if let Some(on) = &start.on {
        constraints.push(joined(format!("{id}.start"), on));
    }
    if let Some(on) = &snap.on {
        constraints.push(joined(format!("{id}.end"), on));
    }
    if let Some(axis) = snap.axis {
        let rule = ["along_x", "along_y", "along_z"][axis];
        constraints.push(json!({"id": ConstraintId::mint().to_string(), rule: [id]}));
    }
    let line = json!({"id": id, "line": {"from": triple(start.at), "to": triple(snap.at)}});
    let params = json!({"entities": [line], "constraints": constraints});
    if model.command_3d("sketch.add", params).is_none() {
        return;
    }
    // A line that ends on a point ends the chain.
    if snap.on.is_some() {
        return;
    }
    let end = format!("{id}.end");
    let solved = held(model).and_then(|h| point_of(&h.entities, &end.parse().ok()?));
    if let Some(editor) = &mut model.sketch.space {
        editor.chain = Some(Anchor {
            at: solved.map_or(snap.at, v),
            on: Some(end),
        });
    }
}

/// What taking hold of `name` drags: a point, or all the points of an entity.
fn grab(entities: &[Entity3], name: &str) -> Vec<(Ref, P3)> {
    let names: Vec<String> = if name.contains('.') {
        vec![name.to_owned()]
    } else {
        entities
            .iter()
            .filter(|e| e.id.to_string() == name)
            .flat_map(points)
            .map(|(name, _)| name)
            .collect()
    };
    names
        .iter()
        .filter_map(|n| {
            let r: Ref = n.parse().ok()?;
            let at = point_of(entities, &r)?;
            Some((r, at))
        })
        .collect()
}

/// The entities of `preview` that moved, as `sketch.move` takes them.
fn moved(before: &[Entity3], preview: &[Entity3]) -> Vec<Value> {
    let changed: Vec<Entity3> = preview
        .iter()
        .filter(|e| !before.contains(e))
        .cloned()
        .collect();
    let Value::Array(mut items) = entities_to_json(&changed) else {
        return Vec::new();
    };
    for item in &mut items {
        if let Some(item) = item.as_object_mut() {
            item.remove("construction");
        }
    }
    items
}

fn dragging(
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    held: &Held,
    press: Option<egui::Pos2>,
) {
    let rect = response.rect;
    let Some(editor) = &mut model.sketch.space else {
        return;
    };
    if response.drag_started_by(egui::PointerButton::Primary)
        && editor.tool.is_none()
        && let Some(press) = press
        && let Some(name) = hit(view, rect, press, &held.entities)
    {
        let grabbed = grab(&held.entities, &name);
        let ray = view.ray_at(rect, press);
        let normal = facing(editor.plane, ray.1);
        if let Some(first) = grabbed.first()
            && let Some(from) = meet(ray, v(first.1), normal)
        {
            editor.selected = vec![name];
            editor.dragging = Some(Dragging {
                grabbed,
                from,
                normal,
                preview: held.entities.clone(),
            });
        }
    }
    let Some(dragged) = &mut editor.dragging else {
        return;
    };
    if let Some(pointer) = response.interact_pointer_pos()
        && let Some(now) = meet(view.ray_at(rect, pointer), dragged.from, dragged.normal)
    {
        let by = now - dragged.from;
        let targets: Vec<(Ref, P3)> = dragged
            .grabbed
            .iter()
            .map(|(r, at)| (r.clone(), (v(*at) + by).to_array()))
            .collect();
        dragged.preview = drag(&held.entities, &held.constraints, &targets);
    }
    if response.drag_stopped() {
        let items = moved(&held.entities, &dragged.preview);
        editor.dragging = None;
        if !items.is_empty() {
            let _ = model.command_3d("sketch.move", json!({ "entities": items }));
        }
    }
}

/// The 3D view while a 3D sketch is open.
pub(super) fn view(ui: &mut egui::Ui, model: &mut Model, view: &mut View3d, settings: Settings) {
    sync(model);
    if view.fit_pending() {
        let skip = model.sketch.space.as_ref().map(|e| e.sketch.clone());
        view.sketch_bounds = crate::view3d::sketches::bounds(model, skip.as_deref(), None);
    }
    view.weld_beads(crate::bodies::weld_beads(model));
    let press = ui.input(|i| i.pointer.press_origin());
    let response = view.ui(ui, settings, &mut Selection::default());
    let rect = response.rect;
    let (Some(held), true) = (held(model), rect.width() >= 1.0 && rect.height() >= 1.0) else {
        return;
    };
    let dark = view.dark_background();
    let painter = ui.painter_at(rect);
    if settings.sketches_shown {
        let skip = model.sketch.space.as_ref().map(|e| e.sketch.clone());
        crate::view3d::sketches::draw(&painter, view, rect, model, skip.as_deref(), dark);
    }
    let pointer = response
        .hover_pos()
        .filter(|pos| view.cube_face_at(rect, *pos).is_none());
    let snapping = !ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
    dragging(model, view, &response, &held, press);

    let Some(editor) = &model.sketch.space else {
        return;
    };
    let landing = editor.tool.zip(pointer).and_then(|(tool, pointer)| {
        let snapped = snap(
            view,
            rect,
            pointer,
            &held,
            editor.chain.as_ref(),
            editor.plane,
            snapping,
        )?;
        Some((tool, snapped))
    });
    paint(&painter, view, rect, editor, &held, landing.as_ref(), dark);

    let (exit, cancel) = super::corner::show(ui, rect);
    if exit {
        model.exit_3d(true);
        return;
    }
    if cancel {
        model.cancel_3d();
        return;
    }
    if editor_discarding(model) {
        ask_discard(ui.ctx(), model);
        return;
    }
    if !response.clicked() || pointer.is_none() {
        return;
    }
    if let Some((tool, snapped)) = landing {
        click_tool(model, tool, snapped);
    } else if let Some(editor) = &mut model.sketch.space {
        let found = pointer.and_then(|p| hit(view, rect, p, &held.entities));
        let add = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
        match found {
            Some(name) if add => match editor.selected.iter().position(|s| *s == name) {
                Some(i) => {
                    editor.selected.remove(i);
                }
                None => editor.selected.push(name),
            },
            Some(name) => editor.selected = vec![name],
            None if !add => editor.selected.clear(),
            None => {}
        }
    }
}

fn editor_discarding(model: &Model) -> bool {
    model.sketch.space.as_ref().is_some_and(|e| e.discarding)
}

fn ask_discard(ctx: &egui::Context, model: &mut Model) {
    let mut answer = None;
    egui::Modal::new(egui::Id::unique("collet discard 3d sketch")).show(ctx, |ui| {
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
        Some(true) => model.exit_3d(false),
        Some(false) => {
            if let Some(editor) = &mut model.sketch.space {
                editor.discarding = false;
            }
        }
        None => {}
    }
}

fn paint(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    editor: &SpaceEditor,
    held: &Held,
    landing: Option<&(SpaceTool, Snap)>,
    dark: bool,
) {
    let screen = |p: DVec3| view.on_screen(rect, p);
    let definition = held.definition.unwrap_or(Definition::Fully);
    let entities = editor
        .dragging
        .as_ref()
        .map_or(&held.entities, |d| &d.preview);
    painter.circle_stroke(
        screen(DVec3::ZERO),
        4.0,
        egui::Stroke::new(1.5, egui::Color32::from_rgb(220, 60, 60)),
    );
    for entity in entities {
        let id = entity.id.to_string();
        let state = match definition {
            Definition::Over => Definition::Over,
            _ if held.free.contains(&id) => Definition::Under(1),
            _ => Definition::Fully,
        };
        let shade = |name: &str| {
            if editor.selected.iter().any(|s| s == name) {
                draw_lit(dark)
            } else {
                colour(state, dark)
            }
        };
        let line: Vec<egui::Pos2> = run(&entity.geom).into_iter().map(screen).collect();
        if line.len() > 1 {
            let stroke = egui::Stroke::new(1.8, shade(&id));
            if entity.construction {
                dash_dot(painter, &line, stroke);
            } else {
                painter.add(egui::Shape::line(line, stroke));
            }
        }
        for (name, at) in points(entity) {
            let lit = editor.selected.contains(&id) || editor.selected.contains(&name);
            let fill = if lit { draw_lit(dark) } else { shade(&name) };
            painter.circle_filled(screen(at), if lit { 4.0 } else { 2.5 }, fill);
        }
    }
    // Each dimension's name and value, at the middle of what it measures.
    for item in held.stored.iter().filter(|c| c.get("value").is_some()) {
        let middles: Vec<DVec3> = item
            .as_object()
            .into_iter()
            .flatten()
            .find_map(|(_, value)| value["of"].as_array())
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|name| {
                let r: Ref = name.parse().ok()?;
                point_of(entities, &r).map(v).or_else(|| {
                    let run = run(&entities.iter().find(|e| Some(&e.id) == r.entity())?.geom);
                    let (first, last) = (run.first()?, run.last()?);
                    Some((*first + *last) / 2.0)
                })
            })
            .collect();
        if !middles.is_empty() {
            let at = middles.iter().copied().sum::<DVec3>() / middles.len() as f64;
            let name = item["name"].as_str().unwrap_or_default();
            let value = item["value"].as_str().unwrap_or_default();
            painter.text(
                screen(at) + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{name} = {value}"),
                egui::FontId::proportional(12.0),
                colour(definition, dark),
            );
        }
    }
    let ink = colour(Definition::Under(1), dark);
    if let Some(anchor) = &editor.chain {
        painter.circle_filled(screen(anchor.at), 3.0, ink);
    }
    let Some((_, snapped)) = landing else {
        return;
    };
    let at = screen(snapped.at);
    if let Some(anchor) = &editor.chain {
        painter.line_segment([screen(anchor.at), at], egui::Stroke::new(1.2, ink));
    }
    if snapped.on.is_some() {
        let mark = egui::Rect::from_center_size(at, egui::Vec2::splat(9.0));
        painter.rect_stroke(
            mark,
            0.0,
            egui::Stroke::new(1.5, draw_lit(dark)),
            egui::StrokeKind::Middle,
        );
    }
    let note = match snapped.axis {
        Some(axis) => format!("Along {}", ["X", "Y", "Z"][axis]),
        None if snapped.on.is_some() => String::new(),
        None => editor.plane.name().to_owned(),
    };
    painter.text(
        at + egui::vec2(12.0, 8.0),
        egui::Align2::LEFT_TOP,
        note,
        egui::FontId::proportional(12.0),
        ink,
    );
}

/// The Sketch tab while a 3D sketch is open.
pub(super) fn ribbon(
    ui: &mut egui::Ui,
    model: &mut Model,
    large: bool,
    keys: &crate::shortcuts::Bindings,
) {
    let Some(editor) = &model.sketch.space else {
        return;
    };
    let tool = editor.tool;
    let button = |ui: &mut egui::Ui, label, icon, id, on, hint| {
        let hint = keys.hint(id, hint);
        crate::ribbon::tool_button(ui, label, icon, &hint, on, true, large)
    };
    if button(
        ui,
        "Exit Sketch",
        "exit-sketch",
        "sketch.exit",
        false,
        "Leaves the sketch and keeps what was drawn",
    ) {
        model.exit_3d(true);
        return;
    }
    ui.separator();
    if button(
        ui,
        "Line",
        "line",
        "sketch.line",
        tool == Some(SpaceTool::Line),
        "Lines in space, one after another",
    ) {
        use_tool(model, SpaceTool::Line);
    }
    if button(
        ui,
        "Point",
        "point",
        "sketch.point",
        tool == Some(SpaceTool::Point),
        "Points in space",
    ) {
        use_tool(model, SpaceTool::Point);
    }
    ui.separator();
    if button(
        ui,
        "Construction Geometry",
        "construction",
        "sketch.construction",
        false,
        "Turns the selected entities into construction geometry, or back",
    ) {
        model.toggle_construction_3d();
    }
}

/// The left pane while a 3D sketch is open.
pub(super) fn panel(ui: &mut egui::Ui, model: &mut Model) {
    let Some(held) = held(model) else {
        return;
    };
    let message = held
        .message
        .as_ref()
        .map(|m| crate::names::readable(model, m));
    let Some(editor) = &mut model.sketch.space else {
        return;
    };
    ui.strong(&editor.name);
    ui.add_space(4.0);
    match editor.tool {
        Some(SpaceTool::Line) => {
            ui.label("Line");
            ui.weak(if editor.chain.is_some() {
                "Click where the line ends. Esc stops."
            } else {
                "Click where the line starts."
            });
        }
        Some(SpaceTool::Point) => {
            ui.label("Point");
            ui.weak("Click where the point goes.");
        }
        None => {
            ui.weak("Choose a tool on the Sketch tab, or click or drag what is drawn.");
        }
    }
    if editor.tool.is_some() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Plane (Tab)");
            for plane in WorkPlane::ALL {
                ui.selectable_value(&mut editor.plane, plane, plane.name());
            }
        });
        ui.weak("A click near an axis direction follows it. Hold Ctrl to not snap.");
    }
    if let Some(message) = message {
        ui.add_space(6.0);
        ui.colored_label(ui.visuals().warn_fg_color, message);
    }
    if !editor.selected.is_empty() {
        ui.add_space(6.0);
        ui.strong("Selected");
        for name in &editor.selected {
            let (id, point) = name.split_once('.').unzip();
            let id = id.unwrap_or(name);
            let Some(entity) = held.entities.iter().find(|e| e.id.to_string() == id) else {
                continue;
            };
            let text = match (&entity.geom, point) {
                (_, Some(which)) => format!("Point ({which})"),
                (Geom3::Point { .. }, None) => "Point".to_owned(),
                (Geom3::Line { from, to }, None) => {
                    format!("Line, {:.2} mm", v(*from).distance(v(*to)))
                }
                (Geom3::Arc { center, from, .. }, None) => {
                    format!("Arc, radius {:.2} mm", v(*center).distance(v(*from)))
                }
            };
            ui.label(text);
        }
    }
    super::space_relations::panel(ui, model, &held);
}
