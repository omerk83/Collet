//! Geometry for a session: the feature types, a kernel, and rebuild reports.

use crate::sheet_checks;
use std::sync::Arc;

mod appearance;
pub(crate) use appearance::{body_colour, face_colour, properties as part_properties};

use crate::measure::{Reading, Shape};
use collet_commands::{FeatureCatalog, Registry, Snapshot};
use collet_core::{DocId, FeatureId};
use collet_doc::{AnyName, BodyPick, Document, FeatureType, Object, Selection};
use collet_kernel_api::mock::MockKernel;
use collet_kernel_api::{
    BodyId, Curve, EdgeId, ExportDefinition, FaceId, Item, KernelAdapter, Mesh, Op, P3, Surface,
    TessTol, VertexId,
};
use collet_rebuild::{Engine, FeatureSet, Options, Outcome, Param, PartState, Status};
use serde_json::{Map, Value, json};

/// The kernels a session can build with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelChoice {
    /// OpenCASCADE, the kernel the application ships with. Present only in a build that was
    /// given an OCCT installation (see docs/building.md).
    Occt,
    /// solidcore, the experimental second kernel (ADR-0002). Present only in a build with the
    /// `solidcore` feature.
    Solidcore,
    /// The test kernel: straight prisms only. For tests of everything above the kernel.
    Mock,
}

impl Default for KernelChoice {
    /// OpenCASCADE if this build has it, otherwise the test kernel.
    fn default() -> Self {
        if collet_kernel_occt::AVAILABLE {
            KernelChoice::Occt
        } else {
            KernelChoice::Mock
        }
    }
}

impl KernelChoice {
    /// Every choice, whether this build has it or not.
    pub const ALL: [KernelChoice; 3] = [
        KernelChoice::Occt,
        KernelChoice::Solidcore,
        KernelChoice::Mock,
    ];

    /// The choice named `name` (`occt`, `solidcore`, `mock`).
    pub fn named(name: &str) -> Option<KernelChoice> {
        KernelChoice::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The name of the choice, as settings and the command line spell it.
    pub fn name(self) -> &'static str {
        match self {
            KernelChoice::Occt => "occt",
            KernelChoice::Solidcore => "solidcore",
            KernelChoice::Mock => "mock",
        }
    }

    /// True if this build contains the kernel.
    pub fn available(self) -> bool {
        match self {
            KernelChoice::Occt => collet_kernel_occt::AVAILABLE,
            KernelChoice::Solidcore => collet_kernel_solidcore::AVAILABLE,
            KernelChoice::Mock => true,
        }
    }

    /// The built-in feature types among `feature_types` that this kernel cannot build, each
    /// with the operation it lacks. Empty if the kernel is not in this build (the run then
    /// reports that itself) or if it can build them all.
    pub fn missing_operations(self, feature_types: &[&str]) -> Vec<(String, Op)> {
        let Some(kernel) = self.open() else {
            return Vec::new();
        };
        let caps = kernel.capabilities();
        feature_types
            .iter()
            .filter_map(|feature| Some(((*feature).to_owned(), operation_of(feature)?)))
            .filter(|(_, op)| !caps.supports(*op))
            .collect()
    }

    /// A new kernel of this choice; `None` if this build does not have it.
    pub fn open(self) -> Option<Box<dyn KernelAdapter>> {
        match self {
            KernelChoice::Occt => collet_kernel_occt::open(),
            KernelChoice::Solidcore => collet_kernel_solidcore::open(),
            KernelChoice::Mock => Some(Box::new(MockKernel::new())),
        }
    }

    /// The same kernel behind a wrapper that numbers faces, edges and vertices in another
    /// order for every `seed`. Names must not notice (invariant N1); the naming corpus runs
    /// on it.
    pub fn open_renumbered(self, seed: u64) -> Option<Box<dyn KernelAdapter>> {
        Some(Box::new(collet_kernel_api::shuffle::Shuffled::new(
            self.open()?,
            seed,
        )))
    }
}

/// The kernel operation a built-in feature type runs, for the feature types that run one of
/// the operations a kernel can lack. Sketches and other types that run none give `None`.
pub fn operation_of(feature_type: &str) -> Option<Op> {
    match feature_type {
        "builtin/extrude"
        | "builtin/rib"
        | "builtin/base_flange"
        | "builtin/edge_flange"
        | "builtin/hem"
        | "builtin/miter_flange"
        | "builtin/corner_relief"
        | "builtin/closed_corner" => Some(Op::Extrude),
        "builtin/end_cap" | "builtin/gusset" => Some(Op::Extrude),
        "builtin/sketched_bend" | "builtin/jog" => Some(Op::Transform),
        "builtin/revolve" => Some(Op::Revolve),
        "builtin/fillet" | "builtin/face_fillet" => Some(Op::Fillet),
        "builtin/chamfer" => Some(Op::Chamfer),
        "builtin/shell" => Some(Op::Shell),
        "builtin/draft" => Some(Op::Draft),
        "builtin/move_face" | "builtin/trim_member" => Some(Op::MoveFaces),
        "builtin/delete_face" => Some(Op::DeleteFaces),
        "builtin/sweep" | "builtin/coil" | "builtin/thread" => Some(Op::Sweep),
        "builtin/loft" => Some(Op::Loft),
        "builtin/split" => Some(Op::Split),
        "builtin/combine" | "builtin/structural_member" => Some(Op::Boolean),
        "builtin/move_body" | "builtin/insert_part" => Some(Op::Transform),
        "builtin/full_round" => Some(Op::FullRound),
        "builtin/hole" => Some(Op::Revolve),
        "builtin/convert_to_sheet" => Some(Op::Unfold),
        "builtin/import" => Some(Op::Import),
        _ => None,
    }
}

