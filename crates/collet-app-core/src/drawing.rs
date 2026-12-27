//! What a drawing view asks of a session (ADR-0058). Projection happens here, outside the
//! command handlers.
//!
//! It goes in two steps, so that the second can run off the window's thread: [`DrawingJob`]
//! is read from the session without touching the kernel, and then builds its bodies with
//! whichever [`Modeler`] is to hand and projects them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use collet_commands::Snapshot;
use collet_core::{ComponentId, ConfigId, DocId, FeatureId, ViewId};
use collet_doc::{Assembly, Document, Part, Pose, Project};
use collet_drawing::{
    CentreLine, Drawn, Options, Stroke, Style, Thread, ViewLines, draw, flat_drawn, flat_geometry,
    turned_over,
};
use collet_kernel_api::geom::{cross, dot, scale, sub, unit};
use collet_kernel_api::{FaceId, FlatCurve, FlatPattern, Mesh, Surface};
use collet_kernel_api::{Placed, Projection, TessTol, Transform, View};
use collet_naming::Presence;
use collet_rebuild::{Body, PartState, Status};

use crate::drawer::{Drawer, DrawnView, Group};
use crate::library::standard_parts;
use crate::modeling::Modeler;
use crate::section::{Cut, CutFace, SectionCut};
use crate::session::Session;
use crate::session::assembly::AssemblyState;
use crate::session::assembly::pruned_part;
use crate::session::solve::transform_of;
use crate::threads::{threads, without_modelled_threads};
use crate::view_spec::ViewSpec;

/// What a view looks at.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewSubject {
    /// A part of the working copy, in one configuration (`None` is the active one).
    Part {
        /// The part.
        part: DocId,
        /// Its configuration.
        configuration: Option<ConfigId>,
    },
    /// An assembly of the working copy: every component that is not hidden or suppressed.
    Assembly(DocId),
}

/// One part to build, and every place it stands in.
#[derive(Debug, Clone)]
struct Unit {
    snapshot: Snapshot,
    part: DocId,
    copies: Vec<(Vec<ComponentId>, Option<Transform>)>,
}

/// Everything needed to build the bodies of a view, taken from the session.
#[derive(Clone)]
pub struct DrawingJob {
    units: Vec<Unit>,
    /// The feature types to build with: the built-ins and the project's scripts.
    kinds: Arc<collet_rebuild::FeatureSet>,
    /// The moves the exploded view makes of each component of the assembly, in the order its
    /// steps play.
    explode: BTreeMap<ComponentId, Vec<[f64; 3]>>,
}

/// One body where it stands.
#[derive(Debug, Clone)]
pub struct ModelBody {
    /// The chain of components it is in; empty in a part.
    pub component: Vec<ComponentId>,
    /// The body, with its names and topology.
    pub body: Arc<Body>,
    /// Where the component stands; `None` in a part.
    pub placement: Option<Transform>,
    /// What it is made of, by name.
    pub material: Option<String>,
    /// The moves an exploded view makes of it, one a step.
    pub(crate) explode: Vec<[f64; 3]>,
    /// Which body of the model before any cut it is of; its lining leans by this.
    pub(crate) lining: usize,
    state: Arc<PartState>,
}

/// How finely a face is meshed to see which side of it the material is on.
pub(crate) const SIDE_MESH: TessTol = TessTol {
    linear: 0.1,
    angular: 0.5,
};

impl ModelBody {
    /// Whether a feature of its part is built, waiting or gone: what anchors are found
    /// against.
    pub fn presence(&self, feature: &FeatureId) -> Presence {
        match self.state.feature(feature).map(|f| &f.status) {
            None => Presence::Missing,
            Some(Status::Suppressed | Status::RolledBack) => Presence::Suspended,
            Some(_) => Presence::Built,
        }
    }
}

/// The built bodies a view is drawn from. They stay alive in the kernel while this is held.
#[derive(Debug, Clone, Default)]
pub struct DrawingModel {
    /// The bodies, in the order [`ProjectedCurve::part`](collet_kernel_api::ProjectedCurve)
    /// counts them.
    pub bodies: Vec<ModelBody>,
    /// The threads on them, which are not modelled.
    pub threads: Vec<Thread>,
}

