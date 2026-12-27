//! The window on an assembly: its component tree, the mate panel and moving components by
//! hand. The model logic (links, mates, solving) is in the session; this draws it and turns
//! clicks into commands.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use collet_app_core::{
    AssemblyDisplay, BodyState, Display, DisplayBody, MateOutcome, Pose, Problem, Solved,
};
use collet_core::{ComponentId, ConfigId, DocId, MateId};
use serde_json::{Value, json};

use crate::Model;
use crate::actions::Action;
use crate::view3d::Named;

pub(crate) mod checks;
mod drag;
mod explode;
mod mate;
mod pattern;
mod standard;
mod tree;

pub(crate) use drag::view;
pub(crate) use tree::{delete_selected, details, insert_menu, panel, ribbon};

/// What the window keeps about the assembly it shows.
pub struct State {
    /// The assembly document.
    pub(crate) doc: DocId,
    /// The linked parts as built.
    display: AssemblyDisplay,
    /// What the mates do with the stored poses.
    solved: Option<Solved>,
    /// The component picked in the tree or the view.
    pub(crate) selected: Option<ComponentId>,
    /// The mate picked in the tree.
    pub(crate) selected_mate: Option<MateId>,
    /// The component shown alone (Isolate).
    pub(crate) isolated: Option<ComponentId>,
    /// The mate panel, while it is open.
    pub(crate) mate: Option<mate::Panel>,
    /// A drag under way.
    drag: Option<drag::Drag>,
    /// Move Component's Stop at Collision: a drag ends where two parts meet.
    pub(crate) stop_at_collision: bool,
    /// The component pattern panel, while it is open.
    pattern: Option<pattern::Panel>,
    /// The exploded view panel, while it is open.
    explode: Option<explode::Panel>,
    /// The standard part or Smart Fasteners panel, while it is open.
    standard: Option<standard::Panel>,
    /// True while the exploded view is shown.
    exploded: bool,
    /// How far the exploded view draws each component from where it sits.
    offsets: BTreeMap<ComponentId, [f64; 3]>,
    /// What each copy's bodies on screen were made from: its part's bodies and where it
    /// stood. A copy that is the same in both keeps them.
    placed: Vec<(Arc<Vec<DisplayBody>>, Pose)>,
    /// Where a drag has brought each part copy.
    moved: BTreeMap<Vec<ComponentId>, Pose>,
    /// The mate command whose effect is on screen, as its name and parameters.
    previewed: Option<String>,
    /// What the last preview said about the mate.
    preview_holds: bool,
    /// What the menu of the view was opened on.
    pub(crate) menu_on: Option<Named>,
    /// True while the picture is behind the document because a worker held the kernel.
    pub(crate) stale: bool,
    /// The Evaluate windows: interference, mass and the bill of materials.
    checks: checks::Checks,
}

/// The part name the view knows a copy by: the chain of component ids.
pub(crate) fn copy_name(path: &[ComponentId]) -> String {
    path.iter()
        .map(ComponentId::as_str)
        .collect::<Vec<_>>()
        .join("/")
}

/// The chain of component ids of a copy name.
pub(crate) fn copy_path(name: &str) -> Vec<ComponentId> {
    name.split('/').filter_map(|s| s.parse().ok()).collect()
}

impl State {
    fn new(doc: DocId) -> State {
        State {
            doc,
            display: AssemblyDisplay::default(),
            solved: None,
            selected: None,
            selected_mate: None,
            isolated: None,
            mate: None,
            pattern: None,
            explode: None,
            standard: None,
            exploded: false,
            offsets: BTreeMap::new(),
            drag: None,
            stop_at_collision: false,
            placed: Vec::new(),
            moved: BTreeMap::new(),
            previewed: None,
            preview_holds: true,
            menu_on: None,
            stale: false,
            checks: checks::Checks::default(),
        }
    }

    /// The problems of the linked files.
    pub(crate) fn problems(&self) -> &[Problem] {
        &self.display.state.problems
    }

    /// How free the mates leave component `id`.
    pub(crate) fn freedom(&self, id: &ComponentId) -> Option<BodyState> {
        self.solved.as_ref()?.states.get(id).copied()
    }

