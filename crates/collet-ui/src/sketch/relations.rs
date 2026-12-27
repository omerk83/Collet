//! Relations: which ones fit the selected entities (SolidWorks' Add Relations), the
//! relations an entity already has, and the small marks drawn beside entities.

use eframe::egui;
use glam::DVec2;
use serde_json::{Value, json};

use super::geometry::{Geom, Shape};
use super::measure::{entity, point};

/// A relation the selection can take: its name and the constraints one `sketch.add` adds.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// SolidWorks' name for it.
    pub name: &'static str,
    /// The constraints, without ids.
    pub constraints: Vec<Value>,
}

/// What a selected reference is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Point(DVec2),
    Line(DVec2, DVec2),
    Round,
    Ellipse,
    Spline,
}

fn kind(shapes: &[Shape], reference: &str) -> Option<Kind> {
    if reference == "origin" || reference.contains('.') {
        return point(shapes, reference).map(Kind::Point);
    }
    Some(match entity(shapes, reference)? {
        Geom::Point(at) | Geom::Text { at, .. } => Kind::Point(at),
        Geom::Line(a, b) => Kind::Line(a, b),
        Geom::Arc { .. } | Geom::Circle { .. } => Kind::Round,
        Geom::Ellipse { .. } => Kind::Ellipse,
        Geom::Spline(..) => Kind::Spline,
    })
}

/// Pairs of neighbours: `[a, b, c]` gives `(a, b)`, `(b, c)`.
fn chain<'a>(items: &'a [&'a str]) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    items.windows(2).map(|w| (w[0], w[1]))
}

/// Whether curves `a` and `b` join: `Some(None)` if a `coincident` already holds a point
/// of one to a point of the other, `Some` of that relation if two of their points are in
/// one place, `None` if they are apart.
fn joined(a: &str, b: &str, shapes: &[Shape], relations: &[Value]) -> Option<Option<Value>> {
    let of = |r: &Value, id: &str| {
        r.as_str()
            .and_then(|r| r.split_once('.'))
            .is_some_and(|(e, _)| e == id)
    };
    let held = relations.iter().any(|c| {
        c["coincident"]
            .as_array()
            .is_some_and(|pair| pair.iter().any(|r| of(r, a)) && pair.iter().any(|r| of(r, b)))
    });
    if held {
        return Some(None);
    }
    let points = |id: &str| -> Vec<(String, DVec2)> {
        super::geometry::snap_points(shapes)
            .into_iter()
            .filter_map(|snap| match snap {
                super::geometry::Snap::Point { at, reference } => Some((reference, at)),
                _ => None,
            })
            .filter(|(r, _)| {
                r.split_once('.')
                    .is_some_and(|(e, w)| e == id && !matches!(w, "center" | "major" | "minor"))
            })
            .collect()
    };
    let theirs = points(b);
    points(a).into_iter().find_map(|(mine, at)| {
        theirs
            .iter()
            .find(|(_, other)| (*other - at).length() < 1e-6)
            .map(|(their, _)| Some(json!({"coincident": [mine, their]})))
    })
}

