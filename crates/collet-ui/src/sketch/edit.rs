//! The edit tools of the Sketch tab: trim, extend, offset, mirror, sketch fillet, slot and
//! polygon. The commands (`sketch.trim` and the rest) have existed since round 3; this is
//! the buttons, the picking and the values they ask for.
//!
//! As in SolidWorks, a tool is chosen first and then acts on what is picked: Trim and Extend
//! on one click; Sketch Fillet on two lines, with the radius set in the left pane before;
//! Straight Slot and Polygon on two points, with the width or the number of sides set before;
//! Offset and Mirror on the entities picked (or selected before the button was pressed), then
//! OK, or the mirror line. Each tool stays in use until Escape or another tool.

use eframe::egui;
use glam::DVec2;
use serde_json::{Value, json};

use super::entities_of;
use super::geometry::{Geom, Shape};
use crate::Model;

/// An edit tool of the Sketch tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// Cuts away the piece under the click.
    Trim,
    /// Lengthens the end nearer the click to the next entity.
    Extend,
    /// Copies a chain at a distance.
    Offset,
    /// Copies entities mirrored in a line.
    Mirror,
    /// Rounds the corner of two lines.
    Fillet,
    /// A straight slot from the centres of its ends.
    Slot,
    /// A straight slot from its middle and one end.
    CenterSlot,
    /// A curved slot about a centre.
    ArcSlot,
    /// A regular polygon from its centre and a corner.
    Polygon,
    /// Makes sketch geometry from the model's edges, tied to them.
    Convert,
    /// Makes sketch geometry where model faces cross the sketch plane, tied to them.
    Intersect,
}

impl Edit {
    /// The tools, in the order of the ribbon.
    pub const ALL: [Edit; 11] = [
        Edit::Trim,
        Edit::Extend,
        Edit::Offset,
        Edit::Mirror,
        Edit::Fillet,
        Edit::Slot,
        Edit::CenterSlot,
        Edit::ArcSlot,
        Edit::Polygon,
        Edit::Convert,
        Edit::Intersect,
    ];

    /// The words on the button (SolidWorks' names).
    pub fn label(self) -> &'static str {
        match self {
            Edit::Trim => "Trim Entities",
            Edit::Extend => "Extend Entities",
            Edit::Offset => "Offset Entities",
            Edit::Mirror => "Mirror Entities",
            Edit::Fillet => "Sketch Fillet",
            Edit::Slot => "Straight Slot",
            Edit::CenterSlot => "Centerpoint Straight Slot",
            Edit::ArcSlot => "Centerpoint Arc Slot",
            Edit::Polygon => "Polygon",
            Edit::Convert => "Convert Entities",
            Edit::Intersect => "Intersection Curve",
        }
    }

    /// The key of its picture.
    pub fn icon(self) -> &'static str {
        match self {
            Edit::Trim => "trim",
            Edit::Extend => "extend",
            Edit::Offset => "offset",
            Edit::Mirror => "mirror",
            Edit::Fillet => "sketch-fillet",
            Edit::Slot | Edit::CenterSlot | Edit::ArcSlot => "slot",
            Edit::Polygon => "polygon",
            Edit::Convert | Edit::Intersect => "convert",
        }
    }

    /// What the pointer resting on the button says.
    pub fn hint(self) -> &'static str {
        match self {
            Edit::Trim => "Cuts away the piece of an entity you click, up to where others cross it",
            Edit::Extend => {
                "Lengthens the end of a line or arc nearer your click to the next entity"
            }
            Edit::Offset => {
                "Copies the picked lines and arcs, or one ellipse or spline, at a distance"
            }
            Edit::Mirror => "Copies the picked entities mirrored in a line",
            Edit::Fillet => "Rounds the corner of two lines with an arc",
            Edit::Slot => "Draws a straight slot from the centres of its two ends",
            Edit::CenterSlot => "Draws a straight slot from its middle and one end",
            Edit::ArcSlot => "Draws a curved slot from its centre and the two ends",
            Edit::Polygon => "Draws a regular polygon from its centre and a corner",
            Edit::Convert => {
                "Makes sketch lines, arcs and circles from the model's edges that stay on them"
            }
            Edit::Intersect => {
                "Makes the line or circle where a model face crosses the sketch, staying on it"
            }
        }
    }
}

/// An edit tool in use, with what was picked so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Editing {
    /// The tool.
    pub edit: Edit,
    /// The entities picked.
    pub picks: Vec<String>,
    /// The points clicked.
    pub points: Vec<DVec2>,
    /// The radius, distance or width, as typed (an expression).
    pub amount: String,
    /// The number of sides, as typed.
    pub sides: String,
    /// Polygon: the construction circle touches the sides.
    pub inside: bool,
    /// Offset the other way.
    pub reverse: bool,
    /// Mirror: the entities are chosen, the line is next.
    pub line_next: bool,
}

