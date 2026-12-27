//! Flat patterns of sheet shapes made by extrusion, against closed forms. Needs OpenCASCADE;
//! skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::FRAC_PI_2;
use std::path::PathBuf;

use collet_app_core::{BendRule, FlatCurve, KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

const T: f64 = 2.0;
const R: f64 = 3.0;
const K: f64 = 0.44;
/// Height of a flange above its bend.
const B: f64 = 15.0;

fn allowance() -> f64 {
    FRAC_PI_2 * (R + K * T)
}

fn open(name: &str) -> Option<(Session, PathBuf, Value)> {
    let dir = std::env::temp_dir().join(format!("collet-flat-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Sheet").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    }
    let part = run(&mut session, "part.create", json!({"name": "Sheet"}))["id"].clone();
    Some((session, dir, part))
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

#[derive(Clone, Copy)]
enum Piece {
    Line([f64; 2], [f64; 2]),
    /// Centre, from, to; counter-clockwise.
    Arc([f64; 2], [f64; 2], [f64; 2]),
}
use Piece::{Arc, Line};

/// Extrudes the closed `outline`, drawn on datum `plane`, by `depth`.
fn prism(
    session: &mut Session,
    part: &Value,
    plane: &str,
    outline: &[Piece],
    depth: f64,
    operation: &str,
) -> String {
    let entities: Vec<Value> = outline
        .iter()
        .zip(1..)
        .map(|(piece, i)| match *piece {
            Line(from, to) => json!({"id": format!("e_b{i}"), "line": {"from": from, "to": to}}),
            Arc(center, from, to) => json!({"id": format!("e_b{i}"),
                "arc": {"center": center, "from": from, "to": to}}),
        })
        .collect();
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": plane}, "entities": entities}}),
    )["id"]
        .clone();
    let made = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": depth,
                              "operation": operation}}),
    );
    made["id"].as_str().unwrap().to_owned()
}

/// The cross-section of a flange that rises from a flat ending at `u`, going towards `+u`
/// (`way` 1) or `-u` (`way` -1); it includes the closing line at `u`.
fn flange(u: f64, way: f64) -> Vec<Piece> {
    let at = |d: f64, v: f64| [u + way * d, v];
    let (inner, outer, top) = (R, R + T, T + R + B);
    let centre = [u, T + R];
    let arc = |from: [f64; 2], to: [f64; 2]| {
        if way > 0.0 {
            Arc(centre, from, to)
        } else {
            Arc(centre, to, from)
        }
    };
    vec![
        arc(at(0.0, 0.0), at(outer, T + R)),
        Line(at(outer, T + R), at(outer, top)),
        Line(at(outer, top), at(inner, top)),
        Line(at(inner, top), at(inner, T + R)),
        arc(at(0.0, T), at(inner, T + R)),
    ]
}

/// The pattern's cut boundary closes, and its size is `expected` (either way round).
fn check(session: &mut Session, expected: [f64; 2], bends: usize) {
    let sheet = session
        .flat_pattern(None, None, Some(&BendRule::KFactor(K)))
        .unwrap();
    let ends = |curve: &FlatCurve| match curve {
        FlatCurve::Line { from, to } => (*from, *to),
        FlatCurve::Polyline(p) => (p[0], p[p.len() - 1]),
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let at = |a: f64| [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
            (at(*start), at(start + sweep))
        }
    };
    let edges: Vec<_> = sheet.pattern.edges.iter().map(|e| ends(&e.curve)).collect();
    for (_, end) in &edges {
        let meeting = edges
            .iter()
            .filter(|(start, _)| (start[0] - end[0]).hypot(start[1] - end[1]) < 1e-6)
            .count();
        assert_eq!(meeting, 1, "open outline at {end:?}");
    }
    assert_eq!(sheet.pattern.bends.len(), bends);
    for bend in &sheet.pattern.bends {
        assert!(bend.angle > 0.0, "flanges fold towards the default side");
        assert!((bend.allowance - allowance()).abs() < 1e-9);
    }
    let (low, high) = collet_app_core::flat_bounds(&sheet.pattern).unwrap();
    let mut size = [high[0] - low[0], high[1] - low[1]];
    let mut expected = expected;
    size.sort_by(f64::total_cmp);
    expected.sort_by(f64::total_cmp);
    for (a, b) in size.iter().zip(expected) {
        assert!((a - b).abs() < 1e-6, "{size:?} is not {expected:?}");
    }
}

