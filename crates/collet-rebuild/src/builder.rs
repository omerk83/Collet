//! The [`ModelingApi`] a feature sees while the engine builds it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use collet_core::expr::eval_message;
use collet_core::{Dim, DocId, EntityId, EvalError, Expr, FeatureId, Scope};
use collet_doc::{AnyName, Role, Source, TopoName};
use collet_doc::{BodyPick, Feature, Selection, Units};
use collet_kernel_api::geom::{sub, unit};
use collet_kernel_api::{
    Axis, BodyId, BoolOp, ChamferSpec, Curve2, EdgeId, EntityTag, ExchangeFormat, Extent, FaceId,
    KResult, KernelAdapter, KernelError, Loop, OpOutput, Origin, P2, P3, Plane, Profile,
    ResultBody, Segment, Surface, Topology, Transform, V3,
};
use collet_naming::{
    Context, Entity as Named, Env, FaceEntry, NameTable, Outcome, Presence, RefReport, compose,
    evaluate, imported_names,
};
use collet_sketch::space::Entity3;
use collet_sketch::{Entity, Path, Region};

use crate::api::{
    BodyRef, CylinderFace, ErrorKind, FaceRim, FeatureError, FlatEdge, Freedom, ModelShape,
    ModelingApi, Selected, SheetShape, Sketch,
};
use crate::cache::{Input, ValueKind};
use crate::feature::FeatureKind;
use crate::state::{Body, BodyKey, Reference};

/// A kernel refusal. A cancel stops the rebuild; anything else is a failed feature.
fn from_kernel(error: KernelError) -> FeatureError {
    match error {
        KernelError::Cancelled => {
            FeatureError::new(ErrorKind::Cancelled, "the rebuild was cancelled")
        }
        other => FeatureError::kernel(other.to_string()),
    }
}

/// `note` plus the kernel's own message, unless the call was cancelled.
fn from_kernel_or(error: KernelError, note: &str) -> FeatureError {
    if matches!(error, KernelError::Cancelled) {
        return from_kernel(error);
    }
    FeatureError::kernel(format!("{note}: {error}"))
}

/// Evaluates an expression as a length (mm), an angle (rad) or a plain number.
pub(crate) fn value(
    kind: ValueKind,
    expr: &str,
    scope: &dyn Scope,
    units: Units,
) -> Result<f64, String> {
    let (wanted, length, angle) = match kind {
        ValueKind::Length => (Dim::LENGTH, Some(units.length), None),
        ValueKind::Angle => (Dim::ANGLE, None, Some(units.angle)),
        ValueKind::Number => (Dim::NONE, None, None),
    };
    // A plain number is in the project's unit for this kind of field. `40 mm` is already
    // a length, so the project unit does not apply to it.
    let parsed = Expr::parse(expr).map_err(|e| e.to_string())?;
    match parsed.eval_in(scope, wanted, length, angle) {
        Ok(q) => Ok(q.value),
        Err(EvalError::Expected { expected, found }) => {
            Err(format!("expected a {expected}, found a {found}"))
        }
        Err(e) => Err(eval_message(&e, scope)),
    }
}

/// A body the feature made that is not (yet) one of the part's bodies.
struct Loose {
    kernel: BodyId,
    names: NameTable,
    topology: Topology,
}

enum Slot {
    Part(Arc<Body>),
    Loose(Box<Loose>),
    Gone,
}

/// One body a selection is evaluated against: its handle and key (none for the empty
/// stand-in), names and topology.
type Target<'a> = (Option<(BodyRef, &'a BodyKey)>, &'a NameTable, &'a Topology);

/// One reference of a selection, merged over the bodies: the report of the first body (or
/// of the one that has the entity), what was found where, and whether any body said
/// "suspended".
type Merged = (RefReport, Vec<(BodyKey, Named)>, bool);

/// An earlier feature of the part and the kind that builds it.
pub(crate) type Seed = (Arc<Feature>, Arc<dyn FeatureKind>);

/// What the engine lends a feature for one build.
pub(crate) struct Site<'a> {
    pub kernel: &'a mut dyn KernelAdapter,
    pub feature: &'a FeatureId,
    /// The part's features in order, up to and including this one.
    pub order: &'a [FeatureId],
    pub scope: &'a dyn Scope,
    pub units: Units,
    pub presence: &'a dyn Fn(&FeatureId) -> Presence,
    pub sketches: &'a dyn Fn(&FeatureId) -> Option<Arc<Sketch>>,
    pub cancel: Option<&'a AtomicBool>,
    /// An earlier feature of the part, with the kind that builds it: what a pattern repeats.
    pub seeds: &'a dyn Fn(&FeatureId) -> Option<Seed>,
    /// The part's STEP files by content hash.
    pub imports: &'a dyn Fn(&str) -> Option<Arc<str>>,
    /// The bodies of the parts this feature builds from, or why they cannot be had.
    pub inserted: &'a BTreeMap<DocId, Result<Vec<Arc<Body>>, FeatureError>>,
}

