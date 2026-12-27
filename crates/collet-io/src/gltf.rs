//! Binary glTF 2.0 (`.glb`), for renderers such as Blender (ADR-0044): one node and mesh per
//! body, one primitive per appearance, smooth normals within a face and sharp ones between
//! faces.
//!
//! glTF is in metres with Y up, so a point `(x, y, z)` in Collet's millimetres, Z up, is
//! written as `(x, z, -y) / 1000`. Blender's importer turns that back to Z up.

use std::collections::BTreeMap;

use collet_kernel_api::{Mesh, P3};
use serde_json::{Value, json};

use crate::{IoError, triangles};

/// How a surface looks: one glTF material.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The material's name. Unique in one file.
    pub name: String,
    /// The colour, sRGB from 0 to 1.
    pub colour: [f32; 3],
    /// 1 for bare metal, 0 for everything else.
    pub metallic: f32,
    /// 0 is a mirror, 1 is chalk.
    pub roughness: f32,
}

/// One body to write.
#[derive(Debug, Clone, Copy)]
pub struct GltfBody<'a> {
    /// The name a person sees. Any text.
    pub name: &'a str,
    /// A name that stays the same from one export to the next, so that a reader can tell
    /// which of its objects to update.
    pub id: &'a str,
    /// The body's mesh.
    pub mesh: &'a Mesh,
    /// The index into `looks` of each face, by face number. A face past the end has the
    /// first look.
    pub face_looks: &'a [usize],
}

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;

/// sRGB to linear light, which is what glTF colour factors are in.
fn linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A direction in glTF's axes (Y up).
fn y_up([x, y, z]: P3) -> P3 {
    [x, z, -y]
}

#[derive(Default)]
struct Primitive {
    /// Vertex number by face and position (to a millionth of a millimetre).
    index: BTreeMap<(u32, [i64; 3]), u32>,
    positions: Vec<P3>,
    normals: Vec<P3>,
    indices: Vec<u32>,
}

#[derive(Default)]
struct Buffer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffer {
    /// Appends `data` (a whole number of 4-byte words) and returns its accessor number.
    fn add(&mut self, data: &[u8], target: u32, mut accessor: Value) -> usize {
        self.views
            .push(json!({"buffer": 0, "byteOffset": self.bytes.len(),
                               "byteLength": data.len(), "target": target}));
        self.bytes.extend_from_slice(data);
        accessor["bufferView"] = json!(self.views.len() - 1);
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    /// A list of vectors as 32-bit floats, with the bounds glTF wants for positions.
    fn vectors(&mut self, vectors: &[[f32; 3]]) -> usize {
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        let mut data = Vec::with_capacity(vectors.len() * 12);
        for v in vectors {
            for i in 0..3 {
                min[i] = min[i].min(v[i]);
                max[i] = max[i].max(v[i]);
                data.extend_from_slice(&v[i].to_le_bytes());
            }
        }
        self.add(
            &data,
            ARRAY_BUFFER,
            json!({"componentType": FLOAT, "count": vectors.len(), "type": "VEC3",
                   "min": min, "max": max}),
        )
    }
}

/// The triangles of `body`, grouped by look.
fn primitives(body: &GltfBody<'_>, looks: usize) -> Result<BTreeMap<usize, Primitive>, IoError> {
    let mut groups: BTreeMap<usize, Primitive> = BTreeMap::new();
    let corners = triangles(body.name, body.mesh)?;
    for (number, corners) in corners.iter().enumerate() {
        let face = body.mesh.triangle_face.get(number).map_or(0, |f| f.0);
        let [a, b, c] = *corners;
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        // Twice the area along the normal, so larger triangles weigh more.
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let keys = corners.map(|p| (face, p.map(|c| (c * 1e6).round() as i64)));
        if keys[0] == keys[1] || keys[1] == keys[2] || keys[0] == keys[2] {
            continue;
        }
        let look = body
            .face_looks
            .get(face as usize)
            .copied()
            .filter(|&l| l < looks)
            .unwrap_or(0);
        let group = groups.entry(look).or_default();
        for (key, p) in keys.into_iter().zip(corners) {
            let next = group.positions.len() as u32;
            let i = *group.index.entry(key).or_insert(next);
            if i == next {
                group.positions.push(*p);
                group.normals.push([0.0; 3]);
            }
            let sum = &mut group.normals[i as usize];
            *sum = [sum[0] + normal[0], sum[1] + normal[1], sum[2] + normal[2]];
            group.indices.push(i);
        }
    }
    Ok(groups)
}

/// Writes `bodies` as one binary glTF file, with the materials `looks`. The same input
/// always gives the same bytes.
pub fn write_glb(title: &str, looks: &[Look], bodies: &[GltfBody<'_>]) -> Result<Vec<u8>, IoError> {
    if bodies.is_empty() || looks.is_empty() {
        return Err(IoError::Empty);
    }
    let mut buffer = Buffer::default();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for body in bodies {
        let mut parts = Vec::new();
        for (look, group) in primitives(body, looks.len())? {
            let positions: Vec<[f32; 3]> = group
                .positions
                .iter()
                .map(|&p| y_up(p).map(|c| (c * 1e-3) as f32))
                .collect();
            let normals: Vec<[f32; 3]> = group
                .normals
                .iter()
                .map(|&n| {
                    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    if length > 0.0 {
                        y_up(n).map(|c| (c / length) as f32)
                    } else {
                        [0.0, 1.0, 0.0]
                    }
                })
                .collect();
            let position = buffer.vectors(&positions);
            let normal = buffer.vectors(&normals);
            let data: Vec<u8> = group.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let indices = buffer.add(
                &data,
                ELEMENT_ARRAY_BUFFER,
                json!({"componentType": UNSIGNED_INT, "count": group.indices.len(),
                       "type": "SCALAR"}),
            );
            parts.push(
                json!({"attributes": {"POSITION": position, "NORMAL": normal},
                              "indices": indices, "material": look}),
            );
        }
        // A mesh without primitives is not valid glTF.
        if parts.is_empty() {
            continue;
        }
        nodes.push(json!({"name": body.name, "mesh": meshes.len(),
                          "extras": {"collet_body": body.id}}));
        meshes.push(json!({"name": body.name, "primitives": parts}));
    }
    if meshes.is_empty() {
        return Err(IoError::Empty);
    }
    let materials: Vec<Value> = looks
        .iter()
        .map(|look| {
            let [r, g, b] = look.colour.map(linear);
            json!({"name": look.name, "pbrMetallicRoughness": {
                "baseColorFactor": [r, g, b, 1.0],
                "metallicFactor": look.metallic,
                "roughnessFactor": look.roughness,
            }})
        })
        .collect();
    let document = json!({
        "asset": {"version": "2.0", "generator": "Collet"},
        "scene": 0,
        "scenes": [{"name": title, "nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": buffer.accessors,
        "bufferViews": buffer.views,
        "buffers": [{"byteLength": buffer.bytes.len()}],
    });
    container(document.to_string().into_bytes(), buffer.bytes)
}

/// The GLB container: a header, the JSON chunk and the binary chunk.
fn container(mut json: Vec<u8>, binary: Vec<u8>) -> Result<Vec<u8>, IoError> {
    json.resize(json.len().next_multiple_of(4), b' ');
    let total = 12 + 8 + json.len() + 8 + binary.len();
    let size = |n: usize| u32::try_from(n).map_err(|_| IoError::TooLarge);
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&size(total)?.to_le_bytes());
    out.extend_from_slice(&size(json.len())?.to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&size(binary.len())?.to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&binary);
    Ok(out)
}
