//! `part.export` through a real session on OpenCASCADE: a block with a hole written as STL
//! and 3MF, read back and checked against closed forms. Skipped without a kernel unless
//! `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::io::Cursor;
use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use collet_kernel_api::{FaceId, Mesh};
use serde_json::{Value, json};

struct Model {
    session: Session,
    part: Value,
    dir: PathBuf,
}

impl Model {
    fn new(name: &str) -> Option<Model> {
        let dir = std::env::temp_dir().join(format!("collet-export-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Export").unwrap();
        if session.use_kernel(KernelChoice::Occt).is_err() {
            let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
            assert!(
                !required.split(',').any(|k| k.trim() == "occt"),
                "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
            );
            eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
            return None;
        }
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
            .unwrap()["id"]
            .clone();
        Some(Model { session, part, dir })
    }

    fn run(&mut self, command: &str, mut params: Value) -> Result<Value, String> {
        if command != "part.export" {
            params["part"] = self.part.clone();
        }
        self.session
            .run(Actor::Cli, command, params)
            .map_err(|e| e.to_string())
    }

    fn create(&mut self, kind: &str, definition: Value) -> Value {
        self.run(
            "feature.create",
            json!({"type": kind, "definition": definition}),
        )
        .unwrap_or_else(|e| panic!("{kind}: {e}"))["id"]
            .clone()
    }

    /// A 40 x 20 x 10 block with a hole of radius 4 through it, on the XY plane.
    fn block_with_hole(&mut self) -> Value {
        let square = |prefix: &str, x: f64, w: f64, h: f64| {
            let p = [[x, 0.0], [x + w, 0.0], [x + w, h], [x, h]];
            (0..4)
                .map(|i| {
                    json!({"id": format!("e_{prefix}{}", i + 1),
                           "line": {"from": p[i], "to": p[(i + 1) % 4]}})
                })
                .collect::<Vec<_>>()
        };
        let base = self.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": square("a", 0.0, 40.0, 20.0)}),
        );
        let block = self.create(
            "builtin/extrude",
            json!({"profile": {"sketch": base}, "depth": "10 mm"}),
        );
        let hole = self.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"},
                   "entities": [{"id": "e_h1", "circle": {"center": [20, 10], "radius": 4}}]}),
        );
        self.create(
            "builtin/extrude",
            json!({"profile": {"sketch": hole}, "depth": "20 mm", "operation": "cut"}),
        );
        block
    }

    fn export(&mut self, params: Value) -> Result<Value, String> {
        self.run("part.export", params)
    }

    fn out(&self, name: &str) -> String {
        self.dir.join(name).display().to_string()
    }
}

/// The triangles of an STL as a mesh, so that the mesh checks apply to the file.
fn mesh_of(triangles: &[[[f64; 3]; 3]]) -> Mesh {
    let mut mesh = Mesh::default();
    for t in triangles {
        let base = mesh.positions.len() as u32;
        mesh.positions.extend_from_slice(t);
        mesh.triangles.push([base, base + 1, base + 2]);
        mesh.triangle_face.push(FaceId(0));
    }
    mesh
}

#[test]
fn a_block_with_a_hole_exports_closed_and_to_volume_in_both_stl_forms() {
    let Some(mut m) = Model::new("stl") else {
        return;
    };
    m.block_with_hole();
    let exact = 40.0 * 20.0 * 10.0 - PI * 16.0 * 10.0;
    for (file, format) in [("a.stl", "stl"), ("b.stl", "stl-ascii")] {
        let path = m.out(file);
        let result = m.export(json!({"path": path, "format": format})).unwrap();
        assert_eq!(result["bodies"].as_array().unwrap().len(), 1);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(result["bytes"], json!(bytes.len()));
        let mesh = mesh_of(&collet_io::parse_stl(&bytes).unwrap());
        // f32 coordinates: weld to a tenth of a micron.
        mesh.check_watertight(1e-4).unwrap();
        // The hole is a polygon inside the circle, so the mesh is a little heavier than the
        // solid; the 0.05 mm tolerance bounds the difference by the hole's perimeter.
        let tolerance = 2.0 * PI * 4.0 * 10.0 * 0.05;
        assert!(
            (mesh.volume() - exact).abs() < tolerance,
            "{format}: mesh {} against solid {exact}",
            mesh.volume()
        );
    }
}

#[test]
fn the_format_follows_the_extension_and_a_finer_tolerance_makes_more_triangles() {
    let Some(mut m) = Model::new("ext") else {
        return;
    };
    m.block_with_hole();
    let coarse = m
        .export(json!({"path": m.out("c.3mf"), "tolerance": 0.5}))
        .unwrap();
    let fine = m
        .export(json!({"path": m.out("f.3mf"), "tolerance": 0.005}))
        .unwrap();
    assert_eq!(coarse["format"], json!("3mf"));
    let count = |r: &Value| r["bodies"][0]["triangles"].as_u64().unwrap();
    assert!(count(&fine) > count(&coarse), "{coarse:#} {fine:#}");
    let bad = m.export(json!({"path": m.out("x.obj")})).unwrap_err();
    assert!(bad.contains("format"), "{bad}");
    let bad = m
        .export(json!({"path": m.out("x.stl"), "tolerance": 0.0}))
        .unwrap_err();
    assert!(bad.contains("tolerance"), "{bad}");
}