#[test]
fn an_l_bracket_exports_its_blank_in_the_parts_units() {
    let Some((mut session, dir, part)) = open("l") else {
        return;
    };
    let a = 20.0;
    let mut outline = flange(a, 1.0);
    outline.extend([Line([a, T], [0.0, T]), Line([0.0, T], [0.0, 0.0])]);
    outline.push(Line([0.0, 0.0], [a, 0.0]));
    prism(&mut session, &part, "XY", &outline, 30.0, "new");
    let flat = a + B + allowance();
    check(&mut session, [flat, 30.0], 1);

    run(&mut session, "project.set_units", json!({"length": "in"}));
    let result = run(
        &mut session,
        "part.export_flat",
        json!({"path": "l.dxf", "table": [
            {"thickness": T, "radius": R, "angle": 90.0, "allowance": 6.0}]}),
    );
    assert_eq!(result["units"], "in");
    let mut size = [
        result["width"].as_f64().unwrap(),
        result["height"].as_f64().unwrap(),
    ];
    size.sort_by(f64::total_cmp);
    assert!((size[0] - 30.0).abs() < 1e-6 && (size[1] - (a + B + 6.0)).abs() < 1e-6);
    assert!(dir.join("l.dxf").exists());

    // No base flange and no rule: there is nothing to take the bend length from.
    let refused = session.run(Actor::Cli, "part.export_flat", json!({"path": "no.dxf"}));
    assert!(refused.unwrap_err().to_string().contains("base flange"));
    assert!(!dir.join("no.dxf").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_u_channel_takes_two_allowances() {
    let Some((mut session, dir, part)) = open("u") else {
        return;
    };
    let a = 30.0;
    let mut outline = flange(a, 1.0);
    outline.extend(flange(0.0, -1.0));
    outline.extend([Line([0.0, 0.0], [a, 0.0]), Line([a, T], [0.0, T])]);
    prism(&mut session, &part, "XY", &outline, 40.0, "new");
    check(&mut session, [a + 2.0 * (B + allowance()), 40.0], 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_four_flange_tray_unfolds_to_a_cross() {
    let Some((mut session, dir, part)) = open("tray") else {
        return;
    };
    let (a, b) = (40.0, 30.0);
    let base = [
        Line([0.0, -b], [a, -b]),
        Line([a, -b], [a, 0.0]),
        Line([a, 0.0], [0.0, 0.0]),
        Line([0.0, 0.0], [0.0, -b]),
    ];
    prism(&mut session, &part, "XY", &base, T, "new");
    let side = |u: f64, way: f64| {
        let mut outline = flange(u, way);
        outline.push(Line([u, T], [u, 0.0]));
        outline
    };
    // YZ sketches (u = y) run along +X; XZ sketches (u = x) run towards -Y.
    prism(&mut session, &part, "YZ", &side(0.0, 1.0), a, "join");
    prism(&mut session, &part, "YZ", &side(-b, -1.0), a, "join");
    prism(&mut session, &part, "XZ", &side(a, 1.0), b, "join");
    prism(&mut session, &part, "XZ", &side(0.0, -1.0), b, "join");
    let grown = 2.0 * (B + allowance());
    check(&mut session, [a + grown, b + grown], 4);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_base_and_edge_flange_unfold_with_the_base_flanges_k_factor() {
    let Some((mut session, dir, part)) = open("features") else {
        return;
    };
    let corners = [[0, 0], [100, 0], [100, 60], [0, 60]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let base = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/base_flange",
               "definition": {"profile": {"sketch": sketch}, "thickness": "2 mm",
                              "radius": "3 mm", "k_factor": "0.5"}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let edge =
        json!({"edge": {"between": [format!("{base}/cap-end"), format!("{base}/side/e_a1")]}});
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/edge_flange",
               "definition": {"edge": [edge], "length": "20 mm", "position": "bend_outside"}}),
    );
    // No rule given: the base flange's K of 0.5, not the default.
    let result = run(&mut session, "part.export_flat", json!({"path": "f.dxf"}));
    let mut size = [
        result["width"].as_f64().unwrap(),
        result["height"].as_f64().unwrap(),
    ];
    size.sort_by(f64::total_cmp);
    let flat = 60.0 + FRAC_PI_2 * (3.0 + 0.5 * 2.0) + (20.0 - 5.0);
    assert!(
        (size[0] - flat).abs() < 1e-6 && (size[1] - 100.0).abs() < 1e-6,
        "{size:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// An L bracket made by an extrude, not by sheet metal features: flat 20 long, then a flange.
fn solid_l(session: &mut Session, part: &Value) -> String {
    let a = 20.0;
    let mut outline = flange(a, 1.0);
    outline.extend([Line([a, T], [0.0, T]), Line([0.0, T], [0.0, 0.0])]);
    outline.push(Line([0.0, 0.0], [a, 0.0]));
    prism(session, part, "XY", &outline, 30.0, "new")
}

#[test]
fn a_solid_with_a_bend_converts_and_takes_a_flange() {
    let Some((mut session, dir, part)) = open("convert") else {
        return;
    };
    let body = solid_l(&mut session, &part);
    let top = json!([{"face": format!("{body}/side/e_b6")}]);
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/convert_to_sheet",
               "definition": {"face": top, "k_factor": "0.5"}}),
    );
    // The conversion's K-factor, and its face, with nothing given.
    let sheet = session.flat_pattern(None, None, None).unwrap();
    let [bend] = &sheet.pattern.bends[..] else {
        panic!("{sheet:?}");
    };
    assert!((bend.allowance - FRAC_PI_2 * (R + 0.5 * T)).abs() < 1e-9);
    assert!((sheet.pattern.thickness - T).abs() < 1e-9);

    // An edge flange takes the thickness and bend radius from the body.
    let edge = json!([{"edge": {"between": [
        format!("{body}/side/e_b6"), format!("{body}/side/e_b7")]}}]);
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/edge_flange",
               "definition": {"edge": edge, "length": "12 mm"}}),
    );
    let sheet = session.flat_pattern(None, None, None).unwrap();
    assert_eq!(sheet.pattern.bends.len(), 2);
    for bend in &sheet.pattern.bends {
        assert!((bend.radius - R).abs() < 1e-7, "{bend:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_imported_step_bracket_converts_and_flattens() {
    let Some((mut session, dir, part)) = open("step-source") else {
        return;
    };
    let source = part.clone();
    solid_l(&mut session, &source);
    run(
        &mut session,
        "part.export_step",
        json!({"part": part, "path": "l.step"}),
    );
    let step = dir.join("l.step");

    let Some((mut session, other, part)) = open("step-target") else {
        return;
    };
    let imported = run(
        &mut session,
        "part.import_step",
        json!({"part": part, "path": step}),
    );
    let import = imported["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{imported}"))
        .to_owned();
    let names: Vec<String> = session.display().bodies[0]
        .faces
        .iter()
        .map(|f| f.name.clone())
        .collect();
    assert!(names.iter().all(|n| n.starts_with(&import)), "{names:?}");
    // The names say nothing of which face is which: convert from each until one is a side of
    // the sheet, which gives the hand-calculated blank.
    let converted = names.iter().any(|name| {
        let made = run(
            &mut session,
            "feature.create",
            json!({"part": part, "type": "builtin/convert_to_sheet",
                   "definition": {"face": [{"face": name}]}}),
        );
        let flat = session.flat_pattern(None, None, None);
        let good = flat.is_ok_and(|s| {
            let (low, high) = collet_app_core::flat_bounds(&s.pattern).unwrap();
            let mut size = [high[0] - low[0], high[1] - low[1]];
            size.sort_by(f64::total_cmp);
            let long = 20.0 + B + allowance();
            (size[0] - 30.0).abs() < 1e-6 && (size[1] - long).abs() < 1e-6
        });
        if !good {
            run(
                &mut session,
                "feature.delete",
                json!({"part": part, "id": made["id"]}),
            );
        }
        good
    });
    assert!(converted);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(other);
}

