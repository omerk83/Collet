//! The drawing tools: what each click adds to the sketch.
//!
//! A tool collects points; when it has enough it hands back the parameters of one
//! `sketch.add`: the new entities with ids given here (so that relations in the same call
//! can name them) and the relations that snapping and inference found, as SolidWorks adds
//! its automatic relations together with the entity.

use super::text::Fields;
use collet_core::EntityId;
use glam::DVec2;
use serde_json::{Value, json};

use super::geometry::{Geom, Snap};

/// A drawing tool of the Sketch tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Lines, one after another from where the last ended.
    Line,
    /// A rectangle from two opposite corners.
    Rectangle,
    /// A rectangle from its centre and a corner.
    CenterRectangle,
    /// A circle from its centre and a point on it.
    Circle,
    /// An arc from its centre, its start and its end.
    Arc,
    /// An ellipse from its centre, the end of one axis and a point for the other.
    Ellipse,
    /// A spline through points, ended by a double-click or Escape.
    Spline,
    /// A sketch point.
    Point,
    /// Text, placed by its anchor.
    Text,
}

impl Tool {
    /// The tools, in the order of the ribbon.
    pub const ALL: [Tool; 9] = [
        Tool::Line,
        Tool::Rectangle,
        Tool::CenterRectangle,
        Tool::Circle,
        Tool::Arc,
        Tool::Ellipse,
        Tool::Spline,
        Tool::Point,
        Tool::Text,
    ];

    /// The words on the button (SolidWorks' names).
    pub fn label(self) -> &'static str {
        match self {
            Tool::Line => "Line",
            Tool::Rectangle => "Corner Rectangle",
            Tool::CenterRectangle => "Center Rectangle",
            Tool::Circle => "Circle",
            Tool::Arc => "Centerpoint Arc",
            Tool::Ellipse => "Ellipse",
            Tool::Spline => "Spline",
            Tool::Point => "Point",
            Tool::Text => "Sketch Text",
        }
    }

    /// The key of its picture ([`crate::icons::of`]).
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Line => "line",
            Tool::Rectangle | Tool::CenterRectangle => "rectangle",
            Tool::Circle => "circle",
            Tool::Arc => "arc",
            Tool::Ellipse => "ellipse",
            Tool::Spline => "spline",
            Tool::Point => "point",
            Tool::Text => "text",
        }
    }

    /// What the pointer resting on the button says.
    pub fn hint(self) -> &'static str {
        match self {
            Tool::Line => "Draws lines one after another; double-click or Escape ends the chain",
            Tool::Rectangle => "Draws a rectangle from two opposite corners",
            Tool::CenterRectangle => "Draws a rectangle from its centre and a corner",
            Tool::Circle => "Draws a circle from its centre and a point on it",
            Tool::Arc => "Draws an arc from its centre, its start and its end",
            Tool::Ellipse => "Draws an ellipse from its centre and the ends of its two axes",
            Tool::Spline => {
                "Draws a spline through points; double-click or Escape ends it, a click on the \
                 first point closes it"
            }
            Tool::Point => "Places a sketch point",
            Tool::Text => "Writes text: set it in the left pane, then click where it goes",
        }
    }

    /// What the next click does, given how many points are already placed.
    pub fn prompt(self, placed: usize) -> &'static str {
        match (self, placed) {
            (Tool::Line, 0) => "Click where the line starts.",
            (Tool::Line, _) => "Click where the line ends; double-click or Escape to stop.",
            (Tool::Rectangle, 0) => "Click the first corner.",
            (Tool::Rectangle, _) => "Click the opposite corner.",
            (Tool::CenterRectangle, 0) => "Click the centre.",
            (Tool::CenterRectangle, _) => "Click a corner.",
            (Tool::Circle, 0) => "Click the centre.",
            (Tool::Circle, _) => "Click a point on the circle.",
            (Tool::Arc, 0) => "Click the centre.",
            (Tool::Arc, 1) => "Click where the arc starts.",
            (Tool::Arc, _) => "Click where the arc ends.",
            (Tool::Ellipse, 0) => "Click the centre.",
            (Tool::Ellipse, 1) => "Click the end of the first axis.",
            (Tool::Ellipse, _) => "Click to set the second axis.",
            (Tool::Spline, 0) => "Click where the spline starts.",
            (Tool::Spline, _) => {
                "Click the next point; double-click or Escape to finish, or the first point to close."
            }
            (Tool::Point, _) => "Click where the point goes.",
            (Tool::Text, _) => "Click where the text's baseline starts.",
        }
    }
}

