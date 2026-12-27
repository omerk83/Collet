//! The engine: evaluates a part's features in order.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use collet_core::{DocId, FeatureId};
use collet_doc::{Feature, Part, Project, equations, parameter_values, values_of};
use collet_kernel_api::KernelAdapter;
use collet_naming::Presence;

use crate::api::{ErrorKind, FeatureError, Sketch};
use crate::builder::{Builder, Seed, Site, value};
use crate::cache::{Cache, Input, Key, Outcome, hash};
use crate::feature::FeatureSet;
use crate::state::{Body, FeatureState, PartState, Status};

/// The rebuild was cancelled before it finished. Nothing was lost: whatever was built is in
/// the cache and the next rebuild picks up from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the rebuild was cancelled")]
pub struct Cancelled;

/// How to rebuild.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options<'a> {
    /// The rollback bar: the feature it sits in front of. That feature and all after it are
    /// not built.
    pub rollback: Option<&'a FeatureId>,
    /// The rollback bars of the project's parts, for the parts a feature builds from.
    pub rollbacks: Option<&'a BTreeMap<DocId, FeatureId>>,
    /// Set this from another thread to stop the rebuild. It is checked between features and
    /// before every kernel operation, and a kernel that can watches it during a long call.
    pub cancel: Option<&'a AtomicBool>,
}

/// Owns a kernel and builds parts with it.
pub struct Engine {
    kernel: Box<dyn KernelAdapter>,
    kinds: Arc<FeatureSet>,
    cache: Cache,
    /// Every body the engine holds a kernel handle for.
    live: Vec<Arc<Body>>,
}

impl Engine {
    /// An engine on `kernel` that knows the feature types in `kinds`.
    pub fn new(kernel: Box<dyn KernelAdapter>, kinds: Arc<FeatureSet>) -> Self {
        Self {
            kernel,
            kinds,
            cache: Cache::default(),
            live: Vec::new(),
        }
    }

    /// The kernel, for measuring and meshing the bodies of a [`PartState`].
    pub fn kernel(&self) -> &dyn KernelAdapter {
        self.kernel.as_ref()
    }

    /// The kernel, for work that makes bodies of its own and releases them again (a
    /// preview's added and removed material).
    pub fn kernel_mut(&mut self) -> &mut dyn KernelAdapter {
        self.kernel.as_mut()
    }

    /// The feature types.
    pub fn kinds(&self) -> &FeatureSet {
        &self.kinds
    }

    /// Replaces the feature types (a script was added, changed or removed). Results already
    /// cached stay valid: a type's [`FeatureKind::revision`] is part of every cache key.
    pub fn set_kinds(&mut self, kinds: Arc<FeatureSet>) {
        self.kinds = kinds;
    }

    /// The geometric fingerprint of each solid in STEP file `text`, in the order the kernel
    /// lists them. An import feature records these once so that its bodies keep their order
    /// whatever order a kernel lists them in. Makes no lasting bodies.
    pub fn step_fingerprints(&mut self, text: &str) -> Result<Vec<String>, String> {
        let ids = self
            .kernel
            .import(collet_kernel_api::ExchangeFormat::Step, text.as_bytes())
            .map_err(|e| format!("the STEP file could not be read: {e}"))?;
        let probe = FeatureId::mint();
        let mut out = Vec::with_capacity(ids.len());
        let mut failure = None;
        for id in &ids {
            match self.kernel.topology(*id) {
                Ok(topology) => {
                    out.push(collet_naming::imported_names(&probe, &topology).fingerprint)
                }
                Err(e) => failure = Some(e.to_string()),
            }
        }
        for id in ids {
            self.kernel.release(id);
        }
        failure.map_or(Ok(out), Err)
    }

    /// How many feature results the cache holds.
    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// Builds `part`. Features that did not change since an earlier rebuild, and whose
    /// inputs did not change, are taken from the cache.
    pub fn rebuild(
        &mut self,
        project: &Project,
        part: &Part,
        options: &Options<'_>,
    ) -> Result<PartState, Cancelled> {
        self.cache.next_generation();
        let built = self.build_part(project, part, options, &mut Vec::new());
        self.sweep();
        built.map(|(state, _)| state)
    }