/// The feature types of this build.
pub fn feature_set() -> Arc<FeatureSet> {
    Arc::new(crate::library::with_library(collet_features::builtin()))
}

struct Catalog(crate::scripts::SharedKinds);

impl FeatureCatalog for Catalog {
    fn check(&self, feature_type: &FeatureType, definition: Object) -> Result<Object, String> {
        self.0.get().check(feature_type, definition)
    }
}

/// The built-in commands, checking feature definitions against the built-in feature types.
pub fn registry() -> Registry {
    registry_with(crate::scripts::SharedKinds::new(feature_set()))
}

/// The built-in commands, checking feature definitions against `kinds` as it stands at the
/// time (a session keeps it up to date with the project's scripts).
pub fn registry_with(kinds: crate::scripts::SharedKinds) -> Registry {
    Registry::builtin().with_catalog(Arc::new(Catalog(kinds)))
}

/// What the Solid Bodies folder shows for a body: the name a person gave it, or the name of
/// the feature that made it (with the slot after the first body).
pub fn body_name(part: &collet_doc::Part, key: &collet_rebuild::BodyKey) -> String {
    let look = part
        .bodies
        .get(&collet_doc::body_key(&key.feature, key.slot));
    let made_by = part
        .feature(&key.feature)
        .map_or(String::new(), |f| f.name.clone());
    match look.and_then(|l| l.name.clone()) {
        Some(name) => name,
        None if key.slot == 0 => made_by,
        None => format!("{made_by}[{}]", key.slot + 1),
    }
}

/// True if the sketch `id` of `part` is hidden in the 3D view: as a person chose, else
/// hidden once a feature uses it and shown until then, as SolidWorks does (ADR-0024).
pub fn sketch_hidden(part: &collet_doc::Part, id: &collet_core::FeatureId) -> bool {
    if let Some(look) = part.sketches.get(id.as_str()) {
        return look.hidden;
    }
    let quoted = format!("\"{id}\"");
    part.features
        .iter()
        .filter(|f| f.id != *id)
        .any(|f| serde_json::to_string(&f.definition).is_ok_and(|text| text.contains(&quoted)))
}

/// One picked face, edge or vertex, by the body it is on and its place in that body.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    /// The body's part.
    pub part: String,
    /// The feature that added the body.
    pub feature: String,
    /// Which of that feature's bodies.
    pub slot: u32,
    /// What on the body.
    pub item: Item,
}

/// A face, edge or vertex of a displayed body.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entity {
    /// Its name as text. Empty if it has no name.
    pub name: String,
    /// The selection that refers to it, as a feature definition stores it. Null if it has
    /// no name.
    pub reference: Value,
    /// Its geometry, for measuring.
    pub shape: crate::measure::Shape,
}

impl Entity {
    /// True if `wanted` refers to this entity: the same selection, or one stored before the
    /// part had several bodies (no `body` key), which means the entity on any body (ADR-0022).
    pub fn is_referred_to_by(&self, wanted: &Value) -> bool {
        if self.reference == *wanted {
            return true;
        }
        let (Some(mine), Some(theirs)) = (self.reference.as_object(), wanted.as_object()) else {
            return false;
        };
        if theirs.contains_key("body") || !mine.contains_key("body") {
            return false;
        }
        let mut bare = mine.clone();
        bare.remove("body");
        bare == *theirs
    }
}

/// One body as a view shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayBody {
    /// The id of the part it belongs to.
    pub part: String,
    /// The id of the feature that added the body, and which of its bodies this is.
    pub feature: String,
    /// See `feature`.
    pub slot: u32,
    /// The colour it is drawn in (sRGB, 0 to 1); `None` for the view's own colour.
    pub colour: Option<[f32; 3]>,
    /// A face's own colour, by face number, where an appearance gives it one. Empty when no
    /// face of the body has one.
    pub face_colours: Vec<Option<[f32; 3]>>,
    /// True if the body is hidden: not drawn and not picked.
    pub hidden: bool,
    /// Triangles tagged with their face number, edge polylines tagged with their edge number.
    pub mesh: Mesh,
    /// Each face, by face number.
    pub faces: Vec<Entity>,
    /// Each edge, by edge number.
    pub edges: Vec<Entity>,
    /// Each vertex and its position, by vertex number.
    pub vertices: Vec<(Entity, [f64; 3])>,
}

/// `#rrggbb` as sRGB values from 0 to 1.
pub fn parse_colour(text: &str) -> Option<[f32; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let channel = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;
    Some([channel(16), channel(8), channel(0)])
}

