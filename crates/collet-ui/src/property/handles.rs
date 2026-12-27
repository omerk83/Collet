//! On-canvas handles for the feature panel (WP4 of the tool-previews plan): a direction
//! arrow with a drag tip for an extrude's depth, a radial handle for a fillet's radius and a
//! chamfer's distance, and a value callout beside each that edits the same field as the panel.
//!
//! A handle only writes the panel's field (as typing would); the preview, the one command and
//! the undo step are the panel's. A value that is an expression (`width / 2`) is shown but not
//! dragged: dragging would replace it with a number.

use std::time::Instant;

use collet_app_core::ParamKind;
use collet_core::expr::{EmptyScope, Expr};
use collet_core::units::{Dim, Unit};
use eframe::egui;
use glam::{DVec2, DVec3};
use serde_json::json;

use super::Editing;
use super::regions::{profile_of, refresh};
use crate::Model;
use crate::view3d::View3d;

/// How far from a handle's tip the pointer still grabs it, in points.
const REACH: f32 = 11.0;
/// The shortest an arrow or radius is drawn, in points, so that a tiny value can be seen.
const SHORTEST: f32 = 22.0;
/// The smallest value a drag gives.
const LEAST: f64 = 0.01;

/// What a handle is drawn as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Shape {
    /// An arrow from `origin` along the unit vector `dir`; its length is `value * scale`.
    Arrow {
        origin: DVec3,
        dir: DVec3,
        scale: f64,
    },
    /// A radius at `anchor`, drawn up and to the right on screen.
    Radial { anchor: DVec3 },
}

/// One handle of the open panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Handle {
    /// The input it sets.
    pub param: usize,
    /// The direction input that a click on the flip button toggles, if there is one.
    pub flip: Option<usize>,
    /// Its shape.
    pub shape: Shape,
    /// The value in millimetres or degrees, as the field holds it now.
    pub value: f64,
    /// True if the field holds a plain number, which a drag may replace.
    pub draggable: bool,
}

/// `text` as a length in millimetres, if it is a plain value (no parameters). A number
/// without a unit is in `unit`.
pub(crate) fn plain_mm(text: &str, unit: Unit) -> Option<f64> {
    let q = Expr::parse(text).ok()?.eval(&EmptyScope).ok()?;
    let q = collet_core::expr::plain_in(q, Dim::LENGTH, Some(unit), None).ok()?;
    q.in_unit(Unit::Mm)
}

/// A new feature's starting length, written for a document in `unit`: the same text in a
/// metric one, and about the same size, in one round figure, in inches or feet.
pub(crate) fn default_in(default: &str, unit: Unit) -> String {
    let mm = match plain_mm(default, Unit::Mm) {
        Some(mm) if matches!(unit, Unit::In | Unit::Ft) => mm,
        _ => return default.to_owned(),
    };
    let value = mm / unit.scale();
    let round = if value == 0.0 {
        0.0
    } else {
        let step = 10f64.powf(value.abs().log10().floor());
        (value / step).round() * step
    };
    // Enough places for one significant figure, without a tail of zeros.
    let text = format!("{round:.5}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {}", unit.symbol())
}

/// True if `text` is just a number with an optional unit, which a drag may replace.
fn is_plain(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty()
        && !t.chars().any(|c| matches!(c, '+' | '*' | '/' | '(' | '^'))
        && !t
            .trim_start_matches('-')
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
}

/// The id all handles' ids come from.
impl Editing {
    /// The middle of the material the feature removes, or adds if it removes none.
    pub(super) fn delta_centre(&self) -> Option<DVec3> {
        self.delta.as_ref()?.centre().map(DVec3::from_array)
    }
}

fn handle_ids() -> egui::Id {
    static BASE: std::sync::LazyLock<egui::Id> =
        std::sync::LazyLock::new(|| egui::Id::unique("collet handles"));
    *BASE
}

fn index_of(editing: &Editing, key: &str) -> Option<usize> {
    editing.kind.params.iter().position(|p| p.key == key)
}

