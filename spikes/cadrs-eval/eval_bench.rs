//! External evaluation: the eight kernel benchmark cases used for OCCT, SMLib and solidcore.
#![allow(dead_code)]
use cadrs_kernel::*;
use nalgebra::{Point2, Point3, Vector3};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::time::Instant;

fn p(x: f64, y: f64) -> Point2<f64> { Point2::new(x, y) }
fn line(a: Point2<f64>, b: Point2<f64>) -> Curve2 { Curve2::Line { a, b, source: None } }
fn circle(c: Point2<f64>, r: f64) -> Loop { Loop { curves: vec![Curve2::Circle { center: c, radius: r, source: None }] } }
fn polygon(pts: &[Point2<f64>]) -> Loop { let n = pts.len(); Loop { curves: (0..n).map(|i| line(pts[i], pts[(i + 1) % n])).collect() } }
fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop { polygon(&[p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]) }
fn region(outer: Loop) -> Region { Region { outer, holes: vec![], source: None } }
fn at(z: f64, regions: Vec<Region>) -> Profile {
    Profile::new(Plane { origin: Point3::new(0.0, 0.0, z), x_dir: Vector3::x_axis(), normal: Vector3::z_axis() }, regions)
}
fn front() -> Plane { Plane { origin: Point3::origin(), x_dir: Vector3::x_axis(), normal: -Vector3::y_axis() } }

/// Closed and consistently wound: after welding vertices, every directed edge has exactly one
/// opposite. Returns (watertight, signed volume).
fn mesh_check(m: &TriMesh) -> (bool, f64) {
    let mut ids: HashMap<[i64; 3], u32> = HashMap::new();
    let key = |q: &Point3<f64>| [(q.x * 1e6).round() as i64, (q.y * 1e6).round() as i64, (q.z * 1e6).round() as i64];
    let weld: Vec<u32> = m.positions.iter().map(|q| { let n = ids.len() as u32; *ids.entry(key(q)).or_insert(n) }).collect();
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    let mut vol = 0.0;
    for t in &m.indices {
        let w = [weld[t[0] as usize], weld[t[1] as usize], weld[t[2] as usize]];
        if w[0] == w[1] || w[1] == w[2] || w[0] == w[2] { continue; }
        for i in 0..3 { *edges.entry((w[i], w[(i + 1) % 3])).or_insert(0) += 1; }
        let (a, b, c) = (m.positions[t[0] as usize].coords, m.positions[t[1] as usize].coords, m.positions[t[2] as usize].coords);
        vol += a.dot(&b.cross(&c)) / 6.0;
    }
    let ok = edges.iter().all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1));
    (ok, vol)
}

fn report(k: &mut DefaultKernel, case: &str, body: BodyId, expected: Option<f64>, ms: f64) {
    let m = k.mass_properties(body).unwrap();
    let faces = k.faces(body).unwrap().len();
    let rel = expected.map(|e| format!("{:.0e}", ((m.volume - e) / e).abs())).unwrap_or("n/a".into());
    let mesh = k.tessellate(body, Tessellation { deflection: 0.01, angle: PI / 72.0 });
    let (tight, mvol) = mesh.as_ref().map(mesh_check).unwrap_or((false, f64::NAN));
    let step = k.export_step(&[body]).and_then(|bytes| {
        let back = k.import_step(&bytes)?;
        let v: f64 = back.iter().map(|b| k.mass_properties(*b).map(|m| m.volume).unwrap_or(f64::NAN)).sum();
        let f: usize = back.iter().map(|b| k.faces(*b).map(|f| f.len()).unwrap_or(0)).sum();
        Ok((bytes.len(), v, f))
    });
    let step_s = match &step { Ok((n, v, f)) => format!("{:.0e}/{}f ({} bytes)", ((v - m.volume) / m.volume).abs(), f, n), Err(e) => format!("ERR {e}") };
    if let Ok(bytes) = k.export_step(&[body]) { let _ = std::fs::create_dir_all("/tmp/cadrs-step"); let _ = std::fs::write(format!("/tmp/cadrs-step/{case}.step"), bytes); }
    println!("BENCH | {case} | {:.3} | {rel} | {faces} | step {step_s} | mesh watertight {tight} (mesh vol {mvol:.2}) | {ms:.1} ms", m.volume);
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) { let t = Instant::now(); let r = f(); (r, t.elapsed().as_secs_f64() * 1e3) }
fn one(r: Result<OpResult>, case: &str) -> Option<BodyId> {
    match r { Ok(r) if r.bodies.len() == 1 => Some(r.bodies[0]), Ok(r) => { println!("BENCH | {case} | {} bodies", r.bodies.len()); None } Err(e) => { println!("BENCH | {case} | ERROR {e}"); None } }
}
fn plate(k: &mut DefaultKernel) -> Result<OpResult> {
    k.extrude(&at(0.0, vec![Region { outer: rect(0.0, 0.0, 40.0, 20.0), holes: vec![circle(p(20.0, 10.0), 5.0)], source: None }]), Extent::Blind(10.0))
}
fn vertical_edges(k: &DefaultKernel, b: BodyId) -> Vec<EdgeId> {
    k.edges(b).unwrap().into_iter().filter(|e| matches!(e.curve, CurveKind::Line) && (e.start.z - e.end.z).abs() > 9.9
        && ((e.start.x.abs() < 1e-6 || (e.start.x - 40.0).abs() < 1e-6) && (e.start.y.abs() < 1e-6 || (e.start.y - 20.0).abs() < 1e-6))).map(|e| e.id).collect()
}
fn top_face(k: &DefaultKernel, b: BodyId, z: f64) -> FaceId {
    k.faces(b).unwrap().into_iter().find(|f| f.plane.is_some_and(|p| (p.origin.z - z).abs() < 1e-6 && p.normal.z.abs() > 0.99) && (f.center.z - z).abs() < 1e-6).expect("top face").id
}

