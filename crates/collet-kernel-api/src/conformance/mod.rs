//! The conformance suite: tests any adapter runs against itself.
//!
//! An adapter crate adds one test:
//!
//! ```
//! use collet_kernel_api::{conformance, mock::MockKernel};
//! let report = conformance::run(&mut || Box::new(MockKernel::new()));
//! assert!(report.failed.is_empty(), "{report}");
//! ```
//!
//! Every case has a closed-form or invariant answer. A case runs when the adapter claims
//! everything the case needs and is skipped otherwise, so claiming less is always allowed. A
//! claimed operation that fails, or answers "unsupported", fails the case.
//!
//! Tiers: 1 sweeps, 2 booleans, 3 blends, 4 history, 5 exchange, 6 tessellation,
//! 7 robustness, 8 determinism.

mod blends;
mod booleans;
mod exchange_mesh;
mod full_round;
mod helpers;
mod history;
mod loft;
mod modify;
mod revolve;
mod robustness;
mod shell;
mod split;
mod sweep;
mod sweeps;

use std::fmt;

use crate::adapter::KernelAdapter;
use crate::caps::{Capabilities, HistoryLevel, Op};

/// What a case needs from an adapter in order to run.
#[derive(Debug, Clone, Copy, Default)]
pub struct Needs {
    /// Operations that must be supported.
    pub ops: &'static [Op],
    /// Operations whose history must be claimed, exact or derived.
    pub history: &'static [Op],
    /// Arcs and circles in profiles.
    pub arcs: bool,
    /// Holes in profiles.
    pub holes: bool,
    /// STEP import and export.
    pub step: bool,
    /// Mirror images through `transform`.
    pub mirror: bool,
}

impl Needs {
    /// Why `capabilities` cannot run this case, or `None` if it can.
    fn missing(&self, capabilities: &Capabilities) -> Option<String> {
        if let Some(op) = self.ops.iter().find(|op| !capabilities.supports(**op)) {
            return Some(format!("{op:?} is not supported"));
        }
        if let Some(op) = self
            .history
            .iter()
            .find(|op| capabilities.history(**op) == HistoryLevel::None)
        {
            return Some(format!("{op:?} reports no history"));
        }
        if self.arcs && !capabilities.profiles.arcs {
            return Some("arcs in profiles are not supported".to_owned());
        }
        if self.holes && !capabilities.profiles.holes {
            return Some("holes in profiles are not supported".to_owned());
        }
        if self.mirror && !capabilities.mirror {
            return Some("mirror images are not supported".to_owned());
        }
        let step = crate::adapter::ExchangeFormat::Step;
        if self.step
            && !(capabilities.import.contains(&step) && capabilities.export.contains(&step))
        {
            return Some("STEP import and export are not both supported".to_owned());
        }
        None
    }
}

/// The outcome of one case: `Err` says what was wrong.
pub type CaseResult = Result<(), String>;

/// One conformance case.
#[derive(Clone, Copy)]
pub struct Case {
    /// A unique name.
    pub name: &'static str,
    /// The tier, 1 to 8.
    pub tier: u8,
    /// What the adapter must claim for the case to run.
    pub needs: Needs,
    /// The test. It gets a fresh adapter.
    pub run: fn(&mut dyn KernelAdapter) -> CaseResult,
}

/// Every case, in tier order.
pub fn cases() -> Vec<Case> {
    let (revolve, revolve_history) = revolve::cases();
    let (sweep, sweep_history) = sweep::cases();
    let (loft, loft_history) = loft::cases();
    let (split, split_history) = split::cases();
    let (full_round, full_round_history) = full_round::cases();
    let mut all = sweeps::cases();
    all.extend(revolve);
    all.extend(sweep);
    all.extend(loft);
    all.extend(shell::cases());
    all.extend(booleans::cases());
    all.extend(split);
    all.extend(blends::cases());
    all.extend(full_round);
    all.extend(modify::cases());
    all.extend(history::cases());
    all.extend(full_round_history);
    all.extend(revolve_history);
    all.extend(sweep_history);
    all.extend(loft_history);
    all.extend(split_history);
    all.extend(exchange_mesh::cases());
    all.extend(robustness::cases());
    all
}

/// What a run found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The kernel's id and version.
    pub kernel: String,
    /// Names of the cases that passed.
    pub passed: Vec<&'static str>,
    /// Cases that did not run, with the capability that is missing.
    pub skipped: Vec<(&'static str, String)>,
    /// Cases that failed, with the reason.
    pub failed: Vec<(&'static str, String)>,
    /// How long each case that ran took, in case order.
    pub timings: Vec<(&'static str, std::time::Duration)>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "conformance of {}: {} passed, {} skipped, {} failed",
            self.kernel,
            self.passed.len(),
            self.skipped.len(),
            self.failed.len()
        )?;
        for (name, reason) in &self.failed {
            writeln!(f, "  FAILED  {name}: {reason}")?;
        }
        for (name, reason) in &self.skipped {
            writeln!(f, "  skipped {name}: {reason}")?;
        }
        Ok(())
    }
}

