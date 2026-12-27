//! Dimensions as the editor sees them: what a dimension measures, its value read off the
//! solved sketch, where it is drawn, and which dimension Smart Dimension makes from what was
//! clicked.
//!
//! A dimension refers to the sketch as constraints do (`origin`, `e_a1`, `e_a1.start`). The
//! solver drives magnitudes (a distance, a radius, an angle between 0 and 180 degrees), so the
//! value measured on the solved sketch is the dimension's value; dragging uses that and never
//! evaluates an expression itself.

use collet_core::Unit;
use glam::DVec2;
use serde_json::{Value, json};

use super::geometry::{Geom, Shape};

/// The position of point reference `reference` (`origin`, `e_a1.start`, `e_a1.end`,
/// `e_a1.center`, or a point entity's id) in `shapes`.
pub fn point(shapes: &[Shape], reference: &str) -> Option<DVec2> {
    if reference == "origin" {
        return Some(DVec2::ZERO);
    }
    let (id, which) = match reference.split_once('.') {
        Some((id, which)) => (id, Some(which)),
        None => (reference, None),
    };
    let shape = shapes.iter().find(|s| s.id == id)?;
    if let Some(at) = which.and_then(|w| curve_point(&shape.geom, w)) {
        return Some(at);
    }
    match (shape.geom.clone(), which) {
        (Geom::Point(at), None) | (Geom::Text { at, .. }, None) => Some(at),
        (Geom::Line(from, _), Some("start")) | (Geom::Arc { from, .. }, Some("start")) => {
            Some(from)
        }
        (Geom::Line(_, to), Some("end")) | (Geom::Arc { to, .. }, Some("end")) => Some(to),
        (Geom::Arc { center, .. }, Some("center"))
        | (Geom::Circle { center, .. }, Some("center")) => Some(center),
        _ => None,
    }
}

/// A named point of an ellipse or a spline (`major`, `p3`, the ends of an open spline).
fn curve_point(geom: &Geom, which: &str) -> Option<DVec2> {
    match *geom {
        Geom::Ellipse {
            center,
            major,
            minor,
            ..
        } => match which {
            "start" => geom.trimmed_ends().map(|e| e[0]),
            "end" => geom.trimmed_ends().map(|e| e[1]),
            "center" => Some(center),
            "major" => Some(major),
            "minor" => Some(minor),
            _ => None,
        },
        Geom::Spline(ref points, closed, trim) => match which {
            "start" if trim.is_some() => geom.trimmed_ends().map(|e| e[0]),
            "end" if trim.is_some() => geom.trimmed_ends().map(|e| e[1]),
            "start" if !closed => points.first().copied(),
            "end" if !closed => points.last().copied(),
            _ => which
                .strip_prefix('p')
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| points.get(n.checked_sub(1)?).copied()),
        },
        _ => None,
    }
}

/// The shape of entity `id` (a whole entity, not a point of one).
pub fn entity(shapes: &[Shape], id: &str) -> Option<Geom> {
    if id.contains('.') {
        return None;
    }
    shapes.iter().find(|s| s.id == id).map(|s| s.geom.clone())
}

/// What a dimension measures, resolved to positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measure {
    /// The straight distance between two points (a line's length too).
    Aligned(DVec2, DVec2),
    /// The distance along X (`horizontal`) or Y between two points.
    Along(DVec2, DVec2, bool),
    /// The distance from a point to a line (taken as infinite).
    ToLine(DVec2, DVec2, DVec2),
    /// The radius of an arc or circle: its centre and radius.
    Radius(DVec2, f64),
    /// The diameter of an arc or circle.
    Diameter(DVec2, f64),
    /// The angle between two lines, from the first's direction to the second's.
    Angle([DVec2; 2], [DVec2; 2]),
    /// The gap between two circles or arcs: centre and radius of each.
    Gap(DVec2, f64, DVec2, f64),
}