/// The relations that fit `selected` (references: `origin`, `e_a`, `e_a.start`), in
/// SolidWorks' order.
pub fn offers(selected: &[String], shapes: &[Shape], relations: &[Value]) -> Vec<Offer> {
    let mut points: Vec<(&str, DVec2)> = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut rounds: Vec<&str> = Vec::new();
    let mut ellipses: Vec<&str> = Vec::new();
    let mut splines: Vec<&str> = Vec::new();
    for reference in selected {
        match kind(shapes, reference) {
            Some(Kind::Point(at)) => points.push((reference, at)),
            Some(Kind::Line(..)) => lines.push(reference),
            Some(Kind::Round) => rounds.push(reference),
            Some(Kind::Ellipse) => ellipses.push(reference),
            Some(Kind::Spline) => splines.push(reference),
            None => return Vec::new(),
        }
    }
    let n = selected.len();
    let (p, l, r) = (points.len(), lines.len(), rounds.len());
    let mut offers = Vec::new();
    let mut offer = |name, constraints: Vec<Value>| offers.push(Offer { name, constraints });
    let each = |key: &str, items: &[&str]| -> Vec<Value> {
        items.iter().map(|id| json!({ key: [id] })).collect()
    };
    let pairs = |key: &str, items: &[&str]| -> Vec<Value> {
        chain(items).map(|(a, b)| json!({ key: [a, b] })).collect()
    };
    let point_refs: Vec<&str> = points.iter().map(|(r, _)| *r).collect();
    if l == n && l >= 1 {
        offer("Horizontal", each("horizontal", &lines));
        offer("Vertical", each("vertical", &lines));
        if l >= 2 {
            offer("Collinear", pairs("collinear", &lines));
            offer("Parallel", pairs("parallel", &lines));
            if l == 2 {
                offer("Perpendicular", pairs("perpendicular", &lines));
            }
            offer("Equal", pairs("equal", &lines));
        }
    }
    if p == n && p >= 2 {
        offer("Coincident", pairs("coincident", &point_refs));
        offer("Horizontal", pairs("horizontal", &point_refs));
        offer("Vertical", pairs("vertical", &point_refs));
    }
    if p == 1 && n == 2 && (l == 1 || r == 1) {
        let curve = lines
            .first()
            .or(rounds.first())
            .copied()
            .unwrap_or_default();
        offer("Coincident", vec![json!({"on": [point_refs[0], curve]})]);
        if l == 1 {
            offer(
                "Midpoint",
                vec![json!({"midpoint": [point_refs[0], curve]})],
            );
        }
    }
    let e = ellipses.len();
    if p == 1 && n == 2 && (e == 1 || splines.len() == 1) {
        let curve = ellipses
            .first()
            .or(splines.first())
            .copied()
            .unwrap_or_default();
        offer("Coincident", vec![json!({"on": [point_refs[0], curve]})]);
    }
    // A spline is tangent only where it joins the other curve: with a `coincident` there,
    // or with ends already in one place, which the offer then holds together.
    let spline_with = |other: &str| {
        joined(splines[0], other, shapes, relations).map(|join| {
            let mut constraints = Vec::new();
            constraints.extend(join);
            constraints.push(json!({"tangent": [splines[0], other]}));
            constraints
        })
    };
    if n == 2 && splines.len() == 2 {
        if let Some(constraints) = spline_with(splines[1]) {
            offer("Tangent", constraints);
        }
    } else if n == 2 && splines.len() == 1 && (l == 1 || r == 1) {
        let other = lines
            .first()
            .or(rounds.first())
            .copied()
            .unwrap_or_default();
        if let Some(constraints) = spline_with(other) {
            offer("Tangent", constraints);
        }
    } else if n == 2 && e == 1 && (l == 1 || r == 1) {
        let other = lines
            .first()
            .or(rounds.first())
            .copied()
            .unwrap_or_default();
        offer("Tangent", vec![json!({"tangent": [other, ellipses[0]]})]);
    }
    if p == 2 && l == 1 && n == 3 {
        offer(
            "Symmetric",
            vec![json!({"symmetric": [point_refs[0], point_refs[1], lines[0]]})],
        );
    }
    if l == 1 && r == 1 && n == 2 {
        offer("Tangent", vec![json!({"tangent": [lines[0], rounds[0]]})]);
    }
    if r == n && r >= 2 {
        offer("Equal", pairs("equal", &rounds));
        offer("Concentric", pairs("concentric", &rounds));
        if r == 2 {
            offer("Tangent", pairs("tangent", &rounds));
        }
    }
    // Fix: points where they are now, and lines and arcs by their points. Not the origin,
    // which does not move anyway.
    let mut fixes = Vec::new();
    for reference in selected {
        let fixed: Vec<String> = match kind(shapes, reference) {
            Some(Kind::Point(_)) if reference != "origin" => vec![reference.clone()],
            Some(Kind::Line(..)) => ["start", "end"]
                .iter()
                .map(|w| format!("{reference}.{w}"))
                .collect(),
            Some(Kind::Round) => match entity(shapes, reference) {
                Some(Geom::Arc { .. }) => ["center", "start", "end"]
                    .iter()
                    .map(|w| format!("{reference}.{w}"))
                    .collect(),
                _ => Vec::new(),
            },
            Some(Kind::Ellipse) => ["center", "major", "minor"]
                .iter()
                .map(|w| format!("{reference}.{w}"))
                .collect(),
            Some(Kind::Spline) => match entity(shapes, reference) {
                Some(Geom::Spline(points, ..)) => (1..=points.len())
                    .map(|n| format!("{reference}.p{n}"))
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        if fixed.is_empty() {
            fixes.clear();
            break;
        }
        for reference in fixed {
            if let Some(at) = point(shapes, &reference) {
                fixes.push(json!({"fix": [reference], "at": [at.x, at.y]}));
            }
        }
    }
    if !fixes.is_empty() {
        offer("Fix", fixes);
    }
    // A relation the sketch already has is not offered again.
    offers.retain(|o| {
        !o.constraints
            .iter()
            .all(|new| relations.iter().any(|old| same(new, old)))
    });
    offers
}

/// True if two constraints say the same thing, whatever order they name it in.
fn same(a: &Value, b: &Value) -> bool {
    let sorted = |item: &Value| {
        let mut refs = references(item);
        refs.sort();
        refs
    };
    rule(a) == rule(b) && sorted(a) == sorted(b)
}

/// The references a constraint or dimension makes, as text.
pub fn references(item: &Value) -> Vec<String> {
    let Some(map) = item.as_object() else {
        return Vec::new();
    };
    map.iter()
        .filter(|(k, _)| *k != "id" && *k != "at" && *k != "value")
        .flat_map(|(_, value)| match value {
            Value::Array(refs) => refs.clone(),
            Value::Object(body) => body
                .get("of")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            _ => Vec::new(),
        })
        .filter_map(|r| r.as_str().map(str::to_owned))
        .collect()
}

/// The key that says what a constraint is (`horizontal`, `coincident`, ...).
pub fn rule(item: &Value) -> Option<&str> {
    let map = item.as_object()?;
    map.keys()
        .map(String::as_str)
        .find(|k| !matches!(*k, "id" | "at" | "value" | "driven"))
}

/// The name a person reads for constraint key `rule`, as SolidWorks names its relations.
pub fn name(rule: &str) -> &str {
    match rule {
        "coincident" | "on" => "Coincident",
        "horizontal" => "Horizontal",
        "vertical" => "Vertical",
        "collinear" => "Collinear",
        "parallel" => "Parallel",
        "perpendicular" => "Perpendicular",
        "equal" => "Equal",
        "tangent" => "Tangent",
        "concentric" => "Concentric",
        "midpoint" => "Midpoint",
        "symmetric" => "Symmetric",
        "fix" => "Fix",
        // SolidWorks' name for what Convert Entities ties to the model.
        "on_edge" => "On Edge",
        other => other,
    }
}

/// True if `item` refers to entity `id` or one of its points.
pub fn touches(item: &Value, id: &str) -> bool {
    references(item).iter().any(|r| {
        let entity = r.split_once('.').map_or(r.as_str(), |(e, _)| e);
        entity == id || r == id
    })
}

/// Where the mark of a relation on `reference` goes, and the direction to stack further
/// marks in: beside the middle of a line, above a point, at the top of a circle.
pub(super) fn mark_place(shapes: &[Shape], reference: &str) -> Option<(DVec2, DVec2)> {
    if let Some(geom) = entity(shapes, reference) {
        return Some(match geom {
            Geom::Point(at) | Geom::Text { at, .. } => (at, DVec2::Y),
            Geom::Line(a, b) => ((a + b) / 2.0, (b - a).perp().normalize_or(DVec2::Y)),
            Geom::Circle { center, radius } => (center + DVec2::Y * radius, DVec2::Y),
            Geom::Arc { center, from, to } => {
                let r = (from - center).length();
                let mid = ((from - center).normalize_or_zero() + (to - center).normalize_or_zero())
                    .normalize_or(DVec2::Y);
                (center + mid * r, mid)
            }
            Geom::Ellipse { major, center, .. } => (major, (major - center).normalize_or(DVec2::Y)),
            Geom::Spline(..) => {
                let line = geom.polyline();
                (line[line.len() / 2], DVec2::Y)
            }
        });
    }
    point(shapes, reference).map(|at| (at, DVec2::new(1.0, 1.0).normalize()))
}

/// Draws the sign of relation `rule` in the square `rect`.
pub fn glyph(painter: &egui::Painter, rect: egui::Rect, rule: &str, colour: egui::Color32) {
    let stroke = egui::Stroke::new(1.2, colour);
    painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
    let c = rect.center();
    let s = rect.width() * 0.28;
    let line = |a: egui::Vec2, b: egui::Vec2| {
        painter.line_segment([c + a, c + b], stroke);
    };
    let v = egui::vec2;
    match rule {
        "horizontal" => line(v(-s, 0.0), v(s, 0.0)),
        "vertical" => line(v(0.0, -s), v(0.0, s)),
        "collinear" => {
            line(v(-s, s * 0.5), v(-s * 0.15, s * 0.5));
            line(v(s * 0.15, s * 0.5), v(s, s * 0.5));
            line(v(-s, -s * 0.5), v(s, -s * 0.5));
        }
        "parallel" => {
            line(v(-s, s * 0.6), v(-s * 0.2, -s));
            line(v(s * 0.2, s), v(s, -s * 0.6));
        }
        "perpendicular" => {
            line(v(-s, s), v(s, s));
            line(v(0.0, s), v(0.0, -s));
        }
        "equal" => {
            line(v(-s, -s * 0.4), v(s, -s * 0.4));
            line(v(-s, s * 0.4), v(s, s * 0.4));
        }
        "tangent" => {
            painter.circle_stroke(c + v(0.0, -s * 0.3), s * 0.7, stroke);
            line(v(-s, s * 0.4), v(s, s * 0.4));
        }
        "concentric" => {
            painter.circle_stroke(c, s * 0.45, stroke);
            painter.circle_stroke(c, s, stroke);
        }
        "midpoint" => {
            painter.add(egui::Shape::closed_line(
                vec![c + v(0.0, -s), c + v(s, s * 0.8), c + v(-s, s * 0.8)],
                stroke,
            ));
        }
        "symmetric" => {
            line(v(0.0, -s), v(0.0, s));
            line(v(-s, -s * 0.5), v(-s, s * 0.5));
            line(v(s, -s * 0.5), v(s, s * 0.5));
        }
        "on_edge" => {
            line(v(-s, s * 0.6), v(s, -s * 0.6));
            painter.circle_stroke(c + v(0.0, 0.0), s * 0.35, stroke);
        }
        "fix" => {
            line(v(-s, s), v(s, s));
            for x in [-s, 0.0, s] {
                line(v(x, s), v(x - s * 0.6, s * 0.2));
            }
            line(v(0.0, s), v(0.0, -s));
        }
        _ => {
            painter.circle_filled(c, s * 0.4, colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes() -> Vec<Shape> {
        let shape = |id: &str, geom| Shape {
            id: id.to_owned(),
            geom,
            construction: false,
            reference: false,
            follows: None,
        };
        vec![
            shape("e_a", Geom::Line(DVec2::ZERO, DVec2::new(10.0, 1.0))),
            shape(
                "e_b",
                Geom::Line(DVec2::new(10.0, 1.0), DVec2::new(11.0, 9.0)),
            ),
            shape(
                "e_c",
                Geom::Circle {
                    center: DVec2::new(5.0, 5.0),
                    radius: 2.0,
                },
            ),
            shape(
                "e_d",
                Geom::Circle {
                    center: DVec2::new(6.0, 5.0),
                    radius: 1.0,
                },
            ),
        ]
    }

    fn names(selected: &[&str]) -> Vec<&'static str> {
        let selected: Vec<String> = selected.iter().map(|s| (*s).to_owned()).collect();
        offers(&selected, &shapes(), &[])
            .iter()
            .map(|o| o.name)
            .collect()
    }

    #[test]
    fn a_relation_the_sketch_has_is_not_offered_again() {
        let shapes: Vec<Shape> = [
            json!({"id": "e_a", "line": {"from": [0, 0], "to": [4, 0]}}),
            json!({"id": "e_c", "circle": {"center": [2, 3], "radius": 3}}),
        ]
        .iter()
        .filter_map(Shape::from_json)
        .collect();
        let picked = ["e_a".to_owned(), "e_c".to_owned()];
        let has = |relations: &[Value]| {
            offers(&picked, &shapes, relations)
                .iter()
                .any(|o| o.name == "Tangent")
        };
        assert!(has(&[]));
        assert!(!has(&[json!({"id": "c_t", "tangent": ["e_c", "e_a"]})]));
    }

    #[test]
    fn the_offers_fit_the_selection() {
        assert_eq!(names(&["e_a"]), ["Horizontal", "Vertical", "Fix"]);
        assert_eq!(
            names(&["e_a", "e_b"]),
            [
                "Horizontal",
                "Vertical",
                "Collinear",
                "Parallel",
                "Perpendicular",
                "Equal",
                "Fix"
            ]
        );
        assert_eq!(
            names(&["e_a.start", "e_b.end"]),
            ["Coincident", "Horizontal", "Vertical", "Fix"]
        );
        assert_eq!(
            names(&["e_b.end", "e_a"]),
            ["Coincident", "Midpoint", "Fix"]
        );
        assert_eq!(names(&["e_a", "e_c"]), ["Tangent"]);
        assert_eq!(names(&["e_c", "e_d"]), ["Equal", "Concentric", "Tangent"]);
        assert_eq!(names(&["origin", "e_c"]), ["Coincident"]);
        let selected = vec!["e_b.end".to_owned(), "e_a".to_owned()];
        let midpoint = &offers(&selected, &shapes(), &[])[1];
        assert_eq!(
            midpoint.constraints,
            [json!({"midpoint": ["e_b.end", "e_a"]})]
        );
    }

    #[test]
    fn relations_are_found_by_what_they_touch_and_marked_beside_it() {
        let horizontal = json!({"id": "c_1", "horizontal": ["e_a"]});
        let corner = json!({"id": "c_2", "coincident": ["e_a.end", "e_b.start"]});
        let length = json!({"id": "c_3", "distance": {"of": ["e_b"]}, "value": "5"});
        assert!(touches(&horizontal, "e_a"));
        assert!(touches(&corner, "e_b"));
        assert!(touches(&length, "e_b"));
        assert!(!touches(&length, "e_a"));
        assert_eq!(name(rule(&corner).expect("a rule")), "Coincident");
        let (at, _) = mark_place(&shapes(), "e_a").expect("a place");
        assert_eq!(at, DVec2::new(5.0, 0.5));
        assert_eq!(rule(&horizontal), Some("horizontal"));
    }
}

#[cfg(test)]
mod spline_tests {
    use super::*;

    /// Issue #249: no tangency between a spline and a line that do not touch.
    #[test]
    fn a_spline_is_offered_tangent_only_where_it_joins() {
        let shape = |id: &str, geom| Shape {
            id: id.to_owned(),
            geom,
            construction: false,
            reference: false,
            follows: None,
        };
        let spline = |id: &str| {
            let points = [[0.0, 0.0], [5.0, 4.0], [10.0, 0.0]].map(DVec2::from);
            shape(id, Geom::Spline(points.to_vec(), false, None))
        };
        let shapes = vec![
            spline("e_s"),
            shape(
                "e_far",
                Geom::Line(DVec2::new(0.0, 9.0), DVec2::new(9.0, 9.0)),
            ),
            shape(
                "e_near",
                Geom::Line(DVec2::new(10.0, 0.0), DVec2::new(20.0, 0.0)),
            ),
        ];
        let tangent = |other: &str, relations: &[Value]| {
            let selected = vec!["e_s".to_owned(), other.to_owned()];
            offers(&selected, &shapes, relations)
                .into_iter()
                .find(|o| o.name == "Tangent")
                .map(|o| o.constraints)
        };
        assert_eq!(tangent("e_far", &[]), None);
        assert_eq!(
            tangent("e_near", &[]),
            Some(vec![
                json!({"coincident": ["e_s.end", "e_near.start"]}),
                json!({"tangent": ["e_s", "e_near"]}),
            ])
        );
        let held = json!({"coincident": ["e_s.start", "e_far.start"]});
        assert_eq!(
            tangent("e_far", &[held]),
            Some(vec![json!({"tangent": ["e_s", "e_far"]})])
        );
    }
}
