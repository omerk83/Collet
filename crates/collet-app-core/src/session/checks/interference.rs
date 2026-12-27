//! Interference and clearance (18-1), as SolidWorks' Interference Detection: every pair of
//! part copies, compared on their exact shapes. Bodies of one copy are not compared with each
//! other.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use collet_commands::BusError;
use collet_core::ComponentId;
use collet_kernel_api::geom::P3;
use collet_kernel_api::{BodyId, BoolOp, Item, KernelAdapter};

use super::super::Session;
use super::super::solve::transform_of;
use super::gather::{self, Copies, Key, Leaf};
use super::{InterferenceParams, InterferenceResult, Near, Overlap, rejected};
use crate::modeling::Modeler;

/// Bodies nearer than this touch, mm.
const TOUCH: f64 = 1e-6;
/// Shared volume below this is contact, not interference, mm3.
const VOLUME: f64 = 1e-6;

pub(super) struct Job {
    copies: Copies,
    /// Components to check; empty for all.
    chosen: Vec<ComponentId>,
    clearance: Option<f64>,
    coincidence: bool,
}

impl Session {
    pub(super) fn interference_job(&self, params: InterferenceParams) -> Result<Job, BusError> {
        if let Some(c) = params.clearance
            && !(c.is_finite() && c > 0.0)
        {
            return Err(rejected("`clearance` must be above zero"));
        }
        let assembly = self.checked_assembly(params.assembly)?;
        let copies = self.part_copies(&assembly)?;
        for wanted in &params.components {
            if !copies
                .leaves
                .iter()
                .any(|l| l.copy.component.contains(wanted))
            {
                return Err(rejected(format!(
                    "there is no component `{wanted}` to check"
                )));
            }
        }
        Ok(Job {
            copies,
            chosen: params.components,
            clearance: params.clearance,
            coincidence: params.coincidence,
        })
    }
}

/// A body of one copy, moved to where the copy stands.
struct Solid {
    id: BodyId,
    bounds: Option<(P3, P3)>,
}

fn apart(a: &Option<(P3, P3)>, b: &Option<(P3, P3)>, gap: f64) -> bool {
    match (a, b) {
        (Some((al, ah)), Some((bl, bh))) => {
            (0..3).any(|i| al[i] - bh[i] > gap || bl[i] - ah[i] > gap)
        }
        _ => false,
    }
}

/// What two copies have to do with each other.
#[derive(Default)]
struct Pair {
    volume: f64,
    moment: [f64; 3],
    min: Option<P3>,
    max: Option<P3>,
    nearest: Option<(f64, P3, P3)>,
}

impl Pair {
    fn overlap(
        &mut self,
        kernel: &mut dyn KernelAdapter,
        a: BodyId,
        b: BodyId,
    ) -> Result<(), String> {
        let out = kernel
            .boolean(BoolOp::Intersect, a, &[b])
            .map_err(|e| e.to_string())?;
        let mut failed = None;
        for body in &out.bodies {
            match kernel.mass_properties(body.id) {
                Ok(mass) if mass.volume > VOLUME => {
                    self.volume += mass.volume;
                    for i in 0..3 {
                        self.moment[i] += mass.volume * mass.centroid[i];
                    }
                    if let Ok((low, high)) = kernel.bounds(body.id) {
                        self.min = Some(
                            self.min
                                .map_or(low, |m| std::array::from_fn(|i| m[i].min(low[i]))),
                        );
                        self.max = Some(
                            self.max
                                .map_or(high, |m| std::array::from_fn(|i| m[i].max(high[i]))),
                        );
                    }
                }
                Ok(_) => {}
                Err(e) => failed = Some(e.to_string()),
            }
            kernel.release(body.id);
        }
        failed.map_or(Ok(()), Err)
    }
}

