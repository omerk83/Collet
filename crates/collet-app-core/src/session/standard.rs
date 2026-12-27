//! Standard parts and smart fasteners (task 19-2). A standard part is an ordinary
//! `.colletprt` beside the assembly, linked by `component.insert`; a fastener is that plus
//! two `mate.add`, placed where the mates already hold.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use collet_commands::builtin::{
    COMPONENT_INSERT, Fasten, Fastened, InsertStandard, InsertedStandard,
};
use collet_commands::{Actor, Bus, BusError, CommandError, Snapshot};
use collet_core::{ComponentId, DocId, Expr, IdSource, RandomIds, units::Dim};
use collet_doc::{DiskFiles, Element, Pose, Project, parameter_values, save};
use collet_kernel_api::geom::{P3, V3, add, cross, dot, norm, scale, sub, unit};
use serde_json::{Value, json};

use super::Session;
use super::assembly::{Instance, pruned_part};
use crate::library::{StandardPart, standard_part};
use crate::measure::{Shape, Surface};
use crate::modeling::{DisplayBody, registry};
use crate::package;

/// The folder beside an assembly that holds its standard parts.
pub const STANDARD_FOLDER: &str = "standard-parts";

const MOST_HOLES: usize = 100;
/// How close two lengths are to be the same, in millimetres.
const NEAR: f64 = 1e-4;

fn rejected(message: impl Into<String>) -> BusError {
    BusError::Command(CommandError::Rejected(message.into()))
}

/// Nominal diameter, fine clearance hole (ISO 273), coarse clearance hole, tap drill.
const HOLES: [(f64, f64, f64, f64); 11] = [
    (2.0, 2.2, 2.6, 1.6),
    (2.5, 2.7, 3.1, 2.05),
    (3.0, 3.2, 3.6, 2.5),
    (4.0, 4.3, 4.8, 3.3),
    (5.0, 5.3, 5.8, 4.2),
    (6.0, 6.4, 7.0, 5.0),
    (8.0, 8.4, 10.0, 6.8),
    (10.0, 10.5, 12.0, 8.5),
    (12.0, 13.0, 14.5, 10.2),
    (16.0, 17.0, 18.5, 14.0),
    (20.0, 21.0, 24.0, 17.5),
];

fn nominal(size: &str) -> Option<f64> {
    size.strip_prefix('M').unwrap_or(size).parse().ok()
}

/// The screw size for a hole of diameter `d`: a clearance hole first, then a tap drill, then
/// a hole of the nominal size.
pub(crate) fn size_for_hole(sizes: &[String], d: f64) -> Option<&String> {
    let find = |fits: &dyn Fn(f64, f64, f64, f64) -> bool| {
        sizes.iter().rev().find(|size| {
            let Some(n) = nominal(size) else {
                return false;
            };
            HOLES
                .iter()
                .any(|&(h, fine, coarse, tap)| (h - n).abs() < 1e-9 && fits(h, fine, coarse, tap))
        })
    };
    find(&|_, fine, coarse, _| d >= fine - 0.05 && d <= coarse + 0.05)
        .or_else(|| find(&|_, _, _, tap| (d - tap).abs() <= 0.05))
        .or_else(|| find(&|n, _, _, _| (d - n).abs() <= 0.05))
}

/// `20` or `12.5`: a number for a file name.
fn short(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A standard part asked for: what it is and what its file is called.
struct Wanted {
    part: &'static StandardPart,
    size: String,
    length: Option<f64>,
}

impl Wanted {
    /// `units` is the assembly's project: its parameters and length unit read `length`.
    fn new(
        part: &str,
        size: Option<&str>,
        length: Option<&str>,
        units: &Project,
    ) -> Result<Wanted, BusError> {
        let found = standard_part(part).ok_or_else(|| {
            let ids: Vec<&str> = crate::library::standard_parts()
                .iter()
                .map(|p| p.id)
                .collect();
            rejected(format!(
                "there is no standard part `{part}`; there are {}",
                ids.join(", ")
            ))
        })?;
        let (sizes, default) = found.sizes();
        let size = size.unwrap_or(default).to_owned();
        if !sizes.contains(&size) {
            return Err(rejected(format!(
                "{} comes in {}, not `{size}`",
                found.name(),
                sizes.join(", ")
            )));
        }
        let length = match (found.default_length(), length) {
            (None, None) => None,
            (None, Some(_)) => {
                return Err(rejected(format!("{} has no length", found.name())));
            }
            (Some(default), asked) => {
                let text = asked.unwrap_or(default);
                let value = Expr::parse(text)
                    .map_err(|e| rejected(format!("length: {e}")))?
                    .eval(&parameter_values(units, None))
                    .map_err(|e| rejected(format!("length: {e}")))?;
                if value.dim != Dim::LENGTH && value.dim != Dim::NONE {
                    return Err(rejected(format!("length: `{text}` is not a length")));
                }
                Some(if value.dim == Dim::NONE {
                    value.value * units.units.length.scale()
                } else {
                    value.value
                })
            }
        };
        Ok(Wanted {
            part: found,
            size,
            length,
        })
    }

    /// Such as `ISO4762-M6x20`.
    fn designation(&self) -> String {
        let length = self
            .length
            .map(|l| format!("x{}", short(l)))
            .unwrap_or_default();
        format!("{}-{}{length}", self.part.standard, self.size)
    }

    fn definition(&self) -> Value {
        match self.length {
            Some(length) => json!({"size": self.size, "length": format!("{} mm", short(length))}),
            None => json!({"size": self.size}),
        }
    }
}

/// Writes a part file holding one standard part, through the same commands a person's part
/// is made with.
fn write_part(file: &Path, wanted: &Wanted) -> Result<(), BusError> {
    let name = wanted.designation();
    let failed = |e: &dyn std::fmt::Display| rejected(format!("making `{name}`: {e}"));
    let snapshot = Snapshot::new(Project::new(&name));
    let mut bus = Bus::new(Arc::new(registry()), snapshot).map_err(|e| failed(&e))?;
    let part = bus.run(Actor::User, "part.create", json!({"name": name}))?["id"].clone();
    bus.run(
        Actor::User,
        "feature.create",
        json!({
            "part": part,
            "type": wanted.part.script_type(),
            "name": name,
            "definition": wanted.definition(),
        }),
    )?;
    let folder = std::env::temp_dir().join(format!("collet-standard-{}", RandomIds.suffix()));
    let written = save(&bus.committed().project, &mut DiskFiles::new(&folder))
        .map_err(|e| failed(&e))
        .and_then(|_| package::pack(&folder).map_err(|e| failed(&e)))
        .and_then(|bytes| {
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent).map_err(|e| failed(&e))?;
            }
            package::write_atomic(file, &bytes).map_err(|e| failed(&e))
        });
    // Left over at worst in the system's temporary folder.
    let _ = std::fs::remove_dir_all(&folder);
    written
}