/// The distance of an offset curve: from the middle of it square across to its source.
fn offset_of(shapes: &[Shape], id: &str) -> Option<Measure> {
    let shape = shapes.iter().find(|s| s.id == id)?;
    let (of, distance) = shape.follows.as_ref()?;
    let source = shapes.iter().find(|s| &s.id == of)?.geom.polyline();
    let curve = shape.geom.polyline();
    let at = *curve.get(curve.len() / 3)?;
    let foot = source
        .windows(2)
        .map(|w| {
            let along = w[1] - w[0];
            let t = (at - w[0]).dot(along) / along.length_squared().max(1e-18);
            w[0] + along * t.clamp(0.0, 1.0)
        })
        .min_by(|a, b| (*a - at).length().total_cmp(&(*b - at).length()))?;
    // The samples only give the direction; the length is the distance itself.
    let away = (foot - at).normalize_or(DVec2::Y);
    Some(Measure::Aligned(at + away * distance.abs(), at))
}

/// Where a gap between two circles is measured: the nearest points of the two. For
/// concentric circles that is a matter of choice, and `towards` (a direction) chooses.
fn gap_ends(ca: DVec2, ra: f64, cb: DVec2, rb: f64, towards: DVec2) -> (DVec2, DVec2) {
    let d = (cb - ca).length();
    if d < 1e-9 {
        let u = towards.normalize_or(DVec2::X);
        return (ca + u * ra, cb + u * rb);
    }
    let u = (cb - ca) / d;
    if d < (ra - rb).abs() {
        // One inside the other: along the line of centres, away from the bigger one's centre.
        let (big, small, rbig, rsmall) = if ra > rb {
            (ca, cb, ra, rb)
        } else {
            (cb, ca, rb, ra)
        };
        let u = (small - big) / d;
        (big + u * rbig, small + u * rsmall)
    } else {
        (ca + u * ra, cb - u * rb)
    }
}

fn round(geom: Geom) -> Option<(DVec2, f64)> {
    match geom {
        Geom::Circle { center, radius } => Some((center, radius)),
        Geom::Arc { center, from, .. } => Some((center, (from - center).length())),
        _ => None,
    }
}

fn round_of(shapes: &[Shape], id: &str) -> Option<(DVec2, f64)> {
    round(entity(shapes, id)?)
}

fn line(geom: Geom) -> Option<(DVec2, DVec2)> {
    match geom {
        Geom::Line(a, b) => Some((a, b)),
        _ => None,
    }
}

impl Measure {
    /// What the dimension `item` (as the sketch definition stores it) measures in `shapes`.
    pub fn of(item: &Value, shapes: &[Shape]) -> Option<Measure> {
        let refs = |key: &str| -> Option<Vec<String>> {
            let of = item.get(key)?.get("of")?.as_array()?;
            of.iter().map(|r| r.as_str().map(str::to_owned)).collect()
        };
        if let Some(of) = refs("distance") {
            return match &of[..] {
                [one] => offset_of(shapes, one)
                    .or_else(|| line(entity(shapes, one)?).map(|(a, b)| Measure::Aligned(a, b))),
                [a, b]
                    if item["distance"]["direction"].is_null()
                        && round_of(shapes, a).is_some()
                        && round_of(shapes, b).is_some() =>
                {
                    let ((ca, ra), (cb, rb)) = (round_of(shapes, a)?, round_of(shapes, b)?);
                    Some(Measure::Gap(ca, ra, cb, rb))
                }
                [a, b] => {
                    let direction = item["distance"]["direction"].as_str();
                    if let Some(direction) = direction {
                        let horizontal = direction == "horizontal";
                        return Some(Measure::Along(
                            point(shapes, a)?,
                            point(shapes, b)?,
                            horizontal,
                        ));
                    }
                    let as_line = |r: &str| entity(shapes, r).and_then(line);
                    match (as_line(a), as_line(b)) {
                        (Some((s, e)), None) => Some(Measure::ToLine(point(shapes, b)?, s, e)),
                        (None, Some((s, e))) => Some(Measure::ToLine(point(shapes, a)?, s, e)),
                        _ => Some(Measure::Aligned(point(shapes, a)?, point(shapes, b)?)),
                    }
                }
                _ => None,
            };
        }
        for (key, diameter) in [("radius", false), ("diameter", true)] {
            if let Some(of) = refs(key) {
                let (center, radius) = round(entity(shapes, of.first()?)?)?;
                return Some(if diameter {
                    Measure::Diameter(center, radius)
                } else {
                    Measure::Radius(center, radius)
                });
            }
        }
        let of = refs("angle")?;
        let (a, b) = match &of[..] {
            [a, b] => (line(entity(shapes, a)?)?, line(entity(shapes, b)?)?),
            _ => return None,
        };
        Some(Measure::Angle([a.0, a.1], [b.0, b.1]))
    }