impl Editing {
    /// A tool just chosen. Offset and Mirror take what was selected before.
    pub fn new(edit: Edit, selected: &[String]) -> Editing {
        let picks = match edit {
            Edit::Offset | Edit::Mirror => entities_of(selected),
            _ => Vec::new(),
        };
        Editing {
            edit,
            picks,
            points: Vec::new(),
            amount: match edit {
                Edit::Fillet => "3 mm",
                Edit::Offset => "2 mm",
                Edit::Slot | Edit::CenterSlot | Edit::ArcSlot => "6 mm",
                _ => "",
            }
            .to_owned(),
            sides: "6".to_owned(),
            inside: false,
            reverse: false,
            line_next: false,
        }
    }

    /// True while something is picked (Escape drops it before it ends the tool).
    pub fn busy(&self) -> bool {
        !self.picks.is_empty() || !self.points.is_empty()
    }

    /// Forgets what was picked; the tool stays.
    pub fn finish(&mut self) {
        self.picks.clear();
        self.points.clear();
        self.line_next = false;
    }

    /// What the next click does.
    pub fn prompt(&self) -> &'static str {
        match (self.edit, self.points.len(), self.line_next) {
            (Edit::Trim, ..) => "Click the piece of an entity to trim away.",
            (Edit::Extend, ..) => "Click a line or arc near the end to extend.",
            (Edit::Offset, ..) => {
                "Click the lines and arcs (or one ellipse or spline) to copy, then OK."
            }
            (Edit::Mirror, _, false) => "Click the entities to mirror, then Pick Mirror Line.",
            (Edit::Mirror, ..) => "Click the line to mirror in.",
            (Edit::Fillet, ..) => "Click the two lines of the corner.",
            (Edit::Slot, 0, _) => "Click the centre of one end.",
            (Edit::Slot, ..) => "Click the centre of the other end.",
            (Edit::CenterSlot, 0, _) => "Click the middle of the slot.",
            (Edit::CenterSlot, ..) => "Click the centre of one end.",
            (Edit::ArcSlot, 0, _) => "Click the centre of the arc.",
            (Edit::ArcSlot, 1, _) => "Click the centre of the first end.",
            (Edit::ArcSlot, ..) => "Click towards the other end.",
            (Edit::Polygon, 0, _) => "Click the centre.",
            (Edit::Polygon, ..) => "Click a corner.",
            (Edit::Convert, ..) => "Click the model's edges to convert; Escape ends.",
            (Edit::Intersect, ..) => "Click faces that cross the sketch plane; Escape ends.",
        }
    }

    /// A click: the entity or point under the pointer (`hovered`), where the tool aims
    /// (`at`, snapped) and where the pointer is (`raw`). Returns the command it completes
    /// and its parameters (without part and sketch), if it does.
    pub fn click(
        &mut self,
        hovered: Option<&str>,
        at: DVec2,
        raw: DVec2,
        shapes: &[Shape],
    ) -> Option<(&'static str, Value)> {
        let entity = hovered
            .and_then(|h| entities_of(&[h.to_owned()]).pop())
            .and_then(|id| shapes.iter().find(|s| s.id == id));
        match self.edit {
            Edit::Trim => {
                let entity = entity?;
                Some((
                    "sketch.trim",
                    json!({"entity": entity.id, "at": [raw.x, raw.y]}),
                ))
            }
            Edit::Extend => {
                let entity = entity?;
                let (start, end) = match entity.geom {
                    Geom::Line(a, b) => (a, b),
                    Geom::Arc { from, to, .. } => (from, to),
                    ref other => match other.trimmed_ends() {
                        Some(e) => (e[0], e[1]),
                        // The command says why there is nothing to extend.
                        None if matches!(other, Geom::Ellipse { .. } | Geom::Spline(..)) => {
                            (raw, raw)
                        }
                        None => return None,
                    },
                };
                let which = if (raw - start).length() <= (raw - end).length() {
                    "start"
                } else {
                    "end"
                };
                Some(("sketch.extend", json!({"entity": entity.id, "end": which})))
            }
            Edit::Offset => {
                toggle(&mut self.picks, &entity?.id);
                None
            }
            Edit::Mirror if !self.line_next => {
                toggle(&mut self.picks, &entity?.id);
                None
            }
            Edit::Mirror => {
                let line = entity.filter(|s| matches!(s.geom, Geom::Line(..)))?;
                if self.picks.contains(&line.id) {
                    return None;
                }
                Some((
                    "sketch.mirror",
                    json!({"entities": self.picks, "about": line.id}),
                ))
            }
            Edit::Fillet => {
                let line = entity.filter(|s| matches!(s.geom, Geom::Line(..)))?;
                if !self.picks.contains(&line.id) {
                    self.picks.push(line.id.clone());
                }
                (self.picks.len() == 2).then(|| {
                    (
                        "sketch.fillet",
                        json!({"entities": self.picks, "radius": self.amount.trim()}),
                    )
                })
            }
            Edit::Slot => {
                self.points.push(at);
                (self.points.len() == 2).then(|| {
                    let [from, to] = [self.points[0], self.points[1]];
                    (
                        "sketch.slot",
                        json!({"from": [from.x, from.y], "to": [to.x, to.y],
                               "width": self.amount.trim()}),
                    )
                })
            }
            Edit::CenterSlot => {
                self.points.push(at);
                (self.points.len() == 2).then(|| {
                    let [center, to] = [self.points[0], self.points[1]];
                    (
                        "sketch.center_slot",
                        json!({"center": [center.x, center.y], "to": [to.x, to.y],
                               "width": self.amount.trim()}),
                    )
                })
            }
            Edit::ArcSlot => {
                self.points.push(at);
                (self.points.len() == 3).then(|| {
                    let [center, from, to] = [self.points[0], self.points[1], self.points[2]];
                    (
                        "sketch.arc_slot",
                        json!({"center": [center.x, center.y], "from": [from.x, from.y],
                               "to": [to.x, to.y], "width": self.amount.trim(),
                               "clockwise": self.reverse}),
                    )
                })
            }
            // Convert picks the model's edges, not sketch entities: see `convert`.
            Edit::Convert | Edit::Intersect => None,
            Edit::Polygon => {
                self.points.push(at);
                (self.points.len() == 2).then(|| {
                    let [center, corner] = [self.points[0], self.points[1]];
                    (
                        "sketch.polygon",
                        json!({"center": [center.x, center.y], "corner": [corner.x, corner.y],
                               "sides": self.sides.trim().parse::<u64>().unwrap_or(0),
                               "circle": if self.inside { "inscribed" } else { "circumscribed" }}),
                    )
                })
            }
        }
    }

    /// OK of Offset: the copy of what is picked.
    fn offset(&self) -> Option<(&'static str, Value)> {
        (self.edit == Edit::Offset && !self.picks.is_empty()).then(|| {
            (
                "sketch.offset",
                json!({"entities": self.picks, "distance": self.amount.trim(),
                       "reverse": self.reverse}),
            )
        })
    }

    /// What the tool would draw between its first point and the pointer.
    pub fn preview(&self, aim: DVec2) -> Vec<Geom> {
        match (self.edit, self.points.first()) {
            (Edit::Slot, Some(from)) => vec![Geom::Line(*from, aim)],
            (Edit::CenterSlot, Some(center)) => {
                vec![Geom::Line(*center * 2.0 - aim, aim)]
            }
            (Edit::ArcSlot, Some(center)) => {
                let radius = self.points.get(1).map_or(aim, |p| *p) - *center;
                vec![Geom::Circle {
                    center: *center,
                    radius: radius.length(),
                }]
            }
            (Edit::Polygon, Some(center)) => vec![Geom::Circle {
                center: *center,
                radius: (aim - *center).length(),
            }],
            _ => Vec::new(),
        }
    }
}