/// A feature type as an interface offers it.
#[derive(Debug, Clone, PartialEq)]
pub struct KindInfo {
    /// The name in files, such as `builtin/extrude`.
    pub type_name: String,
    /// The name for people.
    pub label: String,
    /// Its inputs; empty if it has no property panel.
    pub params: Vec<Param>,
}

/// Builds the parts of a project and reports on them.
pub struct Modeler {
    engine: Engine,
    /// The last slicing estimate of each part, and the kernel bodies it was made from.
    estimates: std::collections::HashMap<DocId, Estimate>,
    /// Parts of assemblies as they were built, by what they were built from. The engine
    /// forgets a part after some other rebuilds; an assembly has many.
    kept: std::collections::HashMap<String, Kept>,
}

/// A snapshot and the states it built. The states keep their kernel bodies alive.
pub(crate) type Kept = Arc<(Snapshot, Vec<PartState>)>;

/// How many built parts are kept before starting over.
const KEPT: usize = 256;

/// What `print.slice_estimate` said about a set of bodies.
#[derive(Debug, Clone)]
struct Estimate {
    bodies: Vec<collet_kernel_api::BodyId>,
    time_s: Option<f64>,
    filament_g: Option<f64>,
}

/// The bodies of `state` that the part shows.
fn visible_bodies(part: &collet_doc::Part, state: &PartState) -> Vec<collet_kernel_api::BodyId> {
    state
        .bodies()
        .iter()
        .filter(|b| {
            let key = collet_doc::body_key(&b.key.feature, b.key.slot);
            !part.bodies.get(&key).is_some_and(|look| look.hidden)
        })
        .map(|b| b.kernel)
        .collect()
}

/// The smallest number of a sheet metal requirement over the part's sheets, and whether it
/// passes. It fails when the part has no sheet, or one that cannot be laid flat.
fn sheet_result(
    r: &collet_doc::Requirement,
    sheets: Option<&Result<Vec<collet_kernel_api::FlatPattern>, String>>,
) -> (Option<f64>, bool) {
    let Some(Ok(patterns)) = sheets else {
        return (None, false);
    };
    let least = patterns
        .iter()
        .filter_map(|p| match sheet_checks::measure(&r.kind, p)? {
            sheet_checks::Measured::Value(v) => Some(v),
            sheet_checks::Measured::Nothing => None,
        })
        .min_by(f64::total_cmp);
    // A blank that tears has its corner on the bend itself, whatever the limit.
    let met = least.is_none_or(|v| v >= r.limit - 1e-6 && (r.kind != "relief_above" || v > 1e-6));
    (least, met && !patterns.is_empty())
}

fn requirement_row(r: &collet_doc::Requirement, measured: Option<f64>, passed: bool) -> Value {
    json!({
        "id": r.id.to_string(),
        "name": r.name,
        "kind": r.kind,
        "limit": r.limit,
        "measured": measured,
        "passed": passed,
    })
}

impl Modeler {
    /// A modeler on the chosen kernel; `None` if this build does not have that kernel.
    pub fn new(kernel: KernelChoice) -> Option<Self> {
        Some(Self {
            engine: Engine::new(kernel.open()?, feature_set()),
            estimates: Default::default(),
            kept: Default::default(),
        })
    }

    /// A modeler on a kernel made elsewhere (a wrapped kernel in tests, a plugin's later).
    pub fn on(kernel: Box<dyn KernelAdapter>) -> Self {
        Self {
            engine: Engine::new(kernel, feature_set()),
            estimates: Default::default(),
            kept: Default::default(),
        }
    }

    /// Keeps what slicing `bodies` of `part` gave, for the print-time and filament
    /// requirements. A change of the geometry gives new bodies, so the numbers lapse.
    pub(crate) fn record_estimate(
        &mut self,
        part: DocId,
        bodies: Vec<collet_kernel_api::BodyId>,
        time_s: Option<f64>,
        filament_g: Option<f64>,
    ) {
        self.estimates.insert(
            part,
            Estimate {
                bodies,
                time_s,
                filament_g,
            },
        );
    }

    /// The engine, for measuring and meshing bodies of a state it returned.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The kernel, for questions that need temporary bodies (the agent's STEP comparison).
    /// The caller releases what it makes and never the bodies of a rebuilt state.
    pub fn kernel_mut(&mut self) -> &mut dyn KernelAdapter {
        self.engine.kernel_mut()
    }

    pub(crate) fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    /// [`Modeler::rebuild`] of a snapshot that is asked for again and again, such as one
    /// part of an assembly: the answer is kept.
    pub(crate) fn build_kept(&mut self, snapshot: Snapshot) -> Kept {
        let key = snapshot
            .digest()
            .ok()
            .map(|content| format!("{content} {:?}", snapshot.active));
        if let Some(found) = key.as_ref().and_then(|k| self.kept.get(k)) {
            return Arc::clone(found);
        }
        let states = self.rebuild(&snapshot);
        let built = Arc::new((snapshot, states));
        if let Some(key) = key {
            if self.kept.len() >= KEPT {
                self.kept.clear();
            }
            self.kept.insert(key, Arc::clone(&built));
        }
        built
    }