/// One view of a model.
#[derive(Debug, Clone)]
pub struct ProjectedView {
    /// What it looks at.
    pub model: Arc<DrawingModel>,
    /// The direction it looks in.
    pub view: View,
    /// Its hidden-line drawing: all the bodies at once, hiding one another.
    pub projection: Projection,
    /// The faces a section cut left, to be lined.
    pub cut_faces: Vec<CutFace>,
    /// Where lining stops short of a face's outline, as along the foot of a rib: lines to
    /// draw.
    pub seams: Vec<[[f64; 2]; 2]>,
    /// The explode lines of an exploded view: the way each component went.
    pub trails: Vec<[[f64; 2]; 2]>,
    /// The box round the view of the whole model, where the view is a section of it: the view
    /// is placed by this, so that it stays in line with its parent.
    pub uncut: Option<([f64; 2], [f64; 2])>,
    /// Of a flat pattern view, the pattern. `model` and `projection` then hold the sheet
    /// body as the blank has it, so that dimensions find its edges by their names.
    pub flat: Option<Arc<FlatPattern>>,
}

impl ProjectedView {
    /// What to put on the sheet.
    pub fn draw(&self, options: Options) -> Drawn {
        if let Some(flat) = &self.flat {
            return flat_drawn(flat, options.centre_marks);
        }
        let parts: Vec<ViewLines<'_>> = (0..self.model.bodies.len())
            .filter_map(|i| self.lines(i))
            .collect();
        let mut drawn = draw(&self.projection, &parts, &self.model.threads, options);
        drawn
            .strokes
            .extend(self.seams.iter().map(|[from, to]| Stroke {
                curve: FlatCurve::Line {
                    from: *from,
                    to: *to,
                },
                style: Style::Visible,
                source: None,
            }));
        if options.centre_lines {
            drawn.axes.extend(
                self.trails
                    .iter()
                    .map(|&[from, to]| CentreLine { from, to }),
            );
        }
        drawn
    }

    /// The lines of body `part`, with their names. `None` past the last body.
    pub fn lines(&self, part: usize) -> Option<ViewLines<'_>> {
        let body = self.model.bodies.get(part)?;
        Some(ViewLines {
            view: self.view,
            part,
            placement: body.placement,
            projection: &self.projection,
            topology: &body.body.topology,
            names: &body.body.names,
        })
    }
}

impl DrawingJob {
    /// The flat pattern view of the one part of this job, whose built bodies are `model`'s.
    pub(crate) fn flat(
        &self,
        model: &DrawingModel,
        modeler: &mut Modeler,
        flip: bool,
        k_factor: Option<f64>,
        view: View,
    ) -> Result<ProjectedView, String> {
        let [unit] = &self.units[..] else {
            return Err("a flat pattern view shows a part".to_owned());
        };
        if model.bodies.iter().any(|b| !b.component.is_empty()) {
            return Err("a flat pattern view shows a part".to_owned());
        }
        let project = unit.snapshot.effective_project();
        let part = project
            .part(&unit.part)
            .ok_or_else(|| format!("there is no part {}", unit.part))?;
        let bodies: Vec<Arc<Body>> = model.bodies.iter().map(|b| Arc::clone(&b.body)).collect();
        let (sheet, pattern) =
            crate::session::flat_pattern::unfold_part(modeler, &project, part, &bodies, k_factor)?;
        let pattern = if flip { turned_over(pattern) } else { pattern };
        let mut shown = model
            .bodies
            .iter()
            .find(|b| b.body.kernel == sheet)
            .cloned()
            .ok_or("the sheet body is gone")?;
        let (topology, projection) = flat_geometry(&shown.body.topology, &pattern);
        shown.body = Arc::new(Body {
            topology,
            ..(*shown.body).clone()
        });
        Ok(ProjectedView {
            model: Arc::new(DrawingModel {
                bodies: vec![shown],
                threads: Vec::new(),
            }),
            view,
            projection,
            cut_faces: Vec::new(),
            seams: Vec::new(),
            trails: Vec::new(),
            uncut: None,
            flat: Some(Arc::new(pattern)),
        })
    }

