//! Sketches in the 3D view, outside the editor: thin grey lines in the sketch's plane, as
//! SolidWorks draws them (R8-8). Which sketches are drawn follows the build report: a sketch
//! is hidden if a person hid it, or if a feature uses it and nobody showed it
//! (`collet_app_core::sketch_hidden`, ADR-0024).

use eframe::egui;
use glam::DVec3;

use collet_sketch::space::{Geom3, entities_from_json};
use collet_viewport::Bounds;

use super::View3d;
use crate::Model;
use crate::panels::{list, parts, text};
use crate::sketch::geometry::{Geom, Plane, Shape};

/// One curve or point of a shown sketch, in model coordinates.
struct Curve {
    points: Vec<DVec3>,
    construction: bool,
}

/// The sketch of a feature of the report, if it is one that is shown now: its curves, a
/// point being a curve of one point.
fn shown(feature: &serde_json::Value) -> Option<Vec<Curve>> {
    let flat = feature["type"] == crate::sketch::SKETCH;
    let space = feature["type"] == crate::sketch::space::SKETCH3D;
    if !(flat || space) || feature["hidden"] == true {
        return None;
    }
    let sketch = feature.get("sketch")?;
    let mut curves = Vec::new();
    if space {
        for entity in entities_from_json(&sketch["entities"]).ok()? {
            let mut points = crate::sketch::space::run(&entity.geom);
            if let Geom3::Point { at } = entity.geom {
                points = vec![DVec3::from_array(at)];
            }
            curves.push(Curve {
                points,
                construction: entity.construction,
            });
        }
        return Some(curves);
    }
    let plane = Plane::from_json(&sketch["plane"])?;
    for shape in list(&sketch["entities"])
        .iter()
        .filter_map(Shape::from_json)
    {
        let runs = match shape.geom {
            Geom::Point(at) => vec![vec![at]],
            geom => geom.runs(),
        };
        curves.extend(runs.into_iter().map(|run| Curve {
            points: run.into_iter().map(|p| plane.at(p)).collect(),
            construction: shape.construction,
        }));
    }
    Some(curves)
}

/// The sketches drawn in the view now, as `(part id, feature id)`, leaving out `skip` (the
/// sketch being edited, which the editor draws itself).
pub fn drawn(model: &Model, skip: Option<&str>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in parts(model) {
        for feature in list(&part["features"]) {
            let id = text(&feature["id"]);
            if Some(id) != skip && shown(feature).is_some() {
                out.push((text(&part["id"]).to_owned(), id.to_owned()));
            }
        }
    }
    out
}

/// The box around the shown sketches, except `skip`, and around `more` (the plane and
/// shapes of the sketch being edited): what a fit takes in besides the bodies.
pub(crate) fn bounds(
    model: &Model,
    skip: Option<&str>,
    more: Option<(Plane, Vec<Shape>)>,
) -> Option<Bounds> {
    let others = parts(model)
        .iter()
        .flat_map(|part| list(&part["features"]))
        .filter(|feature| Some(text(&feature["id"])) != skip)
        .filter_map(shown);
    let more = more.into_iter().flat_map(|(plane, shapes)| {
        shapes
            .into_iter()
            .flat_map(|shape| shape.geom.runs())
            .flatten()
            .map(move |p| plane.at(p))
    });
    let points = others.flatten().flat_map(|curve| curve.points).chain(more);
    let mut found = Bounds::of(points)?;
    // A lone point has no size to fit: take some room around it.
    if found.radius() < 1.0 {
        let room = glam::DVec3::splat(5.0);
        found.min -= room;
        found.max += room;
    }
    Some(found)
}

/// How close to a curve, in points, the pointer has to be to pick its sketch.
const REACH: f32 = 6.0;

/// The shown sketch of `part` with a curve under `pos`, the nearest if several are.
pub(crate) fn under(
    view: &View3d,
    rect: egui::Rect,
    pos: egui::Pos2,
    model: &Model,
    part: &str,
) -> Option<String> {
    let mut best: Option<(f32, String)> = None;
    for p in parts(model).iter().filter(|p| text(&p["id"]) == part) {
        for feature in list(&p["features"]) {
            let Some(curves) = shown(feature) else {
                continue;
            };
            let near = curves
                .iter()
                .filter(|curve| !curve.construction)
                .filter_map(|curve| {
                    let points: Vec<egui::Pos2> = curve
                        .points
                        .iter()
                        .map(|p| view.on_screen(rect, *p))
                        .collect();
                    points
                        .windows(2)
                        .map(|w| distance(pos, w[0], w[1]))
                        .min_by(f32::total_cmp)
                })
                .min_by(f32::total_cmp);
            if let Some(d) = near.filter(|d| *d <= REACH)
                && best.as_ref().is_none_or(|(b, _)| d < *b)
            {
                best = Some((d, text(&feature["id"]).to_owned()));
            }
        }
    }
    best.map(|(_, id)| id)
}

fn distance(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-8)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// Draws the shown sketches over the picture, except `skip`. The sketch of the selected
/// feature row is drawn in the selection's colour.
pub(crate) fn draw(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    model: &Model,
    skip: Option<&str>,
    dark: bool,
) {
    let grey = if dark {
        egui::Color32::from_gray(170)
    } else {
        egui::Color32::from_gray(105)
    };
    let picked = egui::Color32::from_rgb(255, 140, 26);
    for part in parts(model) {
        for feature in list(&part["features"]) {
            let id = text(&feature["id"]);
            if Some(id) == skip {
                continue;
            }
            let Some(curves) = shown(feature) else {
                continue;
            };
            let selected = model.selected.as_deref() == Some(id);
            let (colour, width) = if selected { (picked, 2.0) } else { (grey, 1.0) };
            let stroke = egui::Stroke::new(width, colour);
            for curve in curves {
                let points: Vec<egui::Pos2> = curve
                    .points
                    .iter()
                    .map(|p| view.on_screen(rect, *p))
                    .collect();
                if let [at] = points[..] {
                    painter.circle_filled(at, 2.0, colour);
                } else if curve.construction {
                    crate::sketch::dash_dot(painter, &points, stroke);
                } else {
                    painter.add(egui::Shape::line(points, stroke));
                }
            }
        }
    }
}
