//! Delete and offset faces against closed forms. Runs only in a build with OCCT.
#![cfg(occt)]

use std::f64::consts::PI;

use collet_kernel_api::{
    BodyId, BoolOp, EdgeId, Extent, FaceId, KernelAdapter, Loop, Plane, Profile, Surface,
};
use collet_kernel_occt::OcctKernel;

fn block_with_hole(k: &mut OcctKernel) -> BodyId {
    let block = k
        .extrude(
            &Profile::rectangle(40.0, 30.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let hole = Profile::of(Loop::circle([12.0, 15.0], 4.0, 0));
    let pin = k
        .extrude(&hole, &Plane::XY, &Extent::blind(10.0))
        .expect("pin")
        .bodies[0]
        .id;
    k.boolean(BoolOp::Subtract, block, &[pin])
        .expect("cut")
        .bodies[0]
        .id
}

fn faces(k: &OcctKernel, body: BodyId, want: impl Fn(&Surface) -> bool) -> Vec<FaceId> {
    let topology = k.topology(body).expect("topology");
    topology
        .faces
        .iter()
        .enumerate()
        .filter(|(_, face)| want(&face.surface))
        .map(|(i, _)| FaceId(i as u32))
        .collect()
}

#[test]
fn deleting_the_wall_of_a_hole_fills_it() {
    let mut k = OcctKernel::new().expect("kernel");
    let body = block_with_hole(&mut k);
    let wall = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    let out = k.delete_faces(body, &wall).expect("delete");
    let id = out.bodies[0].id;
    let volume = k.mass_properties(id).expect("mass").volume;
    assert!((volume - 12000.0).abs() < 1e-6, "{volume}");
    assert_eq!(k.topology(id).expect("topology").faces.len(), 6);
    assert!(k.check(id).expect("check").valid);
}

#[test]
fn offsetting_the_top_thickens_and_offsetting_the_wall_narrows_the_hole() {
    let mut k = OcctKernel::new().expect("kernel");
    let body = block_with_hole(&mut k);
    let top = faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { normal, origin } if normal[2] > 0.9 && origin[2] > 9.0),
    );
    let up = k.offset_faces(body, &[(top[0], 3.0)]).expect("up").bodies[0].id;
    let volume = k.mass_properties(up).expect("mass").volume;
    assert!(
        (volume - (1200.0 - PI * 16.0) * 13.0).abs() < 1e-6,
        "{volume}"
    );
    assert!(k.check(up).expect("check").valid);

    // Outward from a hole's wall is into the hole.
    let wall = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    let narrow = k
        .offset_faces(body, &[(wall[0], 1.0)])
        .expect("narrow")
        .bodies[0]
        .id;
    let volume = k.mass_properties(narrow).expect("mass").volume;
    assert!(
        (volume - (1200.0 - PI * 9.0) * 10.0).abs() < 1e-6,
        "{volume}"
    );
    assert!(k.check(narrow).expect("check").valid);
}

#[test]
fn moving_a_hole_and_moving_a_side() {
    let mut k = OcctKernel::new().expect("kernel");
    let body = block_with_hole(&mut k);
    let wall = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    let out = k.move_faces(body, &wall, [15.0, 3.0, 0.0]).expect("move");
    let id = out.bodies[0].id;
    let mass = k.mass_properties(id).expect("mass");
    let hole = PI * 16.0 * 10.0;
    assert!(
        (mass.volume - (12000.0 - hole)).abs() < 1e-6,
        "{}",
        mass.volume
    );
    // The hole's axis is now at (27, 18).
    let x = (12000.0 * 20.0 - hole * 27.0) / (12000.0 - hole);
    assert!((mass.centroid[0] - x).abs() < 1e-6, "{:?}", mass.centroid);
    assert!(k.check(id).expect("check").valid);
    assert_eq!(k.topology(id).expect("topology").faces.len(), 7);
    assert_eq!(
        faces(&k, id, |s| matches!(s, Surface::Cylinder { .. })).len(),
        1
    );

    let side = faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { normal, origin } if normal[0] > 0.9 && origin[0] > 39.0),
    );
    let wider = k
        .move_faces(body, &side, [5.0, 7.0, 0.0])
        .expect("side")
        .bodies[0]
        .id;
    let volume = k.mass_properties(wider).expect("mass").volume;
    assert!((volume - (13500.0 - hole)).abs() < 1e-6, "{volume}");
}