    /// Builds `part` and returns it with the key of its final state. `chain` holds the parts
    /// that are being built because one inserts the next, for refusing circles.
    fn build_part(
        &mut self,
        project: &Project,
        part: &Part,
        options: &Options<'_>,
        chain: &mut Vec<DocId>,
    ) -> Result<(PartState, Key), Cancelled> {
        let info = self.kernel.info();
        let parameters = parameter_values(project, Some(part));
        let dimensions = equations(project, part, &parameters);
        // Above the freeze bar the parameters have the values they had when it was set.
        let freeze = part.freeze.as_ref().and_then(|freeze| {
            let through = part.position(&freeze.through)?;
            let pinned = values_of(&freeze.project, Some(&freeze.part));
            Some((through, equations(project, part, &pinned), pinned))
        });
        let units = project.units;
        let order: Vec<FeatureId> = part.features.iter().map(|f| f.id.clone()).collect();
        let bar = options
            .rollback
            .and_then(|id| part.position(id))
            .unwrap_or(part.features.len());

        let mut key = hash(&[
            b"collet-rebuild/1",
            info.id.as_bytes(),
            info.version.as_bytes(),
            units.length.symbol().as_bytes(),
            units.angle.symbol().as_bytes(),
        ]);
        let mut states: Vec<FeatureState> = Vec::with_capacity(part.features.len());
        let mut bodies: Vec<Arc<Body>> = Vec::new();

        for (i, feature) in part.features.iter().enumerate() {
            if options.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err(Cancelled);
            }
            let skipped = if i >= bar {
                Some(Status::RolledBack)
            } else if feature.suppressed {
                Some(Status::Suppressed)
            } else if self.kinds.get(&feature.feature_type).is_none() {
                Some(Status::Unknown)
            } else {
                None
            };
            let revision = self
                .kinds
                .get(&feature.feature_type)
                .map(|kind| kind.revision().to_owned())
                .unwrap_or_default();
            let mut base = hash(&[&key, &digest(feature), revision.as_bytes()]);
            if let Some(status) = skipped {
                key = base;
                states.push(FeatureState {
                    id: feature.id.clone(),
                    status,
                    warnings: Vec::new(),
                    references: Vec::new(),
                    bodies: bodies.clone(),
                    sketch: None,
                    reused: false,
                });
                continue;
            }

            // The parts it builds from come first; a change in one of them is a change here.
            let mut inserted = BTreeMap::new();
            let sources = self
                .kinds
                .get(&feature.feature_type)
                .map(|kind| kind.source_parts(feature))
                .unwrap_or_default();
            for source in sources {
                let (found, after) = self.source(project, part, &source, options, chain)?;
                let told = found.as_ref().err().map_or("", |e| e.message.as_str());
                base = hash(&[&base, source.as_str().as_bytes(), &after, told.as_bytes()]);
                inserted.insert(source, found);
            }

            // The parameters, and the dimensions of the sketches before the feature.
            let scope = match &freeze {
                Some((through, dimensions, pinned)) if i <= *through => dimensions.scope(pinned, i),
                _ => dimensions.scope(&parameters, i),
            };
            // What a feature may ask about other features.
            let presence = |id: &FeatureId| match order.iter().position(|f| f == id) {
                // A feature of another part is named inside the faces of an inserted body.
                None if project.parts().any(|p| p.position(id).is_some()) => Presence::Built,
                None => Presence::Missing,
                Some(j) if j < i && states[j].status == Status::Built => Presence::Built,
                Some(_) => Presence::Suspended,
            };
            let seeds = |id: &FeatureId| -> Option<Seed> {
                let j = order.iter().position(|f| f == id).filter(|j| *j < i)?;
                let seed = &part.features[j];
                Some((seed.clone(), self.kinds.get(&seed.feature_type)?.clone()))
            };
            let imports = |hash: &str| part.imports.get(hash).cloned();
            let sketches = |id: &FeatureId| -> Option<Arc<Sketch>> {
                let j = order.iter().position(|f| f == id)?;
                states.get(j)?.sketch.clone()
            };
            let still = |input: &Input| match input {
                Input::Value { kind, expr, result } => {
                    &value(*kind, expr, &scope, units).map(f64::to_bits) == result
                }
                Input::Presence {
                    feature,
                    presence: was,
                } => presence(feature) == *was,
            };

            let (outcome, after, reused) = match self.cache.find(&base, still) {
                Some((outcome, after)) => (outcome, after, true),
                None => {
                    let Some(kind) = self.kinds.get(&feature.feature_type).cloned() else {
                        continue;
                    };
                    let mut builder = Builder::new(
                        Site {
                            kernel: self.kernel.as_mut(),
                            feature: &feature.id,
                            order: &order[..=i],
                            scope: &scope,
                            units,
                            presence: &presence,
                            sketches: &sketches,
                            cancel: options.cancel,
                            imports: &imports,
                            seeds: &seeds,
                            inserted: &inserted,
                        },
                        &bodies,
                    );
                    let result = kind.build(feature, &mut builder);
                    let built = builder.finish(result.is_ok());
                    let status = match result {
                        Ok(()) => Status::Built,
                        Err(e) if e.kind == ErrorKind::Cancelled => {
                            return Err(Cancelled);
                        }
                        Err(e) if e.kind == ErrorKind::Waiting => Status::Waiting(e.message),
                        Err(e) => Status::Error(e.message),
                    };
                    let after_bodies = match built.bodies {
                        Some(new) => {
                            for body in &new {
                                if !self.live.iter().any(|b| Arc::ptr_eq(b, body)) {
                                    self.live.push(body.clone());
                                }
                            }
                            new
                        }
                        // A feature that did not build passes its input through.
                        None => bodies.clone(),
                    };
                    let outcome = Arc::new(Outcome {
                        sketch: built
                            .sketch
                            .filter(|_| status == Status::Built)
                            .map(Arc::new),
                        status,
                        warnings: built.warnings,
                        references: built.references,
                        bodies: after_bodies,
                    });
                    let after = self.cache.store(base, built.inputs, outcome.clone());
                    (outcome, after, false)
                }
            };
            key = after;
            bodies = outcome.bodies.clone();
            states.push(FeatureState {
                id: feature.id.clone(),
                status: outcome.status.clone(),
                warnings: outcome.warnings.clone(),
                references: outcome.references.clone(),
                bodies: outcome.bodies.clone(),
                sketch: outcome.sketch.clone(),
                reused,
            });
        }
        let state = PartState {
            part: part.id.clone(),
            kernel: info,
            features: states,
        };
        Ok((state, key))
    }

    /// The bodies of part `id` for a feature of `host`, with the key of the state they
    /// come from.
    #[allow(clippy::type_complexity)]
    fn source(
        &mut self,
        project: &Project,
        host: &Part,
        id: &DocId,
        options: &Options<'_>,
        chain: &mut Vec<DocId>,
    ) -> Result<(Result<Vec<Arc<Body>>, FeatureError>, Key), Cancelled> {
        let none = Key::default();
        let Some(source) = project.part(id) else {
            let lost = FeatureError::lost("the inserted part is no longer in the project");
            return Ok((Err(lost), none));
        };
        chain.push(host.id.clone());
        if chain.contains(id) {
            let name = |id: &DocId| project.part(id).map_or("?", |p| p.name.as_str()).to_owned();
            let mut names: Vec<String> = chain.iter().map(&name).collect();
            names.push(name(id));
            chain.pop();
            let circle = format!("parts insert each other: {}", names.join(" inserts "));
            return Ok((Err(FeatureError::invalid(circle)), none));
        }
        let own = Options {
            rollback: options.rollbacks.and_then(|bars| bars.get(id)),
            ..*options
        };
        let built = self.build_part(project, source, &own, chain);
        chain.pop();
        let (state, key) = built?;
        // A part with a failed feature is not what its author meant: say so instead of
        // inserting what is left of it.
        let failed = state.features.iter().find_map(|f| match &f.status {
            Status::Error(message) | Status::Waiting(message) => Some((f, message)),
            _ => None,
        });
        if let Some((feature, message)) = failed {
            let label = source
                .features
                .iter()
                .find(|f| f.id == feature.id)
                .map_or("?", |f| f.name.as_str());
            let message = format!(
                "the inserted part `{}` has a feature that does not build, `{label}`: {message}",
                source.name
            );
            return Ok((Err(FeatureError::invalid(message)), key));
        }
        Ok((Ok(state.bodies().to_vec()), key))
    }

    /// Releases the kernel bodies nothing refers to any more: neither the cache nor a
    /// [`PartState`] someone still holds.
    pub fn sweep(&mut self) {
        let kernel = self.kernel.as_mut();
        self.live.retain(|body| {
            let used = Arc::strong_count(body) > 1;
            if !used {
                kernel.release(body.kernel);
            }
            used
        });
    }

    /// How many kernel bodies the engine keeps alive.
    pub fn live_bodies(&self) -> usize {
        self.live.len()
    }
}

/// What of a feature decides its geometry: not its label or note.
fn digest(feature: &Feature) -> Key {
    let definition = serde_json::to_vec(&feature.definition).unwrap_or_default();
    hash(&[
        feature.id.as_str().as_bytes(),
        feature.feature_type.as_str().as_bytes(),
        &[u8::from(feature.suppressed)],
        &definition,
    ])
}