#[test]
fn the_3mf_has_one_named_object_per_visible_body_in_order() {
    let Some(mut m) = Model::new("3mf") else {
        return;
    };
    let first = m.block_with_hole();
    // A second, separate body: a block beside the first, and a third one that is hidden.
    let feature = |m: &mut Model, x: f64| {
        let sketch = m.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": [
                {"id": "e_b1", "line": {"from": [x, 30], "to": [x + 5.0, 30]}},
                {"id": "e_b2", "line": {"from": [x + 5.0, 30], "to": [x + 5.0, 35]}},
                {"id": "e_b3", "line": {"from": [x + 5.0, 35], "to": [x, 35]}},
                {"id": "e_b4", "line": {"from": [x, 35], "to": [x, 30]}}]}),
        );
        m.create(
            "builtin/extrude",
            json!({"profile": {"sketch": sketch}, "depth": "5 mm", "operation": "new"}),
        )
    };
    let second = feature(&mut m, 0.0);
    let third = feature(&mut m, 10.0);
    let name = "Base & <plate> \"1\" 'x'";
    m.run("body.rename", json!({"feature": first, "name": name}))
        .unwrap();
    m.run("body.set_hidden", json!({"feature": third, "hidden": true}))
        .unwrap();

    let path = m.out("two.3mf");
    let result = m.export(json!({"path": path})).unwrap();
    let names: Vec<&str> = result["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "the hidden body is left out: {result:#}");
    assert_eq!(names[0], name);

    let models = threemf::read(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
    let objects = &models[0].resources.object;
    let read: Vec<&str> = objects.iter().map(|o| o.name.as_deref().unwrap()).collect();
    assert_eq!(read, names, "names and order survive the file");
    assert_eq!(models[0].build.item.len(), 2);
    let _ = second;

    // Exporting again gives the same file (stable for a slicer that reloads it).
    let again = m.out("two-again.3mf");
    m.export(json!({"path": again})).unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        std::fs::read(&again).unwrap()
    );
}

#[test]
fn nothing_visible_is_refused_with_a_reason() {
    let Some(mut m) = Model::new("empty") else {
        return;
    };
    let err = m.export(json!({"path": m.out("e.stl")})).unwrap_err();
    assert!(err.contains("no visible body"), "{err}");
}

/// The JSON and binary chunks of a GLB file.
fn glb_chunks(bytes: &[u8]) -> (Value, Vec<u8>) {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[0..4], b"glTF");
    assert_eq!(word(8), bytes.len(), "the header states the file's size");
    let json_len = word(12);
    let json = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    (json, bytes[28 + json_len..].to_vec())
}

#[test]
fn glb_has_the_volume_in_metres_and_one_material_per_colour() {
    let Some(mut model) = Model::new("glb") else {
        return;
    };
    model.block_with_hole();
    model
        .run("material.set", json!({"name": "Aluminium 6061-T6"}))
        .unwrap();
    let result = model
        .run("part.export", json!({"path": "plate.glb"}))
        .unwrap();
    assert_eq!(result["format"], "glb");
    let bytes = std::fs::read(model.dir.join("plate.glb")).unwrap();
    let (json, binary) = glb_chunks(&bytes);
    assert_eq!(json["materials"].as_array().unwrap().len(), 1);
    assert_eq!(json["materials"][0]["name"], "Aluminium 6061-T6");
    assert_eq!(
        json["materials"][0]["pbrMetallicRoughness"]["metallicFactor"],
        1.0
    );
    assert!(json["nodes"][0]["extras"]["collet_body"].is_string());

    let floats = |accessor: &Value| {
        let view = &json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        binary[start..start + len]
            .chunks_exact(4)
            .map(|c| <[u8; 4]>::try_from(c).unwrap())
            .collect::<Vec<_>>()
    };
    let primitive = &json["meshes"][0]["primitives"][0];
    let accessor =
        |name: &str| &json["accessors"][primitive["attributes"][name].as_u64().unwrap() as usize];
    let positions: Vec<f64> = floats(accessor("POSITION"))
        .into_iter()
        .map(|c| f64::from(f32::from_le_bytes(c)))
        .collect();
    let indices: Vec<usize> =
        floats(&json["accessors"][primitive["indices"].as_u64().unwrap() as usize])
            .into_iter()
            .map(|c| u32::from_le_bytes(c) as usize)
            .collect();
    let p = |i: usize| [positions[3 * i], positions[3 * i + 1], positions[3 * i + 2]];
    let volume: f64 = indices
        .chunks_exact(3)
        .map(|t| {
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum();
    let expected = (40.0 * 20.0 * 10.0 - PI * 16.0 * 10.0) * 1e-9;
    assert!(
        (volume - expected).abs() < expected * 2e-3,
        "{volume} {expected}"
    );
    // Y is up: the 10 mm thickness is along Y.
    assert!((accessor("POSITION")["max"][1].as_f64().unwrap() - 0.01).abs() < 1e-6);
}