    /// Its value on the sketch: millimetres, or radians for an angle.
    pub fn value(&self) -> f64 {
        match *self {
            Measure::Aligned(a, b) => (b - a).length(),
            Measure::Along(a, b, true) => (b.x - a.x).abs(),
            Measure::Along(a, b, false) => (b.y - a.y).abs(),
            Measure::ToLine(p, a, b) => {
                let along = (b - a).normalize_or_zero();
                along.perp_dot(p - a).abs()
            }
            Measure::Radius(_, r) => r,
            Measure::Diameter(_, r) => 2.0 * r,
            Measure::Angle(a, b) => {
                let (u, v) = (a[1] - a[0], b[1] - b[0]);
                u.perp_dot(v).atan2(u.dot(v)).abs()
            }
            Measure::Gap(ca, ra, cb, rb) => {
                let d = (cb - ca).length();
                if d < (ra - rb).abs() {
                    (ra - rb).abs() - d
                } else {
                    (d - ra - rb).max(0.0)
                }
            }
        }
    }

    /// True for an angle.
    pub fn is_angle(&self) -> bool {
        matches!(self, Measure::Angle(..))
    }

    /// The point a placement is kept relative to, so that the dimension follows the
    /// geometry when it changes.
    pub fn anchor(&self) -> DVec2 {
        match *self {
            Measure::Aligned(a, b) | Measure::Along(a, b, _) => (a + b) / 2.0,
            Measure::ToLine(p, a, b) => (p + foot(p, a, b)) / 2.0,
            Measure::Radius(c, _) | Measure::Diameter(c, _) => c,
            Measure::Angle(a, b) => crossing(a, b).unwrap_or((a[0] + b[0]) / 2.0),
            Measure::Gap(ca, ra, cb, rb) => {
                let (a, b) = gap_ends(ca, ra, cb, rb, DVec2::X);
                (a + b) / 2.0
            }
        }
    }

    /// Where the dimension goes when nobody placed it: `gap` (millimetres) off the
    /// geometry, on the side away from `inside` (the middle of the sketch).
    pub fn default_place(&self, gap: f64, inside: DVec2) -> DVec2 {
        let away = |middle: DVec2, normal: DVec2| {
            let normal = normal.normalize_or(DVec2::Y);
            let side = if (middle - inside).dot(normal) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            middle + normal * side * gap
        };
        match *self {
            Measure::Aligned(a, b) => away((a + b) / 2.0, (b - a).perp()),
            Measure::Along(a, b, true) => away((a + b) / 2.0, DVec2::Y),
            Measure::Along(a, b, false) => away((a + b) / 2.0, DVec2::X),
            Measure::ToLine(p, a, b) => {
                let f = foot(p, a, b);
                away((p + f) / 2.0, (p - f).perp())
            }
            Measure::Radius(c, r) | Measure::Diameter(c, r) => {
                c + DVec2::new(1.0, 1.0).normalize() * (r + gap)
            }
            Measure::Gap(ca, ra, cb, rb) => {
                let (a, b) = gap_ends(ca, ra, cb, rb, DVec2::new(1.0, 1.0));
                let along = (b - a).normalize_or(DVec2::X);
                (a + b) / 2.0 + along.perp() * gap
            }
            Measure::Angle(a, b) => {
                let at = self.anchor();
                let (u, v) = (
                    (a[1] - a[0]).normalize_or_zero(),
                    (b[1] - b[0]).normalize_or_zero(),
                );
                at + (u + v).normalize_or(u.perp()) * gap * 2.0
            }
        }
    }