/// Horizontal or vertical, inferred from the previous point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Infer {
    /// Level with the previous point.
    Horizontal,
    /// Straight above or below it.
    Vertical,
}

/// A woken point the pointer is lined up with: the new point gets the same X (`Vertical`)
/// or the same Y (`Horizontal`) as that point, by a relation in the same `sketch.add`.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    /// Where the woken point is.
    pub from: DVec2,
    /// How a constraint refers to it.
    pub reference: String,
    /// The direction of the dashed line from it.
    pub axis: Infer,
}

impl Guide {
    /// The relation that keeps point `me` in line with the woken point.
    pub fn relation(&self, me: &str) -> Value {
        match self.axis {
            Infer::Horizontal => json!({"horizontal": [self.reference, me]}),
            Infer::Vertical => json!({"vertical": [self.reference, me]}),
        }
    }
}

/// Where a click goes: the pointer's place after snapping and inference.
#[derive(Debug, Clone, PartialEq)]
pub struct Aim {
    /// The point.
    pub at: DVec2,
    /// The sketch point it snapped to.
    pub snap: Option<Snap>,
    /// The direction it was pulled into from the previous point.
    pub infer: Option<Infer>,
    /// The woken points it lines up with.
    pub guides: Vec<Guide>,
}

/// A tool with the points placed so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// The tool.
    pub tool: Tool,
    /// The points clicked, with what each snapped to.
    pub placed: Vec<(DVec2, Option<Snap>)>,
    /// The woken points each placed point lined up with.
    pub guides: Vec<Vec<Guide>>,
    /// The line drawn last in a chain; the next one starts at its end.
    pub previous: Option<String>,
    /// The start of the chain's first line: closing on it ends the chain.
    pub first: Option<String>,
    /// What Sketch Text would write.
    pub text: Fields,
}

impl Drawing {
    /// A tool with nothing placed.
    pub fn new(tool: Tool) -> Drawing {
        Drawing {
            tool,
            placed: Vec::new(),
            guides: Vec::new(),
            previous: None,
            first: None,
            text: Fields::default(),
        }
    }

    /// Ends a chain of lines (or drops a half-drawn shape); the tool stays.
    pub fn stop(&mut self) {
        self.placed.clear();
        self.guides.clear();
        self.previous = None;
        self.first = None;
    }

    /// True while a shape is half drawn.
    pub fn busy(&self) -> bool {
        !self.placed.is_empty()
    }

    /// The point inference measures from: the last placed one, for a line.
    pub fn anchor(&self) -> Option<DVec2> {
        match self.tool {
            Tool::Line => self.placed.last().map(|(p, _)| *p),
            // So that a level or upright axis is inferred.
            Tool::Ellipse if self.placed.len() == 1 => self.placed.last().map(|(p, _)| *p),
            _ => None,
        }
    }

    /// The first point of a spline, if a click within `reach` of `at` would close it.
    pub fn closing(&self, at: DVec2, reach: f64) -> Option<DVec2> {
        match self.placed.first() {
            Some((first, _))
                if self.tool == Tool::Spline
                    && self.placed.len() >= 3
                    && (at - *first).length() <= reach =>
            {
                Some(*first)
            }
            _ => None,
        }
    }

    /// Ends an open spline (double-click, Escape): the `sketch.add` that draws it, or
    /// `None` if there is nothing to draw. Other tools have nothing to finish.
    pub fn finish(&mut self) -> Option<Value> {
        if self.tool != Tool::Spline || self.placed.len() < 2 {
            return None;
        }
        let params = self.spline(false);
        self.stop();
        Some(params)
    }

