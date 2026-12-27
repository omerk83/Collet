//! External evaluation: definition-of-done scenario 1 (plate, hole on top face, four fillets;
//! then width 40 -> 60; then a pocket inserted before the hole and the fillet).
use cadrs_core::applied::{EdgeOrFace, FilletFeature};
use cadrs_core::commands::{AddExtrude, AddFeature, AddSketch, EditSketch, MoveFeature, SetExtrude};
use cadrs_core::document::{BooleanOp, Document, EdgeRef, EndType, ExtrudeFeature};
use cadrs_core::parts::face_plane;
use cadrs_core::rebuild::{self, Build};
use cadrs_core::samples;
use cadrs_core::{ElementId, Feature, FeatureId, History, Part};
use cadrs_sketch::{PlaneRef, SketchOp, Vec2};
use std::f64::consts::PI;

struct Doc { d: Document, h: History, el: ElementId }
impl Doc {
    fn features(&self) -> Vec<Feature> { self.d.element(self.el).unwrap().features().to_vec() }
    fn build(&self) -> std::sync::Arc<Build> { rebuild::build(&self.features()) }
    fn report(&self, what: &str, expected: f64) -> bool {
        let b = self.build();
        let vol: f64 = b.parts.iter().map(|p| p.mass.unwrap().volume).sum();
        let faces: usize = b.parts.iter().map(|p| p.solid.faces.len()).sum();
        let ok = b.errors.is_empty() && (vol - expected).abs() < 1e-3;
        println!("RESULT {what}: volume {vol:.4} expected {expected:.4} faces {faces} parts {} errors {:?} warnings {:?} elapsed {:?} => {}",
            b.parts.len(), b.errors, b.warnings, b.elapsed, if ok { "PASS" } else { "FAIL" });
        ok
    }
    fn sketch(&mut self, plane: PlaneRef, ops: Vec<SketchOp>) -> FeatureId {
        let f = FeatureId::new();
        self.h.execute(&mut self.d, &AddSketch { element: self.el, feature: f, plane: Some(plane) }).unwrap();
        for op in ops { self.edit(f, op); }
        f
    }
    fn edit(&mut self, f: FeatureId, op: SketchOp) {
        self.h.execute(&mut self.d, &EditSketch { element: self.el, feature: f, op }).unwrap();
    }
    fn extrude(&mut self, s: FeatureId, seed: Vec2, depth: f64, tweak: impl FnOnce(&mut ExtrudeFeature)) -> FeatureId {
        let g = self.d.element(self.el).unwrap().feature(s).unwrap().sketch().unwrap().geometry.clone();
        let regions = samples::region_refs(s, &g, &[seed]);
        assert_eq!(regions.len(), 1, "region at {seed:?}");
        let mut e = samples::extrude_of(regions, depth);
        tweak(&mut e);
        let f = FeatureId::new();
        self.h.execute(&mut self.d, &AddExtrude { element: self.el, feature: f, extrude: ExtrudeFeature::default() }).unwrap();
        self.h.execute(&mut self.d, &SetExtrude { element: self.el, feature: f, extrude: e, label: "Extrude".into() }).unwrap();
        f
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> SketchOp {
    let v = Vec2::new;
    SketchOp::AddPolyline { points: vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)], closed: true, construction: false, label: "Add rectangle" }
}
fn edge_at(part: &Part, p: [f64; 3]) -> EdgeRef {
    let e = part.solid.edges.iter().min_by(|a, b| a.distance(p).total_cmp(&b.distance(p))).unwrap();
    assert!(e.distance(p) < 1e-3, "no edge at {p:?}");
    EdgeRef { part: part.id, edge: e.name, seed: p }
}
/// The top face (normal +z) containing `p`, as a sketch plane, and `p` in its coordinates.
fn top_plane(doc: &Doc, base: FeatureId, p: [f64; 3]) -> (PlaneRef, impl Fn([f64; 3]) -> Vec2 + use<>) {
    let b = doc.build();
    let part = &b.parts[0];
    let s = &part.solid;
    let i = (0..s.faces.len()).find(|&i| s.faces[i].plane.is_some_and(|pl| pl.normal()[2] > 0.999) && s.face_contains(i, p)).expect("top face");
    let plane = face_plane(&doc.features(), base, s.faces[i].name).expect("face plane");
    let fr = plane.frame();
    let local = move |w: [f64; 3]| {
        let d = [w[0] - fr.origin[0], w[1] - fr.origin[1], w[2] - fr.origin[2]];
        Vec2::new(d[0] * fr.u[0] + d[1] * fr.u[1] + d[2] * fr.u[2], d[0] * fr.v[0] + d[1] * fr.v[1] + d[2] * fr.v[2])
    };
    (plane, local)
}

