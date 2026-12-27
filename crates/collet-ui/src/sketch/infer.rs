//! Inference while drawing (R4-4): what the pointer lines up with, as in SolidWorks.
//!
//! Resting the pointer on a sketch point "wakes" it. While drawing, a pointer near the
//! horizontal or vertical through a woken point is pulled onto it and a dashed line shows
//! the alignment; a line being drawn is pulled level or plumb; the pointer snaps to end
//! points, middles and onto curves. The relations found go into the same `sketch.add` as
//! the entity (see [`super::tools`]). Ctrl held turns all of it off.

use eframe::egui;
use glam::DVec2;

use super::geometry::{Geom, Shape, Snap, snap_points};
use super::tools::{Aim, Guide, Infer};

/// How long the pointer rests on a point before it wakes, in seconds.
const DWELL: f64 = 0.25;
/// The most points woken at once; the oldest goes first.
const MOST: usize = 8;

/// A sketch point that was woken by resting the pointer on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Woken {
    /// How a constraint refers to it.
    pub reference: String,
    /// Where it is.
    pub at: DVec2,
}

/// The points woken and the one the pointer is resting on.
#[derive(Debug, Clone, Default)]
pub struct Wake {
    /// The woken points, oldest first.
    pub woken: Vec<Woken>,
    /// The point the pointer rests on, and since when.
    dwell: Option<(String, f64)>,
}

