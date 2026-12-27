//! The planes and the origin of a part in the 3D view (R8-7).
//!
//! A new part shows its three planes and its origin; once the part has a body each of them
//! follows its own state, hidden unless shown (`plane.set_hidden`, saved in the part file,
//! ADR-0023). They are found under the pointer behind the bodies, a left click selects one, a
//! right click opens its menu. As in SolidWorks, a plane drawn in the view is its outline, its
//! name at a corner and a faint fill.

use eframe::egui;
use glam::DVec3;
use serde_json::{Value, json};

use collet_viewport::Filter;

use super::View3d;
use crate::Model;
use crate::actions::Action;
use crate::panels::{list, parts, text};
use crate::sketch::geometry::{Datum, Plane};
use crate::sketch::{draw_lit, plane_corners, plane_inside, plane_size};

/// How close to the origin, in points, the pointer has to be to pick it.
const ORIGIN_REACH: f32 = 9.0;

/// Something this module draws and picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// One of the three datum planes.
    Plane(Datum),
    /// A built reference plane feature (`builtin/plane`), by its feature id.
    RefPlane(String),
    /// The origin.
    Origin,
}

impl Target {
    /// The name `plane.set_hidden` uses, if this is one of the built-in datums.
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Target::Plane(datum) => Some(datum.key()),
            Target::Origin => Some("origin"),
            Target::RefPlane(_) => None,
        }
    }
}

/// How a published-plane feature is drawn (ADR-0030).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefKind {
    Plane,
    Axis,
    Point,
    Csys,
}

impl RefKind {
    fn of(feature_type: &str) -> Option<Self> {
        match feature_type {
            "builtin/plane" => Some(Self::Plane),
            "builtin/axis" => Some(Self::Axis),
            "builtin/point" => Some(Self::Point),
            "builtin/csys" => Some(Self::Csys),
            _ => None,
        }
    }

    fn sketchable(self) -> bool {
        matches!(self, Self::Plane | Self::Csys)
    }
}

/// A built reference-geometry feature in the part (`builtin/plane`, axis, point, csys).
#[derive(Debug, Clone)]
struct RefPlaneEntry {
    id: String,
    name: String,
    kind: RefKind,
    plane: Plane,
}

fn vec3(value: &Value) -> Option<DVec3> {
    let a = value.as_array()?;
    Some(DVec3::new(
        a.first()?.as_f64()?,
        a.get(1)?.as_f64()?,
        a.get(2)?.as_f64()?,
    ))
}

fn ref_planes_of(part: &Value) -> Vec<RefPlaneEntry> {
    list(&part["features"])
        .iter()
        .filter(|f| f["status"].as_str() == Some("built"))
        .filter_map(|f| {
            let kind = RefKind::of(f["type"].as_str()?)?;
            let p = &f["sketch"]["plane"];
            let plane = Plane {
                origin: vec3(&p["origin"])?,
                x: vec3(&p["x"])?,
                normal: vec3(&p["normal"])?,
            };
            Some(RefPlaneEntry {
                id: text(&f["id"]).to_owned(),
                name: text(&f["name"]).to_owned(),
                kind,
                plane,
            })
        })
        .collect()
}

/// A plane a new sketch can go on.
pub struct Choice {
    /// Its name in the feature tree.
    pub name: String,
    /// What a sketch definition's `plane` says for it.
    pub definition: Value,
    /// Where it is.
    pub at: Plane,
}

/// The planes to choose from for a new sketch in `part`: the three datum planes, then the
/// built reference planes and coordinate systems.
pub fn sketch_planes(model: &Model, part: &str) -> Vec<Choice> {
    let datums = Datum::ALL.into_iter().map(|datum| Choice {
        name: datum.name().to_owned(),
        definition: json!({"datum": datum.key()}),
        at: datum.plane(),
    });
    let built = parts(model)
        .iter()
        .find(|p| text(&p["id"]) == part)
        .map(ref_planes_of)
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry.kind.sketchable())
        .map(|entry| Choice {
            definition: json!({"plane": entry.id}),
            name: entry.name,
            at: entry.plane,
        });
    datums.chain(built).collect()
}