pub(crate) struct Builder<'a> {
    site: Site<'a>,
    slots: Vec<Slot>,
    /// The part's bodies now.
    part: Vec<BodyRef>,
    next_slot: u32,
    /// Every kernel body made during this build.
    created: Vec<BodyId>,
    inputs: RefCell<Vec<Input>>,
    warnings: Vec<String>,
    references: Vec<Reference>,
    sketch: Option<Sketch>,
    /// While a pattern builds its seed again: the motion of this copy and its number. New
    /// material the seed makes is moved, and named as copy `k` of what it would be.
    replay: Option<(Transform, [u32; 2])>,
    replayed: bool,
}

/// A fillet or a chamfer: gets a body's kernel handle and the edges to work on.
type Blend<'a> = dyn Fn(&mut dyn KernelAdapter, BodyId, &[EdgeId]) -> KResult<OpOutput> + 'a;
type Rework<'a, T> = dyn Fn(&mut dyn KernelAdapter, BodyId, &[T]) -> KResult<OpOutput> + 'a;

/// What a build leaves behind.
pub(crate) struct Built {
    pub inputs: Vec<Input>,
    pub warnings: Vec<String>,
    pub references: Vec<Reference>,
    pub sketch: Option<Sketch>,
    /// The part's bodies after the feature; `None` if it failed.
    pub bodies: Option<Vec<Arc<Body>>>,
}

impl<'a> Builder<'a> {
    pub fn new(site: Site<'a>, before: &[Arc<Body>]) -> Self {
        site.kernel.set_cancel_flag(site.cancel);
        Self {
            site,
            slots: before.iter().cloned().map(Slot::Part).collect(),
            part: (0..before.len() as u32).map(BodyRef).collect(),
            next_slot: 0,
            created: Vec::new(),
            inputs: RefCell::new(Vec::new()),
            warnings: Vec::new(),
            references: Vec::new(),
            sketch: None,
            replay: None,
            replayed: false,
        }
    }

    /// Ends the build. Kernel bodies the feature made and did not put into the part are
    /// released; if the feature failed, all of them are.
    pub fn finish(self, succeeded: bool) -> Built {
        self.site.kernel.set_cancel_flag(None);
        let bodies: Option<Vec<Arc<Body>>> = succeeded.then(|| {
            self.part
                .iter()
                .filter_map(|r| match &self.slots[r.0 as usize] {
                    Slot::Part(body) => Some(body.clone()),
                    _ => None,
                })
                .collect()
        });
        for id in &self.created {
            let kept = bodies
                .as_ref()
                .is_some_and(|bodies| bodies.iter().any(|b| b.kernel == *id));
            if !kept {
                self.site.kernel.release(*id);
            }
        }
        Built {
            inputs: self.inputs.into_inner(),
            warnings: self.warnings,
            references: self.references,
            sketch: self.sketch,
            bodies,
        }
    }

    fn check_cancelled(&self) -> Result<(), FeatureError> {
        match self.site.cancel {
            Some(flag) if flag.load(Ordering::Relaxed) => Err(FeatureError::new(
                ErrorKind::Cancelled,
                "the rebuild was cancelled",
            )),
            _ => Ok(()),
        }
    }

    fn read(&self, kind: ValueKind, expr: &str) -> Result<f64, String> {
        let result = value(kind, expr, self.site.scope, self.site.units);
        self.inputs.borrow_mut().push(Input::Value {
            kind,
            expr: expr.to_owned(),
            result: result.clone().map(f64::to_bits),
        });
        result
    }

    fn value(&self, kind: ValueKind, expr: &str) -> Result<f64, FeatureError> {
        self.read(kind, expr)
            .map_err(|message| FeatureError::invalid(format!("`{expr}`: {message}")))
    }

    fn presence(&self, feature: &FeatureId) -> Presence {
        let presence = (self.site.presence)(feature);
        self.inputs.borrow_mut().push(Input::Presence {
            feature: feature.clone(),
            presence,
        });
        presence
    }

    fn slot(&self, body: BodyRef) -> Result<&Slot, FeatureError> {
        match self.slots.get(body.0 as usize) {
            Some(Slot::Gone) | None => Err(FeatureError::invalid(
                "a body was used after it was consumed",
            )),
            Some(slot) => Ok(slot),
        }
    }

    fn parts_of(&self, body: BodyRef) -> Result<(BodyId, &NameTable, &Topology), FeatureError> {
        Ok(match self.slot(body)? {
            Slot::Part(b) => (b.kernel, &b.names, &b.topology),
            Slot::Loose(b) => (b.kernel, &b.names, &b.topology),
            Slot::Gone => unreachable!("`slot` rejects consumed bodies"),
        })
    }

    /// True if `name` mentions, at any depth, a copy its pattern is now told to leave out.
    fn names_skipped_copy(&self, name: &AnyName) -> bool {
        match name {
            AnyName::Face(face) => self.face_is_skipped(face),
            AnyName::Edge(edge) => edge.faces().iter().any(|f| self.face_is_skipped(f)),
            AnyName::Vertex(vertex) => vertex.faces().iter().any(|f| self.face_is_skipped(f)),
        }
    }

    fn face_is_skipped(&self, face: &TopoName) -> bool {
        let copy = || {
            let mut indices = face.sources.iter().filter_map(|s| match s {
                Source::Index(i) => Some(*i),
                _ => None,
            });
            let i = indices.next()?;
            Some([i, indices.next().unwrap_or(0)])
        };
        if face.role == Role::Instance
            && let Some(copy) = copy()
            && self.presence(&face.feature) == Presence::Built
            && let Some((feature, kind)) = (self.site.seeds)(&face.feature)
            && kind.skipped(&feature.definition).contains(&copy)
        {
            return true;
        }
        face.sources.iter().any(|source| match source {
            Source::Face(inner) => self.face_is_skipped(inner),
            Source::Edge(edge) => edge.faces().iter().any(|f| self.face_is_skipped(f)),
            _ => false,
        })
    }