    /// Builds every part once and stands its bodies where its copies are.
    pub fn build(
        &self,
        modeler: &mut Modeler,
        cancel: Option<&AtomicBool>,
    ) -> Result<DrawingModel, String> {
        modeler.set_kinds(self.kinds.clone());
        let mut bodies = Vec::new();
        let mut symbols = Vec::new();
        for unit in &self.units {
            let state = modeler
                .rebuild_unless(&plain(&unit.snapshot), cancel)
                .ok_or_else(|| "the view was not wanted any more".to_owned())?
                .into_iter()
                .find(|s| s.part == unit.part)
                .ok_or_else(|| format!("there is no part {}", unit.part))?;
            // A view is not shown uncut where its cut could not be made.
            let failed = state.features.iter().find_map(|f| match &f.status {
                Status::Error(e)
                    if unit.snapshot.project.part(&unit.part).is_some_and(|p| {
                        p.features.iter().any(|x| {
                            x.id == f.id && x.feature_type.as_str().starts_with("drawing/")
                        })
                    }) =>
                {
                    Some(e.clone())
                }
                _ => None,
            });
            if let Some(why) = failed {
                return Err(format!("the model could not be cut: {why}"));
            }
            let state = Arc::new(state);
            let project = unit.snapshot.effective_project();
            let found = threads(&project, &unit.part, &state, &mut |body, face| {
                let kernel = state.bodies().get(body)?.kernel;
                let mesh = modeler.kernel_mut().tessellate(kernel, &SIDE_MESH).ok()?;
                let surface = state.bodies()[body].topology.face(face)?.surface;
                outward(&mesh, face, surface)
            });
            for (component, placement) in &unit.copies {
                let first = bodies.len();
                symbols.extend(found.iter().map(|t| Thread {
                    part: first + t.body,
                    face: t.face,
                    start: t.start,
                    end: t.end,
                    radius: t.radius,
                    symbol: t.other,
                    inside: t.inside,
                    stops: t.stops,
                }));
                bodies.extend(state.bodies().iter().enumerate().map(|(i, body)| {
                    ModelBody {
                        lining: first + i,
                        explode: component
                            .first()
                            .and_then(|c| self.explode.get(c))
                            .cloned()
                            .unwrap_or_default(),
                        component: component.clone(),
                        body: Arc::clone(body),
                        placement: *placement,
                        material: material(&project, &unit.part, body),
                        state: Arc::clone(&state),
                    }
                }));
            }
        }
        Ok(DrawingModel {
            bodies,
            threads: symbols,
        })
    }
}

/// Suppresses feature `id` of `part`, whatever a configuration says.
fn suppress(part: &mut Part, id: &FeatureId) {
    for feature in &mut part.features {
        if &feature.id == id {
            Arc::make_mut(feature).suppressed = true;
        }
    }
    for configuration in &mut part.configurations {
        if let Some(change) = configuration.features.get_mut(id.as_str()) {
            change.suppressed = Some(true);
        }
    }
}

fn material(project: &Project, part: &DocId, body: &Body) -> Option<String> {
    let key = collet_doc::body_key(&body.key.feature, body.key.slot);
    project
        .part(part)?
        .material_of(&key)
        .map(|m| m.name.clone())
}

/// True if a cylindrical face faces away from its axis (a shaft), by its mesh.
pub(crate) fn outward(mesh: &Mesh, face: FaceId, surface: Surface) -> Option<bool> {
    let Surface::Cylinder { origin, axis, .. } = surface else {
        return None;
    };
    let axis = unit(axis)?;
    let mut sum = 0.0;
    for (triangle, of) in mesh.triangles.iter().zip(&mesh.triangle_face) {
        if *of != face {
            continue;
        }
        let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
        let from = sub(a, origin);
        let radial = sub(from, scale(axis, dot(from, axis)));
        sum += dot(cross(sub(b, a), sub(c, a)), radial);
    }
    (sum != 0.0).then_some(sum > 0.0)
}

impl DrawingModel {
    /// The hidden-line view of all the bodies.
    pub fn project(
        self: &Arc<Self>,
        modeler: &mut Modeler,
        view: View,
    ) -> Result<ProjectedView, String> {
        let placed: Vec<Placed> = self
            .bodies
            .iter()
            .map(|b| Placed {
                body: b.body.kernel,
                placement: b.placement,
            })
            .collect();
        let projection = modeler
            .kernel_mut()
            .project(&placed, &view)
            .map_err(|e| e.to_string())?;
        Ok(ProjectedView {
            model: Arc::clone(self),
            view,
            projection,
            cut_faces: Vec::new(),
            seams: Vec::new(),
            trails: Vec::new(),
            uncut: None,
            flat: None,
        })
    }
}

/// The snapshot a view is built from: the configuration applied and no modelled threads.
fn plain(snapshot: &Snapshot) -> Snapshot {
    let mut plain = Snapshot::new(without_modelled_threads(
        snapshot.effective_project().into_owned(),
    ));
    plain.rollback = snapshot.rollback.clone();
    plain
}

