//! Patterns and mirrors of components (task 18-3). The copies are ordinary components with
//! their own ids, so that a mate can name one; the pattern says where they sit.

use std::collections::BTreeMap;

use collet_core::{ComponentId, PatternId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Pose, mul};
use crate::model::Object;

/// The most instances one pattern may make of one seed, the seed included.
const MAX_INSTANCES: u64 = 1000;

/// One direction of a linear pattern.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearStep {
    /// Direction in the assembly; its length does not matter.
    pub direction: [f64; 3],
    /// Distance between neighbours, in millimetres.
    pub spacing: f64,
    /// Instances in this direction, the seed included.
    pub count: u32,
}

/// Where the copies of a pattern sit, in the frame of the assembly.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PatternShape {
    /// In rows along one or two directions.
    Linear {
        /// The first direction.
        first: LinearStep,
        /// The second direction.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        second: Option<LinearStep>,
    },
    /// Around an axis.
    Circular {
        /// A point on the axis.
        point: [f64; 3],
        /// The direction of the axis.
        axis: [f64; 3],
        /// Instances, the seed included.
        count: u32,
        /// Degrees between neighbours, or over all instances with `equal`.
        angle: f64,
        /// Spread the instances evenly over `angle`.
        #[serde(default)]
        equal: bool,
    },
    /// One copy on the other side of a plane. The copy is the same part, turned so that the
    /// local axis `flip` points where its reflection would, about the middle of the part: it
    /// fills the mirror image of a part that is symmetric across that axis. An opposite-hand
    /// part needs the body mirrored.
    Mirror {
        /// A point on the plane.
        point: [f64; 3],
        /// The plane's normal.
        normal: [f64; 3],
        /// `0`, `1` or `2` for the local `x`, `y` or `z` axis.
        flip: u8,
    },
}

// Numbers are checked to be finite before they get into a document.
impl Eq for PatternShape {}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    v.map(|x| x / length)
}

fn check_direction(v: [f64; 3]) -> Result<(), String> {
    let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if length.is_finite() && length > 1e-9 {
        Ok(())
    } else {
        Err("a direction must be a non-zero vector".to_owned())
    }
}

fn finite(values: &[f64]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err("a pattern must hold finite numbers".to_owned())
    }
}

impl PatternShape {
    /// Refuses shapes that make no copy, too many, or copies on top of the seed.
    pub fn check(&self) -> Result<(), String> {
        let (total, _) = self.size();
        match self {
            Self::Linear { first, second } => {
                for step in std::iter::once(first).chain(second) {
                    finite(&[step.spacing])?;
                    check_direction(step.direction)?;
                    if step.count == 0 {
                        return Err("a count must be at least 1".to_owned());
                    }
                    if step.count > 1 && step.spacing.abs() < 1e-9 {
                        return Err("the spacing must not be zero".to_owned());
                    }
                }
            }
            Self::Circular {
                point, axis, angle, ..
            } => {
                finite(point)?;
                finite(&[*angle])?;
                check_direction(*axis)?;
                if angle.abs() < 1e-9 || angle.abs() > 360.0 {
                    return Err("the angle must be between 0 and 360 degrees".to_owned());
                }
            }
            Self::Mirror {
                point,
                normal,
                flip,
            } => {
                finite(point)?;
                check_direction(*normal)?;
                if *flip > 2 {
                    return Err("`flip` is 0, 1 or 2".to_owned());
                }
            }
        }
        if !(2..=MAX_INSTANCES).contains(&total) {
            return Err(format!(
                "a pattern makes 2 to {MAX_INSTANCES} instances; this makes {total}"
            ));
        }
        Ok(())
    }

    /// The number of instances, the seed included, and the two counts.
    fn size(&self) -> (u64, [u32; 2]) {
        let counts = match self {
            Self::Linear { first, second } => [first.count, second.map_or(1, |s| s.count)],
            Self::Circular { count, .. } => [*count, 1],
            Self::Mirror { .. } => [2, 1],
        };
        (u64::from(counts[0]) * u64::from(counts[1]), counts)
    }