#[test]
fn bench() {
    let mut k = DefaultKernel::new();
    let k = &mut k;

    let (b, ms) = timed(|| plate(k));
    if let Some(b) = one(b, "extrude") { report(k, "extrude", b, Some(8000.0 - PI * 250.0), ms); }

    let prof = Profile::new(front(), vec![region(polygon(&[p(8.0, 0.0), p(30.0, 0.0), p(30.0, 6.0), p(15.0, 6.0), p(15.0, 50.0), p(8.0, 50.0)]))]);
    let (b, ms) = timed(|| k.revolve(&prof, Axis { origin: Point3::origin(), dir: Vector3::z_axis() }, TAU));
    if let Some(b) = one(b, "revolve") { report(k, "revolve", b, Some(PI * 12100.0), ms); }

    // r3 circle (in the YZ plane at the origin) along a non-planar degree-3 B-spline that leaves
    // along +X.
    let poles = vec![Point3::new(0.0, 0.0, 0.0), Point3::new(15.0, 0.0, 0.0), Point3::new(30.0, 10.0, 5.0), Point3::new(40.0, 30.0, 20.0), Point3::new(30.0, 50.0, 30.0), Point3::new(10.0, 60.0, 40.0)];
    let path = PathCurve::Bspline(Bspline3 { degree: 3, knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0, 3.0], poles, weights: vec![] });
    let cprof = Profile::new(Plane { origin: Point3::origin(), x_dir: Vector3::y_axis(), normal: Vector3::x_axis() }, vec![region(circle(p(0.0, 0.0), 3.0))]);
    let spec = SweepSpec { body: BodyKind::Solid, path: vec![path], control: SweepControl::None, corners: Default::default(), faces: vec![] };
    let (b, ms) = timed(|| k.sweep_with(&cprof, &spec));
    if let Some(b) = one(b, "sweep3d") { report(k, "sweep3d", b, None, ms); }

    let loft = |k: &mut DefaultKernel, sections: Vec<LoftSection>| k.loft_with(&LoftSpec { body: BodyKind::Solid, sections, start: LoftEnd::default(), end: LoftEnd::default(), source: 9 });
    let (b, ms) = timed(|| loft(k, vec![LoftSection::Profile(at(0.0, vec![region(circle(p(0.0, 0.0), 20.0))])), LoftSection::Profile(at(30.0, vec![region(circle(p(0.0, 0.0), 10.0))]))]));
    if let Some(b) = one(b, "loft-frustum") { report(k, "loft-frustum", b, Some(PI * 30.0 / 3.0 * (400.0 + 200.0 + 100.0)), ms); }

    let (b, ms) = timed(|| loft(k, vec![
        LoftSection::Profile(at(0.0, vec![region(rect(-20.0, -20.0, 20.0, 20.0))])),
        LoftSection::Profile(at(20.0, vec![region(circle(p(0.0, 0.0), 10.0))])),
        LoftSection::Profile(at(40.0, vec![region(rect(-15.0, -15.0, 15.0, 15.0))]))]));
    if let Some(b) = one(b, "loft-sq-circle-sq") { report(k, "loft-sq-circle-sq", b, None, ms); }

    // Box minus a through cylinder (a boolean), r2 on the four vertical edges, r1 on the hole's top rim.
    let (b, ms) = timed(|| -> Result<OpResult> {
        let bx = k.extrude(&at(0.0, vec![region(rect(0.0, 0.0, 40.0, 20.0))]), Extent::Blind(10.0))?.bodies[0];
        let cyl = k.extrude(&at(-5.0, vec![region(circle(p(20.0, 10.0), 5.0))]), Extent::Blind(20.0))?.bodies[0];
        let cut = k.boolean(BoolOp::Subtract, bx, &[cyl])?.bodies[0];
        let f = k.fillet(cut, &vertical_edges(k, cut), 2.0)?.bodies[0];
        let rim: Vec<EdgeId> = k.edges(f)?.into_iter().filter(|e| (e.length - TAU * 5.0).abs() < 1e-6 && (e.mid.z - 10.0).abs() < 1e-6).map(|e| e.id).collect();
        assert_eq!(rim.len(), 1, "one top rim edge");
        k.fillet(f, &rim, 1.0)
    });
    // Expected value: the one OCCT, SMLib and solidcore all agree on (kernels.md).
    if let Some(b) = one(b, "fillet-on-boolean") { report(k, "fillet-on-boolean", b, Some(7173.222), ms); }

    let (b, ms) = timed(|| -> Result<OpResult> {
        let bx = k.extrude(&at(0.0, vec![region(rect(0.0, 0.0, 40.0, 20.0))]), Extent::Blind(10.0))?.bodies[0];
        let f = k.fillet(bx, &vertical_edges(k, bx), 2.0)?.bodies[0];
        let t = top_face(k, f, 10.0);
        k.shell(f, &[t], 1.5)
    });
    let outer = 8000.0 - (4.0 - PI) * 40.0;
    let inner = (37.0 * 17.0 - (4.0 - PI) * 0.25) * 8.5;
    if let Some(b) = one(b, "shell") { report(k, "shell", b, Some(outer - inner), ms); }

    let (b, ms) = timed(|| -> Result<OpResult> {
        let pl = plate(k)?.bodies[0];
        let t = top_face(k, pl, 10.0);
        k.move_faces(pl, &[t], &Motion::translation(Vector3::new(0.0, 0.0, 3.0)))
    });
    if let Some(b) = one(b, "move-face") { report(k, "move-face", b, Some(1.3 * (8000.0 - PI * 250.0)), ms); }
}