impl DrawingJob {
    /// The same model with `cuts` of view `view` taken out of it, and the ids of the features
    /// that do it.
    /// Components in `whole` are left as they are, and the features `bare` names are
    /// suppressed in the copy they are listed for. The cuts are numbered from `first`.
    pub(crate) fn cut(
        &self,
        view: &ViewId,
        cuts: &[Cut],
        whole: &[Vec<ComponentId>],
        bare: &[(Vec<ComponentId>, FeatureId)],
        first: usize,
    ) -> Result<(DrawingJob, Vec<FeatureId>), String> {
        let mut made = Vec::new();
        let mut units = Vec::new();
        for unit in &self.units {
            // Each copy stands differently to the cut.
            for copy in &unit.copies {
                let mut snapshot = unit.snapshot.clone();
                let bar = snapshot.rollback.get(&unit.part).cloned();
                let mut features = Vec::new();
                for (number, cut) in cuts.iter().enumerate() {
                    let divided;
                    let cut = if whole.contains(&copy.0) {
                        match cut.for_whole() {
                            Some(c) => {
                                divided = c;
                                &divided
                            }
                            None => continue,
                        }
                    } else {
                        cut
                    };
                    let feature = cut.feature(view, first + number, copy.1)?;
                    made.push(feature.id.clone());
                    features.push(Arc::new(feature));
                }
                for document in &mut snapshot.project.documents {
                    if let Document::Part(part) = document
                        && part.id == unit.part
                    {
                        let part = Arc::make_mut(part);
                        let at = bar
                            .as_ref()
                            .and_then(|bar| part.features.iter().position(|f| &f.id == bar))
                            .unwrap_or(part.features.len());
                        part.features.splice(at..at, features.drain(..));
                        for (_, id) in bare.iter().filter(|(c, _)| *c == copy.0) {
                            suppress(part, id);
                        }
                    }
                }
                units.push(Unit {
                    snapshot,
                    part: unit.part.clone(),
                    copies: vec![copy.clone()],
                });
            }
        }
        let kinds = Arc::new((*self.kinds).clone().with(Arc::new(SectionCut)));
        let explode = self.explode.clone();
        Ok((
            DrawingJob {
                units,
                kinds,
                explode,
            },
            made,
        ))
    }

    /// The components that are standard fasteners, which drafting does not section.
    pub(crate) fn fasteners(&self) -> Vec<Vec<ComponentId>> {
        let types: Vec<String> = standard_parts()
            .iter()
            .filter(|p| p.id != "ball-bearing")
            .map(|p| p.script_type().to_string())
            .collect();
        self.units
            .iter()
            .filter(|unit| {
                unit.snapshot.project.part(&unit.part).is_some_and(|part| {
                    part.features
                        .iter()
                        .any(|f| types.iter().any(|t| t == f.feature_type.as_str()))
                })
            })
            .flat_map(|unit| unit.copies.iter().map(|c| c.0.clone()))
            // A drawing of the fastener itself sections it like any part.
            .filter(|component| !component.is_empty())
            .collect()
    }

    /// The ids of the rib features of the parts.
    pub(crate) fn ribs(&self) -> Vec<FeatureId> {
        self.units
            .iter()
            .filter_map(|unit| unit.snapshot.project.part(&unit.part))
            .flat_map(|part| part.features.iter())
            .filter(|f| f.feature_type.as_str() == "builtin/rib")
            .map(|f| f.id.clone())
            .collect()
    }

    /// One part, built as `snapshot` has it.
    pub(crate) fn part(
        snapshot: Snapshot,
        part: DocId,
        kinds: Arc<collet_rebuild::FeatureSet>,
    ) -> DrawingJob {
        DrawingJob {
            kinds,
            explode: BTreeMap::new(),
            units: vec![Unit {
                snapshot,
                part,
                copies: vec![(Vec::new(), None)],
            }],
        }
    }

    /// Every component of an assembly that is not hidden; `solved` poses win over stored ones.
    pub(crate) fn assembly(
        state: &AssemblyState,
        solved: &BTreeMap<Vec<ComponentId>, Pose>,
        kinds: Arc<collet_rebuild::FeatureSet>,
    ) -> DrawingJob {
        let mut units: Vec<Unit> = Vec::new();
        let mut known = HashMap::new();
        for instance in state.instances.iter().filter(|i| !i.hidden) {
            let key = (
                instance.file().to_owned(),
                instance.part.clone(),
                instance.configuration.clone(),
            );
            let at = *known.entry(key).or_insert_with(|| {
                let mut snapshot = Snapshot::new(pruned_part(&instance.project, &instance.part));
                if let Some(configuration) = &instance.configuration {
                    snapshot
                        .active
                        .insert(instance.part.clone(), configuration.clone());
                }
                units.push(Unit {
                    snapshot,
                    part: instance.part.clone(),
                    copies: Vec::new(),
                });
                units.len() - 1
            });
            let pose = solved.get(&instance.path).unwrap_or(&instance.pose);
            units[at]
                .copies
                .push((instance.path.clone(), Some(transform_of(pose))));
        }
        DrawingJob {
            units,
            kinds,
            explode: BTreeMap::new(),
        }
    }