fn toggle(list: &mut Vec<String>, id: &str) {
    match list.iter().position(|i| i == id) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(id.to_owned()),
    }
}

/// The left pane's part for the tool in use: what it wants and the value it needs.
pub fn panel(ui: &mut egui::Ui, model: &mut Model) {
    let Some(editing) = model
        .sketch
        .editor
        .as_mut()
        .and_then(|e| e.editing.as_mut())
    else {
        return;
    };
    ui.label(editing.edit.label());
    ui.weak(editing.prompt());
    let field = |ui: &mut egui::Ui, label: &str, text: &mut String| {
        ui.horizontal(|ui| {
            let name = ui.label(label);
            ui.add(egui::TextEdit::singleline(text).desired_width(90.0))
                .labelled_by(name.id)
        })
        .inner
    };
    let mut run = None;
    match editing.edit {
        Edit::Fillet => {
            field(ui, "Radius", &mut editing.amount);
        }
        Edit::Slot | Edit::CenterSlot => {
            field(ui, "Width", &mut editing.amount);
        }
        Edit::ArcSlot => {
            field(ui, "Width", &mut editing.amount);
            ui.checkbox(&mut editing.reverse, "Reverse direction");
        }
        Edit::Polygon => {
            field(ui, "Sides", &mut editing.sides);
            ui.radio_value(&mut editing.inside, false, "Circumscribed circle")
                .on_hover_text("The construction circle goes through the corners.");
            ui.radio_value(&mut editing.inside, true, "Inscribed circle")
                .on_hover_text("A construction circle touches the sides.");
        }
        Edit::Offset => {
            let distance = field(ui, "Distance", &mut editing.amount);
            ui.checkbox(&mut editing.reverse, "Reverse direction");
            let enter = distance.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ok = ui
                .add_enabled(!editing.picks.is_empty(), egui::Button::new("OK"))
                .clicked();
            if ok || enter {
                run = editing.offset();
                editing.finish();
            }
        }
        Edit::Mirror => {
            if !editing.line_next
                && ui
                    .add_enabled(
                        !editing.picks.is_empty(),
                        egui::Button::new("Pick Mirror Line"),
                    )
                    .clicked()
            {
                editing.line_next = true;
            }
        }
        Edit::Trim | Edit::Extend | Edit::Convert | Edit::Intersect => {}
    }
    if !editing.picks.is_empty() {
        ui.add_space(4.0);
        ui.label(format!("{} picked", editing.picks.len()));
    }
    if let Some((command, params)) = run {
        let _ = model.sketch_command(command, params);
    }
}