    /// Names a kernel result and keeps it as a loose body.
    fn adopt(
        &mut self,
        result: ResultBody,
        entities: &BTreeMap<EntityTag, EntityId>,
        swap_caps: bool,
        inputs: &[&NameTable],
        instance: Option<[u32; 2]>,
    ) -> Result<Loose, FeatureError> {
        let topology = self.site.kernel.topology(result.id).map_err(from_kernel)?;
        let ctx = Context {
            feature: self.site.feature,
            order: self.site.order,
            entities,
            instance,
            swap_caps,
            imported: false,
        };
        let names = compose(&ctx, &result.history, &topology, inputs).map_err(|e| {
            FeatureError::kernel(format!("the kernel's history could not be used: {e}"))
        })?;
        Ok(Loose {
            kernel: result.id,
            names,
            topology,
        })
    }

    /// Names the bodies an operation made out of `target` and makes them bodies of the
    /// part. The piece with the most volume continues the target; further ones (the target
    /// fell apart) are new bodies of this feature, in the order of [`geometric_order`]
    /// (ADR-0022: never the kernel's order). The caller puts them in the target's place.
    fn continue_body(
        &mut self,
        target: &Body,
        made: Vec<ResultBody>,
        inputs: &[&NameTable],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let none = BTreeMap::new();
        let mut results = Vec::with_capacity(made.len());
        let made = self.in_geometric_order(made)?;
        for (i, result) in made.into_iter().enumerate() {
            let loose = self.adopt(result, &none, false, inputs, None)?;
            let key = if i == 0 {
                target.key.clone()
            } else {
                self.new_key()
            };
            results.push(self.push(Slot::Part(Arc::new(Body {
                key,
                kernel: loose.kernel,
                names: loose.names,
                topology: loose.topology,
            }))));
        }
        Ok(results)
    }

    /// `made` sorted by [`geometric_order`]; a single piece needs no measuring.
    fn in_geometric_order(&self, made: Vec<ResultBody>) -> Result<Vec<ResultBody>, FeatureError> {
        if made.len() < 2 {
            return Ok(made);
        }
        let mut measured = Vec::with_capacity(made.len());
        for body in made {
            let mass = self.site.kernel.mass_properties(body.id).map_err(|e| {
                from_kernel_or(
                    e,
                    "the pieces of a split body cannot be told apart without their volume",
                )
            })?;
            measured.push((mass, body));
        }
        let largest = measured.iter().map(|(m, _)| m.volume).fold(0.0, f64::max);
        let mut keyed: Vec<_> = measured
            .into_iter()
            .map(|(m, body)| (geometric_order(m.volume, m.centroid, largest), body))
            .collect();
        keyed.sort_by_key(|piece| piece.0);
        Ok(keyed.into_iter().map(|(_, body)| body).collect())
    }

    /// Fillets or chamfers: `run` gets a body's kernel handle and its edges to blend.
    fn blend(&mut self, edges: &[(BodyRef, Named)], run: &Blend<'_>) -> Result<(), FeatureError> {
        let mut picked = Vec::with_capacity(edges.len());
        for (body, entity) in edges {
            let Named::Edge(edge) = entity else {
                return Err(FeatureError::invalid("only edges can be blended"));
            };
            picked.push((*body, *edge));
        }
        if picked.is_empty() {
            return Err(FeatureError::invalid("there are no edges to work on"));
        }
        self.rework(&picked, run)
    }

    /// Replaces each body that has one of `items` (edges or faces) by what `run` makes of it;
    /// the new body continues the old one's names.
    fn rework<T: Copy + Ord>(
        &mut self,
        items: &[(BodyRef, T)],
        run: &Rework<'_, T>,
    ) -> Result<(), FeatureError> {
        self.check_cancelled()?;
        let mut by_body: BTreeMap<BodyRef, Vec<T>> = BTreeMap::new();
        for (body, item) in items {
            by_body.entry(*body).or_default().push(*item);
        }
        for (target, mut ids) in by_body {
            ids.sort();
            ids.dedup();
            let place = self.part.iter().position(|r| *r == target);
            let (Some(place), Slot::Part(body)) = (place, self.slot(target)?) else {
                return Err(FeatureError::invalid(
                    "only edges or faces of the part's bodies can be changed",
                ));
            };
            let body = body.clone();
            let out = run(self.site.kernel, body.kernel, &ids).map_err(from_kernel)?;
            self.warnings.extend(out.warnings);
            self.created.extend(out.bodies.iter().map(|b| b.id));
            // A blend whose result the kernel's checker rejects never enters the part, whatever
            // the adapter said (R8-2); a kernel that cannot check is taken at its word.
            for made in &out.bodies {
                if let Ok(validity) = self.site.kernel.check(made.id)
                    && !(validity.valid && validity.closed)
                {
                    return Err(FeatureError::kernel(
                        "the kernel built a body that is not a valid closed solid; the edges, faces or the size do not allow this"
                            .to_owned(),
                    ));
                }
            }
            let results = self.continue_body(&body, out.bodies, &[&body.names])?;
            self.part.splice(place..=place, results.iter().copied());
            self.slots[target.0 as usize] = Slot::Gone;
        }
        Ok(())
    }