    /// What mate `id` does.
    pub(crate) fn outcome(&self, id: &MateId) -> Option<&MateOutcome> {
        let solved = self.solved.as_ref()?;
        solved.mates.iter().find(|(m, _)| m == id).map(|(_, o)| o)
    }

    /// The degrees of freedom left.
    pub(crate) fn dof(&self) -> Option<usize> {
        self.solved.as_ref().map(|s| s.dof)
    }

    /// The file the parts of component `id` are in, if it has any that are built.
    pub(crate) fn file_of(&self, id: &ComponentId) -> Option<PathBuf> {
        let instances = &self.display.state.instances;
        let found = instances.iter().find(|i| i.path.first() == Some(id))?;
        Some(found.file().to_owned())
    }

    /// The configurations the part of component `id` can be a copy of, by id and name; none
    /// for a sub-assembly or a part that has only Default.
    pub(crate) fn configurations_of(&self, id: &ComponentId) -> Vec<(ConfigId, String)> {
        let instances = &self.display.state.instances;
        let Some(found) = instances.iter().find(|i| i.path == [id.clone()]) else {
            return Vec::new();
        };
        let part = found.project.part(&found.part);
        part.map_or_else(Vec::new, |part| {
            let all = part.configurations.iter();
            all.map(|c| (c.id.clone(), c.name.clone())).collect()
        })
    }

    /// The part copies inside component `id` (itself, for a part).
    pub(crate) fn copies_in(&self, id: &ComponentId) -> Vec<(Vec<ComponentId>, String)> {
        let instances = self.display.state.instances.iter();
        instances
            .filter(|i| i.path.first() == Some(id))
            .map(|i| (i.path.clone(), i.name.clone()))
            .collect()
    }

    /// Every copy's bodies, where they are now. `before` is what this gave last time: what
    /// has not moved since is taken from it, which spares a drag from copying every mesh.
    fn bodies(&mut self, before: Vec<DisplayBody>) -> Vec<DisplayBody> {
        let last = std::mem::take(&mut self.placed);
        let count: usize = last.iter().map(|(bodies, _)| bodies.len()).sum();
        let reusable = count == before.len();
        let mut before = before.into_iter();
        let mut out = Vec::new();
        for (i, (instance, bodies)) in self
            .display
            .state
            .instances
            .iter()
            .zip(&self.display.bodies)
            .enumerate()
        {
            let mut pose = *self.moved.get(&instance.path).unwrap_or(&instance.pose);
            if self.exploded
                && let Some(offset) = instance.path.first().and_then(|id| self.offsets.get(id))
            {
                pose.position = [0, 1, 2].map(|k| pose.position[k] + offset[k]);
            }
            let name = copy_name(&instance.path);
            let held = last.get(i).filter(|_| reusable);
            let old: Vec<DisplayBody> = before
                .by_ref()
                .take(held.map_or(0, |(bodies, _)| bodies.len()))
                .collect();
            let same = held.is_some_and(|(was, at)| Arc::ptr_eq(was, bodies) && *at == pose)
                && old.iter().all(|body| body.part == name);
            let mut old = old.into_iter();
            let alone = self
                .isolated
                .as_ref()
                .is_some_and(|id| instance.path.first() != Some(id));
            let hidden = instance.hidden || alone || self.checks.hides(&instance.path);
            for body in bodies.iter() {
                let mut placed = match old.next().filter(|_| same) {
                    Some(placed) => placed,
                    None => body.placed(&pose),
                };
                placed.part.clone_from(&name);
                placed.hidden = body.hidden || hidden;
                out.push(placed);
            }
            self.placed.push((Arc::clone(bodies), pose));
        }
        out
    }
}

impl Model {
    /// True if the document shown is an assembly.
    pub(crate) fn is_assembly(&self) -> bool {
        self.assembly.is_some()
    }