/// Does `part` (as the build report has it) draw the datum `key`: always while it has no
/// body, afterwards only if it was shown.
pub fn is_shown(part: &Value, key: &str) -> bool {
    list(&part["bodies"]).is_empty()
        || list(&part["shown_datums"])
            .iter()
            .any(|shown| shown.as_str() == Some(key))
}

/// The `plane.set_hidden` action that makes the datums `keys` of `part` hidden or shown.
pub fn set_hidden(part: &str, keys: &[&str], hidden: bool) -> Action {
    Action::run(
        "plane.set_hidden",
        json!({"part": part, "planes": keys, "hidden": hidden}),
    )
}

/// What the view draws of the part it shows.
pub struct Datums {
    part: String,
    /// True if the part has no body: its datums are always shown.
    bare: bool,
    /// True while a panel's plane box is picking: a click goes to the box.
    for_panel: bool,
    shown: Vec<Target>,
    ref_planes: Vec<RefPlaneEntry>,
}

impl Datums {
    /// The datums and built reference planes of the first part, or nothing while a sketch or a
    /// panel has the view. A panel whose plane box is picking shows all of the planes.
    pub fn of(model: &Model) -> Option<Datums> {
        let picking = model.editing.as_ref().and_then(|e| e.plane_input());
        let panel = model.editing.is_some() && picking.is_none();
        if model.sketch.active() || panel || model.session.is_none() {
            return None;
        }
        let for_panel = picking.is_some();
        let part = match &model.editing {
            Some(editing) => parts(model)
                .iter()
                .find(|p| text(&p["id"]) == editing.part)?,
            None => parts(model).first()?,
        };
        let mut shown: Vec<Target> = Datum::ALL
            .into_iter()
            .map(Target::Plane)
            .chain([Target::Origin])
            .filter(|target| match (for_panel, target) {
                (true, target) => *target != Target::Origin,
                _ => target.key().is_some_and(|key| is_shown(part, key)),
            })
            .collect();
        let ref_planes = ref_planes_of(part);
        let planes_shown = Datum::ALL.into_iter().any(|d| is_shown(part, d.key()));
        if planes_shown || for_panel {
            shown.extend(ref_planes.iter().map(|rp| Target::RefPlane(rp.id.clone())));
        }
        Some(Datums {
            part: text(&part["id"]).to_owned(),
            bare: list(&part["bodies"]).is_empty(),
            for_panel,
            shown,
            ref_planes,
        })
    }

    fn plane_of(&self, target: &Target) -> Option<Plane> {
        match target {
            Target::Plane(datum) => Some(datum.plane()),
            Target::RefPlane(id) => self
                .ref_planes
                .iter()
                .find(|r| r.id == *id)
                .map(|r| r.plane),
            Target::Origin => None,
        }
    }

    fn kind_of(&self, target: &Target) -> Option<RefKind> {
        match target {
            Target::Plane(_) => Some(RefKind::Plane),
            Target::RefPlane(id) => self.ref_planes.iter().find(|r| r.id == *id).map(|r| r.kind),
            Target::Origin => None,
        }
    }

    /// True if the selection filter allows a click on `target`.
    pub fn allows(&self, target: &Target, filter: Filter) -> bool {
        match target {
            Target::Origin => filter.vertices,
            Target::Plane(_) => filter.planes,
            Target::RefPlane(_) => match self.kind_of(target) {
                Some(RefKind::Plane) => filter.planes,
                Some(RefKind::Axis) => filter.axes,
                Some(RefKind::Point) => filter.vertices,
                Some(RefKind::Csys) => filter.axes,
                None => false,
            },
        }
    }

