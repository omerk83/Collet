//! Editing a part where it sits in an assembly (18-2, ADR-0052), as SolidWorks does.
//!
//! The part opens in its own tab. The other components of the assembly, read from the
//! assembly's tab, are drawn around it; in a sketch their edges and vertices can be picked,
//! which makes an external reference the part keeps. Coming back to the part reads the
//! neighbours again and moves the references that are not locked.

use std::path::{Path, PathBuf};

use collet_app_core::modeling::DisplayBody;
use collet_app_core::{Actor, Session, is_assembly};
use collet_core::{ComponentId, DocId, EntityId, FeatureId};
use eframe::egui;
use glam::DVec2;
use serde_json::{Value, json};

use crate::actions::{Action, Notice};
use crate::documents::Id;
use crate::sketch::Shape;
use crate::view3d::Named;
use crate::{App, Model};

/// How the body of a neighbour is told apart from the part's own.
const PREFIX: &str = "ctx:";
/// The kind of a pick that is a sketch's plane and no entity.
const PLANE: &str = "plane";

/// What a part edited in an assembly knows about it.
pub(crate) struct InContext {
    /// The tab of the assembly.
    tab: Id,
    assembly: DocId,
    /// The component being edited.
    own: ComponentId,
    /// Its part.
    part: DocId,
    name: String,
    /// What each other component is called, by its chain of ids.
    names: Vec<(Vec<ComponentId>, String)>,
    /// Other copies of the part edited, which it cannot reference.
    copies: Vec<Vec<ComponentId>>,
    /// The references the last look could not follow, with why.
    lost: Vec<(EntityId, String)>,
    /// The same for sketches whose plane is a neighbour's face.
    lost_planes: Vec<(FeatureId, String)>,
    /// The other components, where they are seen from the part.
    neighbours: Vec<DisplayBody>,
    /// The part's bodies with the neighbours, for a sketch to pick from.
    pub(crate) combined: Vec<DisplayBody>,
    /// What `combined` was made of: the build, and whether a sketch was open.
    made: Option<(u64, bool)>,
    /// True if the assembly has to be read again.
    pub(crate) stale: bool,
}

impl InContext {
    pub(crate) fn name_of(&self, chain: &[ComponentId]) -> Option<&str> {
        let found = self.names.iter().find(|(path, _)| path == chain);
        found.map(|(_, name)| name.as_str())
    }

    pub(crate) fn why_plane_lost(&self, sketch: &str) -> Option<&str> {
        let found = self
            .lost_planes
            .iter()
            .find(|(id, _)| id.as_str() == sketch);
        found.map(|(_, why)| why.as_str())
    }

    pub(crate) fn why_lost(&self, entity: &EntityId) -> Option<&str> {
        let found = self.lost.iter().find(|(id, _)| id == entity);
        found.map(|(_, why)| why.as_str())
    }
}

/// A neighbour's edge or vertex clicked in a sketch, or face clicked for a sketch's plane, to be looked up in the assembly.
pub(crate) struct Pick {
    named: Named,
    kind: &'static str,
    at: DVec2,
    shapes: Vec<Shape>,
    ctrl: bool,
}

impl Model {
    /// True if `named` is on a neighbour of the part edited in an assembly.
    pub(crate) fn is_neighbour(named: &Named) -> bool {
        named.part.starts_with(PREFIX)
    }

    /// Keeps a click on a neighbour until the window can ask the assembly about it.
    pub(crate) fn pick_neighbour(
        &mut self,
        named: &Named,
        kind: &'static str,
        at: DVec2,
        shapes: &[Shape],
        ctrl: bool,
    ) {
        self.context_pick = Some(Pick {
            named: named.clone(),
            kind,
            at,
            shapes: shapes.to_vec(),
            ctrl,
        });
    }

    /// Keeps a click on a neighbour's face, chosen as the plane of a new sketch.
    pub fn pick_neighbour_face(&mut self, named: &Named) {
        self.pick_neighbour(named, PLANE, DVec2::ZERO, &[], false);
    }

