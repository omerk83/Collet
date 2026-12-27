//! Assembly mass properties (18-4): each part's, moved to where its copies stand and summed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;

use collet_commands::BusError;
use serde_json::Value;

use super::super::Session;
use super::super::solve::transform_of;
use super::gather::{self, Copies, Key, Leaf};
use super::{MassParams, MassResult};
use crate::modeling::Modeler;

pub(in crate::session) struct Job {
    copies: Copies,
    include_hidden: bool,
}

impl Job {
    /// Every visible copy of `copies`.
    pub(in crate::session) fn visible(copies: Copies) -> Self {
        Job {
            copies,
            include_hidden: false,
        }
    }
}

impl Session {
    pub(super) fn mass_job(&self, params: MassParams) -> Result<Job, BusError> {
        let assembly = self.checked_assembly(params.assembly)?;
        Ok(Job {
            copies: self.part_copies(&assembly)?,
            include_hidden: params.include_hidden,
        })
    }
}

/// Mass properties of one part, in its own coordinates.
struct Own {
    volume: f64,
    area: f64,
    mass: f64,
    centre: [f64; 3],
    /// About the centre of mass, `[xx, yy, zz, xy, xz, yz]`.
    inertia: [f64; 6],
    materials: Vec<String>,
}

fn own(value: &Value) -> Option<Own> {
    let number = |key: &str| value[key].as_f64();
    let list = |key: &str| -> Option<Vec<f64>> {
        value[key].as_array()?.iter().map(Value::as_f64).collect()
    };
    Some(Own {
        volume: number("volume")?,
        area: number("area")?,
        mass: number("mass")?,
        centre: list("centre_of_mass")?.try_into().ok()?,
        inertia: list("inertia_at_centre")?.try_into().ok()?,
        materials: value["materials"]
            .as_array()?
            .iter()
            .filter_map(|m| m.as_str().map(str::to_owned))
            .collect(),
    })
}

/// `R I R^T` for a symmetric tensor given as `[xx, yy, zz, xy, xz, yz]`.
fn turned(r: &[[f64; 3]; 3], t: [f64; 6]) -> [f64; 6] {
    let m = [[t[0], t[3], t[4]], [t[3], t[1], t[5]], [t[4], t[5], t[2]]];
    let out = |i: usize, j: usize| {
        (0..3)
            .flat_map(|k| (0..3).map(move |l| (k, l)))
            .map(|(k, l)| r[i][k] * m[k][l] * r[j][l])
            .sum::<f64>()
    };
    [
        out(0, 0),
        out(1, 1),
        out(2, 2),
        out(0, 1),
        out(0, 2),
        out(1, 2),
    ]
}

/// What a mass `m` at `c` adds to a tensor about the origin.
fn at_point(m: f64, c: [f64; 3]) -> [f64; 6] {
    let [x, y, z] = c;
    [
        m * (y * y + z * z),
        m * (x * x + z * z),
        m * (x * x + y * y),
        -m * x * y,
        -m * x * z,
        -m * y * z,
    ]
}

impl Job {
    pub(in crate::session) fn run(
        &self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<MassResult, String> {
        let mut result = MassResult {
            skipped: self.copies.skipped.clone(),
            inertia_terms: ["xx", "yy", "zz", "xy", "xz", "yz"]
                .map(str::to_owned)
                .to_vec(),
            ..MassResult::default()
        };
        let mut by_key: BTreeMap<&Key, Vec<&Leaf>> = BTreeMap::new();
        for leaf in &self.copies.leaves {
            if leaf.hidden && !self.include_hidden {
                continue;
            }
            by_key.entry(&leaf.key).or_default().push(leaf);
        }
        let mut materials = BTreeSet::new();
        let mut first = [0.0; 3];
        let mut origin = [0.0; 6];
        for (key, leaves) in by_key {
            gather::cancelled(cancel)?;
            // A layout holds sketches alone: it has no mass, so nothing is left out.
            let sketches_only = leaves[0].project.part(&key.part).is_some_and(|part| {
                part.features
                    .iter()
                    .all(|f| collet_doc::is_sketch(&f.feature_type.0))
            });
            if sketches_only {
                continue;
            }
            let built = gather::build(modeler, &leaves[0].project, key);
            let (snapshot, states) = (&built.0, &built.1);
            let project = snapshot.effective_project();
            let found = project
                .part(&key.part)
                .zip(states.iter().find(|s| s.part == key.part))
                .and_then(|(part, state)| own(&modeler.mass_properties(part, state, None)?));
            let Some(found) = found else {
                for leaf in leaves {
                    result.skipped.push(format!(
                        "`{}` has no solid body, or the kernel cannot measure it",
                        leaf.copy.name
                    ));
                }
                continue;
            };
            materials.extend(found.materials.iter().cloned());
            for leaf in leaves {
                let motion = transform_of(&leaf.pose);
                let centre = motion.point(found.centre);
                let moved = turned(&motion.rotation, found.inertia);
                let shift = at_point(found.mass, centre);
                for i in 0..6 {
                    origin[i] += moved[i] + shift[i];
                }
                for i in 0..3 {
                    first[i] += found.mass * centre[i];
                }
                result.volume += found.volume;
                result.area += found.area;
                result.mass += found.mass;
                result.parts += 1;
            }
        }
        if result.mass <= 0.0 {
            let mut why = result.skipped.join("; ");
            if why.is_empty() {
                why = "the assembly has no visible parts".to_owned();
            }
            return Err(format!("nothing to weigh: {why}"));
        }
        result.centre_of_mass = first.map(|f| f / result.mass);
        let shift = at_point(result.mass, result.centre_of_mass);
        result.inertia_at_origin = origin;
        result.inertia_at_centre = std::array::from_fn(|i| origin[i] - shift[i]);
        result.density = result.mass / result.volume * 1e3;
        result.materials = materials.into_iter().collect();
        Ok(result)
    }
}