    /// The place of every copy; `[0, 0]`, the seed itself, is left out.
    pub fn indices(&self) -> Vec<[u32; 2]> {
        let (_, [a, b]) = self.size();
        (0..a)
            .flat_map(|i| (0..b).map(move |j| [i, j]))
            .filter(|index| *index != [0, 0])
            .collect()
    }

    /// Where the copy at `index` of a seed at `seed` sits. `center` is the middle of the
    /// seed's own geometry, in its coordinates; only a mirror reads it.
    pub fn pose(&self, seed: &Pose, index: [u32; 2], center: [f64; 3]) -> Pose {
        match *self {
            Self::Linear { first, second } => {
                let mut position = seed.position;
                for (step, n) in [(Some(first), index[0]), (second, index[1])] {
                    let Some(step) = step else { continue };
                    let d = unit(step.direction);
                    for k in 0..3 {
                        position[k] += d[k] * step.spacing * f64::from(n);
                    }
                }
                Pose {
                    position,
                    rotation: seed.rotation,
                }
            }
            Self::Circular {
                point,
                axis,
                count,
                angle,
                equal,
            } => {
                let step = if !equal {
                    angle
                } else if (angle.abs() - 360.0).abs() < 1e-9 {
                    angle / f64::from(count)
                } else {
                    angle / f64::from(count.saturating_sub(1).max(1))
                };
                let half = (step * f64::from(index[0])).to_radians() / 2.0;
                let a = unit(axis);
                let (s, c) = half.sin_cos();
                let turn = [c, a[0] * s, a[1] * s, a[2] * s];
                let from = [0, 1, 2].map(|k| seed.position[k] - point[k]);
                let turned = Pose {
                    position: point,
                    rotation: turn,
                }
                .point(from);
                Pose {
                    position: turned,
                    rotation: mul(turn, seed.rotation),
                }
            }
            Self::Mirror {
                point,
                normal,
                flip,
            } => {
                let n = unit(normal);
                // The part is first turned over about its own middle, then the whole is
                // reflected. Turning over moves its origin by twice the middle's distance.
                let axis = usize::from(flip.min(2));
                let mut turned_over = [0.0; 3];
                turned_over[axis] = 2.0 * center[axis];
                let from = seed.point(turned_over);
                let off: f64 = (0..3).map(|k| (from[k] - point[k]) * n[k]).sum();
                let position = [0, 1, 2].map(|k| from[k] - 2.0 * off * n[k]);
                // A reflection is a half turn about its normal times -1, and the two -1s of
                // the plane and the local axis cancel.
                let mut local = [0.0; 4];
                local[1 + axis] = 1.0;
                let q = mul(mul([0.0, n[0], n[1], n[2]], seed.rotation), local);
                // `q` and `-q` turn alike; keep the one with w >= 0.
                let rotation = if q[0] < 0.0 { q.map(|v| -v) } else { q };
                Pose { position, rotation }
            }
        }
    }
}

/// What a pattern copy is a copy of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PatternCopy {
    /// The pattern that made it.
    #[schemars(with = "String")]
    pub pattern: PatternId,
    /// The component it follows.
    #[schemars(with = "String")]
    pub seed: ComponentId,
    /// Its place in the pattern.
    pub index: [u32; 2],
}

/// A point in a component's own coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Center(pub [f64; 3]);

// Points are checked to be finite before they get into a document.
impl Eq for Center {}

/// A pattern or mirror of components.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Pattern {
    /// Stable identity.
    #[schemars(with = "String")]
    pub id: PatternId,
    /// The label in the tree, such as `LinearPattern1`.
    pub name: String,
    /// Where the copies sit.
    pub shape: PatternShape,
    /// The components that are copied.
    #[schemars(with = "Vec<String>")]
    pub seeds: Vec<ComponentId>,
    /// Places left empty, as SolidWorks "instances to skip".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<[u32; 2]>,
    /// For a mirror, the middle of each seed's geometry, which the copy is turned over
    /// about; the seed's origin if a seed is not listed. Filled in by the application.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(with = "BTreeMap<String, Center>")]
    pub centers: BTreeMap<ComponentId, Center>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: Object,
}