/// A 100 by 60 plate from a base flange (2 thick, radius 3, K 0.44), then what `add` makes of
/// it; the flat pattern's size.
fn flat_of(name: &str, add: impl FnOnce(&mut Session, &Value, &str)) -> Option<[f64; 2]> {
    flat_of_radius(name, "3 mm", add)
}

fn flat_of_radius(
    name: &str,
    radius: &str,
    add: impl FnOnce(&mut Session, &Value, &str),
) -> Option<[f64; 2]> {
    let (mut session, dir, part) = open(name)?;
    let corners = [[0, 0], [100, 0], [100, 60], [0, 60]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let base = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/base_flange",
               "definition": {"profile": {"sketch": sketch}, "thickness": "2 mm",
                              "radius": radius}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    add(&mut session, &part, &base);
    let result = run(&mut session, "part.export_flat", json!({"path": "f.dxf"}));
    let mut size = [
        result["width"].as_f64().unwrap(),
        result["height"].as_f64().unwrap(),
    ];
    size.sort_by(f64::total_cmp);
    let _ = std::fs::remove_dir_all(dir);
    Some(size)
}

/// A line across the plate's top face at `x`.
fn bend_line(session: &mut Session, part: &Value, base: &str, x: i32) -> Value {
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"face": format!("{base}/cap-end")},
            "entities": [{"id": "e_m1", "line": {"from": [x, -5], "to": [x, 65]}}]}}),
    )["id"]
        .clone()
}