    /// Builds every part of the snapshot, each up to its rollback bar.
    pub fn rebuild(&mut self, snapshot: &Snapshot) -> Vec<PartState> {
        // Without a cancel flag a rebuild cannot be cancelled.
        self.rebuild_unless(snapshot, None).unwrap_or_default()
    }

    /// Like [`Modeler::rebuild`], but stops once `cancel` is set and then gives `None`.
    /// What was built stays in the cache for the next rebuild.
    pub fn rebuild_unless(
        &mut self,
        snapshot: &Snapshot,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Option<Vec<PartState>> {
        let mut states = Vec::new();
        let project = snapshot.effective_project();
        for part in project.parts() {
            let options = Options {
                rollback: snapshot.rollback.get(&part.id),
                rollbacks: Some(&snapshot.rollback),
                cancel,
            };
            match self.engine.rebuild(&project, part, &options) {
                Ok(state) => states.push(state),
                Err(_) if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) => {
                    return None;
                }
                Err(_) => {}
            }
        }
        Some(states)
    }

    /// The least distance between two things on the bodies of `states`, measured on their
    /// exact shapes (boundaries count). `None` if the kernel cannot.
    pub fn distance(&self, states: &[PartState], a: &Picked, b: &Picked) -> Option<Reading> {
        let found = |picked: &Picked| {
            let state = states.iter().find(|s| s.part.to_string() == picked.part)?;
            let body = state.bodies().iter().find(|body| {
                body.key.slot == picked.slot && body.key.feature.to_string() == picked.feature
            })?;
            Some((body.kernel, picked.item))
        };
        let found = self.engine.kernel().distance(found(a)?, found(b)?).ok()?;
        let [x, y, z] = std::array::from_fn(|i| found.b[i] - found.a[i]);
        Some(Reading::Distance {
            value: found.value,
            parts: Some([x, y, z]),
        })
    }

    /// Every body of `states` as a view shows it: a display mesh (fine enough to look
    /// smooth, not for export) and the name of every face, edge and vertex, so that what is
    /// picked on screen is a name at once. A body the kernel cannot mesh is left out.
    pub fn display(&self, states: &[PartState]) -> Vec<DisplayBody> {
        self.display_before(states, None)
    }

    /// Like [`Modeler::display`], but the part of `before` is shown as it is in front of
    /// that feature: what the feature works on, and so what its selections can pick.
    pub fn display_before(
        &self,
        states: &[PartState],
        before: Option<(&DocId, &FeatureId)>,
    ) -> Vec<DisplayBody> {
        let tolerance = TessTol::default();
        // `pick` is the body to write into the reference: set when the part has more than one
        // body, so a pick on one body is never read as a pick on the other (ADR-0022).
        let entity = |name: Option<AnyName>, pick: &Option<BodyPick>, shape: Shape| match name {
            Some(name) => Entity {
                shape,
                name: match &name {
                    AnyName::Face(face) => face.to_string(),
                    AnyName::Edge(edge) => edge.to_string(),
                    AnyName::Vertex(vertex) => vertex.to_string(),
                },
                reference: match pick {
                    Some(pick) => Selection::on_body(name, pick.clone()),
                    None => Selection::of(name),
                }
                .to_json(),
            },
            None => Entity::default(),
        };
        let count = |n: usize| 0..n as u32;
        states
            .iter()
            .flat_map(|state| {
                let bodies = match before {
                    Some((part, feature)) if *part == state.part => state
                        .features
                        .iter()
                        .take_while(|f| f.id != *feature)
                        .last()
                        .map_or(&[][..], |f| &f.bodies[..]),
                    _ => state.bodies(),
                };
                let several = bodies.len() > 1;
                bodies.iter().map(move |body| (state, body, several))
            })
            .filter_map(|(state, body, several)| {
                let pick = several.then(|| BodyPick {
                    feature: body.key.feature.clone(),
                    slot: body.key.slot,
                });
                let mesh = self
                    .engine
                    .kernel()
                    .tessellate(body.kernel, &tolerance)
                    .ok()?;
                let names = &body.names;
                Some(DisplayBody {
                    part: state.part.to_string(),
                    feature: body.key.feature.to_string(),
                    slot: body.key.slot,
                    colour: None,
                    face_colours: Vec::new(),
                    hidden: false,
                    mesh,
                    faces: count(body.topology.faces.len())
                        .map(|i| {
                            let face = &body.topology.faces[i as usize];
                            let shape = Shape::Face {
                                surface: face.surface,
                                area: face.area,
                                point: face.point,
                            };
                            entity(
                                names.face_name(FaceId(i)).cloned().map(AnyName::Face),
                                &pick,
                                shape,
                            )
                        })
                        .collect(),
                    edges: count(body.topology.edges.len())
                        .map(|i| {
                            let edge = &body.topology.edges[i as usize];
                            let shape = Shape::Edge {
                                curve: edge.curve,
                                length: edge.length,
                                point: edge.midpoint,
                                round: match edge.curve {
                                    Curve::Other => edge.faces.iter().find_map(|f| {
                                        match body.topology.faces.get(f.0 as usize)?.surface {
                                            Surface::Cylinder { radius, .. } => Some(radius),
                                            _ => None,
                                        }
                                    }),
                                    _ => None,
                                },
                            };
                            entity(
                                names.edge_name(EdgeId(i)).cloned().map(AnyName::Edge),
                                &pick,
                                shape,
                            )
                        })
                        .collect(),
                    vertices: body
                        .topology
                        .vertices
                        .iter()
                        .zip(0..)
                        .map(|(vertex, i)| {
                            let named =
                                names.vertex_name(VertexId(i)).cloned().map(AnyName::Vertex);
                            (
                                entity(named, &pick, Shape::Point(vertex.point)),
                                vertex.point,
                            )
                        })
                        .collect(),
                })
            })
            .collect()
    }