#[test]
fn moving_a_round_boss_takes_it_with_its_cap() {
    let mut k = OcctKernel::new().expect("kernel");
    let block = k
        .extrude(
            &Profile::rectangle(40.0, 30.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let boss = Profile::of(Loop::circle([12.0, 15.0], 4.0, 0));
    let pin = k
        .extrude(&boss, &Plane::XY, &Extent::blind(15.0))
        .expect("boss")
        .bodies[0]
        .id;
    let body = k
        .boolean(BoolOp::Union, block, &[pin])
        .expect("join")
        .bodies[0]
        .id;
    let mut picked = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    picked.extend(faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { origin, .. } if origin[2] > 14.0),
    ));
    let out = k.move_faces(body, &picked, [15.0, 0.0, 0.0]).expect("move");
    let id = out.bodies[0].id;
    let mass = k.mass_properties(id).expect("mass");
    let cap = PI * 16.0 * 5.0;
    assert!(
        (mass.volume - (12000.0 + cap)).abs() < 1e-6,
        "{}",
        mass.volume
    );
    let x = (12000.0 * 20.0 + cap * 27.0) / (12000.0 + cap);
    assert!((mass.centroid[0] - x).abs() < 1e-6, "{:?}", mass.centroid);
    assert!(k.check(id).expect("check").valid);
}

/// A push right through the far side is refused. It crashed: OpenCASCADE calls it done and
/// gives no shape.
#[test]
fn pushing_a_face_through_the_body_is_refused() {
    let mut k = OcctKernel::new().expect("kernel");
    let block = k
        .extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let edges = k.topology(block).expect("topology");
    let upright = (0..edges.edges.len())
        .map(|i| EdgeId(i as u32))
        .find(|&e| {
            let out = k.fillet(block, &[(e, 2.0)]);
            out.is_ok_and(|o| {
                let volume = k.mass_properties(o.bodies[0].id).expect("mass").volume;
                (volume - (8000.0 - (4.0 - PI) * 10.0)).abs() < 1e-6
            })
        })
        .expect("an upright edge");
    let body = k.fillet(block, &[(upright, 2.0)]).expect("fillet").bodies[0].id;
    let top = faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { normal, origin } if normal[2].abs() > 0.9 && origin[2] > 9.0),
    );
    assert_eq!(top.len(), 1);
    for distance in [-30.0, -10.0] {
        let refused = k.offset_faces(body, &[(top[0], distance)]);
        assert!(refused.is_err(), "{distance}");
        let moved = k.move_faces(body, &top, [0.0, 0.0, distance]);
        assert!(moved.is_err(), "{distance}");
    }
    // The wall of a hole, moved or deleted out of the part, does not crash either.
    let holed = block_with_hole(&mut k);
    let wall = faces(&k, holed, |s| matches!(s, Surface::Cylinder { .. }));
    let _ = k.move_faces(holed, &wall, [500.0, 0.0, 0.0]);
    let all: Vec<FaceId> = faces(&k, holed, |_| true);
    assert!(k.delete_faces(holed, &all).is_err());
    let _ = k.move_faces(holed, &all, [1.0, 0.0, 0.0]);
    let _ = k.offset_faces(holed, &[(wall[0], 50.0)]);
}

#[test]
fn a_hole_moved_along_its_axis_stays_through() {
    let mut k = OcctKernel::new().expect("kernel");
    let body = block_with_hole(&mut k);
    let wall = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    let out = k.move_faces(body, &wall, [15.0, 0.0, 5.0]).expect("move");
    let mass = k.mass_properties(out.bodies[0].id).expect("mass");
    let hole = PI * 16.0 * 10.0;
    assert!(
        (mass.volume - (12000.0 - hole)).abs() < 1e-6,
        "{}",
        mass.volume
    );
    assert!((mass.centroid[2] - 5.0).abs() < 1e-6, "{:?}", mass.centroid);

    let still = k
        .move_faces(body, &wall, [0.0, 0.0, 5.0])
        .expect_err("refused");
    assert!(
        still.to_string().contains("nothing would change"),
        "{still}"
    );
}

