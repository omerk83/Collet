//! Weldment cut lists on drawings (Block 11, task 27-c): lengths and end angles against closed
//! forms, grouping, balloons and edits. Skipped without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_app_core::{Actor, KernelChoice, Session};
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

struct Frame {
    session: Session,
    dir: PathBuf,
    part: Value,
    sketch: Value,
    member: Value,
    drawing: Value,
    sheet: Value,
    view: Value,
}

impl Drop for Frame {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A part with members on `lines`, and a top view of it on a drawing.
fn frame(name: &str, lines: &[[[f64; 2]; 2]], definition: Value) -> Option<Frame> {
    let occt = KernelChoice::named("occt").unwrap();
    if !occt.available() {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("collet-cuts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Session::create(&dir, "Frame").unwrap();
    s.use_kernel(occt).unwrap();
    let part = run(&mut s, "part.create", json!({"name": "Frame"}))["id"].clone();
    let entities: Vec<Value> = lines
        .iter()
        .zip(1..)
        .map(|([from, to], i)| json!({"id": format!("e_a{i}"), "line": {"from": from, "to": to}}))
        .collect();
    let sketch = run(
        &mut s,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    let mut definition = definition;
    definition["path"] = json!({"sketch": sketch});
    let member = run(
        &mut s,
        "feature.create",
        json!({"part": part, "type": "builtin/structural_member", "definition": definition}),
    )["id"]
        .clone();
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 140],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    Some(Frame {
        session: s,
        dir,
        part,
        sketch,
        member,
        drawing,
        sheet,
        view,
    })
}

impl Frame {
    fn add_list(&mut self) -> Value {
        let params = json!({"drawing": self.drawing, "sheet": self.sheet, "kind": "cut_list",
                            "view": self.view, "position": [260, 260]});
        run(&mut self.session, "table.add", params)["id"].clone()
    }

    fn read(&mut self) -> Value {
        let params = json!({"drawing": self.drawing});
        run(&mut self.session, "table.list", params)
    }

    fn rows(&mut self) -> Vec<Vec<String>> {
        let read = self.read();
        let table = &read["tables"][0];
        assert_eq!(table["status"], "shown", "{read}");
        assert_eq!(table["problem"], Value::Null, "{read}");
        serde_json::from_value(table["rows"].clone()).unwrap()
    }
}

fn row(cells: [&str; 6]) -> Vec<String> {
    cells.map(str::to_owned).to_vec()
}

const RECTANGLE: [[[f64; 2]; 2]; 4] = [
    [[0.0, 0.0], [400.0, 0.0]],
    [[400.0, 0.0], [400.0, 300.0]],
    [[400.0, 300.0], [0.0, 300.0]],
    [[0.0, 300.0], [0.0, 0.0]],
];

#[test]
fn a_mitred_frame_lists_two_pairs_at_45_degrees() {
    let Some(mut f) = frame("miter", &RECTANGLE, json!({"size": "SHS 40x40x3"})) else {
        return;
    };
    f.add_list();
    // Longest lengths: the centre line plus half the profile at each end.
    assert_eq!(
        f.rows(),
        [
            row(["1", "2", "SHS 40x40x3", "440", "45°", "45°"]),
            row(["2", "2", "SHS 40x40x3", "340", "45°", "45°"]),
        ]
    );
}

#[test]
fn square_and_butt_ends_and_other_sections() {
    let Some(mut f) = frame(
        "butt",
        &RECTANGLE,
        json!({"size": "CHS 48.3x3.2", "corner": "butt1"}),
    ) else {
        return;
    };
    f.add_list();
    let rows = f.rows();
    // The first drawn runs through at both its ends, the last stops at both.
    let wanted = ["448.3", "400", "300", "251.7"];
    let lengths: Vec<&str> = rows.iter().map(|r| r[3].as_str()).collect();
    assert_eq!(lengths, wanted, "{rows:?}");
}

#[test]
fn an_unequal_mitre_follows_the_angle_and_edits() {
    // 60 degrees between the lines: each end is cut 60 degrees from square.
    let lines = [
        [[0.0, 0.0], [200.0, 0.0]],
        [[0.0, 0.0], [100.0, 100.0 * 3.0_f64.sqrt()]],
    ];
    let Some(mut f) = frame("sixty", &lines, json!({"size": "FB 40x5"})) else {
        return;
    };
    f.add_list();
    let rows = f.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(&rows[0][1..3], ["2", "FB 40x5"]);
    assert_eq!(&rows[0][4..], ["0°", "60°"]);
    // 200 and, at the mitred end, half the width over tan 30 degrees.
    assert_eq!(rows[0][3], "234.64");

    let params = json!({"part": f.part, "id": f.member,
                        "definition": {"path": {"sketch": f.sketch}, "size": "L 40x40x4"}});
    run(&mut f.session, "feature.edit", params);
    assert_eq!(&f.rows()[0][2..4], ["L 40x40x4", "234.64"]);
}

#[test]
fn balloons_number_the_cut_list() {
    let Some(mut f) = frame("balloons", &RECTANGLE, json!({})) else {
        return;
    };
    f.add_list();
    let suggested = run(
        &mut f.session,
        "balloon.suggest",
        json!({"drawing": f.drawing, "view": f.view}),
    );
    let balloons = suggested["balloons"].clone();
    assert_eq!(balloons.as_array().unwrap().len(), 2, "{suggested}");
    run(
        &mut f.session,
        "balloon.add_all",
        json!({"drawing": f.drawing, "view": f.view, "balloons": balloons}),
    );
    let read = f.read();
    let mut items: Vec<&str> = read["balloons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["item"].as_str().unwrap_or("?"))
        .collect();
    items.sort_unstable();
    assert_eq!(items, ["1", "2"], "{read}");
}

#[test]
fn a_part_without_members_says_so() {
    let Some(mut f) = frame("none", &RECTANGLE, json!({})) else {
        return;
    };
    run(
        &mut f.session,
        "feature.suppress",
        json!({"part": f.part, "id": f.member, "suppressed": true}),
    );
    f.add_list();
    let read = f.read();
    assert_eq!(read["tables"][0]["status"], "error", "{read}");
}

#[test]
fn a_turned_profile_is_measured_as_it_stands() {
    for (rotation, long, short) in [("0 deg", "460", "360"), ("90 deg", "440", "340")] {
        let definition = json!({"size": "RHS 60x40x3", "rotation": rotation});
        let Some(mut f) = frame(&format!("turn{}", &rotation[..1]), &RECTANGLE, definition) else {
            return;
        };
        f.add_list();
        let rows = f.rows();
        let lengths: Vec<&str> = rows.iter().map(|r| r[3].as_str()).collect();
        assert_eq!(lengths, [long, short], "{rows:?}");
    }
}

#[test]
fn a_trimmed_end_is_in_the_length() {
    // A T joint: the second member starts in the middle of the first one's line.
    let lines = [[[0.0, 0.0], [400.0, 0.0]], [[200.0, 0.0], [200.0, 300.0]]];
    let Some(mut f) = frame("trim", &lines, json!({})) else {
        return;
    };
    let member = f.member.as_str().unwrap().to_owned();
    let params = json!({"part": f.part, "type": "builtin/trim_member",
                        "definition": {"ends": [{"face": format!("{member}/side/e_a2xstart")}],
                                       "to": [{"face": format!("{member}/side/e_a1x3")}]}});
    run(&mut f.session, "feature.create", params);
    f.add_list();
    assert_eq!(
        f.rows(),
        [
            row(["1", "1", "SHS 40x40x3", "400", "0°", "0°"]),
            row(["2", "1", "SHS 40x40x3", "280", "0°", "0°"]),
        ]
    );
}