    /// What is under `pos`: the origin first, then a point or csys origin, then an axis, then
    /// the nearest plane. Kinds the selection filter leaves out are skipped.
    pub fn under(
        &self,
        view: &View3d,
        rect: egui::Rect,
        pos: egui::Pos2,
        filter: Filter,
    ) -> Option<Target> {
        if self.shown.contains(&Target::Origin)
            && filter.vertices
            && view.on_screen(rect, DVec3::ZERO).distance(pos) <= ORIGIN_REACH
        {
            return Some(Target::Origin);
        }
        let half = plane_size(view);
        let mut nearest_point: Option<(f32, Target)> = None;
        let mut nearest_axis: Option<(f32, Target)> = None;
        for target in &self.shown {
            if !self.allows(target, filter) {
                continue;
            }
            let Some(plane) = self.plane_of(target) else {
                continue;
            };
            match self.kind_of(target) {
                Some(RefKind::Point | RefKind::Csys) => {
                    let d = view.on_screen(rect, plane.origin).distance(pos);
                    if d <= ORIGIN_REACH {
                        nearest_point = Some(match nearest_point {
                            Some((best, t)) if best <= d => (best, t),
                            _ => (d, target.clone()),
                        });
                    }
                }
                Some(RefKind::Axis) => {
                    let a = view.on_screen(rect, plane.origin - plane.x * half);
                    let b = view.on_screen(rect, plane.origin + plane.x * half);
                    let d = dist_to_seg(pos, a, b);
                    if d <= ORIGIN_REACH {
                        nearest_axis = Some(match nearest_axis {
                            Some((best, t)) if best <= d => (best, t),
                            _ => (d, target.clone()),
                        });
                    }
                }
                _ => {}
            }
        }
        if let Some((_, t)) = nearest_point {
            return Some(t);
        }
        if let Some((_, t)) = nearest_axis {
            return Some(t);
        }
        if !filter.planes {
            return None;
        }
        let ray = view.ray_at(rect, pos);
        self.shown
            .iter()
            .filter(|target| {
                matches!(self.kind_of(target), Some(RefKind::Plane) | None)
                    && !matches!(target, Target::Origin)
            })
            .filter_map(|target| Some((target, self.plane_of(target)?)))
            .filter(|(_, plane)| {
                let corners = plane_corners(plane, half).map(|p| view.on_screen(rect, p));
                plane_inside(&corners, pos)
            })
            .filter_map(|(target, plane)| Some((plane.depth(ray)?, target.clone())))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, target)| target)
    }

    /// Draws what is shown, and what is hovered or selected even if it is hidden; then does
    /// what a click and a right click on `over` ask for.
    pub fn show(
        &self,
        ui: &egui::Ui,
        model: &mut Model,
        view: &mut View3d,
        response: &egui::Response,
        over: Option<Target>,
        dark: bool,
    ) {
        let rect = response.rect;
        let painter = ui.painter_at(rect);
        let selected = |target: &Target| match target {
            Target::Plane(datum) => {
                model.sketch.selected_plane.as_ref() == Some(&(self.part.clone(), *datum))
            }
            Target::RefPlane(id) => model.selected.as_deref() == Some(id.as_str()),
            Target::Origin => model.sketch.selected_origin.as_ref() == Some(&self.part),
        };
        let tree = model
            .sketch
            .hover_plane
            .as_ref()
            .filter(|(part, _)| *part == self.part)
            .map(|(_, datum)| Target::Plane(*datum));
        let picked: &[Value] = model.editing.as_ref().map_or(&[], |e| e.plane_entries());
        let entry_of = |target: &Target| match target {
            Target::Plane(datum) => Some(json!({"datum": datum.key()})),
            Target::RefPlane(id) => Some(json!({"plane": id})),
            Target::Origin => None,
        };
        let all = Datum::ALL
            .into_iter()
            .map(Target::Plane)
            .chain(
                self.ref_planes
                    .iter()
                    .map(|r| Target::RefPlane(r.id.clone())),
            )
            .chain([Target::Origin]);
        for target in all {
            let lit = (self.for_panel && entry_of(&target).is_some_and(|e| picked.contains(&e)))
                || (!self.for_panel && selected(&target))
                || over.as_ref() == Some(&target)
                || tree.as_ref() == Some(&target);
            if !lit && !self.shown.contains(&target) {
                continue;
            }
            match &target {
                Target::Plane(datum) => draw_plane(
                    &painter,
                    view,
                    rect,
                    &datum.plane(),
                    datum.name(),
                    dark,
                    lit,
                ),
                Target::RefPlane(id) => {
                    if let Some(entry) = self.ref_planes.iter().find(|r| r.id == *id) {
                        match entry.kind {
                            RefKind::Plane => {
                                draw_plane(
                                    &painter,
                                    view,
                                    rect,
                                    &entry.plane,
                                    &entry.name,
                                    dark,
                                    lit,
                                );
                            }
                            RefKind::Axis => draw_axis(
                                &painter,
                                view,
                                rect,
                                &entry.plane,
                                &entry.name,
                                dark,
                                lit,
                            ),
                            RefKind::Point => {
                                draw_point(
                                    &painter,
                                    view,
                                    rect,
                                    entry.plane.origin,
                                    &entry.name,
                                    dark,
                                    lit,
                                );
                            }
                            RefKind::Csys => draw_csys(
                                &painter,
                                view,
                                rect,
                                &entry.plane,
                                &entry.name,
                                dark,
                                lit,
                            ),
                        }
                    }
                }
                Target::Origin => draw_origin(&painter, view, rect, dark, lit),
            }
        }

        let clicked = response.clicked();
        let secondary = response.secondary_clicked();
        if self.for_panel {
            if let (true, Some(entry)) = (clicked, over.as_ref().and_then(entry_of)) {
                model.pick_panel_plane(entry);
            }
            return;
        }
        if (clicked || secondary)
            && let Some(target) = over.clone()
        {
            if clicked
                && let Target::RefPlane(id) = &target
                && model.pick_direction_axis(id)
            {
                return;
            }
            model.selection.items.clear();
            match target {
                Target::RefPlane(id) => {
                    model.sketch.select_datum(&self.part, None);
                    model.selected = Some(id);
                }
                other => {
                    model.selected = None;
                    model.sketch.select_datum(&self.part, Some(other));
                }
            }
        } else if clicked && !ui.input(|input| input.modifiers.command || input.modifiers.ctrl) {
            // A click elsewhere in the view leaves the datum, as it leaves a body.
            model.sketch.select_datum(&self.part, None);
        }
        if secondary {
            model.sketch.datum_menu = over;
        }
        if let Some(target) = model.sketch.datum_menu.clone() {
            self.menu(response, model, view, &target);
        }
    }

    /// The menu of a right click: Sketch, Hide or Show, Normal To (SolidWorks' order).
    fn menu(&self, response: &egui::Response, model: &mut Model, view: &mut View3d, on: &Target) {
        let shown = self.shown.contains(on);
        let is_plane = match on {
            Target::Plane(_) => true,
            Target::RefPlane(_) => self.kind_of(on).is_some_and(RefKind::sketchable),
            Target::Origin => false,
        };
        let mut hide = None;
        let mut sketch = false;
        let mut normal = false;
        response.context_menu(|ui| {
            if is_plane {
                let icon = crate::icons::of("sketch", ui)
                    .fit_to_exact_size(egui::Vec2::splat(crate::icons::SMALL));
                if ui
                    .add(egui::Button::image_and_text(icon, "Sketch"))
                    .clicked()
                {
                    sketch = true;
                    ui.close();
                }
            }
            if on.key().is_some() {
                let label = if shown { "Hide" } else { "Show" };
                let button = ui
                    .add_enabled(!self.bare, egui::Button::new(label))
                    .on_disabled_hover_text("A part with no body always shows its planes.");
                if button.clicked() {
                    hide = Some(shown);
                    ui.close();
                }
            }
            if is_plane && ui.button("Normal To").clicked() {
                normal = true;
                ui.close();
            }
        });
        if sketch {
            match on {
                Target::Plane(datum) => model.sketch_on(&self.part, json!({"datum": datum.key()})),
                Target::RefPlane(id) => model.sketch_on(&self.part, json!({"plane": id})),
                Target::Origin => {}
            }
        }
        if normal && let Some(plane) = self.plane_of(on) {
            let camera = view.camera_mut();
            camera.orientation = plane.facing();
            let target = camera.target;
            camera.target = target - plane.normal * (target - plane.origin).dot(plane.normal);
        }
        if let (Some(hidden), Some(key)) = (hide, on.key()) {
            model.pending.push(set_hidden(&self.part, &[key], hidden));
        }
    }
}

