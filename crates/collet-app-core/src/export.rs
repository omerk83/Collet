//! `part.export`: writes the visible bodies of a part to an STL, 3MF or glTF file.
//!
//! An effect: the document is not touched and there is no undo step. It lives here because
//! it needs the kernel (to mesh the bodies) and the file system, which the command registry
//! below does not have.

use std::path::{Path, PathBuf};

use collet_commands::builtin::export::{ExportParams, ExportResult, ExportedBody, MeshFormat};
use collet_commands::{CommandError, Snapshot};
use collet_doc::Material;
use collet_io::{Body, GltfBody, Look};
use collet_kernel_api::{FaceId, TessTol};
use serde_json::Value;

use crate::modeling::{body_colour, body_name, face_colour, parse_colour};
use crate::session::Session;

mod assembly;

/// The largest and smallest tolerance accepted, millimetres.
const TOLERANCE: std::ops::RangeInclusive<f64> = 1e-4..=10.0;

/// The id of the command this module runs.
pub const COMMAND: &str = "part.export";

fn rejected(message: impl Into<String>) -> CommandError {
    CommandError::Rejected(message.into())
}

/// Where a relative `path` goes: next to the project file, or in the project folder.
pub(crate) fn resolve(session: &Session, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        return path.to_owned();
    }
    let base = if session.path().is_dir() {
        session.path()
    } else {
        session.path().parent().unwrap_or_else(|| Path::new("."))
    };
    base.join(path)
}

/// The tessellation tolerance for an optional `linear` distance in millimetres.
pub(crate) fn tessellation(linear: Option<f64>) -> Result<TessTol, CommandError> {
    let mut tolerance = TessTol::default();
    if let Some(linear) = linear {
        if !TOLERANCE.contains(&linear) {
            return Err(CommandError::InvalidParams(format!(
                "`tolerance` must be between {} and {} mm",
                TOLERANCE.start(),
                TOLERANCE.end()
            )));
        }
        tolerance.linear = linear;
    }
    Ok(tolerance)
}

/// A visible body that the kernel does not accept as a closed, valid solid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidBody {
    /// The part it belongs to.
    pub part: collet_core::DocId,
    /// The name the Solid Bodies folder shows.
    pub name: String,
    /// The id of the feature that made the body.
    pub feature: String,
    /// The name of that feature.
    pub feature_name: String,
    /// What the kernel found.
    pub issues: Vec<String>,
}

impl InvalidBody {
    /// What is wrong, in a sentence.
    pub fn what(&self) -> String {
        format!(
            "Body `{}` (made by `{}`) is not a valid solid: {}.",
            self.name,
            self.feature_name,
            self.issues.join("; ")
        )
    }

    /// What to try.
    pub fn advice(&self) -> &'static str {
        "Edit or suppress that feature (a smaller fillet radius often helps), then try again."
    }

    /// [`what`](Self::what) and [`advice`](Self::advice) as one sentence for a command error.
    pub fn sentence(&self) -> String {
        format!("{} {}", self.what(), self.advice())
    }
}

/// One visible body of a part, before it is meshed.
struct Visible {
    name: String,
    kernel: collet_kernel_api::BodyId,
    feature: collet_core::FeatureId,
    /// Its name from one export to the next ([`collet_doc::body_key`]).
    key: String,
    /// What it is made of, if the part says.
    material: Option<Material>,
    /// The colour of each face, by face number, where the part gives one.
    colours: Vec<Option<[f32; 3]>>,
}

/// The part, its name and its visible bodies in the order of the Solid Bodies folder. `part`
/// is the project's only part if left out.
fn visible(
    session: &mut Session,
    part: Option<&collet_core::DocId>,
) -> Result<(collet_core::DocId, String, Vec<Visible>), CommandError> {
    let snapshot = session.bus().working().clone();
    visible_in(session, &snapshot, part)
}

/// [`visible`] for a part of `snapshot`.
fn visible_in(
    session: &mut Session,
    snapshot: &Snapshot,
    part: Option<&collet_core::DocId>,
) -> Result<(collet_core::DocId, String, Vec<Visible>), CommandError> {
    let states = session.modeler().rebuild(snapshot);
    let state = match part {
        Some(id) => {
            states
                .iter()
                .find(|s| &s.part == id)
                .ok_or_else(|| CommandError::NotFound {
                    what: "part",
                    id: id.to_string(),
                })?
        }
        None => match states.as_slice() {
            [only] => only,
            [] => return Err(rejected("the project has no part to export")),
            _ => {
                return Err(rejected(
                    "the project has several parts; name one in `part`",
                ));
            }
        },
    };
    // As the active configuration makes it: hidden bodies and names can differ.
    let project = snapshot.effective_project();
    let part = project
        .part(&state.part)
        .ok_or_else(|| rejected("the part is gone"))?;
    let mut bodies = Vec::new();
    for body in state.bodies() {
        let key = collet_doc::body_key(&body.key.feature, body.key.slot);
        let hidden = part.bodies.get(&key).is_some_and(|look| look.hidden);
        if !hidden {
            let whole = body_colour(part, &key);
            let colours = (0..body.topology.faces.len() as u32)
                .map(|i| {
                    body.names
                        .face_name(FaceId(i))
                        .and_then(|name| face_colour(part, name))
                        .or(whole)
                })
                .collect();
            bodies.push(Visible {
                name: body_name(part, &body.key),
                kernel: body.kernel,
                feature: body.key.feature.clone(),
                material: part.material_of(&key).cloned(),
                colours,
                key,
            });
        }
    }
    if bodies.is_empty() {
        return Err(rejected(
            "the part has no visible body to export (nothing is built, or every body is hidden)",
        ));
    }
    Ok((part.id.clone(), part.name.clone(), bodies))
}