    /// The same, with the exploded view of `assembly` for the views that ask for it.
    pub(crate) fn exploding(mut self, assembly: &Assembly) -> DrawingJob {
        for step in &assembly.explode {
            for component in &step.components {
                self.explode
                    .entry(component.clone())
                    .or_default()
                    .push(step.offset);
            }
        }
        self
    }
}

impl DrawingModel {
    /// The model with every component moved as the exploded view moves it.
    pub(crate) fn exploded(&self) -> DrawingModel {
        let mut out = self.clone();
        for body in &mut out.bodies {
            let by = body
                .explode
                .iter()
                .fold([0.0; 3], |sum, s| [0, 1, 2].map(|k| sum[k] + s[k]));
            let by = Transform::translation(by);
            body.placement = Some(crate::section::placed(&by, body.placement));
        }
        out
    }
}

impl Session {
    /// Reads what a view of `subject` needs from the working copy, without the kernel except
    /// for an assembly's mates.
    pub fn drawing_job(&mut self, subject: &ViewSubject) -> Result<DrawingJob, String> {
        let kinds = self.feature_set();
        match subject {
            ViewSubject::Part {
                part,
                configuration,
            } => {
                let mut snapshot = self.working_snapshot();
                if let Some(configuration) = configuration {
                    snapshot.active.insert(part.clone(), configuration.clone());
                }
                Ok(DrawingJob::part(snapshot, part.clone(), kinds))
            }
            ViewSubject::Assembly(assembly) => {
                let state = self.assembly_state(assembly).map_err(|e| e.to_string())?;
                // A part may have changed since its component's pose was stored.
                let solved = self
                    .assembly_mechanism(assembly)
                    .map(|m| m.motion().copies)
                    .unwrap_or_default();
                let job = DrawingJob::assembly(&state, &solved, kinds);
                let found = self.bus().working().project.assembly(assembly);
                Ok(found.map_or(job.clone(), |a| job.clone().exploding(a)))
            }
        }
    }

    /// Starts making `views` of `subject` off the calling thread, superseding the views asked
    /// for before, and returns the number of the job. `None` if there is no worker: a session
    /// with a kernel made elsewhere uses [`Session::project`].
    pub fn submit_drawing(
        &mut self,
        subject: &ViewSubject,
        views: Vec<View>,
    ) -> Result<Option<u64>, String> {
        let busy = matches!(subject, ViewSubject::Assembly(_));
        self.ready_drawer(busy)?;
        let group = Group {
            model: Ok(self.drawing_job(subject)?),
            views: views.into_iter().map(ViewSpec::Fixed).enumerate().collect(),
        };
        Ok(self.drawer.as_mut().map(|d| d.submit(vec![group])))
    }

    /// Starts the worker if there is none. With `solving` (an assembly's mates are about to be
    /// solved here) it refuses while the kernel is busy, which this thread must not wait for.
    pub(crate) fn ready_drawer(&mut self, solving: bool) -> Result<(), String> {
        if solving && self.kernel_busy() {
            if let Some(drawer) = &mut self.drawer {
                drawer.cancel();
            }
            return Err("the kernel is busy; ask again".to_owned());
        }
        if self.drawer.as_ref().is_some_and(Drawer::ended) {
            self.drawer = None;
        }
        if self.drawer.is_none() {
            self.drawer = self.kernel_choice().and_then(Drawer::start);
        }
        Ok(())
    }

    /// The views of the newest job that have been finished since the last call.
    pub fn poll_drawing(&mut self) -> Vec<DrawnView> {
        self.drawer.as_mut().map(Drawer::poll).unwrap_or_default()
    }

    /// Waits for the next view of the newest job. `None` without a worker.
    pub fn wait_drawing(&mut self) -> Option<DrawnView> {
        self.drawer.as_mut()?.wait()
    }

    /// One view of `subject`, built and projected here. A window must not wait for this: it
    /// hands the job to a worker instead.
    pub fn project(&mut self, subject: &ViewSubject, view: View) -> Result<ProjectedView, String> {
        let job = self.drawing_job(subject)?;
        let modeler = self.modeler();
        let model = Arc::new(job.build(modeler, None)?);
        model.project(modeler, view)
    }
}
