//! The 3D view while sketching: datum planes, the sketch drawn over the picture in its
//! plane, the pointer turned into sketch points, and the confirmation corner.
//!
//! Everything here is painted with egui over the renderer's picture; the renderer is not
//! touched.

use eframe::egui;
use glam::{DVec2, DVec3};

use super::geometry::{Geom, Plane, Shape, Snap, snap_points};
use super::infer;
use super::measure::{self, Measure};
use super::reference;
use super::snap_model;
use super::{Contents, Definition, Menu, contents, dimension, drag, marks, sync};
use crate::Model;
use crate::settings::{Settings, SketchSelection};
use crate::view3d::datums::{Choice, Datums, Target, sketch_planes};
use crate::view3d::{Selection, View3d};

/// How near, in points, the pointer has to come to snap or to pick.
const REACH: f32 = 8.0;

/// The colours of sketch mode, in one place. SolidWorks: blue under defined, black fully
/// defined, red over defined. `dark` is a dark background of the 3D view (light colours).
pub fn colour(state: Definition, dark: bool) -> egui::Color32 {
    use egui::Color32;
    match (state, dark) {
        (Definition::Under(_), false) => Color32::from_rgb(20, 80, 220),
        (Definition::Under(_), true) => Color32::from_rgb(90, 150, 255),
        (Definition::Fully, false) => Color32::from_rgb(10, 10, 10),
        (Definition::Fully, true) => Color32::from_rgb(235, 235, 235),
        (Definition::Over, false) => Color32::from_rgb(210, 20, 20),
        (Definition::Over, true) => Color32::from_rgb(255, 90, 90),
    }
}

/// The colour of what is selected, under the pointer, or about to be snapped to.
pub(crate) fn lit(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(255, 170, 40)
    } else {
        egui::Color32::from_rgb(230, 120, 0)
    }
}

/// The colour of the sketch origin and of a datum plane's outline.
fn origin_colour(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(255, 110, 110)
    } else {
        egui::Color32::from_rgb(200, 30, 30)
    }
}

/// The state of one entity of `contents`: the whole sketch when it is over defined.
pub fn entity_state(contents: &Contents, id: &str) -> Definition {
    match contents.definition {
        Definition::Over => Definition::Over,
        _ if contents.free.iter().any(|f| f == id) => Definition::Under(1),
        _ => Definition::Fully,
    }
}

/// A datum plane as drawn: its corners in space.
pub(crate) fn plane_corners(plane: &Plane, half: f64) -> [DVec3; 4] {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(a, b)| plane.at(DVec2::new(a * half, b * half)))
}

/// How large datum planes are drawn: a little smaller than what is shown.
pub(crate) fn plane_size(view: &View3d) -> f64 {
    view.bounds().map_or(40.0, |b| (b.radius() * 0.8).max(10.0))
}

pub(crate) fn plane_inside(corners: &[egui::Pos2; 4], pos: egui::Pos2) -> bool {
    let turns: Vec<f32> = (0..4)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            (b.x - a.x) * (pos.y - a.y) - (b.y - a.y) * (pos.x - a.x)
        })
        .collect();
    turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0)
}

