//! `print.check` and `print.slice_estimate` (ADR-0043): is the part printable, and what does
//! the print cost.

mod material;
mod mesh;

use std::path::{Path, PathBuf};
use std::time::Duration;

use collet_commands::CommandError;
use collet_commands::builtin::print::{
    CheckParams, CheckResult, EstimateParams, Overhang, OverhangFace, Up, Walls,
};
pub use collet_commands::builtin::print::{EstimateResult, MassParams, MassResult};
use collet_core::DocId;
use collet_doc::Project;
use collet_io::Body;
use collet_kernel_api::Mesh;
use collet_slicer::{SliceRequest, SlicerInstall};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::export::{tessellation, visible_bodies};
use crate::modeling::{DisplayBody, body_name};
use crate::session::Session;

/// The id of the check command.
pub const CHECK: &str = "print.check";
/// The id of the quick mass command.
pub const MASS: &str = "print.mass_estimate";
/// The id of the slicing command.
pub const ESTIMATE: &str = "print.slice_estimate";

const DEFAULT_ANGLE: f64 = 45.0;
const DEFAULT_WALL: f64 = 0.8;
const DEFAULT_BED: [f64; 3] = [220.0, 220.0, 250.0];
const DEFAULT_TIME_LIMIT: u64 = 300;
const MAX_TIME_LIMIT: u64 = 1800;
const MAX_FACES: usize = 20;

fn parsed<T: DeserializeOwned>(params: Value) -> Result<T, CommandError> {
    let params = if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    };
    serde_json::from_value(params).map_err(|e| CommandError::InvalidParams(e.to_string()))
}

fn in_range(name: &str, value: f64, lo: f64, hi: f64) -> Result<f64, CommandError> {
    if (lo..=hi).contains(&value) {
        Ok(value)
    } else {
        Err(CommandError::InvalidParams(format!(
            "`{name}` must be between {lo} and {hi}"
        )))
    }
}

/// The part `wanted`, or the project's only one.
fn visible_part<'a>(
    project: &'a Project,
    wanted: Option<&DocId>,
) -> Result<(DocId, &'a collet_doc::Part), CommandError> {
    let part = match wanted {
        Some(id) => project.part(id).ok_or_else(|| CommandError::NotFound {
            what: "part",
            id: id.to_string(),
        })?,
        None => {
            let mut parts = project.parts();
            match (parts.next(), parts.next()) {
                (Some(only), None) => only,
                (None, _) => {
                    return Err(CommandError::Rejected("the project has no part".to_owned()));
                }
                _ => {
                    return Err(CommandError::Rejected(
                        "the project has several parts; name one in `part`".to_owned(),
                    ));
                }
            }
        }
    };
    Ok((part.id.clone(), part))
}

/// The visible bodies of the part (the only one if `part` is left out), with their names.
fn bodies(
    session: &mut Session,
    part: Option<&DocId>,
) -> Result<Vec<(String, DisplayBody)>, CommandError> {
    let snapshot = session.bus().working().clone();
    // As the active configuration makes it.
    let project = snapshot.effective_project();
    let (id, part) = visible_part(&project, part)?;
    let id = id.to_string();
    let found: Vec<(String, DisplayBody)> = session
        .display()
        .bodies
        .into_iter()
        .filter(|b| b.part == id && !b.hidden)
        .map(|b| {
            let name = b
                .feature
                .parse()
                .ok()
                .map(|feature| {
                    body_name(
                        part,
                        &collet_rebuild::BodyKey {
                            feature,
                            slot: b.slot,
                        },
                    )
                })
                .unwrap_or_default();
            (name, b)
        })
        .collect();
    if found.is_empty() {
        return Err(CommandError::Rejected(
            "the part has no visible body to check".to_owned(),
        ));
    }
    Ok(found)
}

/// Runs `print.check` on the working copy of `session`.
pub fn check(session: &mut Session, params: Value) -> Result<CheckResult, CommandError> {
    let params: CheckParams = parsed(params)?;
    let up = params.up.unwrap_or_default();
    let angle = in_range(
        "overhang_angle",
        params.overhang_angle.unwrap_or(DEFAULT_ANGLE),
        0.0,
        89.0,
    )?;
    let min_wall = in_range(
        "min_wall",
        params.min_wall.unwrap_or(DEFAULT_WALL),
        0.01,
        100.0,
    )?;
    let bed = params.bed.unwrap_or(DEFAULT_BED);
    for side in bed {
        in_range("bed", side, 1.0, 100_000.0)?;
    }
    let bodies = bodies(session, params.part.as_ref())?;

    let mut faces = Vec::new();
    let mut walls = Walls {
        limit: min_wall,
        thinnest: None,
        at: None,
        face: String::new(),
        thin_area: 0.0,
    };
    for (name, body) in &bodies {
        let face_name = |i: u32| {
            body.faces
                .get(i as usize)
                .map_or_else(String::new, |f| f.name.clone())
        };
        for over in mesh::overhangs(&body.mesh, up, angle) {
            faces.push(OverhangFace {
                body: name.clone(),
                face: face_name(over.face),
                area: over.area,
                angle: over.angle,
            });
        }
        let thin = mesh::walls(&body.mesh, min_wall);
        walls.thin_area += thin.thin_area;
        if let Some((thickness, at, face)) = thin.min
            && walls.thinnest.is_none_or(|t| thickness < t)
        {
            walls.thinnest = Some(thickness);
            walls.at = Some(at);
            walls.face = face_name(face);
        }
    }
    // Largest first; names settle equal areas, never the kernel's order.
    faces.sort_by(|a, b| {
        b.area
            .total_cmp(&a.area)
            .then_with(|| (&a.body, &a.face).cmp(&(&b.body, &b.face)))
    });
    let area = faces.iter().map(|f| f.area).sum();
    faces.truncate(MAX_FACES);
    Ok(CheckResult {
        overhang: Overhang {
            limit: angle,
            area,
            faces,
        },
        walls,
        bed: mesh::bed_fit(bodies.iter().map(|(_, b)| &b.mesh), up, bed),
    })
}