    /// Names the bodies of a sweep and keeps them as loose bodies of this feature.
    pub(crate) fn sweep_results(
        &mut self,
        out: OpOutput,
        entities: &BTreeMap<EntityTag, EntityId>,
        swap_caps: bool,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.warnings.extend(out.warnings);
        // Register every result before naming any, so that a failure releases them all.
        self.created.extend(out.bodies.iter().map(|b| b.id));
        let mut made = Vec::with_capacity(out.bodies.len());
        for result in out.bodies {
            let mut loose = self.adopt(result, entities, swap_caps, &[], None)?;
            if let Some((motion, k)) = self.replay {
                loose = self.moved(loose, &motion, Some(k))?;
                self.replayed = true;
            }
            made.push(self.push(Slot::Loose(Box::new(loose))));
        }
        Ok(made)
    }

    fn push(&mut self, slot: Slot) -> BodyRef {
        self.slots.push(slot);
        BodyRef(self.slots.len() as u32 - 1)
    }

    fn step_text(&self, file: &str) -> Result<Arc<str>, FeatureError> {
        (self.site.imports)(file).ok_or_else(|| {
            FeatureError::lost(format!(
                "the part has no import file `{file}`; the project is missing its imports folder"
            ))
        })
    }

    fn new_key(&mut self) -> BodyKey {
        let slot = self.next_slot;
        self.next_slot += 1;
        BodyKey {
            feature: self.site.feature.clone(),
            slot,
        }
    }
}

mod bodies;
mod helpers;
mod ops;
mod reach;
mod sheet;

use helpers::{
    body_order, geometric_order, name_text, picked_faces, sizes_by_edge, tagged_profile,
    touches_plane,
};