/// A face of a built part that a fastener mates with.
#[derive(Debug, Clone)]
struct Face {
    face: Value,
    body: Option<Value>,
    /// The direction the solver reads: a plane's normal or a cylinder's axis.
    direction: V3,
}

impl Face {
    fn element(&self, component: Vec<ComponentId>) -> Element {
        Element {
            component,
            face: Some(self.face.clone()),
            body: self.body.clone(),
            ..Element::default()
        }
    }
}

/// One end of a hole: the flat face around it.
#[derive(Debug, Clone)]
struct Seat {
    face: Face,
    /// Where the hole's axis crosses the face.
    at: P3,
    /// Out of the material.
    out: V3,
    /// The cone, if the hole is countersunk at this end.
    cone: Option<Face>,
}

/// Every part copy of an assembly with its bodies.
type Copies = Vec<(Instance, Arc<Vec<DisplayBody>>)>;

/// A round hole through or into one part copy, in assembly coordinates.
#[derive(Debug, Clone)]
struct Hole {
    component: Vec<ComponentId>,
    wall: Face,
    radius: f64,
    /// A point on the axis, and its direction.
    origin: P3,
    axis: V3,
    /// The seats at the low and high end along `axis`.
    ends: [Option<Seat>; 2],
    /// Where the wall starts and stops, along `axis` from `origin`.
    span: [f64; 2],
}

impl Hole {
    /// True if `other` lies on this hole's axis.
    fn coaxial(&self, other: &Hole) -> bool {
        dot(self.axis, other.axis).abs() > 1.0 - 1e-6
            && norm(cross(sub(other.origin, self.origin), self.axis)) < NEAR
    }
}

/// The points of face number `face` of `body`, and its triangles' outward area vectors.
fn face_mesh(body: &DisplayBody, face: usize) -> (Vec<P3>, Vec<(P3, V3)>) {
    let mesh = &body.mesh;
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    for (triangle, of) in mesh.triangles.iter().zip(&mesh.triangle_face) {
        if of.0 as usize != face {
            continue;
        }
        let corners: Vec<P3> = triangle
            .iter()
            .filter_map(|&i| mesh.positions.get(i as usize).copied())
            .collect();
        let [a, b, c] = corners[..] else {
            continue;
        };
        let middle = scale(add(add(a, b), c), 1.0 / 3.0);
        triangles.push((middle, cross(sub(b, a), sub(c, a))));
        points.extend([a, b, c]);
    }
    (points, triangles)
}

/// A vector turned by a pose.
fn turned(pose: &Pose, v: V3) -> V3 {
    sub(pose.point(v), pose.position)
}

/// The radial distance of `p` from the line through `origin` along unit `axis`, and its
/// place along it.
fn about(origin: P3, axis: V3, p: P3) -> (f64, f64) {
    let along = dot(sub(p, origin), axis);
    (norm(sub(sub(p, origin), scale(axis, along))), along)
}

fn face_of(entity: &crate::modeling::Entity, direction: V3) -> Option<Face> {
    Some(Face {
        face: entity.reference.get("face")?.clone(),
        body: entity.reference.get("body").cloned(),
        direction,
    })
}