pub(crate) fn draw_plane(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    plane: &Plane,
    name: &str,
    dark: bool,
) {
    let corners = plane_corners(plane, plane_size(view)).map(|p| view.on_screen(rect, p));
    let edge = lit(dark);
    let fill = egui::Color32::from_rgba_unmultiplied(edge.r(), edge.g(), edge.b(), 40);
    painter.add(egui::Shape::convex_polygon(
        corners.to_vec(),
        fill,
        egui::Stroke::new(1.5, edge),
    ));
    painter.text(
        corners[3] + egui::vec2(4.0, 4.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(11.0),
        edge,
    );
}

/// The plane under `pos`, the nearest one if several are.
fn plane_at(view: &View3d, rect: egui::Rect, pos: egui::Pos2, planes: &[Choice]) -> Option<usize> {
    let ray = view.ray_at(rect, pos);
    let half = plane_size(view);
    planes
        .iter()
        .enumerate()
        .filter(|(_, choice)| {
            let corners = plane_corners(&choice.at, half).map(|p| view.on_screen(rect, p));
            plane_inside(&corners, pos)
        })
        .filter_map(|(i, choice)| Some((choice.at.depth(ray)?, i)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
}

/// The 3D view, with what sketching adds to it. Takes the place of [`View3d::ui`] in the
/// dock.
pub(crate) fn view(ui: &mut egui::Ui, model: &mut Model, view: &mut View3d, settings: Settings) {
    if model.sketch.space.is_some() {
        super::space::view(ui, model, view, settings);
        return;
    }
    sync(model);
    if let Some(editor) = &mut model.sketch.editor
        && std::mem::take(&mut editor.turn)
    {
        // Normal to the sketch plane, keeping what is in the middle of the view.
        let plane = editor.plane;
        let camera = view.camera_mut();
        camera.orientation = plane.facing();
        let target = camera.target;
        camera.target = target - plane.normal * (target - plane.origin).dot(plane.normal);
    }
    if view.fit_pending() {
        let open = contents(model).and_then(|c| {
            let editor = model.sketch.editor.as_ref()?;
            Some((editor.sketch.clone(), editor.plane, c.shapes))
        });
        let skip = open.as_ref().map(|(sketch, ..)| sketch.as_str());
        let more = open
            .as_ref()
            .map(|(_, plane, shapes)| (*plane, shapes.clone()));
        view.sketch_bounds = crate::view3d::sketches::bounds(model, skip, more);
    }
    let axis = crate::property::axis::picking(model);
    // The planes and the origin the part shows, and which is under the pointer. A body under
    // the pointer (as the last frame found) is in front of them; the view's own menu stands
    // aside for a datum's.
    let datums = datums_in_view(model, view, ui, settings.filter);
    if datums.as_ref().is_some_and(|(_, over)| over.is_some()) {
        view.forget_menu();
    }
    view.weld_beads(crate::bodies::weld_beads(model));
    let menus = view.menus;
    view.menus = menus && datums.as_ref().is_none_or(|(_, over)| over.is_none());
    let model_picking = model.sketch.editor.as_ref().is_some_and(reference::picking);
    let response = if model_picking && let Some(editor) = model.sketch.editor.as_mut() {
        // The model's edges and vertices may be picked, to follow them (R8-11).
        let mut settings = settings;
        settings.filter = reference::filter(editor);
        let mut pick = std::mem::take(&mut editor.model_pick);
        pick.items.clear();
        let response = view.ui(ui, settings, &mut pick);
        editor.model_pick = pick;
        response
    } else if model.sketch.editor.is_some() || axis {
        // Clicks draw, or pick an axis; they do not select faces.
        view.ui(ui, settings, &mut Selection::default())
    } else {
        // A click on a pattern's dot skips a copy; the face under it is not picked.
        let before = model
            .editing
            .as_ref()
            .filter(|e| e.kind.type_name == "builtin/pattern")
            .map(|_| model.selection.clone());
        let response = view.ui(ui, settings, &mut model.selection);
        if let Some(before) = before
            && response.clicked()
            && let Some(pos) = response.hover_pos()
            && crate::property::cues::dot_takes_click(model, view, response.rect, pos)
        {
            model.selection = before;
        }
        response
    };
    view.menus = menus;
    let rect = response.rect;
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    if std::mem::take(&mut model.sketch.fit) && !well_framed(model, view, rect) {
        view.fit();
        ui.ctx().request_repaint();
    }
    // Over the picture, so its colours follow the picture's background, not the theme.
    let dark = view.dark_background();
    let painter = ui.painter_at(rect);
    let pointer = response
        .hover_pos()
        .filter(|pos| view.cube_face_at(rect, *pos).is_none());

    if settings.sketches_shown {
        // The sketch being edited is drawn by the editor, the others as in SolidWorks.
        let editing = model.sketch.editor.as_ref().map(|e| e.sketch.clone());
        crate::view3d::sketches::draw(&painter, view, rect, model, editing.as_deref(), dark);
        let ink = if dark {
            egui::Color32::from_rgb(120, 190, 255)
        } else {
            egui::Color32::from_rgb(30, 90, 180)
        };
        for line in model.layout_lines() {
            let on_screen = |p: &[f64; 3]| view.on_screen(rect, glam::DVec3::from_array(*p));
            let points = line.iter().map(on_screen).collect();
            painter.add(egui::Shape::line(points, egui::Stroke::new(1.2, ink)));
        }
    }
    if let Some(part) = model.sketch.choosing.clone() {
        let planes = sketch_planes(model, &part);
        // A face in front wins over the planes, which reach across the model (SolidWorks).
        let face = model
            .selection
            .hover
            .clone()
            .filter(|named| named.kind == collet_viewport::Kind::Face && pointer.is_some());
        let under = pointer
            .filter(|_| face.is_none())
            .and_then(|pos| plane_at(view, rect, pos, &planes));
        for (i, choice) in planes.iter().enumerate() {
            let quiet = dark && under != Some(i);
            draw_plane(&painter, view, rect, &choice.at, &choice.name, quiet);
        }
        if response.clicked() {
            match (face, under) {
                (Some(face), _) if Model::is_neighbour(&face) => model.pick_neighbour_face(&face),
                (Some(face), _) => model.sketch_on(&face.part, face.reference),
                (None, Some(i)) => model.sketch_on(&part, planes[i].definition.clone()),
                (None, None) => {}
            }
        }
        return;
    }
    if axis {
        crate::property::axis::overlay(model, view, &response, &painter, pointer, dark);
        return;
    }
    if model.sketch.editor.is_none() {
        // A panel with a profile shows the sketch's closed regions to pick from.
        // A click on another sketch gives it to the panel; else the regions take it.
        let sketch = model
            .editing
            .as_ref()
            .filter(|e| e.takes_sketches() && settings.sketches_shown)
            .zip(pointer.filter(|_| model.selection.hover.is_none()))
            .and_then(|(e, pos)| {
                let found = crate::view3d::sketches::under(view, rect, pos, model, &e.part)?;
                (!e.holds_sketch(&found)).then_some(found)
            });
        match sketch {
            Some(sketch) => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    model.pick_panel_sketch(&sketch);
                }
            }
            None => crate::property::regions::over_view(ui, model, view, &response, dark),
        }
        crate::property::handles::over_view(ui, model, view, &response, dark);
        crate::property::cues::over_view(ui, model, view, &response, dark);
        if let Some((datums, over)) = datums {
            datums.show(ui, model, view, &response, over, dark);
        }
        return;
    }
    sketching(ui, model, view, &response, pointer, dark, settings);
}

/// The datums the view draws and the one under the pointer, if the view is free for them.
fn datums_in_view(
    model: &Model,
    view: &View3d,
    ui: &egui::Ui,
    filter: collet_viewport::Filter,
) -> Option<(Datums, Option<Target>)> {
    let datums = Datums::of(model)?;
    // Where the view will be: it takes all the space that is left.
    let rect = ui.available_rect_before_wrap();
    let over = ui
        .input(|input| input.pointer.hover_pos())
        .filter(|pos| rect.contains(*pos) && view.cube_face_at(rect, *pos).is_none())
        .filter(|_| model.selection.hover.is_none())
        .and_then(|pos| datums.under(view, rect, pos, filter));
    Some((datums, over))
}

fn stroke_geom(
    painter: &egui::Painter,
    to_screen: &dyn Fn(DVec2) -> egui::Pos2,
    geom: &Geom,
    stroke: egui::Stroke,
) {
    match *geom {
        Geom::Point(at) => {
            painter.circle_filled(to_screen(at), 3.5, stroke.color);
        }
        Geom::Text { at, .. } => {
            for run in geom.runs() {
                let points: Vec<egui::Pos2> = run.into_iter().map(to_screen).collect();
                painter.add(egui::Shape::line(points, stroke));
            }
            painter.circle_filled(to_screen(at), 2.5, stroke.color);
        }
        _ => {
            let points: Vec<egui::Pos2> = geom.polyline().into_iter().map(to_screen).collect();
            painter.add(egui::Shape::line(points, stroke));
            let ends = match *geom {
                Geom::Line(a, b) => vec![a, b],
                Geom::Arc { from, to, .. } => vec![from, to],
                // The points a spline runs through.
                Geom::Spline(ref points, _, trim) => match geom.trimmed_ends() {
                    Some(ends) if trim.is_some() => ends.to_vec(),
                    _ => points.clone(),
                },
                Geom::Ellipse { major, minor, .. } => vec![major, minor],
                _ => Vec::new(),
            };
            for end in ends {
                painter.circle_filled(to_screen(end), 2.5, stroke.color);
            }
        }
    }
}

/// What is under the pointer when no drawing tool is in use: a dimension's text (unless
/// `dimensions` is false), else the nearest sketch point, else the nearest entity.
fn pick(
    pos: Option<egui::Pos2>,
    raw: Option<DVec2>,
    shapes: &[Shape],
    placed: &[dimension::Placed],
    dimensions: bool,
    reach: f64,
) -> Option<String> {
    let (pos, raw) = (pos?, raw?);
    if dimensions && let Some(found) = placed.iter().find(|p| p.rect.contains(pos)) {
        return Some(found.id.clone());
    }
    // The origin wins where it shares a place with another point, and its target is larger.
    if raw.length() <= reach * 1.5 {
        return Some("origin".to_owned());
    }
    let points = snap_points(shapes);
    let point = points
        .iter()
        .filter_map(|snap| match snap {
            Snap::Point { at, reference } => Some(((*at - raw).length(), reference)),
            Snap::Middle { .. } | Snap::Curve { .. } => None,
        })
        .filter(|(d, _)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, reference)) = point {
        return Some(reference.clone());
    }
    shapes
        .iter()
        .map(|s| (s.geom.distance(raw), s))
        .filter(|(d, _)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, s)| s.id.clone())
}