fn text_of(editing: &Editing, key: &str) -> Option<String> {
    let at = index_of(editing, key)?;
    editing.values[at].as_str().map(str::to_owned)
}

/// The centre of the bounds of the sketch regions the feature sweeps, in sketch coordinates.
fn profile_centre(editing: &Editing) -> Option<DVec2> {
    let mut low = DVec2::splat(f64::MAX);
    let mut high = DVec2::splat(f64::MIN);
    for region in &editing.contours.regions {
        for point in region.loops.iter().flatten() {
            low = low.min(*point);
            high = high.max(*point);
        }
    }
    (low.x <= high.x).then(|| (low + high) / 2.0)
}

/// A point on the first picked face and the outward normal there, from the bodies in front
/// of the feature, so the arrow does not move as the preview does.
pub(super) fn first_face(editing: &Editing) -> Option<(DVec3, DVec3)> {
    let at = index_of(editing, "faces")?;
    let wanted = editing.values[at].as_array()?.first()?;
    editing.input.iter().find_map(|body| {
        let number = body
            .faces
            .iter()
            .position(|face| face.is_referred_to_by(wanted))?;
        let collet_app_core::measure::Shape::Face { point, .. } = body.faces[number].shape else {
            return None;
        };
        let point = DVec3::from_array(point);
        let mesh = &body.mesh;
        let mut nearest: Option<(f64, DVec3)> = None;
        for (triangle, face) in mesh.triangles.iter().zip(&mesh.triangle_face) {
            if face.0 as usize != number {
                continue;
            }
            let [a, b, c] =
                triangle.map(|i| mesh.positions.get(i as usize).copied().unwrap_or_default());
            let [a, b, c] = [a, b, c].map(DVec3::from_array);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let away = ((a + b + c) / 3.0 - point).length_squared();
            if normal != DVec3::ZERO && nearest.is_none_or(|(best, _)| away < best) {
                nearest = Some((away, normal));
            }
        }
        nearest.map(|(_, normal)| (point, normal))
    })
}

/// The handles the panel of `editing` has now.
pub(crate) fn plan(
    editing: &mut Editing,
    display: Option<&collet_app_core::Display>,
    revision: u64,
) -> Vec<Handle> {
    let mut found = Vec::new();
    match editing.kind.type_name.as_str() {
        "builtin/extrude" => {
            refresh(editing, display, revision);
            let (Some(depth), Some(plane), Some(centre)) = (
                index_of(editing, "depth"),
                editing.contours.plane,
                profile_centre(editing),
            ) else {
                return found;
            };
            if profile_of(editing).is_none() {
                return found;
            }
            // Only a blind or mid-plane end has a depth to drag.
            let end = text_of(editing, "end").unwrap_or_default();
            let mid = end == "mid_plane";
            if !end.is_empty() && end != "blind" && !mid {
                return found;
            }
            let text = editing.values[depth].as_str().unwrap_or_default();
            let Some(value) = plain_mm(text, editing.unit) else {
                return found;
            };
            let direction = text_of(editing, "direction").unwrap_or_default();
            let sign = if direction == "reverse" { -1.0 } else { 1.0 };
            found.push(Handle {
                param: depth,
                flip: index_of(editing, "direction"),
                shape: Shape::Arrow {
                    origin: plane.at(centre),
                    dir: plane.normal * sign,
                    scale: if direction == "symmetric" || mid {
                        0.5
                    } else {
                        1.0
                    },
                },
                value,
                draggable: is_plain(text),
            });
        }
        kind @ ("builtin/fillet" | "builtin/chamfer") => {
            let key = if kind == "builtin/fillet" {
                "radius"
            } else {
                // Only the equal style has one distance that a handle sets.
                if text_of(editing, "style").is_some_and(|s| s != "equal") {
                    return found;
                }
                "distance"
            };
            let (Some(param), Some(anchor)) = (index_of(editing, key), editing.delta_centre())
            else {
                return found;
            };
            let text = editing.values[param].as_str().unwrap_or_default();
            let Some(value) = plain_mm(text, editing.unit) else {
                return found;
            };
            found.push(Handle {
                param,
                flip: None,
                shape: Shape::Radial { anchor },
                value,
                draggable: is_plain(text),
            });
        }
        "builtin/move_face" => {
            if text_of(editing, "type").is_some_and(|t| t != "offset") {
                return found;
            }
            let (Some(param), Some((point, normal))) =
                (index_of(editing, "distance"), first_face(editing))
            else {
                return found;
            };
            let text = editing.values[param].as_str().unwrap_or_default();
            let Some(value) = plain_mm(text, editing.unit) else {
                return found;
            };
            let flipped = text_of(editing, "flip").is_some_and(|f| f == "yes");
            found.push(Handle {
                param,
                flip: index_of(editing, "flip"),
                shape: Shape::Arrow {
                    origin: point,
                    dir: if flipped { -normal } else { normal },
                    scale: 1.0,
                },
                value,
                draggable: is_plain(text),
            });
        }
        _ => {}
    }
    // A handle sets a length input; anything else is not one.
    found.retain(|h| matches!(editing.kind.params[h.param].kind, ParamKind::Length { .. }));
    found
}

