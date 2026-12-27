//! Sheet metal: how much material a bend takes, and what a flat pattern is (ADR-0069).
//!
//! A bend of angle `a` (the angle the material turns through, so a plain right-angle flange is
//! `π/2`), inside radius `r` and thickness `t` takes a strip of flat material `allowance` long.

use std::f64::consts::PI;

use crate::geom::P2;
use crate::project::FlatCurve;
use crate::topology::{EdgeId, FaceId};

/// How the flat length of a bend is worked out, as the shop states it.
#[derive(Debug, Clone, PartialEq)]
pub enum BendRule {
    /// The neutral line lies `k * t` from the inside face, `0 <= k <= 1`.
    KFactor(f64),
    /// The strip is this long, whatever the bend.
    Allowance(f64),
    /// What is taken off the sum of the two outside flange lengths (up to the sharp corner).
    Deduction(f64),
    /// A shop table. A bend that is not in it is refused; nothing is interpolated.
    Table(Vec<BendRow>),
}

/// One line of a bend table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BendRow {
    /// Material thickness, mm.
    pub thickness: f64,
    /// Inside radius, mm.
    pub radius: f64,
    /// Bend angle, radians.
    pub angle: f64,
    /// Bend allowance, mm.
    pub allowance: f64,
}

/// Why a rule gives no length for a bend.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum BendError {
    /// A thickness, radius, angle or rule value that cannot be.
    #[error("the bend or its rule has a value out of range")]
    OutOfRange,
    /// The table has no line for this thickness, radius and angle.
    #[error("the bend table has no line for this thickness, radius and angle")]
    NotInTable,
    /// A bend deduction is measured to the sharp corner, which a 180 degree bend does not have.
    #[error("a bend deduction cannot describe a bend of 180 degrees or more")]
    NoCorner,
}

/// Table values match to this.
const SAME: f64 = 1e-6;

impl BendRule {
    /// The flat length of one bend. `angle` is in radians and positive whichever way it turns.
    pub fn allowance(&self, thickness: f64, radius: f64, angle: f64) -> Result<f64, BendError> {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if !(positive(thickness) && positive(angle) && radius.is_finite() && radius >= 0.0) {
            return Err(BendError::OutOfRange);
        }
        let length = match self {
            BendRule::KFactor(k) => {
                if !(0.0..=1.0).contains(k) {
                    return Err(BendError::OutOfRange);
                }
                angle * (radius + k * thickness)
            }
            BendRule::Allowance(a) => *a,
            BendRule::Deduction(d) => {
                if angle >= PI - SAME {
                    return Err(BendError::NoCorner);
                }
                2.0 * (radius + thickness) * (angle / 2.0).tan() - d
            }
            BendRule::Table(rows) => {
                rows.iter()
                    .find(|row| {
                        (row.thickness - thickness).abs() < SAME
                            && (row.radius - radius).abs() < SAME
                            && (row.angle - angle).abs() < SAME
                    })
                    .ok_or(BendError::NotInTable)?
                    .allowance
            }
        };
        if positive(length) {
            Ok(length)
        } else {
            Err(BendError::OutOfRange)
        }
    }
}

/// Which boundary of the flat blank a line is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlatBoundary {
    /// The outline of the blank.
    Outline,
    /// A hole or cut-out inside it.
    Hole,
}

/// One line of a flat pattern's cut boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatEdge {
    /// Its shape, running with the material on its left, so that Green's theorem over all the
    /// lines gives the area of the blank. A curve that crosses a bend at a slant comes as a
    /// polyline.
    pub curve: FlatCurve,
    /// The edge of the body it came from.
    pub source: EdgeId,
    /// Outline or hole.
    pub boundary: FlatBoundary,
}

/// One bend of a flat pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatBend {
    /// The cylindrical face of the body, on the side the pattern was made from.
    pub face: FaceId,
    /// Bend angle in radians. Positive folds towards the side the pattern is seen from.
    pub angle: f64,
    /// Inside radius, mm.
    pub radius: f64,
    /// Flat length taken by the bend, mm.
    pub allowance: f64,
    /// The bend's centre line in the flat.
    pub line: [P2; 2],
}

/// A sheet body laid flat, seen from the side of the face it was made from, which lies in place
/// around the origin.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatPattern {
    /// Material thickness, mm.
    pub thickness: f64,
    /// The cut boundary, in no particular order.
    pub edges: Vec<FlatEdge>,
    /// The bends, in no particular order.
    pub bends: Vec<FlatBend>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-12, "{a} != {b}");
    }

    #[test]
    fn each_rule_against_its_formula() {
        let right = PI / 2.0;
        near(
            BendRule::KFactor(0.44).allowance(2.0, 3.0, right).unwrap(),
            right * 3.88,
        );
        near(
            BendRule::Allowance(6.1).allowance(2.0, 3.0, right).unwrap(),
            6.1,
        );
        // At 90 degrees the setback is r + t on each side.
        near(
            BendRule::Deduction(3.9).allowance(2.0, 3.0, right).unwrap(),
            10.0 - 3.9,
        );
    }

    #[test]
    fn a_table_is_exact_or_refused() {
        let table = BendRule::Table(vec![BendRow {
            thickness: 2.0,
            radius: 3.0,
            angle: PI / 2.0,
            allowance: 6.0,
        }]);
        near(table.allowance(2.0, 3.0, PI / 2.0).unwrap(), 6.0);
        assert_eq!(
            table.allowance(2.0, 4.0, PI / 2.0),
            Err(BendError::NotInTable)
        );
    }

    #[test]
    fn what_cannot_be_is_refused() {
        assert_eq!(
            BendRule::Deduction(1.0).allowance(2.0, 3.0, PI),
            Err(BendError::NoCorner)
        );
        assert_eq!(
            BendRule::KFactor(1.5).allowance(2.0, 3.0, 1.0),
            Err(BendError::OutOfRange)
        );
        // A deduction larger than the two setbacks would give a strip of negative length.
        assert_eq!(
            BendRule::Deduction(20.0).allowance(2.0, 3.0, PI / 2.0),
            Err(BendError::OutOfRange)
        );
    }
}