/// A polyline drawn dash-dotted, as construction geometry is.
pub(crate) fn dash_dot(painter: &egui::Painter, points: &[egui::Pos2], stroke: egui::Stroke) {
    const PATTERN: [(f32, bool); 4] = [(9.0, true), (3.0, false), (2.0, true), (3.0, false)];
    let (mut phase, mut left) = (0usize, PATTERN[0].0);
    for pair in points.windows(2) {
        let (mut a, b) = (pair[0], pair[1]);
        let mut length = (b - a).length();
        while length > 0.0 {
            let step = left.min(length);
            let next = a + (b - a).normalized() * step;
            if PATTERN[phase].1 {
                painter.line_segment([a, next], stroke);
            }
            a = next;
            length -= step;
            left -= step;
            if left <= 1e-3 {
                phase = (phase + 1) % PATTERN.len();
                left = PATTERN[phase].0;
            }
        }
    }
}

/// The colour of an entity that follows the model: a muted blue, and the brown SolidWorks uses
/// for what has lost what it was attached to.
fn reference_colour(lost: bool, dark: bool) -> egui::Color32 {
    match (lost, dark) {
        (true, true) => egui::Color32::from_rgb(214, 150, 70),
        (true, false) => egui::Color32::from_rgb(160, 95, 20),
        (false, true) => egui::Color32::from_rgb(130, 170, 215),
        (false, false) => egui::Color32::from_rgb(60, 110, 170),
    }
}