/// The flat face at `end`, out along `out`, that borders a circle of radius `r`.
fn flat_at(body: &DisplayBody, end: P3, out: V3, r: f64) -> Option<(Face, P3)> {
    body.faces.iter().enumerate().find_map(|(i, entity)| {
        let Shape::Face {
            surface: Surface::Plane { origin, normal },
            ..
        } = entity.shape
        else {
            return None;
        };
        if dot(normal, out).abs() < 1.0 - 1e-6 || dot(sub(end, origin), normal).abs() > NEAR {
            return None;
        }
        let (points, triangles) = face_mesh(body, i);
        let facing: f64 = triangles.iter().map(|(_, n)| dot(*n, out)).sum();
        let borders = points
            .iter()
            .any(|p| (about(end, out, *p).0 - r).abs() < 1e-3);
        (facing > 0.0 && borders)
            .then(|| face_of(entity, normal))
            .flatten()
            .map(|face| (face, end))
    })
}

/// The flat face around a countersink that starts at `end` with radius `r`.
fn sunk_at(body: &DisplayBody, end: P3, out: V3, r: f64) -> Option<(Face, P3, Face)> {
    body.faces.iter().enumerate().find_map(|(i, entity)| {
        let Shape::Face {
            surface: Surface::Cone { .. },
            ..
        } = entity.shape
        else {
            return None;
        };
        let (points, _) = face_mesh(body, i);
        if !points
            .iter()
            .any(|p| (about(end, out, *p).0 - r).abs() < 1e-3 && about(end, out, *p).1.abs() < NEAR)
        {
            return None;
        }
        let (radius, depth) = points
            .iter()
            .map(|p| about(end, out, *p))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        if depth < NEAR {
            return None;
        }
        let cone = face_of(entity, out)?;
        let (face, at) = flat_at(body, add(end, scale(out, depth)), out, radius)?;
        Some((face, at, cone))
    })
}

/// The round holes of one built body, in part coordinates (component left empty).
fn holes_of(body: &DisplayBody) -> Vec<(Hole, [f64; 2])> {
    let mut found: Vec<(Hole, [f64; 2])> = Vec::new();
    for (i, entity) in body.faces.iter().enumerate() {
        let Shape::Face {
            surface:
                Surface::Cylinder {
                    origin,
                    axis,
                    radius,
                },
            ..
        } = entity.shape
        else {
            continue;
        };
        let Some(axis) = unit(axis) else {
            continue;
        };
        let Some(wall) = face_of(entity, axis) else {
            continue;
        };
        let (points, triangles) = face_mesh(body, i);
        // A hole's wall faces its axis; a boss's faces away.
        let outwards: f64 = triangles
            .iter()
            .map(|(middle, n)| {
                let along = dot(sub(*middle, origin), axis);
                dot(sub(sub(*middle, origin), scale(axis, along)), *n)
            })
            .sum();
        if outwards >= 0.0 {
            continue;
        }
        let range = points.iter().fold([f64::MAX, f64::MIN], |[lo, hi], p| {
            let t = about(origin, axis, *p).1;
            [lo.min(t), hi.max(t)]
        });
        if range[0] > range[1] {
            continue;
        }
        let hole = Hole {
            component: Vec::new(),
            wall,
            radius,
            origin,
            axis,
            ends: [None, None],
            span: range,
        };
        // A wall split into pieces is one hole.
        match found.iter_mut().find(|(other, t)| {
            let shift = about(other.origin, other.axis, hole.origin).1;
            let sign = dot(other.axis, axis).signum();
            let (a, b) = (shift + sign * range[0], shift + sign * range[1]);
            (other.radius - radius).abs() < NEAR
                && other.coaxial(&hole)
                && a.min(b) <= t[1] + NEAR
                && a.max(b) >= t[0] - NEAR
        }) {
            Some((other, t)) => {
                let shift = about(other.origin, other.axis, origin).1;
                let sign = dot(other.axis, axis).signum();
                for end in range {
                    let at = shift + sign * end;
                    *t = [t[0].min(at), t[1].max(at)];
                }
            }
            None => found.push((hole, range)),
        }
    }
    for (hole, range) in &mut found {
        hole.span = *range;
        for (k, out) in [(0, scale(hole.axis, -1.0)), (1, hole.axis)] {
            let end = add(hole.origin, scale(hole.axis, range[k]));
            let flat = flat_at(body, end, out, hole.radius).map(|(face, at)| (face, at, None));
            let flat = flat.or_else(|| {
                sunk_at(body, end, out, hole.radius).map(|(face, at, cone)| (face, at, Some(cone)))
            });
            hole.ends[k] = flat.map(|(face, at, cone)| Seat {
                face,
                at,
                out,
                cone,
            });
        }
    }
    found
}

/// If `holes[big]` is the counterbore of a smaller hole, that hole and the centre of the
/// counterbore's mouth.
fn bore_of(holes: &[Hole], big: usize) -> Option<(usize, P3)> {
    let counterbore = &holes[big];
    let deep = counterbore.span[1] - counterbore.span[0];
    holes.iter().enumerate().find_map(|(i, bore)| {
        if bore.component != counterbore.component
            || !bore.coaxial(counterbore)
            || 1.4 * bore.radius > counterbore.radius
        {
            return None;
        }
        counterbore.ends.iter().flatten().find_map(|mouth| {
            bore.ends.iter().flatten().find_map(|floor| {
                let down = dot(sub(mouth.at, floor.at), mouth.out);
                (dot(mouth.out, floor.out) > 1.0 - 1e-6 && (down - deep).abs() < NEAR)
                    .then_some((i, mouth.at))
            })
        })
    })
}

