//! Choosing which closed regions of a sketch an Extrude or Revolve sweeps (round 5, R5-1),
//! as SolidWorks' Selected Contours (the row says "Contours": the dock is narrow).
//!
//! While the panel of a feature with a profile is open, the closed regions of the chosen
//! sketch are drawn over the 3D view: a hover lights one, a click adds it to the list or
//! removes it. A pick is stored in `profile.regions` as the entities of the region's outer
//! loop (what `collet_features` names a region by), so it follows the sketch through every
//! rebuild. Nothing picked is the even-odd rule, as before.
//!
//! The panel calls [`rows`] once; the view calls [`over_view`] once.

use collet_core::shown::Shown;
use std::collections::BTreeSet;
use std::f64::consts::TAU;

use collet_app_core::{Display, ParamKind};
use collet_sketch::{Loop, Path, Region, entities_from_json, regions};
use collet_viewport::Filter;
use eframe::egui;
use glam::DVec2;
use serde_json::{Value, json};

use super::Editing;
use crate::Model;
use crate::sketch::geometry::Plane;
use crate::view3d::View3d;

/// Closer than this, end points of sketch curves are one point (as the extrude has it).
const TOLERANCE: f64 = 1e-7;

/// The regions of the sketch of the profile input, as the last build left the sketch.
#[derive(Debug, Clone, Default)]
pub(crate) struct Contours {
    /// Which sketch and which build these were found for.
    found_for: Option<(String, u64)>,
    /// The sketch's plane.
    pub(super) plane: Option<Plane>,
    /// The regions, in the order the sketch gives them.
    pub(super) regions: Vec<Loops>,
}

/// A region as polylines in sketch coordinates.
#[derive(Debug, Clone)]
pub(super) struct Loops {
    /// The entities of the outer loop, sorted: the name of the region.
    key: Vec<String>,
    /// The outer loop, then the holes.
    pub(super) loops: Vec<Vec<DVec2>>,
    /// Nesting depth; even depth is swept when nothing is chosen.
    depth: usize,
    /// Its area.
    area: f64,
}

/// The index of the profile input, and the sketch chosen in it.
pub(super) fn profile_of(editing: &Editing) -> Option<(usize, String)> {
    let index = editing
        .kind
        .params
        .iter()
        .position(|p| matches!(p.kind, ParamKind::Profile) && editing.shown(p))?;
    let sketch = editing.values[index]["sketch"].as_str()?.to_owned();
    Some((index, sketch))
}

/// While no input picks from the 3D view, a panel with a profile takes the clicks of the
/// view for regions: nothing of the model is picked then.
pub(super) fn filter(editing: &Editing) -> Option<Filter> {
    profile_of(editing).map(|_| Filter {
        faces: false,
        edges: false,
        vertices: false,
        planes: false,
        axes: false,
        sketches: false,
    })
}

/// Finds the regions again when the sketch or the build changed.
pub(super) fn refresh(editing: &mut Editing, display: Option<&Display>, revision: u64) {
    let Some((_, sketch)) = profile_of(editing) else {
        editing.contours = Contours::default();
        return;
    };
    let wanted = Some((sketch.clone(), revision));
    if editing.contours.found_for == wanted {
        return;
    }
    editing.contours = read(display, &sketch);
    editing.contours.found_for = wanted;
}

fn read(display: Option<&Display>, sketch: &str) -> Contours {
    let none = Contours::default();
    let Some(parts) = display.and_then(|d| d.report["parts"].as_array()) else {
        return none;
    };
    let built = parts
        .iter()
        .flat_map(|p| p["features"].as_array().into_iter().flatten())
        .find(|f| f["id"] == sketch)
        .map(|f| &f["sketch"]);
    let Some(built) = built else {
        return none;
    };
    let plane = Plane::from_json(&built["plane"]);
    let Ok(entities) = entities_from_json(&built["entities"]) else {
        return none;
    };
    let Ok(found) = regions(&entities, TOLERANCE) else {
        return none;
    };
    Contours {
        found_for: None,
        plane,
        regions: found.iter().map(loops_of).collect(),
    }
}

/// True if sketch `sketch` of part `part` encloses at least one region.
pub(super) fn is_closed(model: &Model, part: &str, sketch: &str) -> bool {
    let Some(session) = &model.session else {
        return false;
    };
    let project = &session.bus().working().project;
    project
        .parts()
        .filter(|p| p.id.as_str() == part)
        .flat_map(|p| p.features.iter())
        .find(|f| f.id.as_str() == sketch)
        .and_then(|f| f.definition.get("entities"))
        .and_then(|entities| entities_from_json(entities).ok())
        .and_then(|entities| regions(&entities, TOLERANCE).ok())
        .is_some_and(|found| !found.is_empty())
}

