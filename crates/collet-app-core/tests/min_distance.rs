//! Measure's minimum distance comes from the kernel, which knows where a face ends (#275).

use collet_app_core::measure::Reading;
use collet_app_core::{Actor, FaceId, Item, KernelChoice, Picked, Session, VertexId};
use serde_json::json;

#[test]
fn the_distance_between_two_picks_is_the_shortest_between_their_shapes() {
    let folder = std::env::temp_dir().join(format!("collet-distance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Box").expect("creates");
    if session.use_kernel(KernelChoice::Occt).is_err() {
        eprintln!("skipped: OpenCASCADE is not built in");
        return;
    }
    let mut run = |command: &str, params| session.run(Actor::Cli, command, params).expect("runs");
    let part = run("part.create", json!({"name": "A"}))["id"].clone();
    let corners = [[0, 0], [10, 0], [10, 10], [0, 10]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let block = run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    )["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let pick = |item| Picked {
        part: part.as_str().expect("an id").to_owned(),
        feature: block.clone(),
        slot: 0,
        item,
    };
    // Every face and vertex of a 10 mm cube are 0 or 10 mm apart.
    for face in 0..6 {
        let reading = session.distance(
            &pick(Item::Face(FaceId(face))),
            &pick(Item::Vertex(VertexId(0))),
        );
        let Some(Reading::Distance { value, .. }) = reading else {
            panic!("a distance: {reading:?}");
        };
        assert!(value.abs() < 1e-7 || (value - 10.0).abs() < 1e-7, "{value}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}