impl Wake {
    /// One frame: wakes the point under a resting pointer, forgets points that are gone.
    /// Nothing stays woken when no tool is in use (`active` false).
    pub fn update(
        &mut self,
        ui: &egui::Ui,
        raw: Option<DVec2>,
        reach: f64,
        shapes: &[Shape],
        active: bool,
    ) {
        if !active {
            *self = Wake::default();
            return;
        }
        let points: Vec<(String, DVec2)> = snap_points(shapes)
            .into_iter()
            .filter_map(|snap| match snap {
                Snap::Point { at, reference } => Some((reference, at)),
                _ => None,
            })
            .collect();
        self.woken.retain_mut(|w| {
            match points
                .iter()
                .find(|(reference, _)| *reference == w.reference)
            {
                Some((_, at)) => {
                    w.at = *at;
                    true
                }
                None => false,
            }
        });
        let near = raw.and_then(|raw| {
            points
                .iter()
                .map(|(reference, at)| ((*at - raw).length(), reference, *at))
                .filter(|(d, ..)| *d <= reach)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let now = ui.input(|i| i.time);
        let Some((_, reference, at)) = near else {
            self.dwell = None;
            return;
        };
        match &self.dwell {
            Some((resting, since)) if resting == reference => {
                if now - since >= DWELL {
                    if !self.woken.iter().any(|w| w.reference == *reference) {
                        if self.woken.len() >= MOST {
                            self.woken.remove(0);
                        }
                        self.woken.push(Woken {
                            reference: reference.clone(),
                            at,
                        });
                    }
                } else {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(60));
                }
            }
            _ => {
                self.dwell = Some((reference.clone(), now));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }
    }
}

/// Where the pointer (at `raw` in the sketch) aims: free with Ctrl held; else snapped to a
/// point or middle of the sketch; else lined up with the previous point (`anchor`) and the
/// woken points; else onto a curve.
pub fn aim(
    ui: &egui::Ui,
    raw: DVec2,
    reach: f64,
    shapes: &[Shape],
    anchor: Option<DVec2>,
    wake: &Wake,
) -> Aim {
    let none = |at| Aim {
        at,
        snap: None,
        infer: None,
        guides: Vec::new(),
    };
    if ui.input(|i| i.modifiers.command || i.modifiers.ctrl) {
        return none(raw);
    }
    if let Some(snap) = super::geometry::nearest_snap(&snap_points(shapes), raw, reach) {
        return Aim {
            at: snap.at(),
            snap: Some(snap),
            infer: None,
            guides: Vec::new(),
        };
    }
    // Level with or plumb above the previous point.
    let (mut at, infer) = match anchor {
        Some(a) if (raw.y - a.y).abs() <= reach && (raw.x - a.x).abs() > reach => {
            (DVec2::new(raw.x, a.y), Some(Infer::Horizontal))
        }
        Some(a) if (raw.x - a.x).abs() <= reach && (raw.y - a.y).abs() > reach => {
            (DVec2::new(a.x, raw.y), Some(Infer::Vertical))
        }
        _ => (raw, None),
    };
    // In line with woken points, on the axis the previous point has not already fixed.
    let mut guides = Vec::new();
    for (axis, taken) in [
        (Infer::Vertical, infer == Some(Infer::Vertical)),
        (Infer::Horizontal, infer == Some(Infer::Horizontal)),
    ] {
        if taken {
            continue;
        }
        let along = |p: DVec2| match axis {
            Infer::Vertical => p.x,
            Infer::Horizontal => p.y,
        };
        let Some(best) = wake
            .woken
            .iter()
            .map(|w| along(w.at))
            .filter(|v| (v - along(raw)).abs() <= reach)
            .min_by(|a, b| (a - along(raw)).abs().total_cmp(&(b - along(raw)).abs()))
        else {
            continue;
        };
        match axis {
            Infer::Vertical => at.x = best,
            Infer::Horizontal => at.y = best,
        }
        guides.extend(
            wake.woken
                .iter()
                .filter(|w| (along(w.at) - best).abs() < 1e-6)
                .map(|w| Guide {
                    from: w.at,
                    reference: w.reference.clone(),
                    axis,
                }),
        );
    }
    if infer.is_some() || !guides.is_empty() {
        // A direction and a curve at once: where the curve crosses the line the direction
        // fixes, the point gets both relations (SolidWorks adds Vertical and Coincident
        // together when a line is drawn plumb onto another line).
        let level =
            infer == Some(Infer::Horizontal) || guides.iter().any(|g| g.axis == Infer::Horizontal);
        let plumb =
            infer == Some(Infer::Vertical) || guides.iter().any(|g| g.axis == Infer::Vertical);
        let mut snap = None;
        if level != plumb {
            let (axis, fixed) = if level {
                (Infer::Horizontal, at.y)
            } else {
                (Infer::Vertical, at.x)
            };
            let free = |p: DVec2| if level { p.x } else { p.y };
            let crossing = shapes
                .iter()
                .flat_map(|s| {
                    crossings(&s.geom, axis, fixed)
                        .into_iter()
                        .map(move |q| (s.id.clone(), q))
                })
                .map(|(id, q)| ((free(q) - free(at)).abs(), id, q))
                .filter(|(d, ..)| *d <= reach)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, entity, q)) = crossing {
                at = q;
                snap = Some(Snap::Curve { at: q, entity });
            }
        }
        return Aim {
            at,
            snap,
            infer,
            guides,
        };
    }
    // Onto a curve.
    let curve = shapes
        .iter()
        .filter_map(|s| on_curve(&s.geom, raw).map(|q| ((q - raw).length(), s, q)))
        .filter(|(d, ..)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match curve {
        Some((_, shape, at)) => Aim {
            at,
            snap: Some(Snap::Curve {
                at,
                entity: shape.id.clone(),
            }),
            infer: None,
            guides: Vec::new(),
        },
        None => none(raw),
    }
}

/// The point of the curve nearest to `p`, if it is not one of its end points' far side:
/// a perpendicular foot on a line, the radial point of a circle or of an arc's sweep.
fn on_curve(geom: &Geom, p: DVec2) -> Option<DVec2> {
    let q = match *geom {
        Geom::Point(_) | Geom::Text { .. } => return None,
        Geom::Ellipse { .. } | Geom::Spline(..) => geom
            .polyline()
            .windows(2)
            .map(|w| {
                let along = w[1] - w[0];
                let t = (p - w[0]).dot(along) / along.length_squared().max(1e-18);
                w[0] + along * t.clamp(0.0, 1.0)
            })
            .min_by(|a, b| (*a - p).length().total_cmp(&(*b - p).length()))?,
        Geom::Line(a, b) => {
            let along = b - a;
            let t = (p - a).dot(along) / along.length_squared().max(1e-18);
            if !(0.0..=1.0).contains(&t) {
                return None;
            }
            a + along * t
        }
        Geom::Circle { center, radius } => {
            let out = p - center;
            if out.length() < 1e-12 {
                return None;
            }
            center + out.normalize() * radius
        }
        Geom::Arc { center, from, .. } => {
            let out = p - center;
            if out.length() < 1e-12 {
                return None;
            }
            center + out.normalize() * (from - center).length()
        }
    };
    (geom.distance(q) < 1e-6).then_some(q)
}

/// One coordinate of a point.
type Pick = fn(DVec2) -> f64;

/// Where the curve crosses the line `y = fixed` (`Horizontal`) or `x = fixed` (`Vertical`),
/// within the drawn part of the curve.
fn crossings(geom: &Geom, axis: Infer, fixed: f64) -> Vec<DVec2> {
    let (along, across): (Pick, Pick) = match axis {
        Infer::Horizontal => (|p| p.x, |p| p.y),
        Infer::Vertical => (|p| p.y, |p| p.x),
    };
    let make = |free: f64| match axis {
        Infer::Horizontal => DVec2::new(free, fixed),
        Infer::Vertical => DVec2::new(fixed, free),
    };
    let round = |center: DVec2, radius: f64| {
        let off = fixed - across(center);
        if off.abs() > radius {
            return Vec::new();
        }
        let half = (radius * radius - off * off).sqrt();
        vec![make(along(center) - half), make(along(center) + half)]
    };
    let found = match *geom {
        Geom::Point(_) | Geom::Ellipse { .. } | Geom::Spline(..) | Geom::Text { .. } => Vec::new(),
        Geom::Line(a, b) => {
            let span = across(b) - across(a);
            if span.abs() < 1e-12 {
                return Vec::new();
            }
            let t = (fixed - across(a)) / span;
            if !(0.0..=1.0).contains(&t) {
                return Vec::new();
            }
            vec![make(along(a) + (along(b) - along(a)) * t)]
        }
        Geom::Circle { center, radius } => round(center, radius),
        Geom::Arc { center, from, .. } => round(center, (from - center).length()),
    };
    found
        .into_iter()
        .filter(|q| geom.distance(*q) < 1e-6)
        .collect()
}

/// The woken points, and the dashed lines from the ones the pointer is lined up with.
pub fn draw_guides(
    painter: &egui::Painter,
    to_screen: &dyn Fn(DVec2) -> egui::Pos2,
    wake: &Wake,
    aim: &Aim,
    colour: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.0, colour);
    for w in &wake.woken {
        let at = to_screen(w.at);
        painter.line_segment(
            [at - egui::vec2(4.0, 0.0), at + egui::vec2(4.0, 0.0)],
            stroke,
        );
        painter.line_segment(
            [at - egui::vec2(0.0, 4.0), at + egui::vec2(0.0, 4.0)],
            stroke,
        );
    }
    for guide in &aim.guides {
        painter.extend(egui::Shape::dashed_line(
            &[to_screen(guide.from), to_screen(aim.at)],
            stroke,
            5.0,
            4.0,
        ));
    }
}