    fn spline(&mut self, closed: bool) -> Value {
        let id = mint();
        let count = self.placed.len();
        let mut relations: Vec<Value> = Vec::new();
        for (n, (_, snap)) in self.placed.iter().enumerate() {
            let name = match n {
                0 if !closed => "start".to_owned(),
                n if !closed && n + 1 == count => "end".to_owned(),
                n => format!("p{}", n + 1),
            };
            let me = format!("{id}.{name}");
            if let Some(snap) = snap {
                relations.push(snap.relation(&me));
            }
            for guide in self.guides.get(n).into_iter().flatten() {
                relations.push(guide.relation(&me));
            }
        }
        let points = self.placed.iter().map(|(p, _)| *p).collect();
        let mut params = json!({"entities": [with_id(&id, Geom::Spline(points, closed, None))]});
        if !relations.is_empty() {
            params["constraints"] = Value::Array(relations);
        }
        params
    }

    /// What would be drawn if the click were at `aim`, to show while the pointer moves.
    pub fn preview(&self, aim: &Aim) -> Vec<Geom> {
        let p = aim.at;
        match (self.tool, &self.placed[..]) {
            (Tool::Text, _) => {
                let spec = self.text.spec();
                match spec.check() {
                    Ok(()) => vec![Geom::Text { at: p, spec }],
                    Err(_) => Vec::new(),
                }
            }
            (Tool::Line, [.., (from, _)]) => vec![Geom::Line(*from, p)],
            (Tool::Rectangle, [(a, _)]) => rectangle(*a, p).map(Vec::from).unwrap_or_default(),
            (Tool::CenterRectangle, [(c, _)]) => rectangle(*c * 2.0 - p, p)
                .map(Vec::from)
                .unwrap_or_default(),
            (Tool::Circle, [(center, _)]) => vec![Geom::Circle {
                center: *center,
                radius: (p - *center).length(),
            }],
            (Tool::Arc, [(center, _)]) => vec![Geom::Line(*center, p)],
            (Tool::Arc, [(center, _), (start, _)]) => arc(*center, *start, p)
                .map(|(geom, _)| vec![geom])
                .unwrap_or_default(),
            (Tool::Ellipse, [(center, _)]) => vec![Geom::Line(*center, p)],
            (Tool::Ellipse, [(center, _), (major, _)]) => ellipse(*center, *major, p)
                .map(|geom| vec![geom])
                .unwrap_or_default(),
            (Tool::Spline, placed @ [_, ..]) => {
                let mut points: Vec<DVec2> = placed.iter().map(|(at, _)| *at).collect();
                if points.last().is_none_or(|last| (p - *last).length() > 1e-9) {
                    points.push(p);
                }
                vec![Geom::Spline(points, false, None)]
            }
            _ => Vec::new(),
        }
    }