/// Runs every case against adapters made by `make` (a fresh one per case).
pub fn run(make: &mut dyn FnMut() -> Box<dyn KernelAdapter>) -> Report {
    let mut report = Report::default();
    for case in cases() {
        let mut adapter = make();
        if report.kernel.is_empty() {
            let info = adapter.info();
            report.kernel = format!("{} {}", info.id, info.version);
        }
        match case.needs.missing(adapter.capabilities()) {
            Some(reason) => report.skipped.push((case.name, reason)),
            None => {
                let started = std::time::Instant::now();
                let outcome = (case.run)(adapter.as_mut());
                report.timings.push((case.name, started.elapsed()));
                match outcome {
                    Ok(()) => report.passed.push(case.name),
                    Err(reason) => report.failed.push((case.name, reason)),
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockKernel;

    #[test]
    fn case_names_are_unique_and_tiers_are_in_order() {
        let cases = cases();
        let mut names: Vec<&str> = cases.iter().map(|c| c.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), cases.len());
        assert!(cases.windows(2).all(|w| w[0].tier <= w[1].tier));
        assert!(cases.iter().all(|c| (1..=8).contains(&c.tier)));
    }

    #[test]
    fn the_mock_passes_what_it_claims() {
        let report = run(&mut || Box::new(MockKernel::new()));
        assert!(report.failed.is_empty(), "{report}");
        // The mock claims little, but what it claims covers these tiers.
        for expected in [
            "box",
            "l-prism",
            "tilted-box",
            "two-areas",
            "history-extrude",
            "history-extrude-clockwise",
            "history-transform",
            "mesh-box",
            "mesh-l-prism",
            "bad-profiles",
            "stale-handles",
            "inputs-are-not-consumed",
            "same-call-same-topology",
            "native-round-trip",
        ] {
            assert!(
                report.passed.contains(&expected),
                "{expected} did not run\n{report}"
            );
        }
        assert!(
            report
                .skipped
                .iter()
                .any(|(name, _)| *name == "subtract-through")
        );
    }
}

/// The suite must catch a kernel that lies. Each fault below is a way a real adapter could be
/// wrong; each must fail the case that guards against it.
#[cfg(test)]
mod faults {
    use super::*;
    use crate::adapter::{BodyId, KResult, KernelInfo, MassProps, OpOutput, TessTol, Validity};
    use crate::geom::{Plane, Transform};
    use crate::history::{Change, Origin};
    use crate::mesh::Mesh;
    use crate::mock::MockKernel;
    use crate::profile::{Extent, Profile};
    use crate::topology::{FaceId, Topology};

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Fault {
        /// Two side faces swap the segments they claim to come from.
        SwappedTags,
        /// History by position: tags are replaced with 0, 1, 2, ...
        PositionalTags,
        /// The caps claim each other's end.
        SwappedCaps,
        /// A face is reported without an origin.
        MissingOrigin,
        /// A moved face claims to come from a different face.
        WrongInputFace,
        /// The volume is off by one part in a million.
        VolumeOff,
        /// One triangle is wound the wrong way.
        FlippedTriangle,
        /// One triangle is missing.
        MeshHole,
        /// A triangle is tagged with the wrong face.
        WrongTriangleFace,
        /// A bad profile is "repaired" silently instead of refused.
        AcceptsEmptyProfile,
        /// A released body still answers.
        ForgetsToRelease,
        /// Face numbering depends on how often the kernel was called.
        Nondeterministic,
        /// The input body is changed by an operation.
        MutatesInput,
    }

    struct Faulty {
        inner: MockKernel,
        fault: Fault,
        calls: std::cell::Cell<u32>,
        released: Vec<BodyId>,
    }

    impl KernelAdapter for Faulty {
        fn info(&self) -> KernelInfo {
            self.inner.info()
        }

        fn capabilities(&self) -> &Capabilities {
            self.inner.capabilities()
        }

        fn extrude(
            &mut self,
            profile: &Profile,
            plane: &Plane,
            extent: &Extent,
        ) -> KResult<OpOutput> {
            if self.fault == Fault::AcceptsEmptyProfile && profile.regions.is_empty() {
                return Ok(OpOutput::default());
            }
            let mut output = self.inner.extrude(profile, plane, extent)?;
            for body in &mut output.bodies {
                let faces = &mut body.history.faces;
                let sides = faces.len() - 2;
                match self.fault {
                    Fault::SwappedTags => faces.swap(0, 2),
                    Fault::PositionalTags => {
                        for (i, face) in faces.iter_mut().take(sides).enumerate() {
                            face.origins = vec![Origin::ProfileSegment {
                                tag: crate::EntityTag(i as u32),
                            }];
                        }
                    }
                    Fault::SwappedCaps => faces.swap(sides, sides + 1),
                    Fault::MissingOrigin => faces[1].origins.clear(),
                    _ => {}
                }
            }
            Ok(output)
        }

        fn transform(&mut self, body: BodyId, motion: &Transform) -> KResult<OpOutput> {
            let mut output = self.inner.transform(body, motion)?;
            if self.fault == Fault::WrongInputFace {
                let faces = &mut output.bodies[0].history.faces;
                faces[0].origins = vec![Origin::InputFace {
                    operand: 0,
                    face: FaceId(1),
                }];
                faces[1].origins = vec![Origin::InputFace {
                    operand: 0,
                    face: FaceId(0),
                }];
                faces[0].change = Change::Kept;
            }
            if self.fault == Fault::MutatesInput {
                // "Move in place": the input now is where the result is.
                let moved = output.bodies[0].id;
                let bytes = self.inner.save_native(moved)?;
                self.inner.release(body);
                let replacement = self.inner.load_native(&bytes)?;
                self.released.push(body);
                self.released.push(replacement);
            }
            Ok(output)
        }

        fn topology(&self, body: BodyId) -> KResult<Topology> {
            if self.fault == Fault::MutatesInput && self.released.first() == Some(&body) {
                return self.inner.topology(self.released[1]);
            }
            let mut topology = self.inner.topology(body)?;
            if self.fault == Fault::Nondeterministic {
                self.calls.set(self.calls.get() + 1);
                if self.calls.get().is_multiple_of(2) {
                    // Same body, faces listed in another order.
                    topology.faces.swap(0, 1);
                }
            }
            Ok(topology)
        }

        fn tessellate(&self, body: BodyId, tolerance: &TessTol) -> KResult<Mesh> {
            let mut mesh = self.inner.tessellate(body, tolerance)?;
            match self.fault {
                Fault::FlippedTriangle => mesh.triangles[0].swap(1, 2),
                Fault::MeshHole => {
                    mesh.triangles.pop();
                    mesh.triangle_face.pop();
                }
                Fault::WrongTriangleFace => {
                    let other = mesh.triangle_face[mesh.triangle_face.len() - 1];
                    mesh.triangle_face[0] = other;
                }
                _ => {}
            }
            Ok(mesh)
        }

        fn mass_properties(&self, body: BodyId) -> KResult<MassProps> {
            let mut mass = self.inner.mass_properties(body)?;
            if self.fault == Fault::VolumeOff {
                mass.volume *= 1.0 + 1e-6;
            }
            Ok(mass)
        }

        fn check(&self, body: BodyId) -> KResult<Validity> {
            self.inner.check(body)
        }

        fn save_native(&self, body: BodyId) -> KResult<Vec<u8>> {
            self.inner.save_native(body)
        }

        fn load_native(&mut self, bytes: &[u8]) -> KResult<BodyId> {
            self.inner.load_native(bytes)
        }

        fn release(&mut self, body: BodyId) {
            if self.fault != Fault::ForgetsToRelease {
                self.inner.release(body);
            }
        }
    }

    #[test]
    fn every_fault_is_caught_by_the_case_that_guards_it() {
        let expectations = [
            (Fault::SwappedTags, "history-extrude"),
            (Fault::PositionalTags, "history-extrude"),
            (Fault::SwappedCaps, "history-extrude"),
            (Fault::MissingOrigin, "history-extrude"),
            (Fault::WrongInputFace, "history-transform"),
            (Fault::VolumeOff, "box"),
            (Fault::FlippedTriangle, "mesh-box"),
            (Fault::MeshHole, "mesh-box"),
            (Fault::WrongTriangleFace, "mesh-l-prism"),
            (Fault::AcceptsEmptyProfile, "bad-profiles"),
            (Fault::ForgetsToRelease, "stale-handles"),
            (Fault::Nondeterministic, "same-call-same-topology"),
            (Fault::MutatesInput, "inputs-are-not-consumed"),
        ];
        for (fault, guard) in expectations {
            let report = run(&mut || {
                Box::new(Faulty {
                    inner: MockKernel::new(),
                    fault,
                    calls: std::cell::Cell::new(0),
                    released: Vec::new(),
                })
            });
            assert!(
                report.failed.iter().any(|(name, _)| *name == guard),
                "{fault:?} was not caught by `{guard}`\n{report}"
            );
        }
    }
}