impl Pattern {
    /// Where the copy of `seed` at `index` sits, the seed being at `pose`.
    pub fn copy_pose(&self, seed: &ComponentId, pose: &Pose, index: [u32; 2]) -> Pose {
        let center = self.centers.get(seed).map_or([0.0; 3], |c| c.0);
        self.shape.pose(pose, index, center)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> Pose {
        // Turned 90 degrees about z, at (10, 0, 0).
        let half = std::f64::consts::FRAC_PI_4;
        Pose {
            position: [10.0, 0.0, 0.0],
            rotation: [half.cos(), 0.0, 0.0, half.sin()],
        }
    }

    fn close(a: [f64; 3], b: [f64; 3]) {
        assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-9), "{a:?} != {b:?}");
    }

    #[test]
    fn a_circular_pattern_turns_the_copy_with_its_place() {
        let shape = PatternShape::Circular {
            point: [0.0; 3],
            axis: [0.0, 0.0, 5.0],
            count: 4,
            angle: 360.0,
            equal: true,
        };
        shape.check().expect("a valid shape");
        assert_eq!(shape.indices(), [[1, 0], [2, 0], [3, 0]]);
        let copy = shape.pose(&seed(), [1, 0], [0.0; 3]);
        close(copy.position, [0.0, 10.0, 0.0]);
        // The local x axis pointed along y; a quarter turn later it points along -x.
        close(copy.point([1.0, 0.0, 0.0]), [-1.0, 10.0, 0.0]);
    }

    #[test]
    fn a_mirrored_copy_reflects_every_axis_but_the_flipped_one() {
        let shape = PatternShape::Mirror {
            point: [2.0, 0.0, 0.0],
            normal: [3.0, 0.0, 0.0],
            flip: 2,
        };
        let copy = shape.pose(&seed(), [1, 0], [0.0; 3]);
        close(copy.position, [-6.0, 0.0, 0.0]);
        copy.check().expect("a proper rotation");
        let at = |p| {
            let q = copy.point(p);
            [0, 1, 2].map(|k| q[k] - copy.position[k])
        };
        // Seed axes: x -> y, y -> -x, z -> z; reflected across x: y, x, z; then z is flipped.
        close(at([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
        close(at([0.0, 1.0, 0.0]), [1.0, 0.0, 0.0]);
        close(at([0.0, 0.0, 1.0]), [0.0, 0.0, -1.0]);
    }

    #[test]
    fn a_mirrored_copy_of_an_off_centre_part_fills_the_mirror_image() {
        // A 20 x 20 x 8 block with its corner on its origin, placed at (10, 10, 5).
        let shape = PatternShape::Mirror {
            point: [0.0; 3],
            normal: [1.0, 0.0, 0.0],
            flip: 0,
        };
        let seed = Pose {
            position: [10.0, 10.0, 5.0],
            ..Pose::default()
        };
        let copy = shape.pose(&seed, [1, 0], [10.0, 10.0, 4.0]);
        close(copy.position, [-30.0, 10.0, 5.0]);
        close(copy.point([20.0, 20.0, 8.0]), [-10.0, 30.0, 13.0]);
    }

    #[test]
    fn shapes_that_make_no_copy_or_too_many_are_refused() {
        let line = |count, spacing| PatternShape::Linear {
            first: LinearStep {
                direction: [1.0, 0.0, 0.0],
                spacing,
                count,
            },
            second: None,
        };
        assert!(line(1, 5.0).check().is_err());
        assert!(line(3, 0.0).check().is_err());
        assert!(line(1001, 5.0).check().is_err());
        line(3, -5.0).check().expect("backwards is allowed");
    }
}