/// The seat facing as `seat` does that is furthest out among the holes on `hole`'s axis,
/// with the hole it belongs to. A counterbore is not such a hole: the head stays on its floor.
fn outermost(holes: &[Hole], hole: Hole, seat: Seat) -> (Hole, Seat) {
    holes
        .iter()
        .filter(|other| other.coaxial(&hole) && other.radius < 1.4 * hole.radius)
        .flat_map(|other| other.ends.iter().flatten().map(move |end| (other, end)))
        .filter(|(_, end)| {
            dot(end.out, seat.out) > 1.0 - 1e-6 && dot(sub(end.at, seat.at), seat.out) > NEAR
        })
        .max_by(|a, b| dot(a.1.at, seat.out).total_cmp(&dot(b.1.at, seat.out)))
        .map(|(other, end)| (other.clone(), end.clone()))
        .unwrap_or((hole, seat))
}

/// How far the stack of holes on `hole`'s axis goes in from `seat`.
fn depth(holes: &[Hole], hole: &Hole, seat: &Seat) -> f64 {
    holes
        .iter()
        .filter(|other| other.coaxial(hole))
        .flat_map(|other| {
            other.span.map(|t| {
                let end = add(other.origin, scale(other.axis, t));
                dot(sub(seat.at, end), seat.out)
            })
        })
        .fold(0.0, f64::max)
}

/// True if `p` is inside the closed mesh of `body`: a ray from it crosses an odd number of
/// triangles. The ray runs off the axes so that it does not graze edges of square work.
fn inside(body: &DisplayBody, p: P3) -> bool {
    let along = [0.5377, 0.6231, 0.5683];
    let mesh = &body.mesh;
    let crossings = mesh
        .triangles
        .iter()
        .filter(|triangle| {
            let corners = triangle.map(|i| mesh.positions.get(i as usize).copied());
            let [Some(a), Some(b), Some(c)] = corners else {
                return false;
            };
            let (e1, e2) = (sub(b, a), sub(c, a));
            let h = cross(along, e2);
            let det = dot(e1, h);
            if det.abs() < 1e-12 {
                return false;
            }
            let s = sub(p, a);
            let u = dot(s, h) / det;
            let q = cross(s, e1);
            let v = dot(along, q) / det;
            u >= 0.0 && v >= 0.0 && u + v <= 1.0 && dot(e2, q) / det > 0.0
        })
        .count();
    crossings % 2 == 1
}

