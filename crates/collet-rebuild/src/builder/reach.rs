//! How far ahead the material goes: hole "up to next".

use collet_kernel_api::geom::{dot, sub};
use collet_kernel_api::{BoolOp, P3, TessTol};

use super::{Builder, Slot};
use crate::api::{BodyRef, FeatureError};

impl Builder<'_> {
    /// [`crate::api::ModelingApi::first_stretch`].
    pub(super) fn stretch_ahead(
        &mut self,
        probe: BodyRef,
        mut origin: P3,
        mut along: [f64; 3],
    ) -> Result<Option<(f64, Option<f64>)>, FeatureError> {
        self.check_cancelled()?;
        // In a pattern's copy the probe has already been moved; its frame moves with it.
        if let Some((motion, _)) = &self.replay {
            origin = motion.point(origin);
            along = motion.direction(along);
        }
        let (probe, _, _) = self.parts_of(probe)?;
        let tolerance = TessTol {
            linear: 0.01,
            angular: 0.1,
        };
        let failed = |e: collet_kernel_api::KernelError| FeatureError::kernel(e.to_string());
        let mut stretches = Vec::new();
        for body in self.part.clone() {
            let Slot::Part(target) = self.slot(body)? else {
                continue;
            };
            let target = target.kernel;
            let out = self
                .site
                .kernel
                .boolean(BoolOp::Intersect, probe, &[target])
                .map_err(failed)?;
            self.created.extend(out.bodies.iter().map(|b| b.id));
            for piece in out.bodies {
                let mesh = self
                    .site
                    .kernel
                    .tessellate(piece.id, &tolerance)
                    .map_err(failed)?;
                let mut range = (f64::INFINITY, f64::NEG_INFINITY);
                for p in &mesh.positions {
                    let t = dot(sub(*p, origin), along);
                    range = (range.0.min(t), range.1.max(t));
                }
                // A piece wholly behind the start is not ahead of the hole.
                if range.1 > 1e-6 {
                    stretches.push(range);
                }
            }
        }
        stretches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // Pieces of different bodies that overlap or touch are one wall.
        let mut ahead = stretches.into_iter();
        let Some((_, mut end)) = ahead.next() else {
            return Ok(None);
        };
        for (start, stop) in ahead {
            if start > end + 1e-6 {
                return Ok(Some((end, Some(start))));
            }
            end = end.max(stop);
        }
        Ok(Some((end, None)))
    }
}