    /// What is drawn for the dimension placed at `place`: lines and arrow heads in sketch
    /// coordinates, and where its text goes. `px` is the size of a screen point in
    /// millimetres, so that gaps and overshoots look the same at every zoom.
    pub fn annotation(&self, place: DVec2, px: f64) -> Annotation {
        let mut drawn = Annotation {
            lines: Vec::new(),
            arrows: Vec::new(),
            text_at: place,
        };
        let gap = 3.0 * px;
        let over = 5.0 * px;
        // Extension lines from the measured points `a` and `b` out to the dimension line
        // from `da` to `db`, which has arrows at both ends and the text in its middle.
        let linear = |a: DVec2, b: DVec2, da: DVec2, db: DVec2, drawn: &mut Annotation| {
            for (from, to) in [(a, da), (b, db)] {
                let offset = to - from;
                let length = offset.length();
                if length > gap {
                    let dir = offset / length;
                    drawn
                        .lines
                        .push(vec![from + dir * gap, from + dir * (length + over)]);
                }
            }
            drawn.lines.push(vec![da, db]);
            let along = (db - da).normalize_or_zero();
            drawn.arrows.push((da, -along));
            drawn.arrows.push((db, along));
            drawn.text_at = (da + db) / 2.0;
        };
        // The dimension line of `a` to `b` pushed out along `normal` to the placement.
        let pushed = |a: DVec2, b: DVec2, normal: DVec2| {
            let normal = normal.normalize_or(DVec2::Y);
            let offset = (place - a).dot(normal) * normal;
            (a + offset, b + offset)
        };
        match *self {
            Measure::Aligned(a, b) => {
                let (da, db) = pushed(a, b, (b - a).perp());
                linear(a, b, da, db, &mut drawn);
            }
            Measure::Along(a, b, true) => {
                let (da, db) = (DVec2::new(a.x, place.y), DVec2::new(b.x, place.y));
                linear(a, b, da, db, &mut drawn);
            }
            Measure::Along(a, b, false) => {
                let (da, db) = (DVec2::new(place.x, a.y), DVec2::new(place.x, b.y));
                linear(a, b, da, db, &mut drawn);
            }
            Measure::ToLine(p, a, b) => {
                let f = foot(p, a, b);
                let (dp, df) = pushed(p, f, (p - f).perp());
                linear(p, f, dp, df, &mut drawn);
            }
            Measure::Gap(ca, ra, cb, rb) => {
                // The dimension line across the gap, out to the placement for the text.
                let (a, b) = gap_ends(ca, ra, cb, rb, place - ca);
                let along = (b - a).normalize_or(DVec2::X);
                drawn.lines.push(vec![a, b]);
                drawn.arrows.push((a, along));
                drawn.arrows.push((b, -along));
                drawn.text_at = (a + b) / 2.0 + along.perp() * (3.0 * gap);
                drawn.lines.push(vec![(a + b) / 2.0, drawn.text_at]);
            }
            Measure::Radius(c, r) => {
                let dir = (place - c).normalize_or(DVec2::X);
                let rim = c + dir * r;
                drawn.lines.push(vec![c, place]);
                drawn.arrows.push((rim, dir));
            }
            Measure::Diameter(c, r) => {
                let dir = (place - c).normalize_or(DVec2::X);
                drawn.lines.push(vec![c - dir * r, place]);
                drawn.arrows.push((c + dir * r, dir));
                drawn.arrows.push((c - dir * r, -dir));
            }
            Measure::Angle(a, b) => {
                let at = self.anchor();
                let radius = (place - at).length().max(4.0 * gap);
                let (u, v) = (
                    (a[1] - a[0]).normalize_or(DVec2::X),
                    (b[1] - b[0]).normalize_or(DVec2::Y),
                );
                // Of the sector between the two directions and the one opposite it (the same
                // angle), the one nearer to where the pointer put it.
                let towards = (place - at).normalize_or(u + v);
                let (u, v) = if (u + v).dot(towards) >= 0.0 {
                    (u, v)
                } else {
                    (-u, -v)
                };
                let start = u.to_angle();
                let sweep = u.perp_dot(v).atan2(u.dot(v));
                let steps = 24;
                let arc: Vec<DVec2> = (0..=steps)
                    .map(|i| {
                        let t = start + sweep * f64::from(i) / f64::from(steps);
                        at + DVec2::from_angle(t) * radius
                    })
                    .collect();
                if let (Some(first), Some(last)) = (arc.first(), arc.last()) {
                    let turn = sweep.signum();
                    drawn.arrows.push((*first, -u.perp() * turn));
                    drawn.arrows.push((*last, v.perp() * turn));
                }
                // Extension lines along the two lines out to the arc.
                for (line, dir) in [(a, u), (b, v)] {
                    let ends = [line[0] - at, line[1] - at];
                    let reach = ends.iter().map(|e| e.dot(dir)).fold(0.0_f64, f64::max);
                    if radius > reach + gap {
                        drawn
                            .lines
                            .push(vec![at + dir * (reach + gap), at + dir * (radius + over)]);
                    }
                }
                drawn.text_at = at + DVec2::from_angle(start + sweep / 2.0) * (radius + 3.0 * gap);
                drawn.lines.push(arc);
            }
        }
        drawn
    }
}