impl ModelingApi for Builder<'_> {
    fn length(&mut self, expr: &str) -> Result<f64, FeatureError> {
        self.value(ValueKind::Length, expr)
    }

    fn angle(&mut self, expr: &str) -> Result<f64, FeatureError> {
        self.value(ValueKind::Angle, expr)
    }

    fn replay(
        &mut self,
        seed: &FeatureId,
        motion: &Transform,
        instance: [u32; 2],
    ) -> Result<(), FeatureError> {
        if self.replay.is_some() {
            return Err(FeatureError::invalid("a pattern cannot repeat a pattern"));
        }
        match self.presence(seed) {
            Presence::Missing => {
                return Err(FeatureError::lost(format!("there is no feature `{seed}`")));
            }
            Presence::Suspended => {
                return Err(FeatureError::waiting(format!(
                    "feature `{seed}` is suppressed, failed, or comes later"
                )));
            }
            Presence::Built => {}
        }
        let Some((feature, kind)) = (self.site.seeds)(seed) else {
            return Err(FeatureError::lost(format!("there is no feature `{seed}`")));
        };
        self.replay = Some((*motion, instance));
        self.replayed = false;
        let built = kind.build(&feature, self);
        self.replay = None;
        built?;
        if !self.replayed {
            return Err(FeatureError::invalid(format!(
                "`{seed}` makes no new material to repeat; a pattern repeats a feature that adds or cuts material"
            )));
        }
        Ok(())
    }

    fn number(&mut self, expr: &str) -> Result<f64, FeatureError> {
        self.value(ValueKind::Number, expr)
    }

    fn sketch(&mut self, id: &FeatureId) -> Result<Arc<Sketch>, FeatureError> {
        match self.presence(id) {
            Presence::Missing => Err(FeatureError::lost(format!("there is no sketch `{id}`"))),
            Presence::Suspended => Err(FeatureError::waiting(format!(
                "sketch `{id}` is suppressed, failed, or comes later"
            ))),
            Presence::Built => (self.site.sketches)(id)
                .ok_or_else(|| FeatureError::invalid(format!("`{id}` is not a sketch"))),
        }
    }

    fn publish_sketch(&mut self, plane: Plane, entities: Vec<Entity>, freedom: Freedom) {
        self.sketch = Some(Sketch {
            feature: self.site.feature.clone(),
            plane,
            entities,
            freedom,
            space: None,
        });
    }

    fn publish_space_sketch(&mut self, entities: Vec<Entity3>, freedom: Freedom) {
        self.publish_sketch(Plane::XY, Vec::new(), freedom);
        if let Some(sketch) = &mut self.sketch {
            sketch.space = Some(entities);
        }
    }

    fn select(&mut self, selection: &Selection) -> Result<Selected, FeatureError> {
        let presence = |f: &FeatureId| self.presence(f);
        let length = |expr: &str| self.read(ValueKind::Length, expr);

        // Against every body of the part; with no bodies, against nothing, which still
        // tells suspended references from lost ones.
        let empty = (NameTable::default(), Topology::default());
        let mut targets: Vec<Target<'_>> = Vec::new();
        for r in &self.part {
            if let Slot::Part(body) = &self.slots[r.0 as usize] {
                targets.push((Some((*r, &body.key)), &body.names, &body.topology));
            }
        }
        if targets.is_empty() {
            targets.push((None, &empty.0, &empty.1));
        }

        let mut items = Vec::new();
        let mut waiting: Vec<String> = Vec::new();
        let mut reports: Vec<Merged> = Vec::new();
        for (i, (body, names, topology)) in targets.iter().enumerate() {
            // A reference that names a body resolves on that body only (ADR-0022).
            let pick = body.map(|(_, key)| BodyPick {
                feature: key.feature.clone(),
                slot: key.slot,
            });
            let env = Env {
                presence: &presence,
                length: &length,
                body: pick.as_ref(),
            };
            let eval = evaluate(selection, names, topology, &env)
                .map_err(|e| FeatureError::invalid(e.to_string()))?;
            waiting.extend(eval.waiting_for.iter().map(|f| format!("feature `{f}`")));
            if let Some((r, _)) = body {
                items.extend(eval.entities.iter().map(|e| (*r, *e)));
            }
            for (k, report) in eval.refs.into_iter().enumerate() {
                let found: Vec<(BodyKey, Named)> = match body {
                    Some((_, key)) => report
                        .outcome
                        .entities()
                        .into_iter()
                        .map(|e| ((*key).clone(), e))
                        .collect(),
                    None => Vec::new(),
                };
                let suspended = report.outcome == Outcome::Suspended;
                if i == 0 {
                    reports.push((report, found, suspended));
                } else if let Some(merged) = reports.get_mut(k) {
                    // The outcome of the body that has the entity wins.
                    if merged.1.is_empty() && !found.is_empty() {
                        merged.0.outcome = report.outcome;
                    }
                    merged.1.extend(found);
                    merged.2 |= suspended;
                }
            }
        }
        let mut lost = 0;
        for (report, found, suspended) in reports {
            let outcome = match (&found[..], &report.outcome) {
                ([], _) if suspended => Outcome::Suspended,
                ([], _) if self.names_skipped_copy(&report.name) => Outcome::Suspended,
                ([], _) => Outcome::Lost,
                ([one], Outcome::Exact(_)) => Outcome::Exact(one.clone()),
                ([one], _) => Outcome::Alias(one.clone()),
                _ => Outcome::Split(found),
            };
            match outcome {
                Outcome::Suspended => waiting.push(format!("`{}`", name_text(&report.name))),
                Outcome::Lost => lost += 1,
                _ => {}
            }
            self.references.push(Reference {
                name: report.name,
                hint: report.hint,
                outcome,
            });
        }
        if !waiting.is_empty() {
            waiting.sort();
            waiting.dedup();
            return Err(FeatureError::waiting(format!(
                "waits for {}",
                waiting.join(", ")
            )));
        }
        items.sort();
        items.dedup();
        Ok(Selected { items, lost })
    }

    fn plane_of(&mut self, face: (BodyRef, Named)) -> Result<Plane, FeatureError> {
        let (_, _, topology) = self.parts_of(face.0)?;
        let surface = match face.1 {
            Named::Face(id) => topology.face(id).map(|f| f.surface),
            _ => None,
        };
        let Some(Surface::Plane { origin, normal }) = surface else {
            return Err(FeatureError::invalid("a sketch needs a planar face"));
        };
        Plane::facing(origin, normal).ok_or_else(|| FeatureError::kernel("a face without a normal"))
    }

    fn face_rim(&mut self, face: (BodyRef, Named)) -> Result<FaceRim, FeatureError> {
        let (_, names, topology) = self.parts_of(face.0)?;
        let drawn = match face.1 {
            Named::Face(id) => names.face_name(id).and_then(|name| {
                name.sources.iter().find_map(|source| match source {
                    Source::SketchEntity(entity) => Some(entity.clone()),
                    _ => None,
                })
            }),
            _ => None,
        };
        let found = match face.1 {
            Named::Face(id) => topology.face(id),
            _ => None,
        };
        let Some(found) = found else {
            return Err(FeatureError::invalid("only a face has a boundary"));
        };
        let edges = found.loops.first().map_or_else(Vec::new, |outer| {
            outer
                .iter()
                .map(|edge| crate::api::model_shape(topology, Named::Edge(*edge)))
                .collect()
        });
        Ok(FaceRim {
            point: found.point,
            drawn,
            edges,
        })
    }

    fn cylinder_of(&mut self, face: (BodyRef, Named)) -> Result<CylinderFace, FeatureError> {
        self.cylinder_face(face)
    }

    fn section_of(
        &mut self,
        face: (BodyRef, Named),
        plane: &Plane,
    ) -> Result<Vec<ModelShape>, FeatureError> {
        self.face_section(face, plane)
    }

    fn shape_of(&mut self, item: (BodyRef, Named)) -> Result<ModelShape, FeatureError> {
        let (_, _, topology) = self.parts_of(item.0)?;
        Ok(crate::api::model_shape(topology, item.1))
    }

    fn bodies(&self) -> Vec<BodyRef> {
        self.part.clone()
    }

    fn volume(&mut self, body: BodyRef) -> Option<f64> {
        let id = self.parts_of(body).ok()?.0;
        let mass = self.site.kernel.mass_properties(id).ok()?;
        Some(mass.volume)
    }

    fn end_faces(&mut self, body: BodyRef, origin: P3, normal: V3, along: V3) -> Vec<(f64, f64)> {
        self.parts_of(body).map_or_else(
            |_| Vec::new(),
            |(_, _, topology)| sheet::end_faces(topology, origin, normal, along),
        )
    }

    fn centre(&mut self, body: BodyRef) -> Option<P3> {
        let id = self.parts_of(body).ok()?.0;
        Some(self.site.kernel.mass_properties(id).ok()?.centroid)
    }

    fn first_stretch(
        &mut self,
        probe: BodyRef,
        origin: P3,
        along: [f64; 3],
    ) -> Result<Option<(f64, Option<f64>)>, FeatureError> {
        self.stretch_ahead(probe, origin, along)
    }

    fn part_bounds(&mut self) -> Option<(P3, P3)> {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for body in self.part.clone() {
            let (id, _, _) = self.parts_of(body).ok()?;
            for p in self.points_around(id)? {
                for i in 0..3 {
                    low[i] = low[i].min(p[i]);
                    high[i] = high[i].max(p[i]);
                }
            }
        }
        if !low.iter().chain(&high).all(|v| v.is_finite()) {
            return None;
        }
        Some((low, high))
    }

    fn extrude(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        extent: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        // `cap-start` is the cap nearer the sketch plane, whichever way the sweep runs.
        let swap_caps = extent.to.abs() < extent.from.abs();
        let (profile, entities) = tagged_profile(regions);
        let out = self
            .site
            .kernel
            .extrude(&profile, &sketch.plane, &extent)
            .map_err(from_kernel)?;
        self.sweep_results(out, &entities, swap_caps)
    }

    fn extrude_up_to_next(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        extent: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.extrude_up_to_next_on(sketch, regions, extent)
    }

    fn revolve(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        axis: [P2; 2],
        turn: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let plane = sketch.plane;
        let [a, b] = axis.map(|p| plane.point(p, 0.0));
        let Some(dir) = unit(sub(b, a)) else {
            return Err(FeatureError::invalid("the axis has no length"));
        };
        let axis = Axis { origin: a, dir };
        let angle = turn.to - turn.from;
        let full = angle >= std::f64::consts::TAU - 1e-9;
        // The kernel turns from the sketch plane; a turn that starts elsewhere starts from
        // the sketch plane turned to its start. A full turn is the same from anywhere.
        let start = if full || turn.from == 0.0 {
            plane
        } else {
            let motion = Transform::rotation(&axis, turn.from)
                .ok_or_else(|| FeatureError::invalid("the axis has no length"))?;
            Plane::new(
                motion.point(plane.origin),
                motion.direction(plane.x),
                motion.direction(plane.normal),
            )
            .ok_or_else(|| FeatureError::kernel("a degenerate plane"))?
        };
        // As for an extrude: `cap-start` is the cap nearer the sketch plane.
        let swap_caps = turn.to.abs() < turn.from.abs();
        let (profile, entities) = tagged_profile(regions);
        let out = self
            .site
            .kernel
            .revolve(&profile, &start, &axis, angle)
            .map_err(from_kernel)?;
        self.sweep_results(out, &entities, swap_caps)
    }

    fn sweep(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        path: &[collet_kernel_api::Curve2],
        path_plane: Plane,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.swept(profile, regions, path, path_plane, 0.0, None)
    }

    fn sweep_shaped(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        path: &[collet_kernel_api::Curve2],
        path_plane: Plane,
        twist: f64,
        guide: Option<(&[collet_kernel_api::Curve2], Plane)>,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.swept(profile, regions, path, path_plane, twist, guide)
    }

    fn helix(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        axis: [P2; 2],
        helix: collet_kernel_api::geom::Helix,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let [a, b] = axis.map(|p| profile.plane.point(p, 0.0));
        let Some(dir) = unit(sub(b, a)) else {
            return Err(FeatureError::invalid("the axis has no length"));
        };
        let (data, entities) = tagged_profile(regions);
        let out = self
            .site
            .kernel
            .helix(&data, &profile.plane, &Axis { origin: a, dir }, &helix)
            .map_err(from_kernel)?;
        self.sweep_results(out, &entities, false)
    }

    fn loft(
        &mut self,
        sections: &[(&Sketch, &Region)],
        ruled: bool,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.lofted(sections, ruled, None)
    }

    fn loft_along(
        &mut self,
        sections: &[(&Sketch, &Region)],
        path: &[collet_kernel_api::Curve2],
        path_plane: Plane,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.lofted(sections, false, Some((path, path_plane)))
    }

    fn boolean(
        &mut self,
        op: BoolOp,
        target: BodyRef,
        tools: &[BodyRef],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let Some(place) = self.part.iter().position(|r| *r == target) else {
            return Err(FeatureError::invalid(
                "the target of a boolean must be one of the part's bodies",
            ));
        };
        let Slot::Part(target_body) = self.slot(target)? else {
            return Err(FeatureError::invalid(
                "the target of a boolean must be one of the part's bodies",
            ));
        };
        let target_body = target_body.clone();
        let mut kernel_tools = Vec::with_capacity(tools.len());
        let mut tables: Vec<NameTable> = vec![target_body.names.clone()];
        for tool in tools {
            if *tool == target {
                return Err(FeatureError::invalid("a body cannot be its own tool"));
            }
            let (id, names, _) = self.parts_of(*tool)?;
            kernel_tools.push(id);
            tables.push(names.clone());
        }
        let out = self
            .site
            .kernel
            .boolean(op, target_body.kernel, &kernel_tools)
            .map_err(from_kernel)?;
        self.warnings.extend(out.warnings);
        self.created.extend(out.bodies.iter().map(|b| b.id));
        let inputs: Vec<&NameTable> = tables.iter().collect();
        let results = self.continue_body(&target_body, out.bodies, &inputs)?;
        // The results take the target's place; tools are used up.
        self.part.splice(place..=place, results.iter().copied());
        self.part.retain(|r| !tools.contains(r));
        self.slots[target.0 as usize] = Slot::Gone;
        // A tool that was a body of the part is used up. A loose tool can be used again
        // (one tool cutting several bodies) and is released when the feature ends.
        for tool in tools {
            if matches!(self.slots[tool.0 as usize], Slot::Part(_)) {
                self.slots[tool.0 as usize] = Slot::Gone;
            }
        }
        Ok(results)
    }

    fn move_body(&mut self, body: BodyRef, motion: &Transform) -> Result<BodyRef, FeatureError> {
        self.move_part_body(body, motion)
    }

    fn copy_body(
        &mut self,
        body: BodyRef,
        motion: &Transform,
        instance: [u32; 2],
    ) -> Result<BodyRef, FeatureError> {
        self.copy_part_body(body, motion, instance)
    }

    fn remove_body(&mut self, body: BodyRef) -> Result<(), FeatureError> {
        self.remove_part_body(body)
    }

    fn fillet(&mut self, edges: &[(BodyRef, Named)], radius: f64) -> Result<(), FeatureError> {
        self.blend(edges, &|kernel, body, ids| {
            let with_radius: Vec<(EdgeId, f64)> = ids.iter().map(|e| (*e, radius)).collect();
            kernel.fillet(body, &with_radius)
        })
    }

    fn chamfer(&mut self, edges: &[(BodyRef, Named)], distance: f64) -> Result<(), FeatureError> {
        self.blend(edges, &|kernel, body, ids| {
            let with_size: Vec<(EdgeId, ChamferSpec)> = ids
                .iter()
                .map(|e| (*e, ChamferSpec::Distance(distance)))
                .collect();
            kernel.chamfer(body, &with_size)
        })
    }

    fn fillet_each(&mut self, edges: &[((BodyRef, Named), f64)]) -> Result<(), FeatureError> {
        let sizes = sizes_by_edge(edges)?;
        let picked: Vec<(BodyRef, Named)> = edges.iter().map(|(e, _)| *e).collect();
        for (body, sized) in sizes {
            let mine: Vec<(BodyRef, Named)> =
                picked.iter().filter(|(b, _)| *b == body).copied().collect();
            self.blend(&mine, &|kernel, id, ids| {
                let with_radius: Vec<(EdgeId, f64)> = ids.iter().map(|e| (*e, sized[e])).collect();
                kernel.fillet(id, &with_radius)
            })?;
        }
        Ok(())
    }

    fn chamfer_each(
        &mut self,
        edges: &[((BodyRef, Named), ChamferSpec)],
    ) -> Result<(), FeatureError> {
        let sizes = sizes_by_edge(edges)?;
        let picked: Vec<(BodyRef, Named)> = edges.iter().map(|(e, _)| *e).collect();
        for (body, sized) in sizes {
            let mine: Vec<(BodyRef, Named)> =
                picked.iter().filter(|(b, _)| *b == body).copied().collect();
            self.blend(&mine, &|kernel, id, ids| {
                let with_size: Vec<(EdgeId, ChamferSpec)> =
                    ids.iter().map(|e| (*e, sized[e])).collect();
                kernel.chamfer(id, &with_size)
            })?;
        }
        Ok(())
    }

    fn draft(
        &mut self,
        faces: &[(BodyRef, Named)],
        neutral: Plane,
        angle: f64,
    ) -> Result<(), FeatureError> {
        if !(angle.abs() > 0.0 && angle.abs() < std::f64::consts::FRAC_PI_2) {
            return Err(FeatureError::invalid(
                "a draft angle must be between 0 and 90 degrees",
            ));
        }
        let mut picked = Vec::with_capacity(faces.len());
        for (body, entity) in faces {
            let Named::Face(face) = entity else {
                return Err(FeatureError::invalid("only faces can be drafted"));
            };
            picked.push((*body, *face));
        }
        if picked.is_empty() {
            return Err(FeatureError::invalid("there are no faces to draft"));
        }
        self.rework(&picked, &|kernel, id, ids| {
            kernel.draft(id, ids, &neutral, angle)
        })
    }

    fn delete_faces(&mut self, faces: &[(BodyRef, Named)]) -> Result<(), FeatureError> {
        let picked = picked_faces(faces, "delete")?;
        self.rework(&picked, &|kernel, id, ids| kernel.delete_faces(id, ids))
    }

    fn offset_faces(
        &mut self,
        faces: &[(BodyRef, Named)],
        distance: f64,
    ) -> Result<(), FeatureError> {
        if !(distance.abs() > 0.0 && distance.is_finite()) {
            return Err(FeatureError::invalid(
                "the offset distance must not be zero",
            ));
        }
        let picked = picked_faces(faces, "offset")?;
        self.rework(&picked, &|kernel, id, ids| {
            let pushes: Vec<(FaceId, f64)> = ids.iter().map(|&face| (face, distance)).collect();
            kernel.offset_faces(id, &pushes)
        })
    }

    fn move_faces(&mut self, faces: &[(BodyRef, Named)], by: P3) -> Result<(), FeatureError> {
        if !by.iter().all(|c| c.is_finite()) || by.iter().all(|c| *c == 0.0) {
            return Err(FeatureError::invalid("the move must have a length"));
        }
        let picked = picked_faces(faces, "move")?;
        self.rework(&picked, &|kernel, id, ids| kernel.move_faces(id, ids, by))
    }

    fn draft_swept(
        &mut self,
        bodies: &[BodyRef],
        neutral: Plane,
        angle: f64,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.draft_swept_on(bodies, neutral, angle)
    }

    fn split(&mut self, target: BodyRef, plane: Plane) -> Result<Vec<BodyRef>, FeatureError> {
        self.split_on(target, plane)
    }

    fn split_with(
        &mut self,
        target: BodyRef,
        tools: &[BodyRef],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.split_with_on(target, tools)
    }

    fn full_round(
        &mut self,
        centre: (BodyRef, Named),
        sides: [(BodyRef, Named); 2],
    ) -> Result<(), FeatureError> {
        let face = |item: &(BodyRef, Named)| match item.1 {
            Named::Face(face) => Ok((item.0, face)),
            _ => Err(FeatureError::invalid(
                "a full round takes faces: one to round and the two it runs between",
            )),
        };
        let (body, centre_face) = face(&centre)?;
        let (b1, side1) = face(&sides[0])?;
        let (b2, side2) = face(&sides[1])?;
        if b1 != body || b2 != body {
            return Err(FeatureError::invalid(
                "the faces of a full round must belong to one body",
            ));
        }
        self.rework(
            &[(body, centre_face), (body, side1), (body, side2)],
            &|kernel, id, _| kernel.full_round(id, centre_face, [side1, side2]),
        )
    }

    fn face_fillet(
        &mut self,
        faces: [(BodyRef, Named); 2],
        radius: f64,
    ) -> Result<(), FeatureError> {
        let face = |item: &(BodyRef, Named)| match item.1 {
            Named::Face(face) => Ok((item.0, face)),
            _ => Err(FeatureError::invalid("a face fillet takes faces")),
        };
        let (body, first) = face(&faces[0])?;
        let (other, second) = face(&faces[1])?;
        if other != body {
            return Err(FeatureError::invalid(
                "the faces of a face fillet must belong to one body",
            ));
        }
        self.rework(&[(body, first), (body, second)], &|kernel, id, _| {
            collet_kernel_api::blend::blend_faces(kernel, id, [first, second], radius)
        })
    }

    fn shell(&mut self, faces: &[(BodyRef, Named)], thickness: f64) -> Result<(), FeatureError> {
        self.shell_on(faces, thickness)
    }

    fn import_step(&mut self, file: &str, order: &[String]) -> Result<Vec<BodyRef>, FeatureError> {
        self.import_step_on(file, order)
    }

    fn insert_part(&mut self, part: &DocId) -> Result<Vec<BodyRef>, FeatureError> {
        self.copy_in(part)
    }

    fn first_built(&mut self, type_name: &str) -> Option<Arc<Feature>> {
        self.earlier_built(|feature| feature.feature_type.as_str() == type_name)
    }

    fn built(&mut self, id: &FeatureId) -> Option<Arc<Feature>> {
        self.earlier_built(|feature| &feature.id == id)
    }

    fn flat_edge(&mut self, edge: (BodyRef, Named)) -> Result<FlatEdge, FeatureError> {
        let (_, _, topology) = self.parts_of(edge.0)?;
        sheet::flat_edge(topology, edge)
    }

    fn sheet_shape(&mut self, from: (BodyRef, Named), k: f64) -> Result<SheetShape, FeatureError> {
        self.check_cancelled()?;
        let Named::Face(face) = from.1 else {
            return Err(FeatureError::invalid("pick a face"));
        };
        let body = self.parts_of(from.0)?.0;
        sheet::shape(self.site.kernel, body, face, k)
    }

    fn material_behind(&mut self, plane: &Plane) -> bool {
        self.part.clone().into_iter().any(|body| {
            self.parts_of(body)
                .is_ok_and(|(_, _, topology)| sheet::faces_out_of(topology, plane))
        })
    }

    fn add_body(&mut self, body: BodyRef) -> Result<(), FeatureError> {
        let slot = self
            .slots
            .get_mut(body.0 as usize)
            .map(|slot| std::mem::replace(slot, Slot::Gone));
        match slot {
            Some(Slot::Loose(loose)) => {
                let key = self.new_key();
                self.slots[body.0 as usize] = Slot::Part(Arc::new(Body {
                    key,
                    kernel: loose.kernel,
                    names: loose.names,
                    topology: loose.topology,
                }));
                self.part.push(body);
                Ok(())
            }
            Some(other) => {
                self.slots[body.0 as usize] = other;
                Err(FeatureError::invalid(
                    "only a body this feature made and has not used can be added to the part",
                ))
            }
            None => Err(FeatureError::invalid("no such body")),
        }
    }

    fn warn(&mut self, message: String) {
        self.warnings.push(message);
    }
}