/// The first visible body of `part` that is not a valid closed solid, if there is one. A
/// kernel that cannot check bodies accepts every body.
pub fn first_invalid(
    session: &mut Session,
    part: Option<&collet_core::DocId>,
) -> Result<Option<InvalidBody>, CommandError> {
    let (part_id, _, bodies) = visible(session, part)?;
    Ok(invalid_among(session, &part_id, &bodies))
}

fn invalid_among(
    session: &mut Session,
    part_id: &collet_core::DocId,
    bodies: &[Visible],
) -> Option<InvalidBody> {
    let kernel = session.modeler().engine().kernel();
    let (body, validity) = bodies.iter().find_map(|body| {
        let validity = kernel.check(body.kernel).ok()?;
        (!validity.valid || !validity.closed).then_some((body, validity))
    })?;
    let feature_name = session
        .bus()
        .working()
        .project
        .part(part_id)
        .and_then(|p| p.feature(&body.feature))
        .map_or_else(String::new, |f| f.name.clone());
    Some(InvalidBody {
        part: part_id.clone(),
        name: body.name.clone(),
        feature: body.feature.to_string(),
        feature_name,
        issues: if validity.issues.is_empty() {
            vec!["the kernel's checker found a defect".to_owned()]
        } else {
            validity.issues
        },
    })
}

/// Fails with the sentence of [`InvalidBody`] if a visible body of `part` is not a valid
/// solid. Returns the part's id and name.
pub(crate) fn checked_part(
    session: &mut Session,
    part: Option<&collet_core::DocId>,
) -> Result<(collet_core::DocId, String), CommandError> {
    let (part_id, name, bodies) = visible(session, part)?;
    match invalid_among(session, &part_id, &bodies) {
        Some(bad) => Err(rejected(bad.sentence())),
        None => Ok((part_id, name)),
    }
}

/// The colour of a body or face nothing gives a colour, sRGB.
const PLAIN: [f32; 3] = [0.72, 0.74, 0.76];

