//! Helpers for building small bodies and histories by hand.
#![allow(dead_code, clippy::unwrap_used)]

use std::collections::BTreeMap;

use collet_core::{EntityId, FeatureId};
use collet_doc::{EdgeName, Role, Source, TopoName};
use collet_kernel_api::{
    CapEnd, Change, Curve, Edge, EdgeId, EntityTag, Face, FaceHistory, FaceId, History,
    HistoryLevel, Origin, Surface, Topology, Vertex, VertexId,
};
use collet_naming::{Context, NameTable, Presence, compose};

pub fn fid(text: &str) -> FeatureId {
    FeatureId::parse(text).unwrap()
}

pub fn eid(text: &str) -> EntityId {
    EntityId::parse(text).unwrap()
}

pub fn name(text: &str) -> TopoName {
    text.parse().unwrap()
}

pub fn edge(faces: &[&str]) -> EdgeName {
    EdgeName::new(faces.iter().map(|f| name(f)).collect(), None).unwrap()
}

pub fn side(feature: &str, entity: &str) -> TopoName {
    TopoName::new(fid(feature), Role::Side).from(Source::SketchEntity(eid(entity)))
}

/// Tags 0, 1, 2, ... mapped to `e_<prefix>0`, `e_<prefix>1`, ...
pub fn entities(prefix: &str, count: u32) -> BTreeMap<EntityTag, EntityId> {
    (0..count)
        .map(|i| (EntityTag(i), eid(&format!("e_{prefix}{i}"))))
        .collect()
}

pub fn built(_: &FeatureId) -> Presence {
    Presence::Built
}

/// A topology with `faces` faces and one edge per entry of `edges` (the faces it bounds).
/// Geometry is filled with placeholders; tests that need geometry set it afterwards.
pub fn topo(faces: usize, edges: &[&[u32]]) -> Topology {
    let mut t = Topology::default();
    for _ in 0..faces {
        t.faces.push(Face {
            surface: Surface::Plane {
                origin: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
            },
            loops: vec![Vec::new()],
            area: 1.0,
            point: [0.0; 3],
        });
    }
    for (i, on) in edges.iter().enumerate() {
        for f in *on {
            t.faces[*f as usize].loops[0].push(EdgeId(i as u32));
        }
        t.edges.push(Edge {
            curve: Curve::Line {
                dir: [0.0, 0.0, 1.0],
            },
            faces: on.iter().map(|f| FaceId(*f)).collect(),
            vertices: Vec::new(),
            length: 1.0,
            midpoint: [0.0; 3],
            convexity: None,
        });
    }
    t
}

pub fn history(faces: Vec<(Vec<Origin>, Change)>) -> History {
    History {
        faces: faces
            .into_iter()
            .map(|(origins, change)| FaceHistory { origins, change })
            .collect(),
        level: HistoryLevel::Exact,
    }
}

pub fn kept(operand: u32, face: u32) -> (Vec<Origin>, Change) {
    (
        vec![Origin::InputFace {
            operand,
            face: FaceId(face),
        }],
        Change::Modified,
    )
}

pub fn swept(tag: u32) -> (Vec<Origin>, Change) {
    (
        vec![Origin::ProfileSegment {
            tag: EntityTag(tag),
        }],
        Change::Generated,
    )
}

pub fn cap(end: CapEnd) -> (Vec<Origin>, Change) {
    (vec![Origin::Cap { end }], Change::Generated)
}

/// A box as an extrude reports it: face 0 the start cap, 1 the end cap, 2..=5 the sides swept
/// from tags 0..=3, each side touching the next.
pub fn box_body() -> (History, Topology) {
    let h = history(vec![
        cap(CapEnd::Start),
        cap(CapEnd::End),
        swept(0),
        swept(1),
        swept(2),
        swept(3),
    ]);
    let t = topo(
        6,
        &[
            &[0, 2],
            &[0, 3],
            &[0, 4],
            &[0, 5],
            &[1, 2],
            &[1, 3],
            &[1, 4],
            &[1, 5],
            &[2, 3],
            &[3, 4],
            &[4, 5],
            &[5, 2],
        ],
    );
    (h, t)
}

pub fn ctx<'a>(
    feature: &'a FeatureId,
    order: &'a [FeatureId],
    entities: &'a BTreeMap<EntityTag, EntityId>,
) -> Context<'a> {
    Context {
        feature,
        order,
        entities,
        instance: None,
        swap_caps: false,
        imported: false,
    }
}

/// The table of [`box_body`] made by feature `f_box` from entities `e_b0`..`e_b3`.
pub fn box_table() -> NameTable {
    let (h, t) = box_body();
    let f = fid("f_box");
    compose(
        &ctx(&f, std::slice::from_ref(&f), &entities("b", 4)),
        &h,
        &t,
        &[],
    )
    .unwrap()
}