#[test]
fn a_hole_moved_off_the_body_is_refused() {
    let mut k = OcctKernel::new().expect("kernel");
    let body = block_with_hole(&mut k);
    let wall = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    let gone = k
        .move_faces(body, &wall, [60.0, 0.0, 0.0])
        .expect_err("refused");
    assert!(gone.to_string().contains("off the body"), "{gone}");
}

/// Lowering a blind hole whole would bury it; the refusal says so.
#[test]
fn a_pocket_moved_into_the_body_is_refused() {
    let mut k = OcctKernel::new().expect("kernel");
    let block = k
        .extrude(
            &Profile::rectangle(40.0, 30.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let plane = Plane {
        origin: [0.0, 0.0, 6.0],
        ..Plane::XY
    };
    let hole = Profile::of(Loop::circle([12.0, 15.0], 4.0, 0));
    let pin = k
        .extrude(&hole, &plane, &Extent::blind(4.0))
        .expect("pin")
        .bodies[0]
        .id;
    let body = k
        .boolean(BoolOp::Subtract, block, &[pin])
        .expect("cut")
        .bodies[0]
        .id;
    let mut picked = faces(&k, body, |s| matches!(s, Surface::Cylinder { .. }));
    picked.extend(faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { origin, .. } if (origin[2] - 6.0).abs() < 1e-9),
    ));
    assert_eq!(picked.len(), 2);
    let buried = k
        .move_faces(body, &picked, [0.0, 0.0, -2.0])
        .expect_err("refused");
    assert!(buried.to_string().contains("inside the body"), "{buried}");
}

/// A step pushed flush leaves one face, not two on one plane: drafting beside such a seam
/// crashed the process.
#[test]
fn a_face_pushed_flush_joins_its_neighbour() {
    let mut k = OcctKernel::new().expect("kernel");
    let mut block = |width: f64, height: f64| {
        let profile = Profile::rectangle(width, 20.0);
        k.extrude(&profile, &Plane::XY, &Extent::blind(height))
            .expect("block")
            .bodies[0]
            .id
    };
    let (low, high) = (block(40.0, 10.0), block(20.0, 15.0));
    let body = k.boolean(BoolOp::Union, low, &[high]).expect("join").bodies[0].id;
    let step = faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { normal, origin } if normal[2] > 0.9 && (origin[2] - 10.0).abs() < 1e-9),
    );
    let flush = k
        .offset_faces(body, &[(step[0], 5.0)])
        .expect("flush")
        .bodies[0]
        .id;
    assert_eq!(k.topology(flush).expect("topology").faces.len(), 6);
    for face in faces(&k, flush, |_| true) {
        let _ = k.draft(flush, &[face], &Plane::XY, 0.05);
    }
}

/// A wall drawn as two collinear lines is two faces on one plane. Opening one of them opens
/// only that one.
#[test]
fn shelling_open_one_half_of_a_split_wall_leaves_the_other_closed() {
    let mut k = OcctKernel::new().expect("kernel");
    let outline = Loop::polygon(
        &[
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0, 20.0],
            [20.0, 20.0],
            [0.0, 20.0],
        ],
        0,
    );
    let body = k
        .extrude(&Profile::of(outline), &Plane::XY, &Extent::blind(15.0))
        .expect("block")
        .bodies[0]
        .id;
    let halves = faces(
        &k,
        body,
        |s| matches!(s, Surface::Plane { normal, .. } if normal[1] > 0.9),
    );
    assert_eq!(halves.len(), 2);
    // Closed wall of 1, less an opening drawn in by 1 from a 20 x 15 half.
    let expected = (12000.0 - 38.0 * 18.0 * 13.0) - 18.0 * 13.0;
    for half in halves {
        let out = k.shell(body, &[half], 1.0).expect("shell");
        let id = out.bodies[0].id;
        let volume = k.mass_properties(id).expect("mass").volume;
        assert!((volume - expected).abs() < 1e-6, "{volume}");
        assert!(k.check(id).expect("check").valid);
    }
}
