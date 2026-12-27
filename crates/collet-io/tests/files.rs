//! The writers against hand-made meshes and against an independent 3MF reader.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};

use collet_io::{Body, IoError, parse_stl, write_3mf, write_stl_ascii, write_stl_binary};
use collet_kernel_api::{FaceId, Mesh};

/// A cube of side `s` at `at`, counter-clockwise from outside, one vertex per corner.
fn cube(at: [f64; 3], s: f64) -> Mesh {
    let corner = |i: usize| {
        [
            at[0] + if i & 1 != 0 { s } else { 0.0 },
            at[1] + if i & 2 != 0 { s } else { 0.0 },
            at[2] + if i & 4 != 0 { s } else { 0.0 },
        ]
    };
    let triangles = [
        [0, 2, 1],
        [1, 2, 3], // bottom (z = 0, normal down)
        [4, 5, 6],
        [5, 7, 6], // top
        [0, 1, 4],
        [1, 5, 4], // front (y = 0)
        [2, 6, 3],
        [3, 6, 7], // back
        [0, 4, 2],
        [2, 4, 6], // left (x = 0)
        [1, 3, 5],
        [3, 7, 5], // right
    ];
    Mesh {
        positions: (0..8).map(corner).collect(),
        triangles: triangles.to_vec(),
        triangle_face: vec![FaceId(0); 12],
        edges: Vec::new(),
    }
}

