//! A mesh cut by a plane.

use std::collections::HashMap;

use collet_kernel_api::{EdgeId, Mesh, Polyline};
use glam::DVec3;
use serde_json::Value;

/// The part of the model on the side the normal points to is taken away.
pub(super) struct Plane {
    pub point: DVec3,
    pub normal: DVec3,
}

fn vector(value: &Value) -> Option<DVec3> {
    let numbers: Vec<f64> = value.as_array()?.iter().filter_map(Value::as_f64).collect();
    let [x, y, z] = numbers[..] else {
        return None;
    };
    let v = DVec3::new(x, y, z);
    v.is_finite().then_some(v)
}

impl Plane {
    /// `{"axis": "x"|"y"|"z", "offset": mm}` (the cut plane is perpendicular to the axis, at
    /// that coordinate; the side of +axis is taken away, or of -axis with `"flip": true`), or
    /// `{"point": [x, y, z], "normal": [x, y, z]}`.
    pub(super) fn parse(value: Option<&Value>) -> Result<Plane, String> {
        let bad = "`plane` is `{\"axis\": \"z\", \"offset\": 10}` or \
                   `{\"point\": [x, y, z], \"normal\": [x, y, z]}`";
        let Some(plane) = value.filter(|v| v.is_object()) else {
            return Err(bad.to_owned());
        };
        let flip = plane["flip"].as_bool().unwrap_or(false);
        let (point, normal) = if let Some(axis) = plane["axis"].as_str() {
            let normal = match axis.to_ascii_lowercase().as_str() {
                "x" => DVec3::X,
                "y" => DVec3::Y,
                "z" => DVec3::Z,
                _ => return Err(bad.to_owned()),
            };
            let offset = match plane.get("offset") {
                None | Some(Value::Null) => 0.0,
                Some(v) => v.as_f64().filter(|o| o.is_finite()).ok_or(bad)?,
            };
            (normal * offset, normal)
        } else {
            let point = vector(&plane["point"]).ok_or(bad)?;
            let normal = vector(&plane["normal"]).ok_or(bad)?;
            (point, normal)
        };
        let normal = normal.try_normalize().ok_or("the plane's normal is zero")?;
        Ok(Plane {
            point,
            normal: if flip { -normal } else { normal },
        })
    }

    fn side(&self, p: [f64; 3]) -> f64 {
        self.normal.dot(DVec3::from_array(p) - self.point)
    }
}

/// The mesh without what is on the normal's side, with the outline of the cut as edges.
pub(super) fn cut(mesh: &Mesh, plane: &Plane) -> Mesh {
    let mut out = Mesh {
        positions: mesh.positions.clone(),
        ..Mesh::default()
    };
    // The point where the segment between two vertices meets the plane, made once.
    let mut crossings: HashMap<(u32, u32), u32> = HashMap::new();
    let mut outline: Vec<[[f64; 3]; 2]> = Vec::new();
    for (triangle, face) in mesh.triangles.iter().zip(&mesh.triangle_face) {
        let Some(corners) = triangle
            .map(|i| mesh.positions.get(i as usize))
            .into_iter()
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let depth: Vec<f64> = corners.iter().map(|p| plane.side(**p)).collect();
        // Sutherland-Hodgman against one plane: the polygon of what stays.
        let mut polygon: Vec<u32> = Vec::new();
        let mut on_plane: Vec<u32> = Vec::new();
        for k in 0..3 {
            let next = (k + 1) % 3;
            let (a, b) = (triangle[k], triangle[next]);
            let (da, db) = (depth[k], depth[next]);
            if da <= 0.0 {
                polygon.push(a);
            }
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                let key = (a.min(b), a.max(b));
                let index = *crossings.entry(key).or_insert_with(|| {
                    let t = da / (da - db);
                    let (pa, pb) = (corners[k], corners[next]);
                    let p = [0, 1, 2].map(|i| pa[i] + (pb[i] - pa[i]) * t);
                    out.positions.push(p);
                    (out.positions.len() - 1) as u32
                });
                polygon.push(index);
                on_plane.push(index);
            } else if da == 0.0 {
                on_plane.push(a);
            }
        }
        if polygon.len() >= 3 {
            for k in 1..polygon.len() - 1 {
                out.triangles.push([polygon[0], polygon[k], polygon[k + 1]]);
                out.triangle_face.push(*face);
            }
        }
        if let [a, b] = on_plane[..]
            && polygon.len() >= 3
            && a != b
        {
            outline.push([out.positions[a as usize], out.positions[b as usize]]);
        }
    }
    // The model's own edges, as far as they are on the staying side.
    for line in &mesh.edges {
        let mut run: Vec<[f64; 3]> = Vec::new();
        let flush = |run: &mut Vec<[f64; 3]>, out: &mut Mesh| {
            if run.len() >= 2 {
                out.edges.push(Polyline {
                    edge: line.edge,
                    points: std::mem::take(run),
                });
            }
            run.clear();
        };
        for pair in line.points.windows(2) {
            let (da, db) = (plane.side(pair[0]), plane.side(pair[1]));
            if da > 0.0 && db > 0.0 {
                flush(&mut run, &mut out);
                continue;
            }
            let at = |t: f64| [0, 1, 2].map(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * t);
            let start = if da > 0.0 {
                at(da / (da - db))
            } else {
                pair[0]
            };
            let end = if db > 0.0 {
                at(da / (da - db))
            } else {
                pair[1]
            };
            if run.last() != Some(&start) {
                flush(&mut run, &mut out);
                run.push(start);
            }
            run.push(end);
        }
        flush(&mut run, &mut out);
    }
    for segment in outline {
        out.edges.push(Polyline {
            edge: EdgeId(0),
            points: segment.to_vec(),
        });
    }
    compact(out)
}

/// The mesh with only the vertices its triangles use, so that what was cut away does not
/// count in the box around it.
fn compact(mut mesh: Mesh) -> Mesh {
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut positions = Vec::new();
    for corner in mesh.triangles.iter_mut().flatten() {
        *corner = *map.entry(*corner).or_insert_with(|| {
            positions.push(mesh.positions[*corner as usize]);
            (positions.len() - 1) as u32
        });
    }
    mesh.positions = positions;
    mesh
}