    /// Takes a click. Returns the parameters of the `sketch.add` it completes (without the
    /// part and sketch), or `None` if the tool needs more points.
    pub fn click(&mut self, aim: Aim) -> Option<Value> {
        let Aim {
            at,
            snap,
            infer,
            guides: aligned,
        } = aim;
        if let Some((last, _)) = self.placed.last()
            && (at - *last).length() < 1e-9
        {
            // A second click on the same spot (a double-click) adds nothing.
            return None;
        }
        if self.tool == Tool::Spline {
            // A click on the first point closes the spline; any other adds a point.
            let closes = self.closing(at, 1e-9).is_some();
            if closes {
                let params = self.spline(true);
                self.stop();
                return Some(params);
            }
            if self.placed.len() < collet_sketch::MAX_SPLINE_POINTS {
                self.placed.push((at, snap));
                self.guides.push(aligned);
            }
            return None;
        }
        self.placed.push((at, snap));
        self.guides.push(aligned);
        let guides = self.guides.clone();
        let mut relations: Vec<Value> = Vec::new();
        let relate = |relations: &mut Vec<Value>, snap: &Option<Snap>, me: String| {
            if let Some(snap) = snap {
                relations.push(snap.relation(&me));
            }
        };
        let align = |relations: &mut Vec<Value>, at: usize, me: String| {
            for guide in guides.get(at).into_iter().flatten() {
                relations.push(guide.relation(&me));
            }
        };
        let entities = match (self.tool, &self.placed[..]) {
            (Tool::Point, [(p, snap)]) => {
                let id = mint();
                relate(&mut relations, snap, id.clone());
                align(&mut relations, 0, id.clone());
                let entity = with_id(&id, Geom::Point(*p));
                self.placed.clear();
                vec![entity]
            }
            (Tool::Text, [(p, snap)]) => {
                let id = mint();
                relate(&mut relations, snap, id.clone());
                align(&mut relations, 0, id.clone());
                let spec = self.text.spec();
                let entity = with_id(&id, Geom::Text { at: *p, spec });
                self.placed.clear();
                vec![entity]
            }
            (Tool::Line, [(from, start_snap), (to, end_snap)]) => {
                let id = mint();
                match &self.previous {
                    Some(previous) => relations.push(
                        json!({"coincident": [format!("{previous}.end"), format!("{id}.start")]}),
                    ),
                    None => {
                        relate(&mut relations, start_snap, format!("{id}.start"));
                        align(&mut relations, 0, format!("{id}.start"));
                    }
                }
                align(&mut relations, 1, format!("{id}.end"));
                relate(&mut relations, end_snap, format!("{id}.end"));
                match infer {
                    Some(Infer::Horizontal) => relations.push(json!({"horizontal": [id]})),
                    Some(Infer::Vertical) => relations.push(json!({"vertical": [id]})),
                    None => {}
                }
                let entity = with_id(&id, Geom::Line(*from, *to));
                let closed = matches!(
                    (end_snap, &self.first),
                    (Some(Snap::Point { reference, .. }), Some(first)) if *reference == *first
                );
                if closed {
                    self.stop();
                } else {
                    let end = *to;
                    self.first.get_or_insert_with(|| format!("{id}.start"));
                    self.previous = Some(id);
                    self.placed = vec![(end, None)];
                    self.guides = vec![Vec::new()];
                }
                vec![entity]
            }
            (Tool::Rectangle, [(a, a_snap), (c, c_snap)]) => {
                let Some([bottom, right, top, left]) = rectangle(*a, *c) else {
                    self.placed.pop();
                    self.guides.pop();
                    return None;
                };
                let ids: Vec<String> = (0..4).map(|_| mint()).collect();
                for i in 0..4 {
                    relations.push(json!({"coincident": [
                        format!("{}.end", ids[i]), format!("{}.start", ids[(i + 1) % 4])]}));
                }
                relations.push(json!({"horizontal": [ids[0]]}));
                relations.push(json!({"vertical": [ids[1]]}));
                relations.push(json!({"horizontal": [ids[2]]}));
                relations.push(json!({"vertical": [ids[3]]}));
                relate(&mut relations, a_snap, format!("{}.start", ids[0]));
                relate(&mut relations, c_snap, format!("{}.end", ids[1]));
                align(&mut relations, 0, format!("{}.start", ids[0]));
                align(&mut relations, 1, format!("{}.end", ids[1]));
                self.placed.clear();
                ids.iter()
                    .zip([bottom, right, top, left])
                    .map(|(id, geom)| with_id(id, geom))
                    .collect()
            }
            (Tool::CenterRectangle, [(center, center_snap), (corner, corner_snap)]) => {
                let Some([bottom, right, top, left]) = rectangle(*center * 2.0 - *corner, *corner)
                else {
                    self.placed.pop();
                    self.guides.pop();
                    return None;
                };
                let ids: Vec<String> = (0..4).map(|_| mint()).collect();
                let (diagonal, middle) = (mint(), mint());
                for i in 0..4 {
                    relations.push(json!({"coincident": [
                        format!("{}.end", ids[i]), format!("{}.start", ids[(i + 1) % 4])]}));
                }
                relations.push(json!({"horizontal": [ids[0]]}));
                relations.push(json!({"vertical": [ids[1]]}));
                relations.push(json!({"horizontal": [ids[2]]}));
                relations.push(json!({"vertical": [ids[3]]}));
                // The centre is a point on a construction diagonal, halfway between its ends,
                // so that it stays the centre when the rectangle is dimensioned.
                relations.push(json!({"coincident": [
                    format!("{diagonal}.start"), format!("{}.start", ids[0])]}));
                relations.push(json!({"coincident": [
                    format!("{diagonal}.end"), format!("{}.start", ids[2])]}));
                relations.push(json!({"midpoint": [middle, diagonal]}));
                relate(&mut relations, center_snap, middle.clone());
                relate(&mut relations, corner_snap, format!("{}.end", ids[1]));
                align(&mut relations, 0, middle.clone());
                align(&mut relations, 1, format!("{}.end", ids[1]));
                let (center, corner) = (*center, *corner);
                self.placed.clear();
                let mut made: Vec<Value> = ids
                    .iter()
                    .zip([bottom, right, top, left])
                    .map(|(id, geom)| with_id(id, geom))
                    .collect();
                let mut line = with_id(&diagonal, Geom::Line(center * 2.0 - corner, corner));
                line["construction"] = json!(true);
                made.push(line);
                made.push(with_id(&middle, Geom::Point(center)));
                made
            }
            (Tool::Circle, [(center, center_snap), (rim, rim_snap)]) => {
                let id = mint();
                relate(&mut relations, center_snap, format!("{id}.center"));
                align(&mut relations, 0, format!("{id}.center"));
                // A point the rim snapped to lies on the circle.
                if let Some(Snap::Point { reference, .. }) = rim_snap {
                    relations.push(json!({"on": [reference, id]}));
                }
                let entity = with_id(
                    &id,
                    Geom::Circle {
                        center: *center,
                        radius: (*rim - *center).length(),
                    },
                );
                self.placed.clear();
                vec![entity]
            }
            (Tool::Arc, [(center, center_snap), (start, start_snap), (end, end_snap)]) => {
                let Some((geom, turned)) = arc(*center, *start, *end) else {
                    self.placed.pop();
                    self.guides.pop();
                    return None;
                };
                let id = mint();
                let (start_at, end_at) = if turned {
                    ("end", "start")
                } else {
                    ("start", "end")
                };
                relate(&mut relations, center_snap, format!("{id}.center"));
                relate(&mut relations, start_snap, format!("{id}.{start_at}"));
                relate(&mut relations, end_snap, format!("{id}.{end_at}"));
                align(&mut relations, 0, format!("{id}.center"));
                align(&mut relations, 1, format!("{id}.{start_at}"));
                align(&mut relations, 2, format!("{id}.{end_at}"));
                let entity = with_id(&id, geom);
                self.placed.clear();
                vec![entity]
            }
            (Tool::Ellipse, [(center, center_snap), (major, major_snap), (third, _)]) => {
                let Some(geom) = ellipse(*center, *major, *third) else {
                    self.placed.pop();
                    self.guides.pop();
                    return None;
                };
                let id = mint();
                relate(&mut relations, center_snap, format!("{id}.center"));
                relate(&mut relations, major_snap, format!("{id}.major"));
                align(&mut relations, 0, format!("{id}.center"));
                align(&mut relations, 1, format!("{id}.major"));
                let axis = *major - *center;
                if axis.y.abs() < 1e-9 {
                    relations.push(
                        json!({"horizontal": [format!("{id}.center"), format!("{id}.major")]}),
                    );
                } else if axis.x.abs() < 1e-9 {
                    relations
                        .push(json!({"vertical": [format!("{id}.center"), format!("{id}.major")]}));
                }
                let entity = with_id(&id, geom);
                self.placed.clear();
                vec![entity]
            }
            _ => return None,
        };
        if self.placed.is_empty() {
            self.guides.clear();
        }
        let mut params = json!({"entities": entities});
        if !relations.is_empty() {
            params["constraints"] = Value::Array(relations);
        }
        Some(params)
    }
}