/// The small signs of the relations about to be added, beside the pointer: level or plumb
/// from the previous point, and each alignment with a woken point.
pub fn draw_signs(painter: &egui::Painter, at: egui::Pos2, aim: &Aim, mark: egui::Stroke) {
    let mut axes: Vec<Infer> = aim.infer.into_iter().collect();
    for guide in &aim.guides {
        if !axes.contains(&guide.axis) {
            axes.push(guide.axis);
        }
    }
    for (i, axis) in axes.into_iter().enumerate() {
        let from = at + egui::vec2(10.0 + 18.0 * i as f32, 10.0);
        let sign = egui::Rect::from_min_size(from, egui::vec2(14.0, 14.0));
        painter.rect_stroke(sign, 2.0, mark, egui::StrokeKind::Middle);
        let (a, b) = match axis {
            Infer::Horizontal => (
                sign.left_center() + egui::vec2(3.0, 0.0),
                sign.right_center() - egui::vec2(3.0, 0.0),
            ),
            Infer::Vertical => (
                sign.center_top() + egui::vec2(0.0, 3.0),
                sign.center_bottom() - egui::vec2(0.0, 3.0),
            ),
        };
        painter.line_segment([a, b], mark);
    }
    // The curve the point lands on, beside the direction signs: a dot on a short line.
    if let Some(Snap::Curve { .. }) = &aim.snap
        && (aim.infer.is_some() || !aim.guides.is_empty())
    {
        let count = aim.infer.is_some() as usize
            + aim
                .guides
                .iter()
                .map(|g| g.axis)
                .filter(|axis| Some(*axis) != aim.infer)
                .fold(Vec::new(), |mut seen: Vec<Infer>, axis| {
                    if !seen.contains(&axis) {
                        seen.push(axis);
                    }
                    seen
                })
                .len();
        let from = at + egui::vec2(10.0 + 18.0 * count as f32, 10.0);
        let sign = egui::Rect::from_min_size(from, egui::vec2(14.0, 14.0));
        painter.rect_stroke(sign, 2.0, mark, egui::StrokeKind::Middle);
        painter.line_segment(
            [
                sign.left_bottom() + egui::vec2(3.0, -3.0),
                sign.right_top() + egui::vec2(-3.0, 3.0),
            ],
            mark,
        );
        painter.circle_filled(sign.center(), 2.0, mark.color);
    }
}