/// True if any part copy has material at `centre` or `reach` from the line through it along
/// unit `axis`.
fn taken(copies: &Copies, centre: P3, axis: V3, reach: f64) -> bool {
    let helper = if axis[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let Some(x) = unit(cross(axis, helper)) else {
        return false;
    };
    let y = cross(axis, x);
    let ring = [x, y, scale(x, -1.0), scale(y, -1.0)];
    let mut points = vec![centre];
    points.extend(ring.map(|d| add(centre, scale(d, reach))));
    copies.iter().any(|(instance, bodies)| {
        let pose = instance.pose;
        // The point in the part's own coordinates, where its mesh is.
        points.iter().any(|p| {
            let local = pose
                .relative(&Pose {
                    position: *p,
                    ..Pose::default()
                })
                .position;
            bodies.iter().any(|body| inside(body, local))
        })
    })
}

/// The pose that puts the part's origin at `at` with its +Z along unit `z`.
fn standing(at: P3, z: V3) -> Pose {
    let rotation = if z[2] < -1.0 + 1e-9 {
        [0.0, 1.0, 0.0, 0.0]
    } else {
        let q = [1.0 + z[2], -z[1], z[0], 0.0];
        let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        q.map(|v| v / length + 0.0)
    };
    Pose {
        position: at,
        rotation,
    }
}

/// The faces of a standard part that mates name, and its height above z = 0.
struct Fitting {
    /// The shank or bore.
    round: Face,
    /// The face that bears on what it is put on.
    under: Face,
    /// A washer's other face.
    over: Option<Face>,
    height: f64,
}

/// Which face of a fastener lies on the part.
#[derive(Clone, Copy, PartialEq)]
enum Bearing {
    /// The plane z = 0, facing -Z: screw heads, nuts and washers.
    Below,
    /// The plane z = 0, facing +Z: the top of a countersunk screw.
    Top,
}

fn fitting(bodies: &[DisplayBody], radius: f64, bearing: Bearing) -> Option<Fitting> {
    let up = if bearing == Bearing::Top { 1.0 } else { -1.0 };
    let height = bodies
        .iter()
        .flat_map(|b| b.mesh.positions.iter().map(|p| p[2]))
        .fold(0.0, f64::max);
    let (mut round, mut under, mut over) = (None, None, None);
    for body in bodies {
        for (i, entity) in body.faces.iter().enumerate() {
            match entity.shape {
                Shape::Face {
                    surface:
                        Surface::Cylinder {
                            axis, radius: r, ..
                        },
                    ..
                } if (r - radius).abs() < NEAR && axis[2].abs() > 1.0 - 1e-6 => {
                    round = round.or_else(|| face_of(entity, axis));
                }
                Shape::Face {
                    surface: Surface::Plane { origin, normal },
                    ..
                } if normal[2].abs() > 1.0 - 1e-6 => {
                    let (_, triangles) = face_mesh(body, i);
                    let facing: f64 = triangles.iter().map(|(_, n)| n[2]).sum();
                    if origin[2].abs() < NEAR && facing * up > 0.0 {
                        under = under.or_else(|| face_of(entity, normal));
                    } else if (origin[2] - height).abs() < NEAR && facing > 0.0 {
                        over = over.or_else(|| face_of(entity, normal));
                    }
                }
                _ => {}
            }
        }
    }
    Some(Fitting {
        round: round?,
        under: under?,
        over,
        height,
    })
}

/// A fastener's part file and the faces in it.
struct Stock {
    name: String,
    path: String,
    fitting: Fitting,
}

impl Session {
    /// The part file for `wanted` beside the assembly, written if it is not there yet.
    fn standard_file(&mut self, wanted: &Wanted) -> Result<(PathBuf, String), BusError> {
        let designation = wanted.designation();
        let relative = format!("{STANDARD_FOLDER}/{designation}.{}", package::EXTENSION);
        let file = self.link_base().join(&relative);
        if !file.exists() {
            write_part(&file, wanted)?;
        }
        Ok((file, relative))
    }

    /// The bodies of the only part of the file at `file`.
    fn standard_bodies(&mut self, file: &Path) -> Result<Vec<DisplayBody>, BusError> {
        let shown = file.display();
        let mut loader = self.loader_for(&self.source_of(self.bus.working()));
        let source = loader.open(file).map_err(rejected)?;
        let part = source
            .project
            .parts()
            .next()
            .map(|p| p.id.clone())
            .ok_or_else(|| rejected(format!("`{shown}` holds no part")))?;
        let bodies = self.built(&source.project, &part, None);
        if bodies.is_empty() {
            return Err(rejected(format!("`{shown}` could not be built")));
        }
        Ok(bodies)
    }

    fn built(
        &mut self,
        project: &Project,
        part: &DocId,
        configuration: Option<&collet_core::ConfigId>,
    ) -> Vec<DisplayBody> {
        let mut snapshot = Snapshot::new(pruned_part(project, part));
        if let Some(configuration) = configuration {
            snapshot.active.insert(part.clone(), configuration.clone());
        }
        let states = self.modeler.rebuild(&snapshot);
        let mut bodies = self.modeler.display(&states);
        let part = part.to_string();
        bodies.retain(|b| b.part == part);
        bodies
    }

    /// Runs one command inside the open transaction if there is one, else as its own step.
    fn step(&mut self, actor: Actor, command: &str, params: Value) -> Result<Value, BusError> {
        if self.bus.open_label().is_some() {
            self.execute(command, params)
        } else {
            self.run(actor, command, params)
        }
    }

    /// `component.insert_standard`.
    pub(super) fn insert_standard(
        &mut self,
        actor: Actor,
        params: Value,
    ) -> Result<Value, BusError> {
        let params: InsertStandard = serde_json::from_value(params)
            .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))?;
        self.assembly_at(&params.assembly)?;
        let wanted = Wanted::new(
            &params.part,
            params.size.as_deref(),
            params.length.as_deref(),
            &self.bus.working().project,
        )?;
        let (_, path) = self.standard_file(&wanted)?;
        let mut insert = json!({
            "assembly": params.assembly,
            "path": path,
            "name": wanted.designation(),
        });
        if let Some(pose) = params.pose {
            insert["pose"] = json!(pose);
        }
        if let Some(fixed) = params.fixed {
            insert["fixed"] = json!(fixed);
        }
        let inserted = self.step(actor, COMPONENT_INSERT, insert)?;
        serde_json::from_value::<InsertedStandard>(inserted.clone())
            .map_err(|e| rejected(e.to_string()))?;
        Ok(inserted)
    }

    fn assembly_at(&self, assembly: &DocId) -> Result<(), BusError> {
        match self.bus.working().project.assembly(assembly) {
            Some(_) => Ok(()),
            None => Err(BusError::Command(CommandError::NotFound {
                what: "assembly",
                id: assembly.to_string(),
            })),
        }
    }

    /// Every part copy of `assembly` with its bodies (part coordinates), where the mates put
    /// it.
    fn copies(&mut self, assembly: &DocId) -> Result<Copies, BusError> {
        let shown = self
            .assembly_display(assembly)
            .map_err(|e| rejected(e.to_string()))?;
        Ok(shown
            .state
            .instances
            .into_iter()
            .zip(shown.bodies)
            .collect())
    }

    fn stock(&mut self, wanted: &Wanted, radius: f64, bearing: Bearing) -> Result<Stock, BusError> {
        let (file, path) = self.standard_file(wanted)?;
        let bodies = self.standard_bodies(&file)?;
        let name = wanted.designation();
        let fitting = fitting(&bodies, radius, bearing).ok_or_else(|| {
            rejected(format!(
                "`{}` does not have the faces of a {}; delete it so that it is made again",
                file.display(),
                wanted.part.name()
            ))
        })?;
        Ok(Stock {
            name,
            path,
            fitting,
        })
    }

    /// `component.fasten`: one undo step.
    pub(super) fn fasten(&mut self, actor: Actor, params: Value) -> Result<Value, BusError> {
        let params: Fasten = serde_json::from_value(params)
            .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))?;
        self.assembly_at(&params.assembly)?;
        let own = self.bus.open_label().is_none();
        if own {
            self.begin(actor, "Smart fasteners")?;
        }
        let done = self.fasten_in(actor, &params);
        if own {
            match &done {
                Ok(_) => {
                    self.commit()?;
                }
                Err(_) => self.abort()?,
            }
        }
        serde_json::to_value(done?).map_err(|e| rejected(e.to_string()))
    }

    fn fasten_in(&mut self, actor: Actor, params: &Fasten) -> Result<Fastened, BusError> {
        let screw = params.screw.as_deref().unwrap_or("iso4762");
        if !["iso4762", "iso4017", "iso10642"].contains(&screw) {
            return Err(rejected("`screw` is iso4762, iso4017 or iso10642"));
        }
        let sunk = screw == "iso10642";
        if sunk && params.washer {
            return Err(rejected("a countersunk screw takes no washer"));
        }

        // Every hole of every part copy, in assembly coordinates.
        let mut holes = Vec::new();
        let copies = self.copies(&params.assembly)?;
        for (instance, bodies) in &copies {
            let pose = instance.pose;
            for body in bodies.iter() {
                for (mut hole, _) in holes_of(body) {
                    hole.component.clone_from(&instance.path);
                    hole.origin = pose.point(hole.origin);
                    hole.axis = turned(&pose, hole.axis);
                    hole.wall.direction = turned(&pose, hole.wall.direction);
                    for seat in hole.ends.iter_mut().flatten() {
                        seat.at = pose.point(seat.at);
                        seat.out = turned(&pose, seat.out);
                        seat.face.direction = turned(&pose, seat.face.direction);
                    }
                    holes.push(hole);
                }
            }
        }

        let (seed, end) = self.picked_hole(params, &holes)?;
        let mut seed = holes[seed].clone();
        let mut entry = seed.ends[end]
            .clone()
            .ok_or_else(|| rejected("the hole has no flat face to seat a screw on"))?;
        if params.flip {
            // The head goes on the outer face of the stack, not between two parts.
            (seed, entry) = outermost(&holes, seed, entry);
        }

        let part = standard_part(screw).ok_or_else(|| rejected("no such screw"))?;
        let size = match &params.size {
            Some(size) => size.clone(),
            None => size_for_hole(part.sizes().0, 2.0 * seed.radius)
                .ok_or_else(|| {
                    rejected(format!(
                        "no screw fits a hole of {} mm; give `size`",
                        short(2.0 * seed.radius)
                    ))
                })?
                .clone(),
        };
        let project = self.bus.working().project.clone();
        let wanted = Wanted::new(screw, Some(&size), params.length.as_deref(), &project)?;
        let half = nominal(&size).ok_or_else(|| rejected("no such size"))? / 2.0;
        let bearing = if sunk { Bearing::Top } else { Bearing::Below };
        let screw = self.stock(&wanted, half, bearing)?;
        let washer = if params.washer {
            let wanted = Wanted::new("iso7089", Some(&size), None, &project)?;
            let part = wanted.part;
            let (file, _) = self.standard_file(&wanted)?;
            let bore = self
                .standard_bodies(&file)?
                .iter()
                .flat_map(|b| b.faces.iter())
                .filter_map(|f| match f.shape {
                    Shape::Face {
                        surface: Surface::Cylinder { radius, .. },
                        ..
                    } => Some(radius),
                    _ => None,
                })
                .fold(f64::MAX, f64::min);
            if bore == f64::MAX {
                return Err(rejected(format!("the {} has no bore", part.name())));
            }
            Some(self.stock(&wanted, bore, Bearing::Below)?)
        } else {
            None
        };
        let nut = if params.nut {
            let wanted = Wanted::new("iso4032", Some(&size), None, &project)?;
            Some(self.stock(&wanted, half, Bearing::Below)?)
        } else {
            None
        };

        // The holes to fill: the picked one and, unless told otherwise, its like.
        let mut targets = vec![(seed.clone(), entry.clone())];
        if params.all.unwrap_or(true) {
            for hole in &holes {
                if hole.component != seed.component || (hole.radius - seed.radius).abs() > NEAR {
                    continue;
                }
                let seat = hole.ends.iter().flatten().find(|s| {
                    dot(s.out, entry.out) > 1.0 - 1e-6
                        && dot(sub(s.at, entry.at), entry.out).abs() < NEAR
                });
                if let Some(seat) = seat
                    && (depth(&holes, hole, seat) - depth(&holes, &seed, &entry)).abs() < NEAR
                    && !targets.iter().any(|(other, _)| other.coaxial(hole))
                {
                    targets.push((hole.clone(), seat.clone()));
                }
            }
        }
        if targets.len() > MOST_HOLES {
            return Err(rejected(format!(
                "more than {MOST_HOLES} holes; fill fewer"
            )));
        }

        // Where each nut goes, before anything is added.
        let mut far = Vec::new();
        for (hole, seat) in &targets {
            let rise = washer.as_ref().map_or(0.0, |w| w.fitting.height);
            let above = add(seat.at, scale(seat.out, rise + 0.5));
            if taken(&copies, above, seat.out, 1.4 * half) {
                return Err(rejected(
                    "there is material where a screw head would go; pick the other side of \
                     the hole",
                ));
            }
            if nut.is_none() {
                far.push(None);
                continue;
            }
            let back = scale(seat.out, -1.0);
            let found = holes
                .iter()
                .filter(|other| other.coaxial(hole))
                .flat_map(|other| {
                    let ends = other.ends.iter().flatten();
                    ends.map(move |end| (other, end))
                })
                .filter(|(_, end)| {
                    dot(end.out, back) > 1.0 - 1e-6 && dot(sub(end.at, seat.at), back) > NEAR
                })
                .max_by(|a, b| dot(a.1.at, back).total_cmp(&dot(b.1.at, back)))
                .ok_or_else(|| {
                    rejected("there is no flat face at the far end of a hole for the nut")
                })?;
            let rise = washer.as_ref().map_or(0.0, |w| w.fitting.height);
            let height = nut.as_ref().map_or(0.0, |n| n.fitting.height);
            let middle = add(found.1.at, scale(found.1.out, rise + height / 2.0));
            if taken(&copies, middle, found.1.out, 1.5 * half) {
                return Err(rejected(
                    "there is material where a nut would go: the holes do not go through \
                     the whole stack",
                ));
            }
            far.push(Some((found.0.clone(), found.1.clone())));
        }

        let mut added = Fastened {
            size,
            holes: targets.len(),
            components: Vec::new(),
            mates: Vec::new(),
        };
        for ((hole, seat), far) in targets.iter().zip(far) {
            let mut top = (
                seat.face.element(hole.component.clone()),
                seat.face.direction,
            );
            let mut rise = 0.0;
            if let Some(washer) = &washer {
                let pose = standing(seat.at, seat.out);
                let id = self.place(actor, params, washer, pose, &mut added)?;
                self.join(actor, params, hole, &top, (&id, washer, pose), &mut added)?;
                let over = washer
                    .fitting
                    .over
                    .as_ref()
                    .ok_or_else(|| rejected("the washer has no second face"))?;
                top = (over.element(vec![id]), turned(&pose, over.direction));
                rise = washer.fitting.height;
            }
            let pose = standing(add(seat.at, scale(seat.out, rise)), seat.out);
            let id = self.place(actor, params, &screw, pose, &mut added)?;
            self.join(actor, params, hole, &top, (&id, &screw, pose), &mut added)?;

            let (Some(nut), Some((other, end))) = (&nut, far) else {
                continue;
            };
            let mut top = (
                end.face.element(other.component.clone()),
                end.face.direction,
            );
            let mut rise = 0.0;
            if let Some(washer) = &washer {
                let pose = standing(end.at, end.out);
                let id = self.place(actor, params, washer, pose, &mut added)?;
                self.join(actor, params, &other, &top, (&id, washer, pose), &mut added)?;
                let over = washer
                    .fitting
                    .over
                    .as_ref()
                    .ok_or_else(|| rejected("the washer has no second face"))?;
                top = (over.element(vec![id]), turned(&pose, over.direction));
                rise = washer.fitting.height;
            }
            let pose = standing(add(end.at, scale(end.out, rise)), end.out);
            let id = self.place(actor, params, nut, pose, &mut added)?;
            self.join(actor, params, &other, &top, (&id, nut, pose), &mut added)?;
        }
        Ok(added)
    }

    /// The hole the person picked and which of its ends the screw goes in at.
    fn picked_hole(&mut self, params: &Fasten, holes: &[Hole]) -> Result<(usize, usize), BusError> {
        let element = &params.hole;
        let on = |hole: &&Hole| hole.component == element.component;
        let body = |face: &Face| element.body.is_none() || element.body == face.body;
        let (found, near) = if let Some(face) = &element.face {
            let found = holes.iter().position(|h| {
                let cones = h
                    .ends
                    .iter()
                    .flatten()
                    .filter_map(|seat| seat.cone.as_ref());
                on(&h)
                    && std::iter::once(&h.wall)
                        .chain(cones)
                        .any(|f| f.face == *face && body(f))
            });
            (found, None)
        } else if let Some(edge) = &element.edge {
            let (center, radius) = self.circle_of(params, edge)?;
            let found = holes.iter().position(|h| {
                let (off, _) = about(h.origin, h.axis, center);
                on(&h) && off < NEAR && (h.radius - radius).abs() < NEAR
            });
            (found, Some(center))
        } else {
            return Err(rejected(
                "`hole` needs the `face` or `edge` of a round hole",
            ));
        };
        let mut found = found.ok_or_else(|| {
            rejected("that is not the wall or rim of a round hole in this component")
        })?;
        let mut near = near;
        // A counterbore stands for the hole under it.
        if let Some((bore, mouth)) = bore_of(holes, found) {
            (found, near) = (bore, Some(mouth));
        }
        let hole = &holes[found];
        let score = |k: usize| {
            hole.ends[k].as_ref().map(|seat| match near {
                // By the end of the wall: a countersink's face is further out than its rim.
                Some(center) => -norm(sub(
                    add(hole.origin, scale(hole.axis, hole.span[k])),
                    center,
                )),
                // A countersink first, then upwards, then towards +Y, then +X.
                None => {
                    f64::from(u8::from(seat.cone.is_some())) * 100.0
                        + seat.out[2] * 4.0
                        + seat.out[1] * 2.0
                        + seat.out[0]
                }
            })
        };
        let mut end = match (score(0), score(1)) {
            (Some(a), Some(b)) => usize::from(b > a),
            (Some(_), None) => 0,
            _ => 1,
        };
        if params.flip && hole.ends[1 - end].is_some() {
            end = 1 - end;
        }
        Ok((found, end))
    }

    /// The centre and radius, in assembly coordinates, of the circular edge `edge`.
    fn circle_of(&mut self, params: &Fasten, edge: &Value) -> Result<(P3, f64), BusError> {
        let element = &params.hole;
        for (instance, bodies) in self.copies(&params.assembly)? {
            if instance.path != element.component {
                continue;
            }
            for entity in bodies.iter().flat_map(|b| b.edges.iter()) {
                if entity.reference.get("edge") != Some(edge) {
                    continue;
                }
                if let Shape::Edge {
                    curve: crate::measure::Curve::Circle { center, radius, .. },
                    ..
                } = entity.shape
                {
                    return Ok((instance.pose.point(center), radius));
                }
            }
        }
        Err(rejected("that edge is not a circle of this component"))
    }

    fn place(
        &mut self,
        actor: Actor,
        params: &Fasten,
        stock: &Stock,
        pose: Pose,
        added: &mut Fastened,
    ) -> Result<ComponentId, BusError> {
        let inserted = self.step(
            actor,
            COMPONENT_INSERT,
            json!({
                "assembly": params.assembly,
                "path": stock.path,
                "name": stock.name,
                "pose": pose,
                "fixed": false,
            }),
        )?;
        let inserted: InsertedStandard =
            serde_json::from_value(inserted).map_err(|e| rejected(e.to_string()))?;
        added.components.push(inserted.id.clone());
        Ok(inserted.id)
    }

    /// Concentric with the hole and coincident with what it sits on. The pose already meets
    /// both, so nothing is left to the solver.
    #[allow(clippy::too_many_arguments)]
    fn join(
        &mut self,
        actor: Actor,
        params: &Fasten,
        hole: &Hole,
        on: &(Element, V3),
        (id, stock, pose): (&ComponentId, &Stock, Pose),
        added: &mut Fastened,
    ) -> Result<(), BusError> {
        let align = |a: V3, b: V3| {
            if dot(a, b) >= 0.0 {
                "aligned"
            } else {
                "anti_aligned"
            }
        };
        let fitting = &stock.fitting;
        let mates = [
            (
                "concentric",
                hole.wall.element(hole.component.clone()),
                hole.wall.direction,
                &fitting.round,
            ),
            ("coincident", on.0.clone(), on.1, &fitting.under),
        ];
        for (kind, a, direction, face) in mates {
            let made = self.step(
                actor,
                "mate.add",
                json!({
                    "assembly": params.assembly,
                    "kind": kind,
                    "a": a,
                    "b": face.element(vec![id.clone()]),
                    "alignment": align(direction, turned(&pose, face.direction)),
                    "poses": {},
                }),
            )?;
            let made =
                serde_json::from_value(made["id"].clone()).map_err(|e| rejected(e.to_string()))?;
            added.mates.push(made);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_picks_its_screw() {
        let part = standard_part("iso4762").expect("there");
        let size = |d: f64| size_for_hole(part.sizes().0, d).map(String::as_str);
        assert_eq!(size(6.6), Some("M6"));
        assert_eq!(size(6.0), Some("M6"));
        assert_eq!(size(5.0), Some("M6"), "tap drill");
        assert_eq!(size(5.5), Some("M5"));
        assert_eq!(size(9.0), Some("M8"));
        assert_eq!(size(8.5), Some("M8"), "clearance before tap drill");
        assert_eq!(size(40.0), None);
    }

    #[test]
    fn standing_turns_z_the_way_asked() {
        for z in [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.6, 0.0, -0.8],
        ] {
            let got = turned(&standing([1.0, 2.0, 3.0], z), [0.0, 0.0, 1.0]);
            assert!(norm(sub(got, z)) < 1e-12, "{z:?} -> {got:?}");
        }
    }
}
