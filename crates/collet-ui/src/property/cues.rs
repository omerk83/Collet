//! What a feature's inputs mean, drawn in the view (WP5 of the tool-previews plan): the
//! plane a split, mirror or draft works about, the pull direction of a draft, and the dots of a
//! pattern's copies. The material the feature adds and removes
//! (instances, mirrored copy, the hole) is the preview's own yellow and red.

use eframe::egui;

use super::Editing;
use crate::Model;
use crate::sketch::draw::{draw_plane, lit};
use crate::sketch::geometry::Datum;
use crate::view3d::View3d;

fn text_of(editing: &Editing, key: &str) -> Option<String> {
    let at = editing.kind.params.iter().position(|p| p.key == key)?;
    editing.values[at].as_str().map(str::to_owned)
}

/// The datum planes the entries of input `key` name.
fn datums_of(editing: &Editing, key: &str) -> Vec<Datum> {
    let Some(at) = editing.kind.params.iter().position(|p| p.key == key) else {
        return Vec::new();
    };
    editing.values[at]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| Datum::of_key(entry["datum"].as_str()?))
        .collect()
}

fn arrow(painter: &egui::Painter, from: egui::Pos2, to: egui::Pos2, colour: egui::Color32) {
    painter.line_segment([from, to], egui::Stroke::new(2.0, colour));
    let back = (from - to).normalized() * 10.0;
    let side = egui::vec2(-back.y, back.x) * 0.45;
    painter.add(egui::Shape::convex_polygon(
        vec![to, to + back + side, to + back - side],
        colour,
        egui::Stroke::NONE,
    ));
}

pub(crate) use super::pattern_cues::takes_click as dot_takes_click;

/// Draws the cues of the open panel over the view.
pub(crate) fn over_view(
    ui: &egui::Ui,
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    dark: bool,
) {
    let Some(editing) = &model.editing else {
        return;
    };
    if !model.preview.on() {
        return;
    }
    let rect = response.rect;
    let painter = ui.painter_at(rect);
    let colour = lit(dark);
    if editing.kind.type_name == "builtin/pattern" {
        super::pattern_cues::over_view(&painter, model, view, response, colour);
        return;
    }
    match editing.kind.type_name.as_str() {
        "builtin/split" | "builtin/mirror" => {
            for datum in datums_of(editing, "plane") {
                draw_plane(&painter, view, rect, &datum.plane(), datum.name(), dark);
            }
        }
        "builtin/draft" => {
            let flip = text_of(editing, "flip").is_some_and(|f| f == "yes");
            for datum in datums_of(editing, "neutral") {
                draw_plane(&painter, view, rect, &datum.plane(), datum.name(), dark);
                // The pull direction: the plane's normal, from its middle.
                let plane = datum.plane();
                let long = view.bounds().map_or(20.0, |b| b.radius() * 0.4);
                let sign = if flip { -1.0 } else { 1.0 };
                arrow(
                    &painter,
                    view.on_screen(rect, plane.origin),
                    view.on_screen(rect, plane.origin + plane.normal * long * sign),
                    colour,
                );
            }
        }
        "builtin/move_face" if text_of(editing, "type").is_some_and(|t| t == "translate") => {
            let by = ["dx", "dy", "dz"].map(|key| {
                text_of(editing, key)
                    .and_then(|t| super::handles::plain_mm(&t, editing.unit))
                    .unwrap_or(0.0)
            });
            let by = glam::DVec3::from_array(by);
            if let Some((point, _)) = super::handles::first_face(editing)
                && by != glam::DVec3::ZERO
            {
                arrow(
                    &painter,
                    view.on_screen(rect, point),
                    view.on_screen(rect, point + by),
                    colour,
                );
            }
        }
        _ => {}
    }
}