    /// The visible bodies of `part` as a STEP file, built as `snapshot` stands (up to the
    /// part's rollback bar). Bodies the part hides are left out, as in every view.
    pub fn export_step(&mut self, snapshot: &Snapshot, part: &DocId) -> Result<Vec<u8>, String> {
        let (_state, ids) = self.step_bodies(snapshot, part)?;
        if ids.is_empty() {
            let project = snapshot.effective_project();
            let name = project.part(part).map_or("?", |p| p.name.as_str());
            return Err(format!("part `{name}` has no visible bodies to export"));
        }
        self.engine
            .kernel()
            .export(collet_kernel_api::ExchangeFormat::Step, &ids)
            .map_err(|e| format!("the STEP file could not be written: {e}"))
    }

    /// The part of `snapshot` built for STEP export: its state, which keeps the bodies alive,
    /// and the kernel handles of the visible ones.
    pub(crate) fn step_bodies(
        &mut self,
        snapshot: &Snapshot,
        part: &DocId,
    ) -> Result<(PartState, Vec<BodyId>), String> {
        let project = snapshot.effective_project();
        let part = project
            .part(part)
            .ok_or_else(|| format!("part `{part}` does not exist"))?;
        let options = Options {
            rollback: snapshot.rollback.get(&part.id),
            rollbacks: Some(&snapshot.rollback),
            cancel: None,
        };
        let state = self
            .engine
            .rebuild(&project, part, &options)
            .map_err(|_| "the rebuild was cancelled".to_owned())?;
        if let Some(failed) = state
            .features
            .iter()
            .find(|f| matches!(f.status, Status::Error(_)))
        {
            return Err(format!(
                "feature `{}` of part `{}` has an error; STEP export needs a part that builds",
                failed.id, part.name
            ));
        }
        let ids = state
            .bodies()
            .iter()
            .filter(|b| {
                !part
                    .bodies
                    .get(&collet_doc::body_key(&b.key.feature, b.key.slot))
                    .is_some_and(|look| look.hidden)
            })
            .map(|b| b.kernel)
            .collect();
        Ok((state, ids))
    }

    /// The smallest and largest corner of the box around the visible bodies of `part`, from
    /// their exact surfaces; `None` if it has none or does not build.
    pub(crate) fn part_bounds(&mut self, snapshot: &Snapshot, part: &DocId) -> Option<(P3, P3)> {
        let (_state, ids) = self.step_bodies(snapshot, part).ok()?;
        let mut all: Option<(P3, P3)> = None;
        for id in ids {
            let (low, high) = self.engine.kernel().bounds(id).ok()?;
            all = Some(all.map_or((low, high), |(a, b)| {
                (
                    [0, 1, 2].map(|k| a[k].min(low[k])),
                    [0, 1, 2].map(|k| b[k].max(high[k])),
                )
            }));
        }
        all
    }

    /// Writes an assembly of bodies from [`Modeler::step_bodies`] as a STEP file.
    pub(crate) fn write_assembly_step(
        &mut self,
        definitions: &[ExportDefinition],
    ) -> Result<Vec<u8>, String> {
        self.engine
            .kernel()
            .export_assembly(definitions)
            .map_err(|e| format!("the STEP file could not be written: {e}"))
    }

    /// The geometric fingerprint of each solid of STEP file `text`, in the kernel's order.
    /// See [`Engine::step_fingerprints`].
    pub fn step_fingerprints(&mut self, text: &str) -> Result<Vec<String>, String> {
        self.engine.step_fingerprints(text)
    }

    /// Gives `bodies` the colours and visibility the part files say they have.
    pub fn apply_looks(bodies: &mut [DisplayBody], project: &collet_doc::Project) {
        for body in bodies {
            let Some(part) = body.part.parse().ok().and_then(|id| project.part(&id)) else {
                continue;
            };
            let Ok(feature) = body.feature.parse() else {
                continue;
            };
            appearance::apply(body, part, &collet_doc::body_key(&feature, body.slot));
        }
    }

    /// Builds with these feature types from now on (the built-ins and a project's scripts).
    pub fn set_kinds(&mut self, kinds: Arc<FeatureSet>) {
        // Other feature types may build the same document differently.
        if !std::ptr::eq(self.engine.kinds(), Arc::as_ptr(&kinds)) {
            self.kept.clear();
        }
        self.engine.set_kinds(kinds);
    }