/// A new entity id. Given here so that relations in the same command can name it.
pub(crate) fn mint() -> String {
    EntityId::mint().to_string()
}

pub(crate) fn with_id(id: &str, geom: Geom) -> Value {
    let mut entity = json!({"id": id});
    if let (Some(entity), Value::Object(shape)) = (entity.as_object_mut(), geom.to_json()) {
        entity.extend(shape);
    }
    entity
}

/// The four sides of the rectangle with corners `a` and `c`, as a loop starting at `a`
/// along X: the side at `a`'s level, the one through `c`'s X, the one at `c`'s level and
/// the one through `a`'s X. `None` if it has no area.
fn rectangle(a: DVec2, c: DVec2) -> Option<[Geom; 4]> {
    if (a.x - c.x).abs() < 1e-9 || (a.y - c.y).abs() < 1e-9 {
        return None;
    }
    let b = DVec2::new(c.x, a.y);
    let d = DVec2::new(a.x, c.y);
    Some([
        Geom::Line(a, b),
        Geom::Line(b, c),
        Geom::Line(c, d),
        Geom::Line(d, a),
    ])
}

/// The ellipse about `center` with one axis ending at `major` and the other as long as `p` is
/// from the line of the first, on `p`'s side. `None` if either axis has no length.
fn ellipse(center: DVec2, major: DVec2, p: DVec2) -> Option<Geom> {
    let along = major - center;
    if along.length() < 1e-9 {
        return None;
    }
    let across = along.perp() / along.length();
    let off = (p - center).dot(across);
    (off.abs() > 1e-9).then(|| Geom::Ellipse {
        trim: None,
        center,
        major,
        minor: center + across * off,
    })
}