/// The colour of dimensions over the view.
fn dimension_colour(state: Definition, dark: bool) -> egui::Color32 {
    match state {
        Definition::Over => colour(state, dark),
        _ if dark => egui::Color32::from_rgb(210, 210, 210),
        _ => egui::Color32::from_rgb(40, 40, 40),
    }
}

/// Grey: a driven dimension shows a value but asks nothing of the sketch.
fn driven_colour(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_gray(140)
    } else {
        egui::Color32::from_gray(130)
    }
}

/// True if the open sketch is all in the view and not lost as a speck in it.
fn well_framed(model: &mut Model, view: &View3d, rect: egui::Rect) -> bool {
    let Some(contents) = contents(model) else {
        return true;
    };
    let Some(plane) = model.sketch.editor.as_ref().map(|e| e.plane) else {
        return true;
    };
    let mut around = egui::Rect::NOTHING;
    for point in contents.shapes.iter().flat_map(|s| s.geom.polyline()) {
        around.extend_with(view.on_screen(rect, plane.at(point)));
    }
    rect.contains_rect(around) && around.size().max_elem() >= rect.size().min_elem() / 10.0
}

/// The model's corners and edges that a drawing tool can snap to.
fn model_targets(model: &Model, view: &View3d, contents: &Contents) -> Vec<snap_model::Target> {
    let drawing = model
        .sketch
        .editor
        .as_ref()
        .is_some_and(|e| e.drawing.is_some());
    if drawing {
        snap_model::targets(model, view, &contents.entities)
    } else {
        Vec::new()
    }
}