    /// The feature types this modeler builds with, sorted by name.
    pub fn kinds(&self) -> Vec<KindInfo> {
        self.engine
            .kinds()
            .kinds()
            .map(|kind| KindInfo {
                type_name: kind.type_name().to_owned(),
                label: kind.label().to_owned(),
                params: kind.params(),
            })
            .collect()
    }

    /// Mass properties of all the bodies of `state` together. A `density` in g/cm3 counts
    /// for every body; when `None`, each body has its material's, else the part's, else
    /// PLA's 1.24. Gives volume (mm3), area (mm2), mass (g), centre of mass (mm), and the
    /// tensor of inertia (g mm2) at the centre of mass and at the origin, as
    /// `[xx, yy, zz, xy, xz, yz]`. `density` in the result is the mean (mass over volume) and
    /// `materials` names what the bodies are made of. `None` if the kernel cannot measure inertia or there is no
    /// body.
    pub fn mass_properties(
        &self,
        part: &collet_doc::Part,
        state: &PartState,
        density: Option<f64>,
    ) -> Option<Value> {
        let kernel = self.engine.kernel();
        let (mut volume, mut area, mut mass_total) = (0.0, 0.0, 0.0);
        let mut materials = std::collections::BTreeSet::new();
        let mut first = [0.0; 3];
        // Everything about the origin first: the first moments and the tensor of each body,
        // weighted with its own density (g/mm3).
        let mut origin = [0.0; 6];
        for body in state.bodies() {
            let key = collet_doc::body_key(&body.key.feature, body.key.slot);
            let rho = density.unwrap_or_else(|| part.density_of(&key)) * 1e-3;
            if density.is_none()
                && let Some(material) = part.material_of(&key)
            {
                materials.insert(material.name.clone());
            }
            let mass = kernel.mass_properties(body.kernel).ok()?;
            let at_centre = kernel.inertia(body.kernel).ok()?;
            volume += mass.volume;
            area += mass.area;
            mass_total += mass.volume * rho;
            let c = mass.centroid;
            for k in 0..3 {
                first[k] += rho * mass.volume * c[k];
            }
            let d2 = c[0] * c[0] + c[1] * c[1] + c[2] * c[2];
            let v = mass.volume;
            origin[0] += rho * (at_centre[0] + v * (d2 - c[0] * c[0]));
            origin[1] += rho * (at_centre[1] + v * (d2 - c[1] * c[1]));
            origin[2] += rho * (at_centre[2] + v * (d2 - c[2] * c[2]));
            origin[3] += rho * (at_centre[3] - v * c[0] * c[1]);
            origin[4] += rho * (at_centre[4] - v * c[0] * c[2]);
            origin[5] += rho * (at_centre[5] - v * c[1] * c[2]);
        }
        if volume <= 0.0 {
            return None;
        }
        let m = mass_total;
        let centre = [first[0] / m, first[1] / m, first[2] / m];
        let d2 = centre.iter().map(|c| c * c).sum::<f64>();
        let at_centre = [
            origin[0] - m * (d2 - centre[0] * centre[0]),
            origin[1] - m * (d2 - centre[1] * centre[1]),
            origin[2] - m * (d2 - centre[2] * centre[2]),
            origin[3] + m * centre[0] * centre[1],
            origin[4] + m * centre[0] * centre[2],
            origin[5] + m * centre[1] * centre[2],
        ];
        Some(json!({
            "volume": volume,
            "area": area,
            "density": density.unwrap_or(m / volume * 1e3),
            "materials": materials,
            "mass": m,
            "centre_of_mass": centre,
            "inertia_at_centre": at_centre,
            "inertia_at_origin": origin,
            "inertia_terms": ["xx", "yy", "zz", "xy", "xz", "yz"],
        }))
    }

