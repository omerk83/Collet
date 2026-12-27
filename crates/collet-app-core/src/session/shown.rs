//! Display meshes first, geometry on demand (task 19-5).
//!
//! What a part copy looks like (its mesh, and the name and shape of every face, edge and
//! vertex) is all that opening, drawing, picking and mating an assembly need. It is kept in
//! memory and in the cache folder, under a key of everything that decides it, so that opening
//! an assembly again builds no geometry. The kernel builds a part only when something asks
//! for exact geometry: a check, or a mate on a reference feature.
//!
//! An entry is only ever a saving: one that is missing, damaged or from another build of
//! Collet or its kernel is built again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Once, OnceLock};
use std::time::SystemTime;

use collet_commands::Snapshot;
use collet_core::{ConfigId, DocId};
use collet_doc::Project;
use collet_kernel_api::{Curve, EdgeId, FaceId, Mesh, Polyline, Surface};
use collet_rebuild::Status;
use sha2::{Digest, Sha256};

use super::Session;
use super::assembly::pruned_part;
use crate::measure::Shape;
use crate::modeling::{DisplayBody, Entity, Modeler};
use crate::package;

/// The bodies of one part in one configuration.
pub(super) type Bodies = Arc<Vec<DisplayBody>>;

const MAGIC: &[u8; 8] = b"cltshow1";
/// How much the folder may hold before the entries used longest ago go.
const DISK_LIMIT: u64 = 1 << 30;
/// How many parts stay in memory.
const MEMORY_LIMIT: usize = 512;

/// The display bodies a session has at hand.
#[derive(Default)]
pub(super) struct Meshes {
    held: HashMap<String, Bodies>,
}