/// Runs `print.mass_estimate` on the working copy of `session`.
pub fn mass(session: &mut Session, params: Value) -> Result<MassResult, CommandError> {
    let params: MassParams = parsed(params)?;
    let snapshot = session.bus().working().clone();
    let project = snapshot.effective_project();
    let (id, part) = visible_part(&project, params.part.as_ref())?;
    let display = session.display();
    let id = id.to_string();
    mass_of(
        part,
        display.bodies.iter().filter(|b| b.part == id),
        &params,
    )
}

/// The quick printed mass of `bodies`, which belong to `part`. It asks the kernel nothing, so
/// a window can call it at any time. Hidden bodies count, as in Mass Properties.
pub fn mass_of<'a>(
    part: &collet_doc::Part,
    bodies: impl Iterator<Item = &'a DisplayBody>,
    params: &MassParams,
) -> Result<MassResult, CommandError> {
    let value = |name: &str, value: Option<f64>, default: f64, lo: f64, hi: f64| {
        in_range(name, value.unwrap_or(default), lo, hi)
    };
    let perimeters = f64::from(params.perimeters.unwrap_or(2));
    let solid_layers = f64::from(params.solid_layers.unwrap_or(4));
    let shell = material::Shell {
        wall: in_range("perimeters", perimeters, 0.0, 100.0)?
            * value("line_width", params.line_width, 0.45, 0.05, 5.0)?,
        top_bottom: in_range("solid_layers", solid_layers, 0.0, 1000.0)?
            * value("layer_height", params.layer_height, 0.2, 0.01, 5.0)?,
        infill: value("infill", params.infill, 15.0, 0.0, 100.0)? / 100.0,
    };
    let density = params
        .density
        .map(|d| in_range("density", d, 0.01, 30.0))
        .transpose()?;
    let up = params.up.unwrap_or_default();
    let mut result = MassResult::default();
    let mut any = false;
    for body in bodies {
        let Ok(feature) = body.feature.parse() else {
            continue;
        };
        any = true;
        let rho =
            density.unwrap_or_else(|| part.density_of(&collet_doc::body_key(&feature, body.slot)));
        let printed = material::printed(&body.mesh, up, shell);
        result.volume += printed.solid;
        result.shell_volume += printed.shell;
        result.material_volume += printed.material(shell.infill);
        result.solid_mass_g += printed.solid * rho / 1000.0;
        result.mass_g += printed.material(shell.infill) * rho / 1000.0;
    }
    if any {
        Ok(result)
    } else {
        Err(CommandError::Rejected(
            "the part has no body to estimate".to_owned(),
        ))
    }
}

/// The number a print requirement of `kind` is about, on the meshes of the visible bodies
/// as modelled (+Z up, 45 degrees). `None` if it cannot be measured.
pub(crate) fn measured(kind: &str, meshes: &[Mesh], limit: f64) -> Option<f64> {
    if meshes.is_empty() {
        return None;
    }
    let size = || mesh::bed_fit(meshes.iter(), Up::Z, DEFAULT_BED).size;
    match kind {
        "overhang_below" => Some(
            meshes
                .iter()
                .flat_map(|m| mesh::overhangs(m, Up::Z, DEFAULT_ANGLE))
                .map(|f| f.area)
                .sum(),
        ),
        "wall_above" => meshes
            .iter()
            .filter_map(|m| mesh::walls(m, limit).min)
            .map(|m| m.0)
            .reduce(f64::min),
        "footprint_below" => Some(size()[0].max(size()[1])),
        "height_below" => Some(size()[2]),
        _ => None,
    }
}

/// A slicing run that is ready to start: the model is written. It holds nothing of the
/// session, so a window can run it on another thread.
#[derive(Debug, Clone)]
pub struct SliceJob {
    install: SlicerInstall,
    request: SliceRequest,
    part: DocId,
    bodies: Vec<collet_kernel_api::BodyId>,
}