    /// The curves of the assembly's layout around the part, which the view draws over the
    /// picture: a layout has no faces for the ghosts to show, and lies under the parts it
    /// shapes.
    pub fn layout_lines(&self) -> Vec<&[[f64; 3]]> {
        let neighbours = self.context.iter().flat_map(|c| &c.neighbours);
        neighbours
            .filter(|body| body.faces.is_empty())
            .flat_map(|body| &body.mesh.edges)
            .map(|line| line.points.as_slice())
            .collect()
    }

    /// The neighbours to draw faintly around the part, while no sketch picks from them.
    pub(crate) fn ghosts(&self) -> Option<&[DisplayBody]> {
        let context = self.context.as_ref()?;
        (!self.sketch.active() && self.editing.is_none()).then_some(context.neighbours.as_slice())
    }
}

/// The other components of an assembly, as seen from one.
struct Seen {
    bodies: Vec<DisplayBody>,
    /// Other components that are the same part as the one edited.
    copies: Vec<Vec<ComponentId>>,
    names: Vec<(Vec<ComponentId>, String)>,
}

/// The components of `assembly` but `own`, in the part coordinates of `own`.
fn neighbours(session: &mut Session, assembly: &DocId, own: &ComponentId) -> Result<Seen, String> {
    let shown = session
        .assembly_display(assembly)
        .map_err(|e| e.to_string())?;
    let layouts = session
        .assembly_layouts(assembly)
        .map_err(|e| e.to_string())?;
    let mine = shown
        .state
        .instances
        .iter()
        .find(|i| i.path == [own.clone()])
        .ok_or("the component is no longer in the assembly")?;
    let same: Vec<Vec<ComponentId>> = shown
        .state
        .instances
        .iter()
        .filter(|i| i.path != mine.path && i.part == mine.part && i.file() == mine.file())
        .map(|i| i.path.clone())
        .collect();
    let mine = mine.pose;
    let mut names = Vec::new();
    let mut out = Vec::new();
    for (instance, bodies) in shown.state.instances.iter().zip(&shown.bodies) {
        if instance.path == [own.clone()] || instance.hidden {
            continue;
        }
        names.push((instance.path.clone(), instance.name.clone()));
        let pose = mine.relative(&instance.pose);
        let chain: Vec<&str> = instance.path.iter().map(ComponentId::as_str).collect();
        let layout = layouts.iter().find(|(path, _)| *path == instance.path);
        for body in bodies.iter().chain(layout.map(|(_, body)| body)) {
            let mut body = body.placed(&pose);
            body.part = format!("{PREFIX}{}", chain.join("/"));
            out.push(body);
        }
    }
    Ok(Seen {
        bodies: out,
        copies: same,
        names,
    })
}

/// Where the layout of the assembly saved at `assembly` goes: beside its file.
fn layout_file(assembly: &Path) -> PathBuf {
    let stem = assembly
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("assembly");
    let folder = if is_assembly(assembly) {
        assembly.parent().unwrap_or(assembly)
    } else {
        assembly
    };
    folder.join(format!("{stem} layout.colletprt"))
}

fn make_layout(file: &Path) -> Result<(), String> {
    let mut session = Session::create(file, "Layout").map_err(|e| e.to_string())?;
    session
        .run(Actor::User, "part.create", json!({"name": "Layout"}))
        .map_err(|e| e.to_string())?;
    session.save().map_err(|e| e.to_string())?;
    session.close().map_err(|e| e.to_string())
}

/// "1 reference", "2 references".
fn references(count: usize) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} reference{plural}")
}

/// What the status line says of references that could not follow.
fn kept(count: usize, why: &str) -> String {
    let their = if count == 1 { "its" } else { "their" };
    let what = references(count);
    format!("{what} to neighbours kept {their} last shape: {why}.")
}

fn told(text: impl Into<String>, error: bool) -> Notice {
    Notice {
        text: text.into(),
        error,
    }
}