fn loops_of(region: &Region) -> Loops {
    let mut loops = vec![polyline(&region.outer)];
    loops.extend(region.holes.iter().map(polyline));
    Loops {
        key: key_of(region),
        loops,
        depth: region.depth,
        area: region.area(),
    }
}

/// The entities of the outer loop, sorted and without repeats.
fn key_of(region: &Region) -> Vec<String> {
    let ids: BTreeSet<String> = region
        .outer
        .segments
        .iter()
        .map(|s| s.entity.to_string())
        .collect();
    ids.into_iter().collect()
}

/// Points along a loop, close enough together to draw it with straight pieces.
fn polyline(boundary: &Loop) -> Vec<DVec2> {
    let at = |p: [f64; 2]| DVec2::new(p[0], p[1]);
    let around = |center: DVec2, radius: f64, start: f64, sweep: f64| -> Vec<DVec2> {
        let steps = ((sweep.abs() / TAU) * 96.0).ceil().max(4.0) as usize;
        (0..=steps)
            .map(|i| {
                let a = start + sweep * i as f64 / steps as f64;
                center + DVec2::new(a.cos(), a.sin()) * radius
            })
            .collect()
    };
    let mut points: Vec<DVec2> = Vec::new();
    for segment in &boundary.segments {
        let piece = match segment.path.clone() {
            Path::Line { from, to } => vec![at(from), at(to)],
            Path::Circle { center, radius } => around(at(center), radius, 0.0, TAU),
            Path::Arc {
                center,
                from,
                to,
                ccw,
            } => {
                let (center, from, to) = (at(center), at(from), at(to));
                let start = (from - center).to_angle();
                let mut sweep = ((to - center).to_angle() - start).rem_euclid(TAU);
                if sweep < 1e-12 {
                    sweep = TAU;
                }
                if !ccw {
                    sweep -= TAU;
                }
                around(center, (from - center).length(), start, sweep)
            }
            Path::Ellipse {
                center,
                major,
                minor,
            } => collet_sketch::curve::ellipse_polyline(center, major, minor, 96)
                .into_iter()
                .map(at)
                .collect(),
            Path::Spline { spans } => spans
                .iter()
                .flat_map(|b| {
                    (0..=16).map(|i| at(collet_sketch::curve::bezier_point(b, f64::from(i) / 16.0)))
                })
                .collect(),
        };
        let skip = usize::from(!points.is_empty());
        points.extend(piece.into_iter().skip(skip));
    }
    points
}

/// True if `p` is inside the region: inside an odd number of its loops (the outer loop
/// and the holes).
fn contains(region: &Loops, p: DVec2) -> bool {
    let mut inside = false;
    for boundary in &region.loops {
        let n = boundary.len();
        for i in 0..n {
            let (a, b) = (boundary[i], boundary[(i + 1) % n]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                inside = !inside;
            }
        }
    }
    inside
}

/// The regions picked, as the sorted entity lists they are stored as.
fn picked(editing: &Editing, index: usize) -> Vec<Vec<String>> {
    editing.values[index]["regions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|region| {
            let ids: BTreeSet<&str> = region
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            ids.into_iter().map(str::to_owned).collect()
        })
        .collect()
}

/// Adds the region named `key`, or removes it if it is picked. With nothing left the key
/// goes, which is the even-odd rule again.
fn toggle(editing: &mut Editing, index: usize, key: &[String]) {
    let mut now = picked(editing, index);
    match now.iter().position(|k| k == key) {
        Some(at) => {
            now.remove(at);
        }
        None => now.push(key.to_vec()),
    }
    let profile = &mut editing.values[index];
    if !profile.is_object() {
        *profile = json!({});
    }
    if now.is_empty() {
        profile.as_object_mut().map(|o| o.remove("regions"));
    } else {
        profile["regions"] = json!(now);
    }
}

/// An area in the document's unit, without a tail of zeros.
fn size(mm2: f64, shown: Shown) -> String {
    let (factor, symbol) = shown.factor("mm²");
    let text = format!("{:.*}", if factor == 1.0 { 2 } else { 5 }, mm2 / factor);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {symbol}")
}