    /// How each requirement of `part` stands against the rebuilt `state` (ADR-0031): its
    /// name, kind, limit, the measured number and whether it passes. A part that did not build
    /// cleanly fails every requirement, since its numbers cannot be trusted.
    pub fn requirements(
        &mut self,
        project: &collet_doc::Project,
        part: &collet_doc::Part,
        state: &PartState,
    ) -> Vec<Value> {
        // The sheet metal numbers come from the flat patterns, only when one is asked for.
        let sheets = part
            .requirements
            .iter()
            .any(|r| sheet_checks::KINDS.contains(&r.kind.as_str()))
            .then(|| {
                let shown = visible_bodies(part, state);
                crate::session::flat_pattern::unfold_sheets(
                    self,
                    project,
                    part,
                    state.bodies(),
                    &shown,
                )
            });
        let kernel = self.engine.kernel();
        let (mut volume, mut mass_total, mut count) = (0.0, 0.0, 0usize);
        for body in state.bodies() {
            if let Ok(mass) = kernel.mass_properties(body.kernel) {
                volume += mass.volume;
                let key = collet_doc::body_key(&body.key.feature, body.key.slot);
                // mm3 to cm3, times g/cm3.
                mass_total += mass.volume / 1000.0 * part.density_of(&key);
            }
            count += 1;
        }
        // The print numbers look at the visible bodies, as `print.check` does, and are only
        // worked out when a requirement asks.
        let visible = visible_bodies(part, state);
        let needs_mesh = part.requirements.iter().any(|r| {
            matches!(
                r.kind.as_str(),
                "overhang_below" | "wall_above" | "footprint_below" | "height_below"
            )
        });
        let meshes: Option<Vec<_>> = needs_mesh
            .then(|| {
                visible
                    .iter()
                    .map(|&b| kernel.tessellate(b, &TessTol::default()).ok())
                    .collect()
            })
            .flatten();
        let estimate = self.estimates.get(&part.id).filter(|e| e.bodies == visible);
        part.requirements
            .iter()
            .map(|r| {
                if sheet_checks::KINDS.contains(&r.kind.as_str()) {
                    let (measured, met) = sheet_result(r, sheets.as_ref());
                    return requirement_row(r, measured, met && state.is_clean());
                }
                let measured = match r.kind.as_str() {
                    // A density of the requirement's own counts for every body; else the
                    // materials do.
                    "mass_below" => Some(r.density.map_or(mass_total, |d| volume / 1000.0 * d)),
                    "body_count" => Some(count as f64),
                    "volume_below" | "volume_above" => Some(volume),
                    "print_time_below" => estimate.and_then(|e| e.time_s).map(|s| s / 60.0),
                    "filament_below" => estimate.and_then(|e| e.filament_g),
                    kind => meshes
                        .as_deref()
                        .and_then(|m| crate::printcheck::measured(kind, m, r.limit)),
                };
                let met = measured.is_some_and(|measured| match r.kind.as_str() {
                    "volume_above" | "wall_above" => measured >= r.limit - 1e-6,
                    "body_count" => (measured - r.limit).abs() < 0.5,
                    _ => measured <= r.limit + 1e-6,
                });
                requirement_row(r, measured, met && state.is_clean())
            })
            .collect()
    }