/// What a dimension looks like, in sketch coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    /// Lines and arcs, as polylines.
    pub lines: Vec<Vec<DVec2>>,
    /// Arrow heads: the tip and the direction it points.
    pub arrows: Vec<(DVec2, DVec2)>,
    /// The middle of the text.
    pub text_at: DVec2,
}

/// The foot of the perpendicular from `p` to the line through `a` and `b`.
fn foot(p: DVec2, a: DVec2, b: DVec2) -> DVec2 {
    let along = b - a;
    if along.length_squared() < 1e-24 {
        return a;
    }
    a + along * ((p - a).dot(along) / along.length_squared())
}

/// Where the lines through `a` and `b` cross; `None` if they are parallel.
fn crossing(a: [DVec2; 2], b: [DVec2; 2]) -> Option<DVec2> {
    let (u, v) = (a[1] - a[0], b[1] - b[0]);
    let det = u.perp_dot(v);
    if det.abs() < 1e-12 * u.length() * v.length() {
        return None;
    }
    let t = (b[0] - a[0]).perp_dot(v) / det;
    Some(a[0] + u * t)
}

/// A number as a dimension shows it: up to two decimals, no tail of zeros.
pub fn number(x: f64) -> String {
    let text = format!("{x:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// A length of `mm` millimetres as `unit` shows it, to about a hundredth of a millimetre.
pub fn length(mm: f64, unit: Unit) -> String {
    let x = mm / unit.scale();
    let decimals = match unit {
        Unit::Um => 0,
        Unit::Cm => 3,
        Unit::In => 4,
        Unit::Ft => 5,
        Unit::M => 5,
        _ => 2,
    };
    let text = format!("{x:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// The text on a dimension, from its value on the sketch, in the document's `unit`.
pub fn label(measure: &Measure, unit: Unit) -> String {
    let value = measure.value();
    let shown = || length(value, unit);
    match measure {
        Measure::Radius(..) => format!("R{}", shown()),
        // U+00D8, in egui's bundled fonts.
        Measure::Diameter(..) => format!("\u{d8}{}", shown()),
        Measure::Angle(..) => format!("{}\u{b0}", number(value.to_degrees())),
        _ => shown(),
    }
}

/// The value field's first text: the measured value with its unit.
pub fn typed(measure: &Measure, unit: Unit) -> String {
    if measure.is_angle() {
        format!("{} deg", number(measure.value().to_degrees()))
    } else {
        format!("{} {}", length(measure.value(), unit), unit.symbol())
    }
}

/// How a thing clicked with Smart Dimension counts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Point,
    Line(DVec2, DVec2),
    Round(bool),
}

fn kind(shapes: &[Shape], reference: &str) -> Option<Kind> {
    if reference == "origin" || reference.contains('.') {
        return point(shapes, reference).map(|_| Kind::Point);
    }
    match entity(shapes, reference)? {
        Geom::Point(_) | Geom::Text { .. } => Some(Kind::Point),
        Geom::Line(a, b) => Some(Kind::Line(a, b)),
        Geom::Arc { .. } => Some(Kind::Round(true)),
        Geom::Circle { .. } => Some(Kind::Round(false)),
        // Dimension their points, not the curve.
        Geom::Ellipse { .. } | Geom::Spline(..) => None,
    }
}

/// True if Smart Dimension has what it needs from `picks` and should place a dimension
/// rather than take another pick.
pub fn complete(picks: &[String], shapes: &[Shape]) -> bool {
    match picks {
        [one] => !matches!(kind(shapes, one), Some(Kind::Point) | None),
        [_, _] => true,
        _ => false,
    }
}

/// How a distance between two points, or along a line, is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orient {
    /// Straight from one to the other.
    Aligned,
    /// Along X.
    Horizontal,
    /// Along Y.
    Vertical,
}

impl Orient {
    /// Its word, for messages.
    pub fn word(self) -> &'static str {
        match self {
            Orient::Aligned => "aligned",
            Orient::Horizontal => "horizontal",
            Orient::Vertical => "vertical",
        }
    }
}

/// The type SolidWorks gives a distance between `pa` and `pb` dimensioned at `place`: beside
/// the two points it is vertical, above or below them horizontal, anywhere else aligned.
pub fn orient_at(pa: DVec2, pb: DVec2, place: DVec2) -> Orient {
    let (lo, hi) = (pa.min(pb), pa.max(pb));
    let within_x = (lo.x..=hi.x).contains(&place.x);
    let within_y = (lo.y..=hi.y).contains(&place.y);
    match (within_x, within_y) {
        (true, false) => Orient::Horizontal,
        (false, true) => Orient::Vertical,
        _ => Orient::Aligned,
    }
}

/// The two points a pick stands for when its dimension may be horizontal, vertical or
/// aligned: a line's ends, or two points (a circle or arc counts by its centre). `None` for
/// everything else, which has one type only.
pub fn between(picks: &[String], shapes: &[Shape]) -> Option<(String, String)> {
    let center = |r: &String| format!("{r}.center");
    let as_point = |r: &String| match kind(shapes, r)? {
        Kind::Round(_) => Some(center(r)),
        Kind::Point => Some(r.clone()),
        Kind::Line(..) => None,
    };
    match picks {
        [one] => match kind(shapes, one)? {
            Kind::Line(..) => Some((format!("{one}.start"), format!("{one}.end"))),
            _ => None,
        },
        // Two circles about one centre have no distance between centres to measure: what
        // there is to dimension is the gap between them.
        [a, b] if concentric(a, b, shapes) => None,
        [a, b] => Some((as_point(a)?, as_point(b)?)),
        _ => None,
    }
}

/// True if `a` and `b` are circles or arcs about one centre.
fn concentric(a: &str, b: &str, shapes: &[Shape]) -> bool {
    match (round_of(shapes, a), round_of(shapes, b)) {
        (Some((ca, _)), Some((cb, _))) => (ca - cb).length() < 1e-9,
        _ => false,
    }
}

/// The dimension Smart Dimension makes from what was clicked, placed at `place` (which
/// chooses horizontal, vertical or aligned for a line or two points, as SolidWorks does,
/// unless `lock` fixes the type), without its value. `None` if the picks do not make one.
pub fn propose(
    picks: &[String],
    shapes: &[Shape],
    place: DVec2,
    lock: Option<Orient>,
) -> Option<Value> {
    let center = |r: &str| format!("{r}.center");
    if let Some((p, q)) = between(picks, shapes) {
        let (pa, pb) = (point(shapes, &p)?, point(shapes, &q)?);
        let orient = lock.unwrap_or_else(|| orient_at(pa, pb, place));
        let mut distance = json!({"of": [p, q]});
        match (picks, orient) {
            // A line along the way it is measured keeps the plain form: its length.
            ([one], Orient::Aligned) => distance = json!({"of": [one]}),
            ([one], Orient::Horizontal) if (pb.y - pa.y).abs() < 1e-9 => {
                distance = json!({"of": [one]});
            }
            ([one], Orient::Vertical) if (pb.x - pa.x).abs() < 1e-9 => {
                distance = json!({"of": [one]});
            }
            (_, Orient::Horizontal) => distance["direction"] = json!("horizontal"),
            (_, Orient::Vertical) => distance["direction"] = json!("vertical"),
            (_, Orient::Aligned) => {}
        }
        return Some(json!({ "distance": distance }));
    }
    match picks {
        [one] => match kind(shapes, one)? {
            Kind::Round(true) => Some(json!({"radius": {"of": [one]}})),
            Kind::Round(false) => Some(json!({"diameter": {"of": [one]}})),
            Kind::Line(..) | Kind::Point => None,
        },
        [a, b] => {
            let (ka, kb) = (kind(shapes, a)?, kind(shapes, b)?);
            let as_point = |r: &String, k: Kind| match k {
                Kind::Round(_) => Some(center(r)),
                Kind::Point => Some(r.clone()),
                Kind::Line(..) => None,
            };
            match (ka, kb) {
                (Kind::Line(a0, a1), Kind::Line(b0, b1)) => {
                    let (u, v) = ((a1 - a0).normalize_or_zero(), (b1 - b0).normalize_or_zero());
                    if u.perp_dot(v).abs() < 1e-6 {
                        Some(json!({"distance": {"of": [a, format!("{b}.start")]}}))
                    } else {
                        Some(json!({"angle": {"of": [a, b]}}))
                    }
                }
                (Kind::Line(..), other) => {
                    Some(json!({"distance": {"of": [a, as_point(b, other)?]}}))
                }
                (other, Kind::Line(..)) => {
                    Some(json!({"distance": {"of": [b, as_point(a, other)?]}}))
                }
                (Kind::Round(_), Kind::Round(_)) if concentric(a, b, shapes) => {
                    Some(json!({"distance": {"of": [a, b]}}))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The type a dimension of `picks` placed at `place` would have now, if its type can be
/// locked (a line, or two points).
pub fn orient_now(picks: &[String], shapes: &[Shape], place: DVec2) -> Option<Orient> {
    let (p, q) = between(picks, shapes)?;
    Some(orient_at(point(shapes, &p)?, point(shapes, &q)?, place))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(id: &str, geom: Geom) -> Shape {
        Shape {
            id: id.to_owned(),
            geom,
            construction: false,
            reference: false,
            follows: None,
        }
    }

    fn sketch() -> Vec<Shape> {
        vec![
            shape("e_a", Geom::Line(DVec2::ZERO, DVec2::new(30.0, 0.0))),
            shape(
                "e_b",
                Geom::Line(DVec2::new(30.0, 0.0), DVec2::new(30.0, 20.0)),
            ),
            shape(
                "e_c",
                Geom::Circle {
                    center: DVec2::new(10.0, 10.0),
                    radius: 4.0,
                },
            ),
            shape(
                "e_d",
                Geom::Line(DVec2::new(0.0, 20.0), DVec2::new(30.0, 20.0)),
            ),
            shape("e_p", Geom::Point(DVec2::new(5.0, 25.0))),
        ]
    }

    fn measured(dimension: Value) -> f64 {
        Measure::of(&dimension, &sketch())
            .expect("measures")
            .value()
    }

    /// Bug report #2: two circles about one centre, 10 and 12 mm across.
    fn rings() -> Vec<Shape> {
        let ring = |id: &str, radius: f64| {
            shape(
                id,
                Geom::Circle {
                    center: DVec2::new(3.0, 4.0),
                    radius,
                },
            )
        };
        vec![ring("e_in", 5.0), ring("e_out", 6.0)]
    }

    #[test]
    fn concentric_circles_are_dimensioned_by_the_gap_between_them() {
        let shapes = rings();
        let picks = vec!["e_in".to_owned(), "e_out".to_owned()];
        assert!(complete(&picks, &shapes));
        let made = propose(&picks, &shapes, DVec2::new(20.0, 4.0), None).expect("a dimension");
        assert_eq!(made, json!({"distance": {"of": ["e_in", "e_out"]}}));
        let measure = Measure::of(&made, &shapes).expect("measures");
        assert!((measure.value() - 1.0).abs() < 1e-12);
        let drawn = measure.annotation(DVec2::new(20.0, 4.0), 0.1);
        assert!(!drawn.lines.is_empty() && drawn.arrows.len() == 2);
    }

    #[test]
    fn circles_about_different_centres_keep_the_distance_between_centres() {
        let mut shapes = rings();
        shapes[1].geom = Geom::Circle {
            center: DVec2::new(10.0, 4.0),
            radius: 6.0,
        };
        let picks = vec!["e_in".to_owned(), "e_out".to_owned()];
        let made = propose(&picks, &shapes, DVec2::new(5.0, 20.0), None).expect("a dimension");
        assert_eq!(
            made["distance"]["of"],
            json!(["e_in.center", "e_out.center"])
        );
    }

    #[test]
    fn values_are_read_off_the_sketch_as_the_solver_drives_them() {
        assert_eq!(measured(json!({"distance": {"of": ["e_a"]}})), 30.0);
        assert_eq!(
            measured(json!({"distance": {"of": ["origin", "e_b.end"]}})),
            (30f64 * 30.0 + 400.0).sqrt()
        );
        assert_eq!(
            measured(json!({"distance": {"of": ["e_b.end", "origin"], "direction": "horizontal"}})),
            30.0
        );
        assert_eq!(measured(json!({"distance": {"of": ["e_a", "e_p"]}})), 25.0);
        assert_eq!(measured(json!({"radius": {"of": ["e_c"]}})), 4.0);
        assert_eq!(measured(json!({"diameter": {"of": ["e_c"]}})), 8.0);
        let angle = measured(json!({"angle": {"of": ["e_a", "e_b"]}}));
        assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn smart_dimension_makes_what_solidworks_makes() {
        let shapes = sketch();
        let at = DVec2::new(15.0, -8.0);
        let make = |picks: &[&str], place: DVec2| {
            let picks: Vec<String> = picks.iter().map(|p| (*p).to_owned()).collect();
            propose(&picks, &shapes, place, None)
        };
        assert_eq!(
            make(&["e_a"], at),
            Some(json!({"distance": {"of": ["e_a"]}}))
        );
        assert_eq!(
            make(&["e_c"], at),
            Some(json!({"diameter": {"of": ["e_c"]}}))
        );
        assert_eq!(
            make(&["e_a", "e_b"], at),
            Some(json!({"angle": {"of": ["e_a", "e_b"]}}))
        );
        assert_eq!(
            make(&["e_a", "e_d"], at),
            Some(json!({"distance": {"of": ["e_a", "e_d.start"]}}))
        );
        assert_eq!(
            make(&["e_c", "e_a"], at),
            Some(json!({"distance": {"of": ["e_a", "e_c.center"]}}))
        );
        // Two points: below them horizontal, beside them vertical, else aligned.
        let two = ["origin", "e_b.end"];
        assert_eq!(
            make(&two, at)
                .expect("a distance")
                .pointer("/distance/direction"),
            Some(&json!("horizontal"))
        );
        assert_eq!(
            make(&two, DVec2::new(40.0, 10.0))
                .expect("a distance")
                .pointer("/distance/direction"),
            Some(&json!("vertical"))
        );
        assert_eq!(
            make(&two, DVec2::new(40.0, 30.0)),
            Some(json!({"distance": {"of": ["origin", "e_b.end"]}}))
        );
        assert_eq!(make(&["origin"], at), None);
        assert!(!complete(&["origin".to_owned()], &shapes));
        assert!(complete(&["e_a".to_owned()], &shapes));
    }

    #[test]
    fn a_dimension_is_drawn_where_it_was_placed() {
        let line = Measure::Aligned(DVec2::ZERO, DVec2::new(30.0, 0.0));
        let drawn = line.annotation(DVec2::new(12.0, -10.0), 0.1);
        // Dimension line at the placement's offset, text in its middle.
        assert!(
            drawn
                .lines
                .contains(&vec![DVec2::new(0.0, -10.0), DVec2::new(30.0, -10.0)])
        );
        assert_eq!(drawn.text_at, DVec2::new(15.0, -10.0));
        assert_eq!(drawn.arrows.len(), 2);
        // Placed away from the middle of the sketch by default.
        let place = line.default_place(5.0, DVec2::new(15.0, 10.0));
        assert_eq!(place, DVec2::new(15.0, -5.0));
        assert_eq!(
            label(&Measure::Diameter(DVec2::ZERO, 2.5), Unit::Mm),
            "\u{d8}5"
        );
        assert_eq!(typed(&line, Unit::Mm), "30 mm");
        let angle = Measure::Angle([DVec2::ZERO, DVec2::X], [DVec2::ZERO, DVec2::new(1.0, 1.0)]);
        assert_eq!(label(&angle, Unit::Mm), "45\u{b0}");
        assert_eq!(angle.anchor(), DVec2::ZERO);
    }
}