fn volume(triangles: &[[[f64; 3]; 3]]) -> f64 {
    triangles
        .iter()
        .map(|[a, b, c]| {
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

#[test]
fn binary_and_ascii_stl_read_back_to_the_same_solid() {
    let a = cube([0.0; 3], 2.0);
    let b = cube([10.0, 0.0, 0.0], 3.0);
    let bodies = [
        Body {
            name: "A",
            mesh: &a,
        },
        Body {
            name: "B",
            mesh: &b,
        },
    ];
    let binary = write_stl_binary("two cubes", &bodies).unwrap();
    assert_eq!(binary.len(), 84 + 50 * 24);
    assert!(
        !binary.starts_with(b"solid"),
        "a binary file must not look like ASCII"
    );
    let ascii = write_stl_ascii("two cubes", &bodies).unwrap();
    assert!(ascii.starts_with(b"solid two cubes\n"));
    for bytes in [binary, ascii] {
        let triangles = parse_stl(&bytes).unwrap();
        assert_eq!(triangles.len(), 24);
        assert!((volume(&triangles) - (8.0 + 27.0)).abs() < 1e-5);
    }
}

#[test]
fn the_same_bodies_give_the_same_bytes() {
    let a = cube([0.0; 3], 2.0);
    let bodies = [Body {
        name: "A",
        mesh: &a,
    }];
    assert_eq!(
        write_3mf("t", &bodies).unwrap(),
        write_3mf("t", &bodies).unwrap()
    );
    assert_eq!(
        write_stl_binary("t", &bodies).unwrap(),
        write_stl_binary("t", &bodies).unwrap()
    );
}

#[test]
fn nothing_to_write_is_an_error() {
    assert!(write_3mf("t", &[]).is_err());
    assert!(write_stl_binary("t", &[]).is_err());
    assert!(write_stl_ascii("t", &[]).is_err());
}

#[test]
fn a_3mf_is_a_zip_with_one_named_object_per_body_in_order() {
    let a = cube([0.0; 3], 2.0);
    let b = cube([10.0, 0.0, 0.0], 3.0);
    let names = ["Base & <plate>", "Boss \"2\" 'x' > 1"];
    let bodies = [
        Body {
            name: names[0],
            mesh: &a,
        },
        Body {
            name: names[1],
            mesh: &b,
        },
    ];
    let bytes = write_3mf("Part & <1>", &bodies).unwrap();

    // The container.
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
    let entries: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    assert_eq!(
        entries,
        ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
    );
    let mut model = String::new();
    zip.by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut model)
        .unwrap();
    assert!(model.contains("unit=\"millimeter\""));
    // Welded: a cube has 8 vertices and 12 triangles.
    assert_eq!(model.matches("<vertex ").count(), 16);
    assert_eq!(model.matches("<triangle ").count(), 24);

    // An independent reader.
    let models = threemf::read(Cursor::new(bytes.as_slice())).unwrap();
    assert_eq!(models.len(), 1);
    let objects = &models[0].resources.object;
    assert_eq!(objects.len(), 2);
    for (object, name) in objects.iter().zip(names) {
        assert_eq!(object.name.as_deref(), Some(name));
    }
    let items = &models[0].build.item;
    let ids: Vec<usize> = items.iter().map(|i| i.objectid).collect();
    let object_ids: Vec<usize> = objects.iter().map(|o| o.id).collect();
    assert_eq!(ids, object_ids, "the build lists the objects in body order");
    let mesh = objects[1].mesh.as_ref().unwrap();
    assert_eq!(mesh.vertices.vertex.len(), 8);
    assert_eq!(mesh.triangles.triangle.len(), 12);
}

#[test]
fn control_characters_in_a_name_cannot_break_the_xml() {
    let a = cube([0.0; 3], 1.0);
    let bytes = write_3mf(
        "t",
        &[Body {
            name: "line\none\u{1}",
            mesh: &a,
        }],
    )
    .unwrap();
    let models = threemf::read(Cursor::new(bytes.as_slice())).unwrap();
    assert_eq!(
        models[0].resources.object[0].name.as_deref(),
        Some("line one ")
    );
}

/// One triangle that names a vertex the mesh does not have.
fn dangling() -> Mesh {
    Mesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        triangles: vec![[0, 1, 3]],
        triangle_face: vec![FaceId(0)],
        edges: Vec::new(),
    }
}

fn parse_message(bytes: &[u8]) -> String {
    match parse_stl(bytes) {
        Err(IoError::Parse(message)) => message,
        other => panic!("expected a parse error, got {other:?}"),
    }
}

#[test]
fn a_vertex_index_past_the_end_is_a_bad_mesh_and_writes_nothing() {
    let mesh = dangling();
    let bodies = [Body {
        name: "Hole",
        mesh: &mesh,
    }];
    for result in [
        write_stl_binary("Hole", &bodies),
        write_stl_ascii("Hole", &bodies),
        write_3mf("Hole", &bodies),
    ] {
        match result {
            Err(IoError::BadMesh(name)) => assert_eq!(name, "Hole"),
            other => panic!("expected BadMesh and no bytes, got {other:?}"),
        }
    }
}

#[test]
fn parse_stl_rejects_text_that_is_not_an_stl() {
    assert_eq!(parse_message(b"not a solid"), "not an STL file");
    assert_eq!(
        parse_message(b"solid cut\nvertex 1 2\nendsolid cut\n"),
        "a vertex line has no three numbers"
    );
    assert_eq!(
        parse_message(b"solid cut\nvertex 0 0 0\nendsolid cut\n"),
        "the vertices do not make whole triangles"
    );
    assert_eq!(
        parse_message(&[0xff, 0xfe, 0xfd]),
        "not a binary STL and not text"
    );
}

#[test]
fn an_empty_binary_stl_has_no_triangles() {
    let bytes = vec![0u8; 84];
    assert!(parse_stl(&bytes).unwrap().is_empty());
}

#[test]
fn a_binary_stl_whose_count_does_not_match_its_length_is_an_error() {
    // Header claims two triangles (184 bytes) but the file is short, so the binary path
    // must give up. Reading the claimed count anyway would run past the end.
    let mut bytes = b"solid cut\nvertex 1 2\n".to_vec();
    bytes.resize(90, 0);
    bytes[80..84].copy_from_slice(&2u32.to_le_bytes());
    assert_ne!(bytes.len(), 84 + 50 * 2);
    assert_eq!(parse_message(&bytes), "a vertex line has no three numbers");
}

#[test]
fn a_non_ascii_body_name_round_trips_through_3mf() {
    let mesh = cube([0.0; 3], 1.0);
    let name = "Ø 12 mm Bracket";
    let bytes = write_3mf(name, &[Body { name, mesh: &mesh }]).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
    let mut xml = String::new();
    zip.by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(
        xml.contains(&format!("name=\"{name}\"")),
        "the name attribute is the body name, as UTF-8"
    );
    let models = threemf::read(Cursor::new(bytes.as_slice())).unwrap();
    assert_eq!(models[0].resources.object[0].name.as_deref(), Some(name));
}