/// The index in `looks` of a surface of `material` with `colour`, adding it if it is new.
/// The name is the material's, with the colour added where an appearance changes it, so a
/// renderer can keep its own settings per name from one export to the next.
fn look(looks: &mut Vec<Look>, material: Option<&Material>, colour: Option<[f32; 3]>) -> usize {
    let own = material
        .and_then(|m| m.color.as_deref())
        .and_then(parse_colour);
    let colour = colour.or(own);
    let hex = |c: [f32; 3]| {
        let [r, g, b] = c.map(|v| (v * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let name = match (material, colour) {
        (Some(m), Some(c)) if Some(c) != own => format!("{} {}", m.name, hex(c)),
        (Some(m), _) => m.name.clone(),
        (None, Some(c)) => hex(c),
        (None, None) => "Default".to_owned(),
    };
    if let Some(found) = looks.iter().position(|l| l.name == name) {
        return found;
    }
    let category = material
        .and_then(|m| collet_doc::materials::find(&m.name))
        .map_or("", |m| m.category);
    let (metallic, roughness) = match category {
        "Aluminium" | "Steel" | "Titanium and nickel" | "Copper and magnesium" => (1.0, 0.4),
        "Composites" => (0.0, 0.35),
        _ => (0.0, 0.5),
    };
    looks.push(Look {
        name,
        colour: colour.unwrap_or(PLAIN),
        metallic,
        roughness,
    });
    looks.len() - 1
}

/// The visible bodies of `part` as a binary glTF file, with its materials and colours.
fn glb(
    session: &mut Session,
    part: Option<&collet_core::DocId>,
    tolerance: &TessTol,
) -> Result<(Vec<u8>, Vec<ExportedBody>), CommandError> {
    let (part_id, part_name, bodies) = visible(session, part)?;
    if let Some(bad) = invalid_among(session, &part_id, &bodies) {
        return Err(rejected(bad.sentence()));
    }
    let mut meshed = Vec::new();
    for body in bodies {
        let mesh = tessellate(session, &body, tolerance)?;
        meshed.push((body, mesh));
    }
    write_glb(&part_name, &meshed)
}

/// Meshed bodies as a binary glTF file.
fn write_glb(
    name: &str,
    bodies: &[(Visible, collet_kernel_api::Mesh)],
) -> Result<(Vec<u8>, Vec<ExportedBody>), CommandError> {
    let mut looks = Vec::new();
    let face_looks: Vec<Vec<usize>> = bodies
        .iter()
        .map(|(body, _)| {
            body.colours
                .iter()
                .map(|&c| look(&mut looks, body.material.as_ref(), c))
                .collect()
        })
        .collect();
    let written: Vec<GltfBody<'_>> = bodies
        .iter()
        .zip(&face_looks)
        .map(|((body, mesh), face_looks)| GltfBody {
            name: &body.name,
            id: &body.key,
            mesh,
            face_looks,
        })
        .collect();
    let bytes =
        collet_io::write_glb(name, &looks, &written).map_err(|e| rejected(e.to_string()))?;
    let exported = bodies
        .iter()
        .map(|(body, mesh)| ExportedBody {
            name: body.name.clone(),
            triangles: mesh.triangles.len(),
        })
        .collect();
    Ok((bytes, exported))
}

fn tessellate(
    session: &mut Session,
    body: &Visible,
    tolerance: &TessTol,
) -> Result<collet_kernel_api::Mesh, CommandError> {
    session
        .modeler()
        .engine()
        .kernel()
        .tessellate(body.kernel, tolerance)
        .map_err(|e| rejected(format!("meshing `{}` failed: {e}", body.name)))
}

/// The name of a part and its visible bodies as named meshes, in the order of the Solid
/// Bodies folder. `part` is the project's only part if left out. A body that is not a valid
/// solid is named in the error instead of failing in the mesher.
pub(crate) fn visible_bodies(
    session: &mut Session,
    part: Option<&collet_core::DocId>,
    tolerance: &TessTol,
) -> Result<(String, Vec<(String, collet_kernel_api::Mesh)>), CommandError> {
    let (part_id, part_name, bodies) = visible(session, part)?;
    if let Some(bad) = invalid_among(session, &part_id, &bodies) {
        return Err(rejected(bad.sentence()));
    }
    let mut named = Vec::new();
    for body in bodies {
        let mesh = tessellate(session, &body, tolerance)?;
        named.push((body.name, mesh));
    }
    Ok((part_name, named))
}

/// Runs `part.export` on the working copy of `session`.
pub fn run(session: &mut Session, params: Value) -> Result<Value, CommandError> {
    let params: ExportParams = serde_json::from_value(if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    })
    .map_err(|e| CommandError::InvalidParams(e.to_string()))?;
    let format = params
        .format
        .or_else(|| MeshFormat::from_path(&params.path))
        .ok_or_else(|| {
            rejected(format!(
                "`{}` has no .stl, .3mf or .glb extension; name the `format` (stl, stl-ascii, 3mf, glb)",
                params.path
            ))
        })?;
    let tolerance = tessellation(params.tolerance)?;
    let part = params.part.as_ref();
    let assembly = part
        .is_none()
        .then(|| session.assembly_document())
        .flatten();
    let (bytes, exported) = match format {
        MeshFormat::Glb => match &assembly {
            Some(assembly) => assembly::glb(session, assembly, &tolerance)?,
            None => glb(session, part, &tolerance)?,
        },
        _ => {
            let (part_name, named) = match &assembly {
                Some(assembly) => assembly::bodies(session, assembly, &tolerance)?,
                None => visible_bodies(session, part, &tolerance)?,
            };
            let bodies: Vec<Body<'_>> = named
                .iter()
                .map(|(name, mesh)| Body { name, mesh })
                .collect();
            let bytes = match format {
                MeshFormat::Stl => collet_io::write_stl_binary(&part_name, &bodies),
                MeshFormat::StlAscii => collet_io::write_stl_ascii(&part_name, &bodies),
                _ => collet_io::write_3mf(&part_name, &bodies),
            }
            .map_err(|e| rejected(e.to_string()))?;
            let exported = named
                .iter()
                .map(|(name, mesh)| ExportedBody {
                    name: name.clone(),
                    triangles: mesh.triangles.len(),
                })
                .collect();
            (bytes, exported)
        }
    };

    let target = resolve(session, &params.path);
    crate::package::write_atomic(&target, &bytes)
        .map_err(|e| rejected(format!("writing `{}`: {e}", target.display())))?;
    let result = ExportResult {
        path: target.display().to_string(),
        format,
        bodies: exported,
        bytes: bytes.len() as u64,
        tolerance: tolerance.linear,
    };
    serde_json::to_value(&result).map_err(|e| rejected(e.to_string()))
}