    /// A report of `states` (from [`Modeler::rebuild`] on the same snapshot) as JSON: per
    /// part the status of every feature and the measurements of every body.
    pub fn report(&mut self, snapshot: &Snapshot, states: &[PartState]) -> Value {
        let info = self.engine.kernel().info();
        let project = snapshot.effective_project();
        let parts: Vec<Value> = states
            .iter()
            .filter_map(|state| {
                let part = project.documents.iter().find_map(|d| match d {
                    Document::Part(p) if p.id == state.part => Some(p),
                    _ => None,
                })?;
                let features: Vec<Value> = state
                    .features
                    .iter()
                    .zip(&part.features)
                    .map(|(built, feature)| {
                        let mut map = Map::new();
                        map.insert("id".into(), json!(feature.id.to_string()));
                        map.insert("name".into(), json!(feature.name));
                        map.insert("type".into(), json!(feature.feature_type.as_str()));
                        // A feature made by a script that is not there is left out of the
                        // model: that is a failure to show, not to pass over.
                        let missing = match built.status {
                            Status::Unknown => missing_script(feature.feature_type.as_str()),
                            _ => None,
                        };
                        let (status, message) = match &built.status {
                            Status::Built => ("built", None),
                            Status::Error(m) => ("error", Some(m)),
                            Status::Waiting(m) => ("waiting", Some(m)),
                            Status::Suppressed => ("suppressed", None),
                            Status::RolledBack => ("rolled_back", None),
                            Status::Unknown => match &missing {
                                Some(m) => ("error", Some(m)),
                                None => ("unknown_type", None),
                            },
                        };
                        map.insert("status".into(), json!(status));
                        if collet_doc::is_sketch(feature.feature_type.as_str()) {
                            map.insert("hidden".into(), json!(sketch_hidden(part, &feature.id)));
                        }
                        let through = part.freeze.as_ref().and_then(|f| part.position(&f.through));
                        if through.is_some_and(|through| {
                            part.position(&feature.id).is_some_and(|i| i <= through)
                        }) {
                            map.insert("frozen".into(), json!(true));
                        }
                        if feature.suppressed {
                            // The rollback bar can hide this in the status.
                            map.insert("suppressed".into(), json!(true));
                        }
                        if let Some(message) = message {
                            map.insert("message".into(), json!(message));
                        }
                        if !built.warnings.is_empty() {
                            map.insert("warnings".into(), json!(built.warnings));
                        }
                        if let Some(sketch) = &built.sketch {
                            let free: Vec<String> = sketch
                                .freedom
                                .free
                                .iter()
                                .map(ToString::to_string)
                                .collect();
                            map.insert(
                                "sketch".into(),
                                json!({
                                    "entities": match &sketch.space {
                                        Some(space) => collet_sketch::space::entities_to_json(space),
                                        None => collet_sketch::entities_to_json(&sketch.entities),
                                    },
                                    "degrees_of_freedom": sketch.freedom.dof,
                                    "space": sketch.space.is_some(),
                                    "plane": {
                                        "origin": sketch.plane.origin,
                                        "x": sketch.plane.x,
                                        "normal": sketch.plane.normal,
                                    },
                                    "free": free,
                                    "lost": sketch
                                        .freedom
                                        .lost
                                        .iter()
                                        .map(ToString::to_string)
                                        .collect::<Vec<_>>(),
                                }),
                            );
                        }
                        if !built.references.is_empty() {
                            let refs: Vec<Value> = built
                                .references
                                .iter()
                                .map(|r| {
                                    let name = match &r.name {
                                        AnyName::Face(n) => n.to_string(),
                                        AnyName::Edge(n) => n.to_string(),
                                        AnyName::Vertex(n) => n.to_string(),
                                    };
                                    let outcome = match &r.outcome {
                                        Outcome::Exact(_) => "exact",
                                        Outcome::Alias(_) => "alias",
                                        Outcome::Split(_) => "split",
                                        Outcome::Suspended => "suspended",
                                        Outcome::Lost => "lost",
                                    };
                                    json!({"name": name, "outcome": outcome})
                                })
                                .collect();
                            map.insert("references".into(), Value::Array(refs));
                        }
                        Value::Object(map)
                    })
                    .collect();
                let bodies: Vec<Value> = state
                    .bodies()
                    .iter()
                    .map(|body| {
                        let mut map = Map::new();
                        map.insert("feature".into(), json!(body.key.feature.to_string()));
                        map.insert("slot".into(), json!(body.key.slot));
                        let look = part
                            .bodies
                            .get(&collet_doc::body_key(&body.key.feature, body.key.slot));
                        let name = body_name(part, &body.key);
                        map.insert("name".into(), json!(name));
                        if let Some(color) = look.and_then(|l| l.color.as_ref()) {
                            map.insert("color".into(), json!(color));
                        }
                        let key = collet_doc::body_key(&body.key.feature, body.key.slot);
                        if let Some(material) = part.material_of(&key) {
                            map.insert("material".into(), json!(material.name));
                        }
                        if look.is_some_and(|l| l.hidden) {
                            map.insert("hidden".into(), json!(true));
                        }
                        if let Ok(mass) = self.engine.kernel().mass_properties(body.kernel) {
                            map.insert("volume".into(), json!(mass.volume));
                            map.insert("area".into(), json!(mass.area));
                        }
                        if let Ok(validity) = self.engine.kernel().check(body.kernel) {
                            map.insert("valid".into(), json!(validity.valid && validity.closed));
                        }
                        // How many faces lie on each kind of surface.
                        let mut surfaces = std::collections::BTreeMap::new();
                        for face in &body.topology.faces {
                            *surfaces.entry(face.surface.class()).or_insert(0u32) += 1;
                        }
                        map.insert("surfaces".into(), json!(surfaces));
                        map.insert("faces".into(), json!(body.names.face_count()));
                        map.insert("edges".into(), json!(body.names.edge_count()));
                        map.insert("vertices".into(), json!(body.names.vertex_count()));
                        map.insert(
                            "unverified_names".into(),
                            json!(body.names.unverified_faces()),
                        );
                        Value::Object(map)
                    })
                    .collect();
                // The configuration the part was built in, and what it names that is gone.
                let configuration = snapshot.project.part(&part.id).and_then(|base| {
                    let id = snapshot.active.get(&part.id)?;
                    let c = base.configuration(id)?;
                    let (_, problems) =
                        collet_doc::configured_part(base, &snapshot.project.parameters, c);
                    Some(json!({"id": c.id.to_string(), "name": c.name, "problems": problems}))
                });
                Some(json!({
                    "configuration": configuration,
                    "id": part.id.to_string(),
                    "name": part.name,
                    "clean": state.is_clean(),
                    "features": features,
                    "bodies": bodies,
                    "requirements": self.requirements(&project, part, state),
                    "material": part.material.as_ref().map(|m| m.name.clone()),
                    "properties": appearance::properties(&project, part),
                    "mass_properties": self.mass_properties(part, state, None),
                    // The planes and the origin the part shows although it has bodies.
                    "shown_datums": collet_doc::DATUMS
                        .into_iter()
                        .filter(|key| collet_doc::DatumLook::draws(part.datums.get(*key), key))
                        .collect::<Vec<_>>(),
                }))
            })
            .collect();
        json!({
            "kernel": {"id": info.id, "version": info.version},
            "clean": states.iter().all(PartState::is_clean),
            "parts": parts,
        })
    }
}

/// Why a feature of type `script/<package>/…` has no script to build it.
fn missing_script(type_name: &str) -> Option<String> {
    let (package, id) = type_name.strip_prefix("script/")?.split_once('/')?;
    Some(if package == crate::scripts::PACKAGE {
        format!("no script here makes `{id}`: it was removed, or waits for your permission to run")
    } else {
        format!(
            "package `{package}` is not installed: install it again (Tools > Packages) to get \
             this feature back"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kernel_is_told_which_of_its_feature_types_it_lacks() {
        // The mock kernel extrudes but does not revolve.
        let types = ["builtin/sketch", "builtin/extrude", "builtin/revolve"];
        assert_eq!(
            KernelChoice::Mock.missing_operations(&types),
            [("builtin/revolve".to_owned(), Op::Revolve)]
        );
    }

    #[test]
    fn only_operation_feature_types_name_an_operation() {
        assert_eq!(operation_of("builtin/revolve"), Some(Op::Revolve));
        assert_eq!(operation_of("builtin/sketch"), None);
        assert_eq!(operation_of("user/whatever"), None);
    }
}