fn sketching(
    ui: &mut egui::Ui,
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    pointer: Option<egui::Pos2>,
    dark: bool,
    settings: Settings,
) {
    let unit = model.length_unit();
    let selection = settings.selection;
    let allow_sketches = settings.filter.sketches;
    let rect = response.rect;
    let Some(contents) = contents(model) else {
        return;
    };
    let Some(editor) = model.sketch.editor.as_mut() else {
        return;
    };
    let plane = editor.plane;
    let to_screen = |p: DVec2| view.on_screen(rect, plane.at(p));
    let px = view.camera().mm_per_pixel(f64::from(rect.height()));
    let reach = f64::from(REACH) * px;
    // A chain whose last line was undone or removed starts again.
    if let Some(drawing) = &mut editor.drawing
        && let Some(previous) = &drawing.previous
        && !contents.shapes.iter().any(|s| s.id == *previous)
    {
        drawing.stop();
    }
    // Something selected that is gone (undone, removed) is no longer selected.
    editor.selected.retain(|id| {
        let entity = id.split_once('.').map_or(id.as_str(), |(e, _)| e);
        id == "origin"
            || contents.shapes.iter().any(|s| s.id == entity)
            || contents.dimension_list().iter().any(|d| d["id"] == *id)
    });
    if editor
        .relation
        .as_ref()
        .is_some_and(|r| !marks::is_relation(&contents, r))
    {
        editor.relation = None;
    }
    let shapes: Vec<Shape> = match &editor.dragging {
        Some(dragging) => dragging.shapes(),
        None => contents.shapes.clone(),
    };
    let placed = dimension::placed(ui, &contents, &shapes, px, unit, &to_screen);
    let anchor = editor.drawing.as_ref().and_then(|d| d.anchor());
    let raw = pointer.and_then(|pos| plane.hit(view.ray_at(rect, pos)));
    // While drawing, the model's corners and edges in the sketch plane are there to snap to.
    let model_targets = model_targets(model, view, &contents);
    let Some(editor) = model.sketch.editor.as_mut() else {
        return;
    };
    let snapping: Vec<Shape> = shapes
        .iter()
        .chain(model_targets.iter().map(|t| &t.shape))
        .cloned()
        .collect();
    editor
        .wake
        .update(ui, raw, reach, &snapping, editor.drawing.is_some());
    let aimed = raw.map(|raw| infer::aim(ui, raw, reach, &snapping, anchor, &editor.wake));
    let picking = editor.drawing.is_none() && editor.typing.is_none() && editor.dragging.is_none();
    let mut hovered = if picking && allow_sketches {
        let dimensions = editor.dimensioning.is_none();
        pick(pointer, raw, &shapes, &placed, dimensions, reach)
    } else {
        None
    };
    // The relation marks, and the one under the pointer (it takes the pointer from what lies
    // beneath it).
    let show = marks::Show {
        all: model.sketch.show_relations,
        relation: editor.relation.as_deref(),
        selected: &editor.selected,
        hovered: hovered.as_deref().or(editor.mark_keep.as_deref()),
    };
    let relation_marks = marks::layout(&contents, &shapes, &show, px, &to_screen);
    let on_mark = marks::under(editor, &relation_marks, pointer, hovered.as_deref())
        .filter(|_| picking && editor.dimensioning.is_none() && editor.editing.is_none());
    if on_mark.is_some() {
        hovered = None;
    }
    let tied = editor
        .relation
        .as_ref()
        .map(|r| marks::tied(&contents, r))
        .unwrap_or_default();
    let lit_now = |id: &str| {
        tied.iter().any(|r| r == id)
            || editor.selected.iter().any(|s| s == id)
            || editor
                .editing
                .as_ref()
                .is_some_and(|e| e.picks.iter().any(|p| p == id))
            || hovered.as_deref() == Some(id)
            || editor
                .dimensioning
                .as_ref()
                .is_some_and(|d| d.picks.iter().any(|p| p == id))
    };

    // The sketch origin.
    let origin = to_screen(DVec2::ZERO);
    let red = origin_colour(dark);
    let axis = |direction: DVec2| {
        let tip = to_screen(direction * reach * 2.0);
        painter_arrow(ui, rect, origin, tip, red);
    };
    axis(DVec2::X);
    axis(DVec2::Y);
    let painter = ui.painter_at(rect);
    painter.circle_stroke(origin, 3.0, egui::Stroke::new(1.5, red));

    // The entities, coloured by how well they are defined; construction geometry
    // dash-dotted.
    for shape in &shapes {
        let lost = contents.lost.contains(&shape.id);
        let colour = if lit_now(&shape.id) {
            lit(dark)
        } else if shape.reference {
            reference_colour(lost, dark)
        } else {
            colour(entity_state(&contents, &shape.id), dark)
        };
        if let (true, Geom::Text { .. }) = (shape.construction, &shape.geom) {
            for run in shape.geom.runs() {
                let points: Vec<egui::Pos2> = run.into_iter().map(to_screen).collect();
                dash_dot(&painter, &points, egui::Stroke::new(1.5, colour));
            }
        } else if shape.reference {
            // A model edge in the sketch: thin and plain, dashed when it is lost.
            let points: Vec<egui::Pos2> =
                shape.geom.polyline().into_iter().map(to_screen).collect();
            let stroke = egui::Stroke::new(1.5, colour);
            match shape.geom {
                Geom::Point(at) => {
                    painter.circle_stroke(to_screen(at), 3.5, stroke);
                }
                _ if lost => dash_dot(&painter, &points, stroke),
                _ => {
                    painter.add(egui::Shape::line(points, stroke));
                }
            }
        } else if shape.construction {
            let points: Vec<egui::Pos2> =
                shape.geom.polyline().into_iter().map(to_screen).collect();
            if let Geom::Point(at) = shape.geom {
                painter.circle_stroke(to_screen(at), 3.0, egui::Stroke::new(1.0, colour));
            } else {
                dash_dot(&painter, &points, egui::Stroke::new(1.5, colour));
            }
        } else if shape.follows.is_some() {
            // One curve, with no points to drag but its ends.
            let points: Vec<egui::Pos2> =
                shape.geom.polyline().into_iter().map(to_screen).collect();
            if let (Some(a), Some(b)) = (points.first(), points.last())
                && a != b
            {
                painter.circle_filled(*a, 2.5, colour);
                painter.circle_filled(*b, 2.5, colour);
            }
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.0, colour)));
        } else {
            stroke_geom(
                &painter,
                &to_screen,
                &shape.geom,
                egui::Stroke::new(2.0, colour),
            );
        }
    }
    // The centre of every circle and arc, always, as SolidWorks draws it.
    for shape in &shapes {
        if let Geom::Circle { center, .. }
        | Geom::Arc { center, .. }
        | Geom::Ellipse { center, .. } = shape.geom
        {
            let at = to_screen(center);
            let colour = if lit_now(&format!("{}.center", shape.id)) {
                lit(dark)
            } else {
                colour(entity_state(&contents, &shape.id), dark)
            };
            let stroke = egui::Stroke::new(1.2, colour);
            painter.line_segment(
                [at - egui::vec2(3.5, 0.0), at + egui::vec2(3.5, 0.0)],
                stroke,
            );
            painter.line_segment(
                [at - egui::vec2(0.0, 3.5), at + egui::vec2(0.0, 3.5)],
                stroke,
            );
        }
    }
    // Points selected or under the pointer.
    for snap in snap_points(&shapes) {
        if let Snap::Point { at, reference } = snap
            && lit_now(&reference)
        {
            painter.circle_filled(to_screen(at), 4.5, lit(dark));
        }
    }

    // Relation marks beside the entities.
    marks::draw(
        &painter,
        &relation_marks,
        editor.relation.as_deref(),
        on_mark.as_deref(),
        dark,
    );

    // The dimensions.
    let background = view.background_colour();
    for dim in &placed {
        let colour = if lit_now(&dim.id) {
            lit(dark)
        } else if dim.driven {
            driven_colour(dark)
        } else {
            dimension_colour(contents.definition, dark)
        };
        dimension::draw(
            &painter,
            &to_screen,
            &dim.annotation,
            &dim.text,
            colour,
            background,
        );
        if editor.dragging.is_none() {
            // The name, which other dimensions use in their expressions.
            let id = ui.scope_id().with(("dimension hint", &dim.id));
            ui.interact(dim.rect, id, egui::Sense::hover())
                .on_hover_text(&dim.hint);
        }
    }
    let weak = if dark {
        egui::Color32::from_gray(170)
    } else {
        egui::Color32::from_gray(110)
    };
    // Smart Dimension: the dimension the next click would place, following the pointer.
    if let (Some(dimensioning), Some(at)) = (&editor.dimensioning, raw)
        && editor.typing.is_none()
        && measure::complete(&dimensioning.picks, &shapes)
        && let Some(proposed) =
            measure::propose(&dimensioning.picks, &shapes, at, dimensioning.lock)
        && let Some(measured) = Measure::of(&proposed, &shapes)
    {
        let annotation = measured.annotation(at, px);
        let text = measure::label(&measured, unit);
        dimension::draw(&painter, &to_screen, &annotation, &text, weak, background);
    }
    // The locked type, at the pointer.
    if let (Some(dimensioning), Some(pos)) = (&editor.dimensioning, pointer)
        && editor.typing.is_none()
        && let Some(lock) = dimensioning.lock
    {
        dimension::draw_lock(&painter, pos, lock.word(), lit(dark), background);
    }
    // The dimension whose value is being typed.
    let mut field_at = None;
    if let Some(typing) = &editor.typing
        && let Some(measured) = Measure::of(&typing.dimension, &shapes)
    {
        let at = measured.anchor() + typing.offset;
        let annotation = measured.annotation(at, px);
        dimension::draw(
            &painter,
            &to_screen,
            &annotation,
            &measure::label(&measured, unit),
            lit(dark),
            background,
        );
        field_at = Some(to_screen(annotation.text_at));
    }

    // What the tool would draw, and where the pointer snaps.
    if let (Some(drawing), Some(aim)) = (&editor.drawing, &aimed) {
        infer::draw_guides(&painter, &to_screen, &editor.wake, aim, lit(dark));
        for geom in drawing.preview(aim) {
            stroke_geom(&painter, &to_screen, &geom, egui::Stroke::new(1.5, weak));
        }
        let at = to_screen(aim.at);
        let mark = egui::Stroke::new(1.5, lit(dark));
        match &aim.snap {
            Some(Snap::Point { .. }) => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(at, egui::vec2(9.0, 9.0)),
                    0.0,
                    mark,
                    egui::StrokeKind::Middle,
                );
            }
            Some(Snap::Middle { .. }) => {
                let s = 5.5;
                painter.add(egui::Shape::closed_line(
                    vec![
                        at + egui::vec2(0.0, -s),
                        at + egui::vec2(s, s * 0.8),
                        at + egui::vec2(-s, s * 0.8),
                    ],
                    mark,
                ));
            }
            Some(Snap::Curve { .. }) => {
                painter.circle_stroke(at, 5.0, mark);
            }
            None => {}
        }
        infer::draw_signs(&painter, at, aim, mark);
    }

    // What an edit tool would draw, and where its points are.
    if let (Some(editing), Some(aim)) = (&editor.editing, &aimed) {
        for geom in editing.preview(aim.at) {
            stroke_geom(&painter, &to_screen, &geom, egui::Stroke::new(1.5, weak));
        }
    }
    // What the tool's command would do at the pointer: yellow is new, red goes. Cut pieces
    // first, so what stays is drawn over them.
    editor.ghosts.clear();
    if let Some(editing) = &editor.editing {
        let mut ghosts = super::preview::ghosts(
            model.session.as_ref(),
            &editor.part,
            &editor.sketch,
            editing,
            hovered.as_deref(),
            raw,
            &shapes,
        );
        ghosts.sort_by_key(|g| g.mark != super::preview::Mark::Cut);
        editor.ghosts = ghosts.clone();
        for ghost in ghosts {
            let width = if ghost.mark == super::preview::Mark::Cut {
                4.0
            } else {
                2.5
            };
            let colour = super::preview::colour(ghost.mark, dark, weak);
            stroke_geom(
                &painter,
                &to_screen,
                &ghost.geom,
                egui::Stroke::new(width, colour),
            );
        }
    }

    let (exit, cancel) = super::corner::show(ui, rect);
    if exit {
        model.exit_sketch(true);
        return;
    }
    if cancel {
        model.cancel_sketch();
        return;
    }
    if editor.discarding {
        model.discard_question(ui.ctx());
        return;
    }

    // The menu of a relation mark.
    match marks::menu(ui, editor) {
        Some(marks::Choice::Delete(id)) => {
            model.remove_item(&id);
            return;
        }
        Some(marks::Choice::Select(id)) => {
            marks::select_entities(editor, marks::tied(&contents, &id));
            return;
        }
        None => {}
    }

    // The value field of a dimension takes the keys and clicks until it closes.
    if let Some(pos) = field_at {
        // A click on another dimension puts its name into the value.
        if response.clicked()
            && let Some(at) = pointer
            && let Some(found) = placed.iter().find(|p| p.rect.contains(at))
            && let Some(told) = dimension::insert_name(editor, &contents, &found.id)
        {
            model.say(told, false);
        }
        dimension::value_field(ui, model, pos);
        return;
    }
    // So do the question and the menu of a dimension.
    if editor.asking.is_some() {
        dimension::asking(ui, model);
        return;
    }
    if editor.freezing.is_some() {
        dimension::freezing(ui, model);
        return;
    }
    if editor.menu.is_some() {
        dimension::menu(ui, model, px);
        return;
    }

    // Dragging, with no tool in use: one frame of the solver per frame, one command at the
    // end.
    let primary = egui::PointerButton::Primary;
    let free =
        editor.drawing.is_none() && editor.dimensioning.is_none() && editor.editing.is_none();
    if free && response.drag_started_by(primary) && editor.dragging.is_none() {
        let origin = ui.input(|i| i.pointer.press_origin());
        let from = origin.and_then(|pos| plane.hit(view.ray_at(rect, pos)));
        let on_press = origin.and_then(|pos| marks::hit(&relation_marks, pos));
        let held =
            pick(origin, from, &shapes, &placed, false, reach).filter(|_| on_press.is_none());
        if let (Some(held), Some(from)) = (held, from) {
            editor.dragging = drag::Dragging::start(
                &held,
                from,
                &contents.entities,
                &contents.constraints,
                &contents.dimensions,
                &contents.shapes,
            );
            if editor.dragging.is_some() {
                editor.selected = vec![held];
            }
        }
    }
    if let Some(dragging) = &mut editor.dragging {
        if response.dragged_by(primary)
            && let Some(at) = raw
        {
            dragging.to(at);
        }
        if !response.dragged() {
            let moved = dragging.moved();
            editor.dragging = None;
            if !moved.is_empty() {
                let _ =
                    model.sketch_command("sketch.move", serde_json::json!({ "entities": moved }));
            } else if contents.definition == Definition::Fully {
                model.say("The sketch is fully defined: nothing can move.", false);
            }
        }
        return;
    }

    // A click draws with the tool, picks for Smart Dimension, or selects.
    if response.double_clicked() {
        if let Some(drawing) = &mut editor.drawing {
            let params = drawing.finish();
            drawing.stop();
            if let Some(params) = params {
                model.add_to_sketch(params);
            }
        } else if let Some(id) = hovered.as_ref().filter(|h| h.starts_with("c_")) {
            dimension::edit(editor, &contents, id, px);
        }
        return;
    }
    if response.secondary_clicked() {
        // While placing a dimension: lock or unlock its type. Otherwise a dimension's menu.
        if editor.dimensioning.is_some() {
            if let Some(at) = raw
                && let Some(told) = dimension::lock(editor, at, &shapes)
            {
                model.say(told, false);
            }
        } else if let Some(id) = hovered.as_ref().filter(|h| h.starts_with("c_"))
            && let Some(pos) = pointer
            && contents.dimension_list().iter().any(|d| d["id"] == *id)
        {
            editor.menu = Some(Menu {
                id: id.clone(),
                pos,
            });
        } else if let Some(id) = &on_mark {
            // A relation's mark: its menu (Delete, Select entities).
            editor.mark_menu = Some((id.clone(), pointer.unwrap_or_default()));
        }
        return;
    }
    if !response.clicked() {
        return;
    }
    // A click on the model's edge or vertex, where no sketch entity is: follow it.
    if let Some(named) = reference::take_click(editor)
        && hovered.is_none()
        && on_mark.is_none()
        && reference::picking(editor)
        && let Some(at) = raw
    {
        let kind = view.sketch_kind(&named);
        let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
        model.click_on_model(&named, kind, at, &contents.shapes, ctrl);
        return;
    }
    // A click on a mark selects its relation, and lights what it ties.
    if editor.drawing.is_none()
        && editor.dimensioning.is_none()
        && editor.editing.is_none()
        && let Some(id) = on_mark
    {
        editor.relation = Some(id);
        editor.selected.clear();
        return;
    }
    if editor.dimensioning.is_some() {
        if let Some(at) = raw {
            dimension::click(editor, hovered, at, &shapes, unit);
        }
        return;
    }
    if let Some(editing) = &mut editor.editing {
        if let (Some(aim), Some(raw)) = (&aimed, raw) {
            let done = editing.click(hovered.as_deref(), aim.at, raw, &contents.shapes);
            if let Some((command, params)) = done {
                editing.finish();
                let _ = model.sketch_command(command, params);
            }
        }
        return;
    }
    let Some(mut aim) = aimed else {
        return;
    };
    match &mut editor.drawing {
        Some(drawing) => {
            if let Some(first) = drawing.closing(aim.at, reach) {
                aim.at = first;
            }
            let mut drawing = drawing.clone();
            let added = drawing.click(aim);
            let mut ok = true;
            if let Some(mut params) = added {
                snap_model::tie(&mut params, &model_targets);
                ok = model.add_to_sketch(params);
            }
            if let Some(editor) = &mut model.sketch.editor {
                if !ok {
                    drawing.stop();
                }
                editor.drawing = Some(drawing);
            }
        }
        None => {
            let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
            editor.relation = None;
            select_click(&mut editor.selected, hovered, ctrl, selection);
        }
    }
}