#[test]
fn a_bend_along_a_line_and_a_jog_leave_the_blank_as_it_was() {
    for (name, kind, extra) in [
        ("bent", "builtin/sketched_bend", json!({"angle": "60 deg"})),
        ("jogged", "builtin/jog", json!({"offset": "12 mm"})),
    ] {
        let Some(size) = flat_of(name, |session, part, base| {
            let sketch = bend_line(session, part, base, 40);
            let mut definition = extra.clone();
            definition["profile"] = json!({"sketch": sketch});
            run(
                session,
                "feature.create",
                json!({"part": part, "type": kind, "definition": definition}),
            );
        }) else {
            return;
        };
        assert!(
            (size[0] - 60.0).abs() < 1e-6 && (size[1] - 100.0).abs() < 1e-6,
            "{name}: {size:?}"
        );
    }
}

#[test]
fn an_open_hem_unfolds_to_its_blank() {
    let Some(size) = flat_of("hem", |session, part, base| {
        let edge =
            json!({"edge": {"between": [format!("{base}/cap-end"), format!("{base}/side/e_a1")]}});
        run(
            session,
            "feature.create",
            json!({"part": part, "type": "builtin/hem",
                   "definition": {"edge": [edge], "gap": "1 mm", "length": "10 mm"}}),
        );
    }) else {
        return;
    };
    // The plate trimmed by 2.5, half a turn of inside radius 0.5, and 7.5 straight.
    let flat = 60.0 - 2.5 + std::f64::consts::PI * (0.5 + 0.44 * 2.0) + 7.5;
    assert!(
        (size[0] - flat).abs() < 1e-6 && (size[1] - 100.0).abs() < 1e-6,
        "{size:?}"
    );
}

#[test]
fn a_mitred_flange_along_two_edges_unfolds() {
    let Some(size) = flat_of("miter", |session, part, base| {
        // A vertical leg from the top face's corner, on the plane square to the first edge.
        let sketch = run(
            session,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "definition": {
                "plane": {"datum": "YZ"},
                "entities": [{"id": "e_p1", "line": {"from": [0, 2], "to": [0, 22]}}]}}),
        )["id"]
            .clone();
        let edge = |side: &str| json!({"edge": {"between": [format!("{base}/cap-end"), format!("{base}/side/{side}")]}});
        run(
            session,
            "feature.create",
            json!({"part": part, "type": "builtin/miter_flange", "definition": {
                "profile": {"sketch": sketch}, "edges": [edge("e_a1"), edge("e_a2")]}}),
        );
    }) else {
        return;
    };
    // Each wall: the plate trimmed by 3, a quarter turn of inside radius 3, and 17 straight.
    let more = -3.0 + std::f64::consts::FRAC_PI_2 * (3.0 + 0.44 * 2.0) + 17.0;
    assert!(
        (size[0] - (60.0 + more)).abs() < 1e-6 && (size[1] - (100.0 + more)).abs() < 1e-6,
        "{size:?}"
    );
}

