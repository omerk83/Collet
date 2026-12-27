//! Moving a component by hand: the mates are read once when the drag starts, and each step
//! after that only solves, so no step asks the kernel anything.

use std::collections::BTreeMap;

use collet_core::{ComponentId, DocId};
use collet_doc::Pose;
use collet_kernel_api::geom::{P3, Transform};
use collet_mate::{MateStatus, Solution, drag, solve, solve_from};

use serde_json::Value;

use super::Session;
use super::solve::{Built, Prepared, transform_of};
use crate::pose_of;

/// Where a drag has brought the assembly.
#[derive(Debug, Clone, Default)]
pub struct Motion {
    /// Where every part copy is now, by the chain of component ids down to it.
    pub copies: BTreeMap<Vec<ComponentId>, Pose>,
    /// The components that have moved since the start, as `component.move` takes them.
    pub poses: BTreeMap<ComponentId, Pose>,
    /// The same inside flexible sub-assemblies.
    pub inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

/// What a mate command would do, for showing it before it is run.
#[derive(Debug, Clone, Default)]
pub struct MatePreview {
    /// Where every part copy would be.
    pub copies: BTreeMap<Vec<ComponentId>, Pose>,
    /// False if the mate could not be met.
    pub holds: bool,
}

/// An assembly's mates, ready to be moved by hand.
pub struct Mechanism {
    built: Built,
    /// The poses at the start, to tell what moved.
    start: Vec<Transform>,
    /// Where the bodies are now.
    now: Solution,
}

/// Where a mechanism stands, to go back to.
pub(super) struct Held {
    poses: Vec<Transform>,
    now: Solution,
}

/// `p` in the coordinates of the body at `t`.
fn inside(t: &Transform, p: P3) -> P3 {
    let d = [0, 1, 2].map(|i| p[i] - t.translation[i]);
    [0, 1, 2].map(|i| (0..3).map(|j| t.rotation[j][i] * d[j]).sum())
}

impl Mechanism {
    /// Solves `built` where it stands.
    fn new(built: Built) -> Mechanism {
        let now = solve(&built.problem);
        let start = built.problem.bodies.iter().map(|b| b.pose).collect();
        let mut mechanism = Mechanism {
            built,
            start,
            now: now.clone(),
        };
        mechanism.step(now);
        mechanism
    }

    fn body(&self, copy: &[ComponentId]) -> Option<usize> {
        self.built.leaves.get(copy).map(|leaf| leaf.body)
    }

    /// True if the part copy at `copy` can be moved at all.
    pub fn movable(&self, copy: &[ComponentId]) -> bool {
        self.body(copy).is_some_and(|body| {
            !self.built.problem.bodies[body].fixed
                && self.now.bodies[body] == collet_mate::BodyState::Under
        })
    }

    /// The point of the part copy at `copy` that is at `at` now, in coordinates that move
    /// with it: what [`Mechanism::drag`] takes.
    pub fn grab(&self, copy: &[ComponentId], at: P3) -> Option<P3> {
        let body = self.body(copy)?;
        Some(inside(&self.now.poses[body], at))
    }

    /// Where the point `grabbed` of the copy is now.
    pub fn at(&self, copy: &[ComponentId], grabbed: P3) -> Option<P3> {
        Some(self.now.poses[self.body(copy)?].point(grabbed))
    }

    pub(super) fn held(&self) -> Held {
        Held {
            poses: self.built.problem.bodies.iter().map(|b| b.pose).collect(),
            now: self.now.clone(),
        }
    }

    pub(super) fn restore(&mut self, held: &Held) {
        for (body, pose) in self.built.problem.bodies.iter_mut().zip(&held.poses) {
            body.pose = *pose;
        }
        self.now = held.now.clone();
    }

    fn step(&mut self, solution: Solution) {
        for (body, pose) in self.built.problem.bodies.iter_mut().zip(&solution.poses) {
            body.pose = *pose;
        }
        self.now = solution;
    }

    /// Drags the grabbed point of the copy toward `target`, as far as the mates allow.
    pub fn drag(&mut self, copy: &[ComponentId], grabbed: P3, target: P3) -> Motion {
        if let Some(body) = self.body(copy) {
            let solution = drag(&self.built.problem, body, grabbed, target);
            self.step(solution);
        }
        self.motion()
    }