    /// Looks at another of the project's assemblies, or (`None`) back at what the project
    /// is: its parts, or its first assembly.
    pub(crate) fn open_assembly(&mut self, id: Option<DocId>) {
        if self.editing.is_some() || self.sketch.active() || self.agent_holds().is_some() {
            return;
        }
        let Some(session) = &mut self.session else {
            return;
        };
        session.view_assembly(id);
        self.selected = None;
        self.show_document();
        self.revision += 1;
    }

    /// Puts the bodies of the assembly where `State` now has them on screen.
    pub(crate) fn recompose(&mut self) {
        let Some(state) = &mut self.assembly else {
            return;
        };
        let kernel = self.session.as_ref().and_then(|s| s.kernel_name());
        let before = self.display.take().map(|d| d.bodies).unwrap_or_default();
        self.display = Some(Display {
            report: json!({"parts": [], "kernel": {"id": kernel, "version": ""}}),
            bodies: state.bodies(before),
        });
        self.revision += 1;
    }

    /// Reads the parts of the assembly shown and builds them, unless a worker is in the
    /// kernel, in which case it is done as soon as the worker is out.
    pub(crate) fn show_assembly(&mut self, doc: DocId) {
        let mut state = match self.assembly.take() {
            Some(state) if state.doc == doc => state,
            _ => Box::new(State::new(doc.clone())),
        };
        state.drag = None;
        state.moved.clear();
        state.previewed = None;
        state.menu_on = None;
        state.checks.outdated = true;
        state.stale = self.kernel_busy();
        if !state.stale
            && let Some(session) = &mut self.session
        {
            match session.assembly_display(&doc) {
                Ok(display) => state.display = display,
                Err(e) => self.problem = Some(e.to_string()),
            }
            state.solved = session.assembly_solve(&doc);
        }
        self.building = None;
        self.assembly = Some(state);
        self.forget_gone();
        self.follow_explode();
        self.recompose();
    }

    /// Drops what the window remembers about components and mates that are no longer there.
    fn forget_gone(&mut self) {
        let Some(assembly) = self.assembly_document() else {
            return;
        };
        let Some(state) = &mut self.assembly else {
            return;
        };
        let gone = |id: &Option<ComponentId>| {
            id.as_ref()
                .is_some_and(|id| assembly.component(id).is_none())
        };
        if gone(&state.isolated) {
            state.isolated = None;
        }
        if gone(&state.selected) {
            state.selected = None;
        }
        if state
            .selected_mate
            .as_ref()
            .is_some_and(|id| assembly.mate(id).is_none())
        {
            state.selected_mate = None;
        }
    }

    /// Reads the exploded view's offsets from the document.
    fn follow_explode(&mut self) {
        let Some(assembly) = self.assembly_document() else {
            return;
        };
        if let Some(state) = &mut self.assembly {
            state.offsets = assembly
                .components
                .iter()
                .map(|c| (c.id.clone(), assembly.explode_offset(&c.id)))
                .collect();
            if assembly.explode.is_empty() {
                state.exploded = false;
            }
        }
    }

    /// The assembly as the working copy has it.
    pub(crate) fn assembly_document(&self) -> Option<Arc<collet_app_core::Assembly>> {
        let doc = &self.assembly.as_ref()?.doc;
        let snapshot = self.session.as_ref()?.working_snapshot();
        snapshot.project.assembly(doc).cloned()
    }

    /// Shows where `command` would put the components, without running it, or takes that
    /// away again (`None`). Returns false if the mate could not be met.
    pub(crate) fn preview_mate(&mut self, wanted: Option<(&str, Value)>) -> bool {
        let busy = self.kernel_busy() || self.agent_holds().is_some();
        let Some(state) = &mut self.assembly else {
            return true;
        };
        let wanted = wanted.map(|(command, mut params)| {
            params["assembly"] = json!(state.doc);
            (command, params)
        });
        let key = wanted.as_ref().map(|(c, p)| format!("{c} {p}"));
        if key == state.previewed {
            return state.preview_holds;
        }
        let Some((command, params)) = wanted else {
            state.previewed = None;
            state.preview_holds = true;
            state.moved.clear();
            self.recompose();
            return true;
        };
        if busy {
            return true;
        }
        let doc = state.doc.clone();
        let preview = self
            .session
            .as_mut()
            .map(|s| s.assembly_preview(&doc, command, params));
        if let Some(state) = &mut self.assembly {
            state.previewed = key;
            // A command that would be refused shows nothing; OK then says why.
            let preview = preview.and_then(Result::ok);
            state.preview_holds = preview.as_ref().is_none_or(|p| p.holds);
            state.moved = preview.map(|p| p.copies).unwrap_or_default();
        }
        self.recompose();
        self.assembly.as_ref().is_none_or(|s| s.preview_holds)
    }