/// The same body with its faces, edges and vertices listed in another order: face `i`
/// becomes face `faces[i]`, and likewise for edges and vertices.
pub fn permute(
    h: &History,
    t: &Topology,
    faces: &[usize],
    edges: &[usize],
    vertices: &[usize],
) -> (History, Topology) {
    let f = |id: &FaceId| FaceId(faces[id.0 as usize] as u32);
    let e = |id: &EdgeId| EdgeId(edges[id.0 as usize] as u32);
    let v = |id: &VertexId| VertexId(vertices[id.0 as usize] as u32);
    let mut out = Topology {
        faces: t.faces.clone(),
        edges: t.edges.clone(),
        vertices: t.vertices.clone(),
    };
    let mut hist = h.clone();
    for (i, face) in t.faces.iter().enumerate() {
        let mut face = face.clone();
        for lp in &mut face.loops {
            *lp = lp.iter().map(e).collect();
        }
        out.faces[faces[i]] = face;
        hist.faces[faces[i]] = h.faces[i].clone();
    }
    for (i, edge) in t.edges.iter().enumerate() {
        let mut edge = edge.clone();
        edge.faces = edge.faces.iter().map(f).collect();
        edge.vertices = edge.vertices.iter().map(v).collect();
        out.edges[edges[i]] = edge;
    }
    for (i, vertex) in t.vertices.iter().enumerate() {
        let mut vertex: Vertex = vertex.clone();
        vertex.edges = vertex.edges.iter().map(e).collect();
        out.vertices[vertices[i]] = vertex;
    }
    (hist, out)
}

/// The box with the edge between sides 0 and 1 filleted by `f_fil`.
pub fn filleted_box() -> NameTable {
    let input = box_table();
    let [filleted] = input.edges_named(&edge(&["f_box/side/e_b0", "f_box/side/e_b1"])) else {
        panic!("the edge exists once");
    };
    let mut faces: Vec<_> = (0..6).map(|i| kept(0, i)).collect();
    faces.push((
        vec![Origin::InputEdge {
            operand: 0,
            edge: *filleted,
        }],
        Change::Generated,
    ));
    let t = topo(
        7,
        &[
            &[0, 2],
            &[0, 3],
            &[0, 4],
            &[0, 5],
            &[1, 2],
            &[1, 3],
            &[1, 4],
            &[1, 5],
            &[3, 4],
            &[4, 5],
            &[5, 2],
            &[6, 2],
            &[6, 3],
            &[6, 0],
            &[6, 1],
        ],
    );
    let f = fid("f_fil");
    let order = [fid("f_box"), f.clone()];
    compose(
        &ctx(&f, &order, &BTreeMap::new()),
        &history(faces),
        &t,
        &[&input],
    )
    .unwrap()
}

/// The box with a slot cut across its top by `f_slot`. Result faces: 0 bottom, 1 and 2 the
/// two pieces of the top, 3..=6 the sides, 7 and 8 the slot walls, 9 the slot floor.
pub fn slotted_box(wall_entities: [&str; 2]) -> NameTable {
    let target = box_table();
    let slot = fid("f_slot");
    let order = [fid("f_box"), slot.clone()];
    let map: BTreeMap<_, _> = [
        (EntityTag(0), eid(wall_entities[0])),
        (EntityTag(1), eid(wall_entities[1])),
    ]
    .into();
    // The tool: two walls and the cap that becomes the floor.
    let tool = compose(
        &ctx(&slot, &order, &map),
        &history(vec![swept(0), swept(1), cap(CapEnd::Start)]),
        &topo(3, &[&[0, 2], &[1, 2]]),
        &[],
    )
    .unwrap();
    let (h, t) = slot_result();
    compose(&ctx(&slot, &order, &map), &h, &t, &[&target, &tool]).unwrap()
}

/// The history and topology used by [`slotted_box`], for the shuffle test.
pub fn slot_result() -> (History, Topology) {
    let split = |face| {
        (
            vec![Origin::InputFace {
                operand: 0,
                face: FaceId(face),
            }],
            Change::Split,
        )
    };
    let h = history(vec![
        kept(0, 0),
        split(1),
        split(1),
        kept(0, 2),
        kept(0, 3),
        kept(0, 4),
        kept(0, 5),
        kept(1, 0),
        kept(1, 1),
        kept(1, 2),
    ]);
    let t = topo(
        10,
        &[
            &[0, 3],
            &[0, 4],
            &[0, 5],
            &[0, 6],
            &[3, 4],
            &[4, 5],
            &[5, 6],
            &[6, 3],
            &[1, 6],
            &[1, 3],
            &[1, 5],
            &[1, 7],
            &[2, 4],
            &[2, 3],
            &[2, 5],
            &[2, 8],
            &[7, 9],
            &[8, 9],
            &[7, 3],
            &[7, 5],
            &[8, 3],
            &[8, 5],
            &[9, 3],
            &[9, 5],
        ],
    );
    (h, t)
}