/// Points per millimetre along the unit model vector `dir` at `at`, on screen, and the
/// direction on screen.
fn per_mm(view: &View3d, rect: egui::Rect, at: DVec3, dir: DVec3) -> egui::Vec2 {
    view.on_screen(rect, at + dir) - view.on_screen(rect, at)
}

/// Draws the handles over the view and takes what the pointer does with them.
pub(crate) fn over_view(
    ui: &egui::Ui,
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    dark: bool,
) {
    let (display, revision) = (&model.display, model.revision);
    let on = model.preview.on();
    let unit = model.length_unit();
    let Some(editing) = &mut model.editing else {
        return;
    };
    if !on {
        return;
    }
    let handles = plan(editing, display.as_ref(), revision);
    editing.handle_tips.clear();
    editing.handle_bases.clear();
    let rect = response.rect;
    let painter = ui.painter_at(rect);
    let blue = if dark {
        egui::Color32::from_rgb(110, 175, 255)
    } else {
        egui::Color32::from_rgb(20, 90, 220)
    };
    for handle in handles {
        let (base, tip, pull) = match handle.shape {
            Shape::Arrow { origin, dir, scale } => {
                let along = per_mm(view, rect, origin, dir * scale);
                let mut length = along * handle.value as f32;
                if length.length() < SHORTEST {
                    let unit = if along.length() > 1e-3 {
                        along.normalized()
                    } else {
                        egui::vec2(0.0, -1.0)
                    };
                    length = unit * SHORTEST;
                }
                let base = view.on_screen(rect, origin);
                (base, base + length, along)
            }
            Shape::Radial { anchor } => {
                let right = view.camera().right();
                let ppm = per_mm(view, rect, anchor, right).length().max(1e-3);
                let unit = egui::vec2(1.0, -1.0).normalized();
                let length = (handle.value as f32 * ppm).max(SHORTEST);
                let base = view.on_screen(rect, anchor);
                (base, base + unit * length, unit * ppm)
            }
        };
        if !rect.shrink(2.0).contains(base) && !rect.shrink(2.0).contains(tip) {
            continue;
        }
        editing.handle_tips.push(tip);
        editing.handle_bases.push(base);
        let id = handle_ids().with((editing.kind.type_name.as_str(), handle.param));
        let grab = ui.interact(
            egui::Rect::from_center_size(tip, egui::Vec2::splat(REACH * 2.0)),
            id,
            if handle.draggable {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::hover()
            },
        );
        let lit = grab.hovered() || grab.dragged();
        if lit && handle.draggable {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let stroke = egui::Stroke::new(if lit { 3.5 } else { 2.5 }, blue);
        painter.line_segment([base, tip], stroke);
        if let Shape::Arrow { .. } = handle.shape {
            let back = (base - tip).normalized() * 11.0;
            let side = egui::vec2(-back.y, back.x) * 0.45;
            painter.add(egui::Shape::convex_polygon(
                vec![tip, tip + back + side, tip + back - side],
                blue,
                egui::Stroke::NONE,
            ));
        } else {
            painter.circle_filled(base, 3.5, blue);
        }
        painter.circle(
            tip,
            if lit { 7.5 } else { 6.0 },
            if handle.draggable {
                blue
            } else {
                egui::Color32::GRAY
            },
            egui::Stroke::new(1.5, egui::Color32::WHITE),
        );
        // Dragging: the value follows the pointer's travel along the handle's direction.
        let start = id.with("start");
        if grab.drag_started() {
            let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(tip);
            ui.data_mut(|d| d.insert_temp(start, (handle.value, at)));
        }
        if grab.dragged()
            && let (Some((from, origin)), Some(now)) = (
                ui.data(|d| d.get_temp::<(f64, egui::Pos2)>(start)),
                ui.input(|i| i.pointer.latest_pos()),
            )
        {
            let along = pull.length_sq().max(1e-6);
            let travel = (now - origin).dot(pull) / along;
            let value = (from + f64::from(travel)).max(LEAST);
            let text = format!(
                "{} {}",
                crate::sketch::measure::length(value, unit),
                unit.symbol()
            );
            if editing.values[handle.param].as_str() != Some(text.as_str()) {
                editing.values[handle.param] = json!(text);
                editing.typed_at = Some(Instant::now());
            }
        }
        // Flip: the little button beside the base of an arrow.
        if let (Shape::Arrow { .. }, Some(direction)) = (handle.shape, handle.flip) {
            let side = (tip - base).normalized();
            let button = base + egui::vec2(-side.y, side.x) * 18.0;
            let flip = ui.interact(
                egui::Rect::from_center_size(button, egui::Vec2::splat(18.0)),
                id.with("flip"),
                egui::Sense::click(),
            );
            let fill = if flip.hovered() {
                blue
            } else {
                blue.gamma_multiply(0.6)
            };
            painter.circle(
                button,
                8.0,
                fill,
                egui::Stroke::new(1.5, egui::Color32::WHITE),
            );
            // Two small arrows pointing opposite ways (no font has a glyph to rely on).
            let white = egui::Stroke::new(1.5, egui::Color32::WHITE);
            for (from, to) in [(-4.0, 4.0), (4.0, -4.0)] {
                let y = if from < 0.0 { -2.5 } else { 2.5 };
                let (a, b) = (button + egui::vec2(from, y), button + egui::vec2(to, y));
                painter.line_segment([a, b], white);
                let back = (a - b).normalized() * 2.5;
                let side = egui::vec2(-back.y, back.x);
                painter.line_segment([b, b + back + side], white);
                painter.line_segment([b, b + back - side], white);
            }
            flip.clone().on_hover_text("Reverse direction");
            if flip.clicked() {
                // A direction is forward or reverse; a flip switch is no or yes.
                let (on, off) = if editing.kind.params[direction].key == "flip" {
                    ("yes", "no")
                } else {
                    ("reverse", "forward")
                };
                let now = editing.values[direction].as_str().unwrap_or(off);
                editing.values[direction] = json!(if now == on { off } else { on });
            }
        }
        // The value callout: the same field as the panel's, edited in place.
        let text = editing.values[handle.param]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut edited = text.clone();
        egui::Area::new(id.with("callout"))
            .order(egui::Order::Foreground)
            .fixed_pos(tip + egui::vec2(12.0, -12.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(3.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut edited)
                                .id_salt(("callout", handle.param))
                                .desired_width(64.0),
                        )
                        .on_hover_text("Drag the handle, or type a value or expression here.");
                    });
            });
        if edited != text {
            editing.values[handle.param] = json!(edited);
            editing.typed_at = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod default_tests {
    use super::*;

    #[test]
    fn a_starting_length_reads_in_inches_in_an_inch_document() {
        assert_eq!(default_in("10 mm", Unit::Mm), "10 mm");
        assert_eq!(default_in("10 mm", Unit::In), "0.4 in");
        assert_eq!(default_in("2 mm", Unit::In), "0.08 in");
        assert_eq!(default_in("0 mm", Unit::In), "0 in");
    }
}