    /// Turns the copy by `angle` radians about `axis` through the grabbed point, as far as
    /// the mates allow.
    pub fn turn(&mut self, copy: &[ComponentId], grabbed: P3, axis: P3, angle: f64) -> Motion {
        if let Some(body) = self.body(copy)
            && self.movable(copy)
        {
            let old = self.built.problem.bodies[body].pose;
            let centre = old.point(grabbed);
            let half = angle / 2.0;
            let length = axis.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
            let q = [
                half.cos(),
                axis[0] / length * half.sin(),
                axis[1] / length * half.sin(),
                axis[2] / length * half.sin(),
            ];
            let turn = transform_of(&Pose {
                position: [0.0; 3],
                rotation: q,
            });
            let rotation = [0, 1, 2].map(|i| {
                [0, 1, 2].map(|j| {
                    (0..3)
                        .map(|k| turn.rotation[i][k] * old.rotation[k][j])
                        .sum()
                })
            });
            let arm = turn.direction([0, 1, 2].map(|i| old.translation[i] - centre[i]));
            let before: Vec<Transform> = self.built.problem.bodies.iter().map(|b| b.pose).collect();
            let mut problem = self.built.problem.clone();
            problem.bodies[body].pose = Transform {
                rotation,
                translation: [0, 1, 2].map(|i| centre[i] + arm[i]),
            };
            // Hold the turned part first, so that what is geared to it does the following.
            problem.bodies[body].fixed = true;
            let held = solve_from(&problem, &before);
            problem.bodies[body].fixed = false;
            let mut solution = if held.solved() {
                for (body, pose) in problem.bodies.iter_mut().zip(&held.poses) {
                    body.pose = *pose;
                }
                solve(&problem)
            } else {
                solve_from(&problem, &before)
            };
            // The solver compares with the turned start; what moved is told against the last.
            solution.moved.fill(true);
            if solution.solved() {
                self.step(solution);
            }
        }
        self.motion()
    }

    /// Where everything is now.
    pub fn motion(&self) -> Motion {
        let mut solution = self.now.clone();
        solution.moved = self
            .start
            .iter()
            .zip(&solution.poses)
            .map(|(a, b)| {
                let (a, b) = (pose_of(a), pose_of(b));
                let off = |x: &[f64], y: &[f64]| x.iter().zip(y).any(|(x, y)| (x - y).abs() > 1e-9);
                off(&a.position, &b.position) || off(&a.rotation, &b.rotation)
            })
            .collect();
        let (poses, inner) = self.built.changes(&solution);
        let copies = self
            .built
            .leaves
            .iter()
            .map(|(path, leaf)| {
                let body = pose_of(&self.now.poses[leaf.body]);
                (path.clone(), body.then_inside(&pose_of(&leaf.local)))
            })
            .collect();
        Motion {
            copies,
            poses,
            inner,
        }
    }
}

impl Session {
    /// The mates of `assembly` as the working copy has them, to move its components by hand.
    /// This reads part geometry, so it is not for while a worker holds the kernel.
    pub fn assembly_mechanism(&mut self, assembly: &DocId) -> Option<Mechanism> {
        let snapshot = self.bus.working().clone();
        let prepared = self.problem_of(&snapshot, assembly)?;
        Some(Mechanism::new(prepared.built))
    }

    /// What `command` (`mate.add` or `mate.edit`) with `params` would do to `assembly`,
    /// without doing it. Reads part geometry, as [`Session::assembly_mechanism`] does.
    pub fn assembly_preview(
        &mut self,
        assembly: &DocId,
        command: &str,
        params: Value,
    ) -> Result<MatePreview, String> {
        let edited = params
            .get("mate")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let params = self
            .solve_params(command, params)
            .map_err(|e| e.to_string())?;
        let next = self
            .bus
            .preview(command, params)
            .map_err(|e| e.to_string())?;
        let Prepared {
            built,
            assembly: found,
            solved_mates,
            ..
        } = self
            .problem_of(&next, assembly)
            .ok_or_else(|| "the assembly is not there".to_owned())?;
        // A new mate is the last one.
        let id = found
            .mates
            .iter()
            .find(|m| edited.as_deref() == Some(m.id.as_str()))
            .or_else(|| found.mates.last())
            .map(|m| m.id.clone());
        let index = solved_mates
            .iter()
            .find(|(_, m)| Some(m) == id.as_ref())
            .map(|(i, _)| *i);
        let mechanism = Mechanism::new(built);
        let holds = index.is_some_and(|i| {
            matches!(
                mechanism.now.mates.get(i),
                Some(MateStatus::Satisfied | MateStatus::Redundant)
            )
        });
        Ok(MatePreview {
            copies: mechanism.motion().copies,
            holds,
        })
    }
}