    /// Runs a command about the assembly shown now, for a panel that stays if it is refused.
    pub(crate) fn assembly_run(
        &mut self,
        command: &str,
        mut params: Value,
    ) -> Result<Value, String> {
        if let Some(state) = &self.assembly {
            params["assembly"] = json!(state.doc);
        }
        self.apply(Action::run(command, params))
    }

    /// Queues a command about the assembly shown; `params` gets its id.
    pub(crate) fn assembly_command(&mut self, command: &str, mut params: Value) {
        if let Some(state) = &self.assembly {
            params["assembly"] = json!(state.doc);
            self.pending.push(Action::run(command, params));
        }
    }

    /// Inserts the part or assembly file at `path`, beside what is already there.
    pub(crate) fn insert_component(&mut self, path: &std::path::Path) -> Result<(), String> {
        let Some(doc) = self.assembly.as_ref().map(|s| s.doc.clone()) else {
            return Ok(());
        };
        let before = self.display.as_ref().and_then(|d| extent(&d.bodies));
        let mut params = json!({"assembly": doc, "path": path.display().to_string()});
        // Named after its file, as SolidWorks names a component.
        if let Some(name) = path.file_stem().and_then(|n| n.to_str()) {
            params["name"] = json!(name);
        }
        let inserted = self.apply(Action::run("component.insert", params))?;
        let Some(id) = inserted["id"].as_str().map(str::to_owned) else {
            return Ok(());
        };
        let Some((_, high)) = before else {
            return Ok(());
        };
        let new = self.display.as_ref().and_then(|d| {
            let ours: Vec<DisplayBody> = d
                .bodies
                .iter()
                .filter(|b| b.part.split('/').next() == Some(&id))
                .cloned()
                .collect();
            extent(&ours)
        });
        let Some((low, top)) = new else {
            return Ok(());
        };
        // Past the right-hand end of the others, with a gap, so that it can be picked.
        let gap = 0.2 * (top[0] - low[0]).max(10.0);
        let pose = Pose {
            position: [high[0] - low[0] + gap, 0.0, 0.0],
            ..Pose::default()
        };
        self.apply(Action::run(
            "component.move",
            json!({"assembly": doc, "poses": {id.as_str(): pose}}),
        ))?;
        if let Some(session) = &mut self.session {
            session
                .fold(2, "Insert component")
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The component a part name of the view belongs to.
    pub(crate) fn component_of_copy(name: &str) -> Option<ComponentId> {
        copy_path(name).into_iter().next()
    }

    /// Takes in a kernel worker finishing, for an assembly that waited for it.
    pub(crate) fn follow_assembly(&mut self) -> bool {
        let checking = self.follow_checks();
        let waiting = self.assembly.as_ref().is_some_and(|s| s.stale);
        if !waiting {
            return checking;
        }
        if self.kernel_busy() {
            return true;
        }
        if let Some(doc) = self.assembly.as_ref().map(|s| s.doc.clone()) {
            self.show_assembly(doc);
        }
        checking
    }
}

/// The box around the visible bodies.
fn extent(bodies: &[DisplayBody]) -> Option<([f64; 3], [f64; 3])> {
    let mut points = bodies
        .iter()
        .filter(|b| !b.hidden)
        .flat_map(|b| b.mesh.positions.iter().copied());
    let first = points.next()?;
    Some(points.fold((first, first), |(low, high), p| {
        (
            [0, 1, 2].map(|i| low[i].min(p[i])),
            [0, 1, 2].map(|i| high[i].max(p[i])),
        )
    }))
}