impl App {
    /// Opens the layout of the assembly looked at in context. An assembly without one gets
    /// a part of its own file for it, holding sketches only, fixed at the origin.
    pub(crate) fn edit_layout(&mut self) {
        match self.layout() {
            Ok(component) => self.edit_in_context(&component),
            Err(why) => self.model.notice = Some(told(format!("Layout: {why}"), true)),
        }
    }

    fn layout(&mut self) -> Result<ComponentId, String> {
        let assembly = self
            .model
            .assembly_document()
            .ok_or("no assembly is open")?;
        let at = self
            .model
            .folder
            .clone()
            .ok_or("the assembly has no file")?;
        let file = layout_file(&at);
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("the assembly has no name")?;
        let linked = assembly
            .components
            .iter()
            .find(|c| c.source.file.as_deref() == Some(name));
        if let Some(found) = linked {
            return Ok(found.id.clone());
        }
        if !file.exists() {
            make_layout(&file)?;
        }
        self.model.insert_component(&file)?;
        let (doc, added) = self
            .model
            .assembly_document()
            .and_then(|a| {
                let added = a
                    .components
                    .iter()
                    .find(|c| c.source.file.as_deref() == Some(name))?;
                Some((a.id.clone(), added.clone()))
            })
            .ok_or("it was not inserted")?;
        if !added.fixed {
            let params = json!({"assembly": doc, "components": [added.id], "fixed": true});
            self.model.apply(Action::run("component.fix", params))?;
        }
        Ok(added.id.clone())
    }