impl SliceJob {
    /// Keeps what the run gave on the session it was prepared on, so that the print-time
    /// and filament requirements show it while the model stays as sliced.
    pub fn record(&self, session: &mut Session, result: &EstimateResult) {
        session.modeler().record_estimate(
            self.part.clone(),
            self.bodies.clone(),
            result.time_s,
            result.filament_g,
        );
    }

    /// Runs the slicer; returns when it ends or its time limit is reached.
    pub fn run(&self) -> Result<EstimateResult, String> {
        let report =
            collet_slicer::slice(&self.install, &self.request).map_err(|e| e.to_string())?;
        Ok(EstimateResult {
            time_s: report.time_s,
            filament_g: report.filament_g,
            filament_m: report.filament_m,
            plates: report.plates,
        })
    }
}

/// Writes the model to slice under `<project>/.collet/slicer/estimate/`, turned so that `up`
/// is +Z, and finds the slicer among `installs`.
pub fn prepare(
    session: &mut Session,
    params: Value,
    installs: &[SlicerInstall],
) -> Result<SliceJob, CommandError> {
    let params: EstimateParams = parsed(params)?;
    let limit = params.time_limit.unwrap_or(DEFAULT_TIME_LIMIT);
    if !(1..=MAX_TIME_LIMIT).contains(&limit) {
        return Err(CommandError::InvalidParams(format!(
            "`time_limit` must be between 1 and {MAX_TIME_LIMIT} seconds"
        )));
    }
    let settings = |name: &str, path: Option<String>| -> Result<Option<PathBuf>, CommandError> {
        let Some(path) = path.filter(|p| !p.trim().is_empty()) else {
            return Ok(None);
        };
        let full = crate::export::resolve(session, path.trim());
        if full.is_file() {
            Ok(Some(full))
        } else {
            Err(CommandError::Rejected(format!(
                "the {name} settings file `{}` is not there",
                full.display()
            )))
        }
    };
    let machine = settings("machine", params.machine)?;
    let process = settings("process", params.process)?;
    let filament = settings("filament", params.filament)?;
    let install = installs
        .first()
        .cloned()
        .ok_or_else(|| CommandError::Rejected(collet_slicer::SlicerError::NotFound.to_string()))?;

    // What the requirements will compare against: the visible bodies of the part.
    let snapshot = session.bus().working().clone();
    let states = session.modeler().rebuild(&snapshot);
    let project = snapshot.effective_project();
    let (part_id, _) = visible_part(&project, params.part.as_ref())?;
    let sliced = states
        .iter()
        .find(|s| s.part == part_id)
        .map(|state| {
            let part = project.part(&part_id);
            state
                .bodies()
                .iter()
                .filter(|b| {
                    let key = collet_doc::body_key(&b.key.feature, b.key.slot);
                    !part.is_some_and(|p| p.bodies.get(&key).is_some_and(|l| l.hidden))
                })
                .map(|b| b.kernel)
                .collect()
        })
        .unwrap_or_default();

    let up = params.up.unwrap_or(Up::Z);
    let (part_name, mut named) =
        visible_bodies(session, params.part.as_ref(), &tessellation(None)?)?;
    for (_, body) in &mut named {
        for p in &mut body.positions {
            *p = mesh::turned(*p, up);
        }
    }
    let bodies: Vec<Body<'_>> = named
        .iter()
        .map(|(name, mesh)| Body { name, mesh })
        .collect();
    let bytes = collet_io::write_3mf(&part_name, &bodies)
        .map_err(|e| CommandError::Rejected(e.to_string()))?;

    let folder = if session.path().is_dir() {
        session.path().to_owned()
    } else {
        session
            .path()
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_owned()
    };
    let work = std::path::absolute(folder.join(".collet/slicer/estimate"))
        .map_err(|e| CommandError::Rejected(e.to_string()))?;
    std::fs::create_dir_all(&work)
        .map_err(|e| CommandError::Rejected(format!("creating `{}`: {e}", work.display())))?;
    let model = work.join(collet_slicer::file_name(&part_name));
    crate::package::write_atomic(&model, &bytes)
        .map_err(|e| CommandError::Rejected(format!("writing `{}`: {e}", model.display())))?;
    Ok(SliceJob {
        part: part_id,
        bodies: sliced,
        install,
        request: SliceRequest {
            model,
            out_dir: work.join("out"),
            machine,
            process,
            filament,
            time_limit: Duration::from_secs(limit),
        },
    })
}

/// The slicers installed on this computer.
pub fn installed() -> Vec<SlicerInstall> {
    collet_slicer::detect(&collet_slicer::Search::from_system())
}

/// Runs one of the print commands, for [`Session::run`].
pub(crate) fn run(
    session: &mut Session,
    command: &str,
    params: Value,
) -> Result<Value, CommandError> {
    let result = if command == CHECK {
        serde_json::to_value(check(session, params)?)
    } else if command == MASS {
        serde_json::to_value(mass(session, params)?)
    } else {
        let job = prepare(session, params, &installed())?;
        let result = job.run().map_err(CommandError::Rejected)?;
        job.record(session, &result);
        serde_json::to_value(result)
    };
    result.map_err(|e| CommandError::Rejected(e.to_string()))
}