/// The "Selected Contours" row of the panel, under the sketch input at `index`.
pub(super) fn rows(
    ui: &mut egui::Ui,
    editing: &mut Editing,
    display: Option<&Display>,
    revision: u64,
    index: usize,
) {
    // A path or guide is followed, not filled, and a slot with no sketch has nothing to
    // choose from yet.
    let followed = ["path", "guide"].contains(&editing.kind.params[index].key.as_str());
    if followed || editing.values[index]["sketch"].as_str().is_none() {
        return;
    }
    refresh(editing, display, revision);
    let mut words = egui::RichText::new("Contours");
    if super::theme::on(ui) {
        words = words.color(super::theme::tokens(ui).muted);
    }
    let label = ui.label(words).on_hover_text(
        "Selected Contours: click inside a closed outline of the sketch, in the 3D view, to sweep it; click \
         again to leave it out.",
    );
    let now = picked(editing, index);
    let mut remove = None;
    if now.is_empty() {
        // Not in a column of its own, which would sit lower than its name.
        ui.weak("All closed regions").on_hover_text(
            "Without a pick, each outline is swept and an outline inside another is a \
             hole.",
        );
        ui.end_row();
        return;
    }
    ui.vertical(|ui| {
        for (at, key) in now.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("Remove").clicked() {
                    remove = Some(key.clone());
                }
                let words = match editing.contours.regions.iter().position(|r| &r.key == key) {
                    Some(n) => {
                        let area = editing.contours.regions[n].area;
                        format!("Region {} ({})", n + 1, size(area, Shown(editing.unit)))
                    }
                    None => format!("Region {} (not in the sketch any more)", at + 1),
                };
                ui.add(egui::Label::new(&words).truncate())
                    .labelled_by(label.id)
                    .on_hover_text(words);
            });
        }
    });
    ui.end_row();
    if let Some(key) = remove {
        toggle(editing, index, &key);
    }
}

/// Draws the regions over the view, lights the one under the pointer and takes the click.
/// `dark` is a dark background of the view.
pub(crate) fn over_view(
    ui: &egui::Ui,
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    dark: bool,
) {
    let (display, revision) = (&model.display, model.revision);
    let Some(editing) = &mut model.editing else {
        return;
    };
    if editing.picking.is_some() {
        return;
    }
    let Some((index, _)) = profile_of(editing) else {
        return;
    };
    refresh(editing, display.as_ref(), revision);
    let Some(plane) = editing.contours.plane else {
        return;
    };
    let rect = response.rect;
    let pointer = response
        .hover_pos()
        .filter(|pos| view.cube_face_at(rect, *pos).is_none());
    let under = pointer
        .and_then(|pos| plane.hit(view.ray_at(rect, pos)))
        .and_then(|p| editing.contours.regions.iter().position(|r| contains(r, p)));
    let chosen = picked(editing, index);
    let painter = ui.painter_at(rect);
    let to_screen = |p: DVec2| view.on_screen(rect, plane.at(p));
    for (at, region) in editing.contours.regions.iter().enumerate() {
        let is_picked = chosen.contains(&region.key);
        // What is swept now: the picks, or with none the even-odd rule.
        let swept = if chosen.is_empty() {
            region.depth % 2 == 0
        } else {
            is_picked
        };
        let (rgb, alpha) = if under == Some(at) {
            (if dark { [255, 170, 40] } else { [230, 120, 0] }, 120)
        } else if swept {
            (if dark { [90, 150, 255] } else { [20, 80, 220] }, 80)
        } else {
            (if dark { [150, 150, 150] } else { [90, 90, 90] }, 24)
        };
        let screen: Vec<Vec<egui::Pos2>> = region
            .loops
            .iter()
            .map(|l| l.iter().map(|p| to_screen(*p)).collect())
            .collect();
        fill(&painter, rect, &screen, rgb, alpha);
        let width = if is_picked { 2.5 } else { 1.0 };
        let outline = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        for boundary in &screen {
            let mut points = boundary.clone();
            points.extend(boundary.first().copied());
            painter.add(egui::Shape::line(points, egui::Stroke::new(width, outline)));
        }
    }
    if let (Some(at), true) = (under, response.clicked()) {
        let key = editing.contours.regions[at].key.clone();
        toggle(editing, index, &key);
    }
}

/// Fills the area inside the loops (inside an odd number of them) with scan lines, since
/// the painter fills only convex shapes.
fn fill(
    painter: &egui::Painter,
    rect: egui::Rect,
    loops: &[Vec<egui::Pos2>],
    rgb: [u8; 3],
    alpha: u8,
) {
    let colour = egui::Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha);
    let ys = loops.iter().flatten().map(|p| p.y);
    let (low, high) = ys.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
    if low > high {
        return;
    }
    let mut mesh = egui::Mesh::default();
    let mut y = low.max(rect.top()).floor();
    let end = high.min(rect.bottom());
    while y < end {
        let at = y + 0.5;
        let mut crossings: Vec<f32> = Vec::new();
        for boundary in loops {
            let n = boundary.len();
            for i in 0..n {
                let (a, b) = (boundary[i], boundary[(i + 1) % n]);
                if (a.y > at) != (b.y > at) {
                    crossings.push(a.x + (at - a.y) / (b.y - a.y) * (b.x - a.x));
                }
            }
        }
        crossings.sort_by(f32::total_cmp);
        for pair in crossings.chunks_exact(2) {
            let span =
                egui::Rect::from_min_max(egui::pos2(pair[0], y), egui::pos2(pair[1], y + 1.0));
            mesh.add_colored_rect(span, colour);
        }
        y += 1.0;
    }
    painter.add(egui::Shape::mesh(mesh));
}