impl Job {
    pub(super) fn run(
        self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<InterferenceResult, String> {
        let mut result = InterferenceResult {
            skipped: self.copies.skipped.clone(),
            checked: self.copies.leaves.len(),
            ..InterferenceResult::default()
        };
        let mut solids: Vec<Vec<Solid>> =
            (0..self.copies.leaves.len()).map(|_| Vec::new()).collect();
        let outcome = self.place(modeler, cancel, &mut solids, &mut result);
        let outcome = outcome.and_then(|()| self.compare(modeler, cancel, &solids, &mut result));
        for solid in solids.iter().flatten() {
            modeler.kernel_mut().release(solid.id);
        }
        outcome.map(|()| result)
    }

    /// Builds each part once and places a copy of its bodies for every place it stands.
    fn place(
        &self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
        solids: &mut [Vec<Solid>],
        result: &mut InterferenceResult,
    ) -> Result<(), String> {
        let mut by_key: BTreeMap<&Key, Vec<(usize, &Leaf)>> = BTreeMap::new();
        for (i, leaf) in self.copies.leaves.iter().enumerate() {
            by_key.entry(&leaf.key).or_default().push((i, leaf));
        }
        for (key, leaves) in by_key {
            gather::cancelled(cancel)?;
            let built = gather::build(modeler, &leaves[0].1.project, key);
            let states = &built.1;
            let bodies: Vec<BodyId> = states
                .iter()
                .filter(|s| s.part == key.part)
                .flat_map(|s| s.bodies().iter().map(|b| b.kernel))
                .collect();
            let clean = states
                .iter()
                .filter(|s| s.part == key.part)
                .all(|s| s.is_clean());
            for (i, leaf) in leaves {
                if !clean {
                    result.skipped.push(format!(
                        "`{}` has features that do not build",
                        leaf.copy.name
                    ));
                }
                let motion = transform_of(&leaf.pose);
                for id in &bodies {
                    let kernel = modeler.kernel_mut();
                    match kernel.transform(*id, &motion) {
                        Ok(out) => {
                            for made in out.bodies {
                                let bounds = kernel.bounds(made.id).ok();
                                solids[i].push(Solid {
                                    id: made.id,
                                    bounds,
                                });
                            }
                        }
                        Err(e) => result
                            .skipped
                            .push(format!("`{}` could not be placed: {e}", leaf.copy.name)),
                    }
                }
            }
        }
        Ok(())
    }

    fn selected(&self, leaf: &Leaf) -> bool {
        self.chosen.iter().any(|c| leaf.copy.component.contains(c))
    }

    fn compare(
        &self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
        solids: &[Vec<Solid>],
        result: &mut InterferenceResult,
    ) -> Result<(), String> {
        let leaves = &self.copies.leaves;
        let gap = self.clearance.unwrap_or(0.0) + TOUCH;
        for i in 0..leaves.len() {
            for j in i + 1..leaves.len() {
                let (a, b) = (&leaves[i], &leaves[j]);
                let wanted = match self.chosen.len() {
                    0 => true,
                    1 => self.selected(a) != self.selected(b),
                    _ => self.selected(a) && self.selected(b),
                };
                if !wanted {
                    continue;
                }
                let mut pair = Pair::default();
                for x in &solids[i] {
                    for y in &solids[j] {
                        if apart(&x.bounds, &y.bounds, gap) {
                            continue;
                        }
                        gather::cancelled(cancel)?;
                        let kernel = modeler.kernel_mut();
                        let found = match kernel.distance((x.id, Item::Body), (y.id, Item::Body)) {
                            Ok(found) => found,
                            Err(e) => {
                                result.skipped.push(format!(
                                    "`{}` and `{}` could not be compared: {e}",
                                    a.copy.name, b.copy.name
                                ));
                                continue;
                            }
                        };
                        if pair.nearest.is_none_or(|(d, _, _)| found.value < d) {
                            pair.nearest = Some((found.value, found.a, found.b));
                        }
                        if found.value <= TOUCH
                            && let Err(e) = pair.overlap(kernel, x.id, y.id)
                        {
                            result.skipped.push(format!(
                                "`{}` and `{}` touch but their overlap could not be measured: {e}",
                                a.copy.name, b.copy.name
                            ));
                        }
                    }
                }
                if pair.volume > VOLUME {
                    let centre = pair.moment.map(|m| m / pair.volume);
                    result.interferences.push(Overlap {
                        a: a.copy.clone(),
                        b: b.copy.clone(),
                        volume: pair.volume,
                        centre,
                        min: pair.min.unwrap_or(centre),
                        max: pair.max.unwrap_or(centre),
                    });
                    continue;
                }
                let Some((distance, point_a, point_b)) = pair.nearest else {
                    continue;
                };
                let near = Near {
                    a: a.copy.clone(),
                    b: b.copy.clone(),
                    distance: if distance <= TOUCH { 0.0 } else { distance },
                    point_a,
                    point_b,
                };
                if distance <= TOUCH && self.coincidence {
                    result.coincidences.push(near.clone());
                }
                if self.clearance.is_some_and(|c| distance <= c + TOUCH) {
                    result.clearances.push(near);
                }
            }
        }
        Ok(())
    }
}