    /// Opens the part of `component`, of the assembly looked at, to edit it there.
    pub(crate) fn edit_in_context(&mut self, component: &ComponentId) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let found = (|| {
            let state = self.model.assembly.as_ref()?;
            let file = state.file_of(component)?;
            let found = self
                .model
                .assembly_document()?
                .component(component)?
                .clone();
            Some((found, state.doc.clone(), file))
        })();
        let Some((found, assembly, file)) = found else {
            return;
        };
        self.open_file(&file);
        // Nothing opened: the reason has been said.
        if self.active_tab() == Some(tab) {
            return;
        }
        self.model.context = Some(Box::new(InContext {
            tab,
            assembly,
            own: found.id.clone(),
            part: found.source.document.clone(),
            name: found.name.clone(),
            names: Vec::new(),
            copies: Vec::new(),
            lost: Vec::new(),
            lost_planes: Vec::new(),
            neighbours: Vec::new(),
            combined: Vec::new(),
            made: None,
            stale: true,
        }));
    }

    /// Keeps the part edited in an assembly in step with it. Called between frames.
    pub(crate) fn follow_context(&mut self) {
        let Some(mut context) = self.model.context.take() else {
            self.model.context_pick = None;
            return;
        };
        if self.parked(context.tab).is_none() {
            self.model.context_pick = None;
            self.model.notice = Some(told("The assembly was closed.", false));
            self.model.revision += 1;
            return;
        }
        let pick = self.model.context_pick.take();
        let busy =
            self.model.kernel_busy() || self.parked(context.tab).is_some_and(|m| m.kernel_busy());
        if context.stale && !busy {
            context.stale = false;
            self.read_neighbours(&mut context);
        }
        if let Some(pick) = pick {
            if busy {
                self.model.notice = Some(told("The kernel is busy; click again.", true));
            } else {
                self.reference_neighbour(&context, pick);
            }
        }
        let sketching = self.model.sketch.active();
        if context.made != Some((self.model.revision, sketching)) {
            let own = self.model.display.as_ref().map(|d| d.bodies.clone());
            context.combined = own.unwrap_or_default();
            context.combined.extend(context.neighbours.iter().cloned());
            // The view takes the bodies again.
            self.model.revision += 1;
            context.made = Some((self.model.revision, sketching));
        }
        self.model.context = Some(context);
    }

    /// Reads the neighbours again and moves the references that follow them.
    fn read_neighbours(&mut self, context: &mut InContext) {
        context.made = None;
        let Some(part) = self.model.session.as_ref().and_then(|s| {
            let project = &s.bus().committed().project;
            project.part(&context.part).cloned()
        }) else {
            return;
        };
        let Some(session) = self.parked(context.tab).and_then(|m| m.session.as_mut()) else {
            return;
        };
        let read = neighbours(session, &context.assembly, &context.own).and_then(|seen| {
            let updates = session
                .context_updates(&context.assembly, &part)
                .map_err(|e| e.to_string())?;
            Ok((seen, updates))
        });
        let (seen, updates) = match read {
            Ok(read) => read,
            Err(why) => {
                self.model.notice = Some(told(format!("In context: {why}"), true));
                return;
            }
        };
        context.neighbours = seen.bodies;
        context.names = seen.names;
        context.copies = seen.copies;
        context.lost = updates.lost.clone();
        context.lost_planes = updates.lost_planes.clone();
        // A change waits while the sketch or a feature is open; the next visit makes it.
        let free = !self.model.sketch.open()
            && self.model.editing.is_none()
            && self.model.agent_open.is_none();
        if free && !updates.updates.is_empty() {
            let count = updates.updates.len();
            let params = json!({"part": context.part, "updates": updates.updates});
            let done = self
                .model
                .apply(Action::run("sketch.update_external_references", params));
            if done.is_ok() {
                self.model.notice = Some(told(
                    format!("Updated {} to neighbours.", references(count)),
                    false,
                ));
            }
        }
        let first = updates.lost.first().map(|(_, why)| why);
        let first = first.or_else(|| updates.lost_planes.first().map(|(_, why)| why));
        if let Some(why) = first {
            let count = updates.lost.len() + updates.lost_planes.len();
            self.model.notice = Some(told(kept(count, why), true));
        }
    }

    fn reference_neighbour(&mut self, context: &InContext, pick: Pick) {
        let chain: Option<Vec<ComponentId>> = pick
            .named
            .part
            .strip_prefix(PREFIX)
            .map(|path| path.split('/').filter_map(|id| id.parse().ok()).collect());
        let Some(component) = chain else {
            return;
        };
        if context.copies.contains(&component) {
            let text = "That is another copy of this part; a part cannot follow itself.";
            self.model.notice = Some(told(text, true));
            return;
        }
        let own = vec![context.own.clone()];
        let element: Value = pick.named.reference.clone();
        let Some(session) = self.parked(context.tab).and_then(|m| m.session.as_mut()) else {
            return;
        };
        let shape = session.context_shape(&context.assembly, &own, &component, &element);
        let shape = match shape {
            Ok(shape) => shape,
            Err(e) => {
                self.model.notice = Some(told(e.to_string(), true));
                return;
            }
        };
        let reference = json!({
            "assembly": context.assembly, "own": own, "component": component,
            "element": element, "shape": shape,
        });
        if pick.kind == PLANE {
            let part = context.part.to_string();
            self.model
                .sketch_on(&part, json!({ "external": reference }));
            return;
        }
        let params = json!({"reference": reference, "kind": pick.kind});
        let Some(done) = self
            .model
            .sketch_command("sketch.add_external_reference", params)
        else {
            return;
        };
        if let Some(id) = done["entity"].as_str() {
            self.model
                .use_reference(id.to_owned(), pick.at, &pick.shapes, pick.ctrl);
        }
    }

    /// The bar over a part edited in an assembly.
    pub(crate) fn context_bar(&mut self, ui: &mut egui::Ui) {
        let Some(context) = &self.model.context else {
            return;
        };
        let (tab, name) = (context.tab, context.name.clone());
        let lost = context.lost.len() + context.lost_planes.len();
        let assembly = self.tabs().into_iter().find(|t| t.id == tab);
        let Some(assembly) = assembly else {
            return;
        };
        let mut back = false;
        egui::Panel::top("context").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Editing {name} in {}", assembly.name));
                ui.weak("Save the part to see its changes in the assembly.");
                if lost > 0 {
                    let text = format!("{} lost", references(lost));
                    ui.colored_label(ui.visuals().error_fg_color, text);
                }
                back = ui.button("Return to Assembly").clicked();
            });
        });
        if back {
            self.activate(tab);
        }
    }
}