/// What tells this build of the program from another: names and meshes may differ.
fn program() -> &'static str {
    static STAMP: OnceLock<String> = OnceLock::new();
    STAMP.get_or_init(|| {
        let exe = std::env::current_exe().and_then(std::fs::metadata);
        let changed = exe.ok().map(|m| (m.len(), m.modified().ok()));
        format!("{} {changed:?}", env!("CARGO_PKG_VERSION"))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Session {
    /// How many feature results this session's kernel has built and holds: none after
    /// opening an assembly whose parts all came from the cache.
    pub fn features_built(&self) -> usize {
        self.modeler.engine().cached()
    }

    /// The bodies of `part` of `project` in `configuration`, from the cache or built.
    pub(super) fn shown_part(
        &mut self,
        project: &Project,
        part: &DocId,
        configuration: Option<&ConfigId>,
    ) -> Bodies {
        let mut snapshot = Snapshot::new(pruned_part(project, part));
        if let Some(configuration) = configuration {
            snapshot.active.insert(part.clone(), configuration.clone());
        }
        // Scripted features come from files that the key does not cover.
        let builtin = snapshot.project.parts().all(|p| {
            p.features
                .iter()
                .all(|f| f.feature_type.as_str().starts_with("builtin/"))
        });
        let info = self.modeler.engine().kernel().info();
        let key = snapshot.digest().ok().filter(|_| builtin).map(|content| {
            let mut hasher = Sha256::new();
            for piece in [
                content.as_str(),
                part.as_str(),
                configuration.map_or("", ConfigId::as_str),
                &info.id,
                &info.version,
                program(),
            ] {
                hasher.update((piece.len() as u64).to_le_bytes());
                hasher.update(piece);
            }
            hex(&hasher.finalize())
        });
        // A kernel made elsewhere (a wrapped one in tests) may not be what its name says.
        let folder = self
            .kernel
            .is_some()
            .then(|| package::cache_folder().join("display"));
        if let Some(key) = &key {
            if let Some(found) = self.meshes.held.get(key) {
                return Arc::clone(found);
            }
            if let Some(found) = folder.as_deref().and_then(|f| read(&f.join(key))) {
                return self.meshes.hold(key.clone(), found);
            }
        }
        let built = self.modeler.build_kept(snapshot);
        let (snapshot, states) = (&built.0, &built.1);
        let mut shown = self.modeler.display(states);
        Modeler::apply_looks(&mut shown, &snapshot.effective_project());
        let wanted = part.to_string();
        shown.retain(|b| b.part == wanted);
        let whole = states.iter().all(|s| {
            s.features
                .iter()
                .all(|f| !matches!(f.status, Status::Error(_) | Status::Unknown))
        });
        match key {
            Some(key) if whole => {
                if let Some(folder) = &folder {
                    store(folder, &key, &shown);
                }
                self.meshes.hold(key, shown)
            }
            _ => Arc::new(shown),
        }
    }
}

impl Meshes {
    fn hold(&mut self, key: String, bodies: Vec<DisplayBody>) -> Bodies {
        if self.held.len() >= MEMORY_LIMIT {
            self.held.clear();
        }
        let bodies = Arc::new(bodies);
        self.held.insert(key, Arc::clone(&bodies));
        bodies
    }
}

fn read(file: &Path) -> Option<Vec<DisplayBody>> {
    let bytes = std::fs::read(file).ok()?;
    let found = decode(&bytes)?;
    // Used now, so it is among the last to go. Not being able to say so costs nothing.
    if let Ok(open) = std::fs::File::options().write(true).open(file) {
        let _ = open.set_modified(SystemTime::now());
    }
    Some(found)
}

fn store(folder: &Path, key: &str, bodies: &[DisplayBody]) {
    static TRIM: Once = Once::new();
    if std::fs::create_dir_all(folder).is_err() {
        return;
    }
    TRIM.call_once(|| trim(folder, DISK_LIMIT));
    // Without the entry the part is built again, no more.
    let _ = package::write_atomic(&folder.join(key), &encode(bodies));
}

/// Removes the entries used longest ago until the folder holds less than `limit` bytes.
fn trim(folder: &Path, limit: u64) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .filter_map(|e| {
            let e = e.ok()?;
            let meta = e.metadata().ok()?;
            meta.is_file()
                .then(|| (meta.modified().ok(), meta.len(), e.path()))
                .and_then(|(at, len, path)| Some((at?, len, path)))
        })
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (_, len, path) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

// The entry: the magic, the SHA-256 of the rest, then the bodies, numbers little-endian and
// every list behind its length.

fn encode(bodies: &[DisplayBody]) -> Vec<u8> {
    let mut out = Out(Vec::new());
    out.list(bodies, Out::body);
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&Sha256::digest(&out.0));
    file.append(&mut out.0);
    file
}

fn decode(file: &[u8]) -> Option<Vec<DisplayBody>> {
    let rest = file.strip_prefix(MAGIC.as_slice())?;
    let (sum, rest) = rest.split_at_checked(32)?;
    if Sha256::digest(rest).as_slice() != sum {
        return None;
    }
    let mut from = In(rest);
    let bodies = from.list(In::body)?;
    from.0.is_empty().then_some(bodies)
}

struct Out(Vec<u8>);

impl Out {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn f32(&mut self, v: &f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn point(&mut self, p: &[f64; 3]) {
        p.iter().for_each(|v| self.f64(*v));
    }

    fn text(&mut self, v: &str) {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v.as_bytes());
    }

    fn list<T>(&mut self, items: &[T], mut one: impl FnMut(&mut Out, &T)) {
        self.u32(items.len() as u32);
        items.iter().for_each(|item| one(self, item));
    }

    fn colour(&mut self, colour: &Option<[f32; 3]>) {
        self.0.push(u8::from(colour.is_some()));
        colour.iter().flatten().for_each(|v| self.f32(v));
    }

    fn surface(&mut self, surface: &Surface) {
        match surface {
            Surface::Plane { origin, normal } => {
                self.0.push(1);
                self.point(origin);
                self.point(normal);
            }
            Surface::Cylinder {
                origin,
                axis,
                radius,
            } => {
                self.0.push(2);
                self.point(origin);
                self.point(axis);
                self.f64(*radius);
            }
            Surface::Sphere { center, radius } => {
                self.0.push(3);
                self.point(center);
                self.f64(*radius);
            }
            Surface::Cone {
                apex,
                axis,
                half_angle,
            } => {
                self.0.push(4);
                self.point(apex);
                self.point(axis);
                self.f64(*half_angle);
            }
            Surface::Torus {
                center,
                axis,
                major,
                minor,
            } => {
                self.0.push(5);
                self.point(center);
                self.point(axis);
                self.f64(*major);
                self.f64(*minor);
            }
            Surface::Other => self.0.push(0),
        }
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Other => self.0.push(0),
            Shape::Face {
                surface,
                area,
                point,
            } => {
                self.0.push(1);
                self.surface(surface);
                self.f64(*area);
                self.point(point);
            }
            Shape::Edge {
                curve,
                length,
                point,
                round,
            } => {
                self.0.push(2);
                match curve {
                    Curve::Line { dir } => {
                        self.0.push(1);
                        self.point(dir);
                    }
                    Curve::Circle {
                        center,
                        axis,
                        radius,
                    } => {
                        self.0.push(2);
                        self.point(center);
                        self.point(axis);
                        self.f64(*radius);
                    }
                    Curve::Other => self.0.push(0),
                }
                self.f64(*length);
                self.point(point);
                match round {
                    Some(radius) => {
                        self.0.push(1);
                        self.f64(*radius);
                    }
                    None => self.0.push(0),
                }
            }
            Shape::Point(p) => {
                self.0.push(3);
                self.point(p);
            }
        }
    }

    fn entity(&mut self, entity: &Entity) {
        self.text(&entity.name);
        self.text(&entity.reference.to_string());
        self.shape(&entity.shape);
    }

    fn body(&mut self, body: &DisplayBody) {
        self.text(&body.part);
        self.text(&body.feature);
        self.u32(body.slot);
        self.colour(&body.colour);
        self.list(&body.face_colours, Out::colour);
        self.0.push(u8::from(body.hidden));
        self.list(&body.mesh.positions, Out::point);
        self.list(&body.mesh.triangles, |o, t| {
            t.iter().for_each(|v| o.u32(*v))
        });
        self.list(&body.mesh.triangle_face, |o, f| o.u32(f.0));
        self.list(&body.mesh.edges, |o, line| {
            o.u32(line.edge.0);
            o.list(&line.points, Out::point);
        });
        self.list(&body.faces, Out::entity);
        self.list(&body.edges, Out::entity);
        self.list(&body.vertices, |o, (entity, at)| {
            o.entity(entity);
            o.point(at);
        });
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn f32(&mut self) -> Option<f32> {
        self.take().map(f32::from_le_bytes)
    }

    fn f64(&mut self) -> Option<f64> {
        self.take().map(f64::from_le_bytes)
    }

    fn point(&mut self) -> Option<[f64; 3]> {
        Some([self.f64()?, self.f64()?, self.f64()?])
    }

    fn text(&mut self) -> Option<String> {
        let length = self.u32()? as usize;
        let (head, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        String::from_utf8(head.to_vec()).ok()
    }

    fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let length = self.u32()? as usize;
        // Every item takes at least a byte.
        if length > self.0.len() {
            return None;
        }
        (0..length).map(|_| one(self)).collect()
    }

    fn colour(&mut self) -> Option<Option<[f32; 3]>> {
        Some(match self.u8()? {
            0 => None,
            _ => Some([self.f32()?, self.f32()?, self.f32()?]),
        })
    }

    fn surface(&mut self) -> Option<Surface> {
        Some(match self.u8()? {
            0 => Surface::Other,
            1 => Surface::Plane {
                origin: self.point()?,
                normal: self.point()?,
            },
            2 => Surface::Cylinder {
                origin: self.point()?,
                axis: self.point()?,
                radius: self.f64()?,
            },
            3 => Surface::Sphere {
                center: self.point()?,
                radius: self.f64()?,
            },
            4 => Surface::Cone {
                apex: self.point()?,
                axis: self.point()?,
                half_angle: self.f64()?,
            },
            5 => Surface::Torus {
                center: self.point()?,
                axis: self.point()?,
                major: self.f64()?,
                minor: self.f64()?,
            },
            _ => return None,
        })
    }

    fn shape(&mut self) -> Option<Shape> {
        Some(match self.u8()? {
            0 => Shape::Other,
            1 => Shape::Face {
                surface: self.surface()?,
                area: self.f64()?,
                point: self.point()?,
            },
            2 => Shape::Edge {
                curve: match self.u8()? {
                    0 => Curve::Other,
                    1 => Curve::Line { dir: self.point()? },
                    2 => Curve::Circle {
                        center: self.point()?,
                        axis: self.point()?,
                        radius: self.f64()?,
                    },
                    _ => return None,
                },
                length: self.f64()?,
                point: self.point()?,
                round: match self.u8()? {
                    0 => None,
                    1 => Some(self.f64()?),
                    _ => return None,
                },
            },
            3 => Shape::Point(self.point()?),
            _ => return None,
        })
    }

    fn entity(&mut self) -> Option<Entity> {
        Some(Entity {
            name: self.text()?,
            reference: serde_json::from_str(&self.text()?).ok()?,
            shape: self.shape()?,
        })
    }

    fn body(&mut self) -> Option<DisplayBody> {
        Some(DisplayBody {
            part: self.text()?,
            feature: self.text()?,
            slot: self.u32()?,
            colour: self.colour()?,
            face_colours: self.list(In::colour)?,
            hidden: self.u8()? != 0,
            mesh: Mesh {
                positions: self.list(In::point)?,
                triangles: self.list(|i| Some([i.u32()?, i.u32()?, i.u32()?]))?,
                triangle_face: self.list(|i| i.u32().map(FaceId))?,
                edges: self.list(|i| {
                    Some(Polyline {
                        edge: EdgeId(i.u32()?),
                        points: i.list(In::point)?,
                    })
                })?,
            },
            faces: self.list(In::entity)?,
            edges: self.list(In::entity)?,
            vertices: self.list(|i| Some((i.entity()?, i.point()?)))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collet_core::{IdSource, RandomIds};
    use serde_json::json;

    fn body() -> DisplayBody {
        let face = Entity {
            name: "f_a/top".to_owned(),
            reference: json!({"face": "f_a/top"}),
            shape: Shape::Face {
                surface: Surface::Cylinder {
                    origin: [1.0, 2.0, 3.0],
                    axis: [0.0, 0.0, 1.0],
                    radius: 4.0,
                },
                area: 5.0,
                point: [6.0, 7.0, 8.0],
            },
        };
        let edge = Entity {
            shape: Shape::Edge {
                curve: Curve::Line {
                    dir: [1.0, 0.0, 0.0],
                },
                length: 9.0,
                point: [0.5; 3],
                round: Some(2.0),
            },
            ..Entity::default()
        };
        DisplayBody {
            part: "d_a".to_owned(),
            feature: "f_a".to_owned(),
            slot: 1,
            colour: Some([0.1, 0.2, 0.3]),
            face_colours: vec![None, Some([1.0, 0.0, 0.0])],
            hidden: true,
            mesh: Mesh {
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                triangles: vec![[0, 1, 2]],
                triangle_face: vec![FaceId(0)],
                edges: vec![Polyline {
                    edge: EdgeId(3),
                    points: vec![[0.0; 3], [1.0, 0.0, 0.0]],
                }],
            },
            faces: vec![face],
            edges: vec![edge],
            vertices: vec![(
                Entity {
                    shape: Shape::Point([1.0; 3]),
                    ..Entity::default()
                },
                [1.0; 3],
            )],
        }
    }

    #[test]
    fn an_entry_reads_back_and_a_damaged_one_does_not() {
        let bodies = vec![body(), body()];
        let file = encode(&bodies);
        assert_eq!(decode(&file), Some(bodies));
        for cut in [0, 7, 20, file.len() - 1] {
            assert_eq!(decode(&file[..cut]), None, "{cut}");
        }
        let mut changed = file.clone();
        changed[file.len() / 2] ^= 1;
        assert_eq!(decode(&changed), None);
    }

    #[test]
    fn the_folder_is_kept_under_its_limit() {
        let name = format!("collet-trim-{}", RandomIds.suffix());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("folder");
        for (name, age) in [("old", 100), ("new", 0)] {
            let file = folder.as_path().join(name);
            std::fs::write(&file, [0; 10]).expect("write");
            let at = SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options()
                .write(true)
                .open(&file)
                .expect("open")
                .set_modified(at)
                .expect("time");
        }
        trim(&folder, 15);
        assert!(!folder.as_path().join("old").exists());
        assert!(folder.as_path().join("new").exists());
        let _ = std::fs::remove_dir_all(folder);
    }
}