/// The arc about `center` from `start` towards `end` (put on the circle through `start`),
/// the shorter way round. Stored counter-clockwise, so `true` if its ends had to swap.
fn arc(center: DVec2, start: DVec2, end: DVec2) -> Option<(Geom, bool)> {
    let radius = (start - center).length();
    let towards = end - center;
    if radius < 1e-9 || towards.length() < 1e-9 {
        return None;
    }
    let end = center + towards.normalize() * radius;
    if (end - start).length() < 1e-9 {
        return None;
    }
    let turned = (start - center).perp_dot(end - center) < 0.0;
    let (from, to) = if turned { (end, start) } else { (start, end) };
    Some((Geom::Arc { center, from, to }, turned))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aim(x: f64, y: f64) -> Aim {
        Aim {
            at: DVec2::new(x, y),
            snap: None,
            infer: None,
            guides: Vec::new(),
        }
    }

    #[test]
    fn a_chain_of_lines_joins_each_to_the_last_and_closes_on_its_start() {
        let mut drawing = Drawing::new(Tool::Line);
        assert_eq!(drawing.click(aim(0.0, 0.0)), None);
        let first = drawing.click(Aim {
            infer: Some(Infer::Horizontal),
            ..aim(10.0, 0.0)
        });
        let first = first.expect("a line");
        let a = first["entities"][0]["id"]
            .as_str()
            .expect("present")
            .to_owned();
        assert_eq!(first["constraints"], json!([{"horizontal": [a]}]));
        let second = drawing.click(aim(10.0, 5.0)).expect("a line");
        let b = second["entities"][0]["id"]
            .as_str()
            .expect("present")
            .to_owned();
        assert_eq!(
            second["constraints"],
            json!([{"coincident": [format!("{a}.end"), format!("{b}.start")]}])
        );
        let close = Snap::Point {
            at: DVec2::ZERO,
            reference: format!("{a}.start"),
        };
        let third = drawing
            .click(Aim {
                snap: Some(close),
                ..aim(0.0, 0.0)
            })
            .expect("a line");
        let c = third["entities"][0]["id"]
            .as_str()
            .expect("present")
            .to_owned();
        assert_eq!(
            third["constraints"][1],
            json!({"coincident": [format!("{c}.end"), format!("{a}.start")]})
        );
        // Closed: the chain is over, the tool is not.
        assert!(!drawing.busy());
        assert_eq!(drawing.tool, Tool::Line);
    }

    #[test]
    fn a_rectangle_is_four_lines_with_eight_relations() {
        let mut drawing = Drawing::new(Tool::Rectangle);
        assert_eq!(drawing.click(aim(0.0, 0.0)), None);
        let added = drawing.click(aim(30.0, -20.0)).expect("a rectangle");
        assert_eq!(added["entities"].as_array().expect("present").len(), 4);
        assert_eq!(added["constraints"].as_array().expect("present").len(), 8);
        assert_eq!(
            added["entities"][1]["line"],
            json!({"from": [30.0, 0.0], "to": [30.0, -20.0]})
        );
    }

    #[test]
    fn a_center_rectangle_is_four_lines_a_construction_diagonal_and_its_centre() {
        let mut drawing = Drawing::new(Tool::CenterRectangle);
        assert_eq!(drawing.click(aim(10.0, 5.0)), None);
        let added = drawing.click(aim(16.0, 8.0)).expect("a rectangle");
        let entities = added["entities"].as_array().expect("present");
        assert_eq!(entities.len(), 6);
        // Corners 6 and 3 from the centre: 12 by 6.
        assert_eq!(
            entities[0]["line"],
            json!({"from": [4.0, 2.0], "to": [16.0, 2.0]})
        );
        assert_eq!(entities[4]["construction"], json!(true));
        assert_eq!(entities[5]["point"]["at"], json!([10.0, 5.0]));
        let relations = added["constraints"].as_array().expect("present");
        assert!(relations.iter().any(|r| r.get("midpoint").is_some()));
    }

    #[test]
    fn an_ellipse_takes_a_centre_an_axis_and_a_width() {
        let mut drawing = Drawing::new(Tool::Ellipse);
        drawing.click(aim(0.0, 0.0));
        drawing.click(aim(20.0, 0.0));
        let added = drawing.click(aim(7.0, 5.0)).expect("an ellipse");
        assert_eq!(
            added["entities"][0]["ellipse"],
            json!({"center": [0.0, 0.0], "major": [20.0, 0.0], "minor": [0.0, 5.0]})
        );
        assert!(added["constraints"][0].get("horizontal").is_some());
    }

    #[test]
    fn a_click_places_the_typed_text() {
        let mut drawing = Drawing::new(Tool::Text);
        drawing.text.string = "PART 7".to_owned();
        drawing.text.bold = true;
        let added = drawing.click(aim(3.0, 4.0)).expect("a text");
        let text = &added["entities"][0]["text"];
        assert_eq!(text["string"], json!("PART 7"));
        assert_eq!(text["at"], json!([3.0, 4.0]));
        assert_eq!(
            (&text["height"], &text["bold"]),
            (&json!(5.0), &json!(true))
        );
        assert!(!drawing.busy(), "the tool is ready for the next text");
    }

    #[test]
    fn a_spline_ends_open_on_finish_and_closed_on_its_first_point() {
        let mut drawing = Drawing::new(Tool::Spline);
        assert_eq!(drawing.finish(), None);
        for at in [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0)] {
            assert_eq!(drawing.click(aim(at.0, at.1)), None);
        }
        let added = drawing.finish().expect("a spline");
        assert_eq!(
            added["entities"][0]["spline"],
            json!({"points": [[0.0, 0.0], [10.0, 5.0], [20.0, 0.0]]})
        );
        assert!(!drawing.busy());
        for at in [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0)] {
            drawing.click(aim(at.0, at.1));
        }
        let closed = drawing.click(aim(0.0, 0.0)).expect("closes");
        assert_eq!(closed["entities"][0]["spline"]["closed"], json!(true));
    }

    #[test]
    fn an_arc_goes_the_short_way_and_is_stored_counter_clockwise() {
        let mut drawing = Drawing::new(Tool::Arc);
        drawing.click(aim(0.0, 0.0));
        drawing.click(aim(0.0, 10.0));
        // Clockwise from the top to the right: stored from the right to the top.
        let added = drawing.click(aim(20.0, 0.0)).expect("an arc");
        assert_eq!(
            added["entities"][0]["arc"],
            json!({"center": [0.0, 0.0], "from": [10.0, 0.0], "to": [0.0, 10.0]})
        );
    }
}