#[test]
fn a_relieved_corner_between_two_flanges_unfolds() {
    relieved("3 mm", 3.0, "6 mm");
}

#[test]
fn a_relief_wider_than_twice_the_radius_unfolds() {
    relieved("1 mm", 1.0, "4 mm");
    relieved("1 mm", 1.0, "10 mm");
}

fn relieved(radius: &str, r: f64, size_of: &str) {
    let Some(size) = flat_of_radius(
        &format!("relief-{radius}-{size_of}").replace(" ", ""),
        radius,
        |session, part, base| {
            let flange = |session: &mut Session, side: &str| {
                let edge = json!({"edge": {"between":
                [format!("{base}/cap-end"), format!("{base}/side/{side}")]}});
                run(
                    session,
                    "feature.create",
                    json!({"part": part, "type": "builtin/edge_flange", "definition": {
                    "edge": [edge], "length": "20 mm", "position": "bend_outside"}}),
                )["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            let bend = |id: String| json!({"face": format!("{id}/side/e_inbend")});
            let bends = [bend(flange(session, "e_a1")), bend(flange(session, "e_a2"))];
            run(
                session,
                "feature.create",
                json!({"part": part, "type": "builtin/corner_relief",
                   "definition": {"bends": bends, "relief_size": size_of}}),
            );
        },
    ) else {
        return;
    };
    // The plate, a quarter turn and the straight left of 20, on two sides.
    let more = std::f64::consts::FRAC_PI_2 * (r + 0.44 * 2.0) + 20.0 - (r + 2.0);
    assert!(
        (size[0] - (60.0 + more)).abs() < 1e-6 && (size[1] - (100.0 + more)).abs() < 1e-6,
        "{size:?}"
    );
}

#[test]
fn a_closed_corner_between_two_flanges_unfolds() {
    let Some(size) = flat_of("closed", |session, part, base| {
        let flange = |session: &mut Session, side: &str| {
            let edge = json!({"edge": {"between":
                [format!("{base}/cap-end"), format!("{base}/side/{side}")]}});
            run(
                session,
                "feature.create",
                json!({"part": part, "type": "builtin/edge_flange", "definition": {
                    "edge": [edge], "length": "20 mm", "position": "bend_outside"}}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let bend = |id: String| json!({"face": format!("{id}/side/e_inbend")});
        let bends = [bend(flange(session, "e_a1")), bend(flange(session, "e_a2"))];
        run(
            session,
            "feature.create",
            json!({"part": part, "type": "builtin/closed_corner",
                   "definition": {"bends": bends}}),
        );
    }) else {
        return;
    };
    // The plate, a quarter turn and the straight left of 20, on two sides.
    let more = std::f64::consts::FRAC_PI_2 * (3.0 + 0.44 * 2.0) + 15.0;
    assert!(
        (size[0] - (60.0 + more)).abs() < 1e-6 && (size[1] - (100.0 + more)).abs() < 1e-6,
        "{size:?}"
    );
}

/// #692: flanges of different positions, whose bends cross short of one flange's end.
#[test]
fn a_relief_between_flanges_of_different_positions_unfolds() {
    for size_of in ["1.5 mm", "4 mm", "8 mm"] {
        let name = format!("mixed-{size_of}").replace(' ', "");
        let Some(_) = flat_of_radius(&name, "1 mm", |session, part, base| {
            let flange = |session: &mut Session, side: &str, position: &str| {
                let edge = json!({"edge": {"between":
                    [format!("{base}/cap-end"), format!("{base}/side/{side}")]}});
                run(
                    session,
                    "feature.create",
                    json!({"part": part, "type": "builtin/edge_flange", "definition": {
                        "edge": [edge], "length": "10 mm", "position": position}}),
                )["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            let bend = |id: String| json!({"face": format!("{id}/side/e_outbend")});
            let bends = [
                bend(flange(session, "e_a1", "bend_outside")),
                bend(flange(session, "e_a2", "material_inside")),
            ];
            run(
                session,
                "feature.create",
                json!({"part": part, "type": "builtin/corner_relief",
                       "definition": {"bends": bends, "relief_size": size_of}}),
            );
        }) else {
            return;
        };
    }
}