/// What a click does to the selection, the same for every kind of item (a point, an entity,
/// a dimension): as SolidWorks, a click selects it alone and Ctrl adds it or takes it out; as
/// Onshape, a click adds it or takes it out. A click on nothing clears, except SolidWorks'
/// Ctrl-click, which leaves the selection as it is.
fn select_click(
    selected: &mut Vec<String>,
    hovered: Option<String>,
    ctrl: bool,
    style: SketchSelection,
) {
    let Some(id) = hovered else {
        if !(ctrl && style == SketchSelection::SolidWorks) {
            selected.clear();
        }
        return;
    };
    let toggle = match style {
        SketchSelection::SolidWorks => ctrl,
        SketchSelection::Onshape => true,
    };
    if !toggle {
        *selected = vec![id];
    } else if let Some(i) = selected.iter().position(|s| *s == id) {
        selected.remove(i);
    } else {
        selected.push(id);
    }
}

/// A short arrow for an axis of the sketch origin.
fn painter_arrow(
    ui: &egui::Ui,
    rect: egui::Rect,
    from: egui::Pos2,
    to: egui::Pos2,
    colour: egui::Color32,
) {
    let painter = ui.painter_at(rect);
    let stroke = egui::Stroke::new(1.5, colour);
    painter.line_segment([from, to], stroke);
    let along = (to - from).normalized();
    let side = egui::vec2(-along.y, along.x);
    let back = to - along * 6.0;
    painter.line_segment([to, back + side * 3.5], stroke);
    painter.line_segment([to, back - side * 3.5], stroke);
}