#[test]
fn scenario_1() {
    let d = Document::new("eval");
    let el = d.elements[0].id;
    let mut doc = Doc { d, h: History::default(), el };
    let fillets = (4.0 - PI) * 4.0 * 10.0;
    let hole = PI * 25.0 * 10.0;

    // Base: 40 x 20 x 10.
    let s1 = doc.sketch(PlaneRef::Top, vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let e1 = doc.extrude(s1, Vec2::new(20.0, 10.0), 10.0, |e| e.op = BooleanOp::New);
    let mut ok = doc.report("plate", 8000.0);

    // r5 hole sketched on the top face at world (20, 10), cut through all.
    let (plane, local) = top_plane(&doc, e1, [20.0, 10.0, 10.0]);
    let c = local([20.0, 10.0, 10.0]);
    let s2 = doc.sketch(plane, vec![SketchOp::AddCircle { center: c, radius: 5.0, construction: false }]);
    let _e2 = doc.extrude(s2, c, 10.0, |e| { e.op = BooleanOp::Remove; e.end = EndType::ThroughAll; e.flip = true; });
    if !doc.report("hole (flip=true)", 8000.0 - hole) {
        println!("NOTE: retrying the cut with flip=false");
        let f = doc.features().last().unwrap().clone();
        let mut e = f.extrude().unwrap().clone();
        e.flip = false;
        doc.h.execute(&mut doc.d, &SetExtrude { element: doc.el, feature: f.id, extrude: e, label: "flip".into() }).unwrap();
        ok &= doc.report("hole (flip=false)", 8000.0 - hole);
    }

    // r2 on the four vertical edges.
    let part = doc.build().parts[0].clone();
    let edges: Vec<EdgeOrFace> = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]].iter()
        .map(|p| EdgeOrFace::Edge(edge_at(&part, [p[0], p[1], 5.0]))).collect();
    for e in &edges { if let EdgeOrFace::Edge(r) = e { println!("stored edge name: {:?}", r.edge); } }
    let add = AddFeature::fillet(doc.el, FeatureId::new(), FilletFeature { entities: edges, size: 2.0, size_expr: "2 mm".into(), ..FilletFeature::default() });
    doc.h.execute(&mut doc.d, &add).unwrap();
    ok &= doc.report("base, W=40", 8000.0 - hole - fillets);

    // Width 40 -> 60: move the two sketch points at x = 40.
    let g = doc.d.element(doc.el).unwrap().feature(s1).unwrap().sketch().unwrap().geometry.clone();
    let moves: Vec<_> = g.points.iter().filter(|(_, p)| (p.pos.x - 40.0).abs() < 1e-9).map(|(id, p)| (id, Vec2::new(60.0, p.pos.y))).collect();
    assert_eq!(moves.len(), 2);
    doc.edit(s1, SketchOp::MovePoints { moves });
    ok &= doc.report("W=60", 12000.0 - hole - fillets);

    // A pocket (8 x 4, 2 deep, at world x 44..52, y 8..12) added, then moved to just after the
    // base extrude, before the hole and the fillet.
    let (plane, local) = top_plane(&doc, e1, [48.0, 10.0, 10.0]);
    let (a, b) = (local([44.0, 8.0, 10.0]), local([52.0, 12.0, 10.0]));
    let s3 = doc.sketch(plane, vec![rect(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))]);
    let e3 = doc.extrude(s3, local([48.0, 10.0, 10.0]), 2.0, |e| { e.op = BooleanOp::Remove; e.flip = true; });
    if !doc.report("pocket appended (flip=true)", 12000.0 - hole - fillets - 64.0) {
        let f = doc.features().last().unwrap().clone();
        let mut e = f.extrude().unwrap().clone();
        e.flip = false;
        doc.h.execute(&mut doc.d, &SetExtrude { element: doc.el, feature: f.id, extrude: e, label: "flip".into() }).unwrap();
        ok &= doc.report("pocket appended (flip=false)", 12000.0 - hole - fillets - 64.0);
    }
    println!("order before: {:?}", doc.features().iter().map(|f| f.name.clone()).collect::<Vec<_>>());
    for (f, to) in [(s3, 2usize), (e3, 3usize)] {
        doc.h.execute(&mut doc.d, &MoveFeature { element: doc.el, feature: f, to, label: "Move".into() }).unwrap();
    }
    println!("order after:  {:?}", doc.features().iter().map(|f| f.name.clone()).collect::<Vec<_>>());
    ok &= doc.report("W=60 + pocket inserted before hole and fillet", 12000.0 - hole - fillets - 64.0);

    // Back to W=40 with the pocket moved out of the way? No: the pocket sits at x 44..52, so
    // only undo everything and check the document returns to the plate state count.
    assert!(ok, "see RESULT lines");
}