/// The colour of a datum that is only shown, not lit: quiet, so that it does not shout over
/// the model.
fn quiet(dark: bool) -> egui::Color32 {
    if dark {
        egui::Color32::from_rgb(140, 170, 215)
    } else {
        egui::Color32::from_rgb(70, 100, 150)
    }
}

fn draw_plane(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    plane: &Plane,
    name: &str,
    dark: bool,
    lit: bool,
) {
    let corners = plane_corners(plane, plane_size(view)).map(|p| view.on_screen(rect, p));
    let edge = if lit { draw_lit(dark) } else { quiet(dark) };
    let alpha = if lit { 70 } else { 26 };
    let fill = egui::Color32::from_rgba_unmultiplied(edge.r(), edge.g(), edge.b(), alpha);
    painter.add(egui::Shape::convex_polygon(
        corners.to_vec(),
        fill,
        egui::Stroke::new(if lit { 2.0 } else { 1.0 }, edge),
    ));
    painter.text(
        corners[3] + egui::vec2(4.0, 4.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(11.0),
        edge,
    );
}

fn dist_to_seg(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 < 1e-8 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

fn draw_axis(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    plane: &Plane,
    name: &str,
    dark: bool,
    lit: bool,
) {
    let half = plane_size(view);
    let a = view.on_screen(rect, plane.origin - plane.x * half);
    let b = view.on_screen(rect, plane.origin + plane.x * half);
    let edge = if lit { draw_lit(dark) } else { quiet(dark) };
    painter.line_segment([a, b], egui::Stroke::new(if lit { 2.5 } else { 1.5 }, edge));
    painter.text(
        b + egui::vec2(4.0, 4.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(11.0),
        edge,
    );
}

fn draw_point(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    origin: DVec3,
    name: &str,
    dark: bool,
    lit: bool,
) {
    let at = view.on_screen(rect, origin);
    let colour = if lit { draw_lit(dark) } else { quiet(dark) };
    painter.circle_filled(at, if lit { 5.5 } else { 3.5 }, colour);
    painter.text(
        at + egui::vec2(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(11.0),
        colour,
    );
}

fn draw_csys(
    painter: &egui::Painter,
    view: &View3d,
    rect: egui::Rect,
    plane: &Plane,
    name: &str,
    dark: bool,
    lit: bool,
) {
    let at = view.on_screen(rect, plane.origin);
    let length = plane_size(view) * 0.25;
    let y = plane.normal.cross(plane.x);
    let axes = [
        (plane.x, egui::Color32::from_rgb(220, 60, 60)),
        (y, egui::Color32::from_rgb(60, 180, 80)),
        (plane.normal, egui::Color32::from_rgb(70, 120, 230)),
    ];
    for (axis, colour) in axes {
        let end = view.on_screen(rect, plane.origin + axis * length);
        painter.line_segment([at, end], egui::Stroke::new(1.5, colour));
    }
    let colour = if lit { draw_lit(dark) } else { quiet(dark) };
    painter.circle_filled(at, if lit { 5.5 } else { 3.5 }, colour);
    painter.text(
        at + egui::vec2(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(11.0),
        colour,
    );
}

/// The origin: a point with a short stub along each axis (X red, Y green, Z blue).
fn draw_origin(painter: &egui::Painter, view: &View3d, rect: egui::Rect, dark: bool, lit: bool) {
    let at = view.on_screen(rect, DVec3::ZERO);
    let length = plane_size(view) * 0.25;
    let axes = [
        (DVec3::X, egui::Color32::from_rgb(220, 60, 60)),
        (DVec3::Y, egui::Color32::from_rgb(60, 180, 80)),
        (DVec3::Z, egui::Color32::from_rgb(70, 120, 230)),
    ];
    for (axis, colour) in axes {
        let end = view.on_screen(rect, axis * length);
        painter.line_segment([at, end], egui::Stroke::new(1.5, colour));
    }
    let colour = if lit { draw_lit(dark) } else { quiet(dark) };
    painter.circle_filled(at, if lit { 5.5 } else { 3.5 }, colour);
}
