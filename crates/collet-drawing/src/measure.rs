//! What a dimension reads. The value comes from the model, through the view it is drawn in:
//! sizes are true sizes, distances are those seen in the view's plane.

use collet_core::FeatureId;
use collet_doc::TopoName;
use collet_kernel_api::Surface;
use collet_kernel_api::geom::P2;
use collet_naming::{Presence, resolve_face};

use crate::anchor::Anchor;
use crate::lines::{Found, Shape, ViewLines, distance};

/// A dimension on a view: what it measures and what it is attached to.
#[derive(Debug, Clone, PartialEq)]
pub enum Dimension {
    /// The length of one straight line as drawn.
    Length(Anchor),
    /// Between two lines, points or circle centres, straight across.
    Distance(Anchor, Anchor),
    /// The same, level: how far apart left to right.
    Horizontal(Anchor, Anchor),
    /// The same, upright: how far apart bottom to top.
    Vertical(Anchor, Anchor),
    /// Between two straight lines, degrees, at most 90.
    Angle(Anchor, Anchor),
    /// Of a circle, or of a cylinder by its outline or axis.
    Diameter(Anchor),
    /// Of a circle or arc, or of a cylinder by its outline or axis.
    Radius(Anchor),
    /// Of a chamfer: the slanted line, then the line its angle is read from. The value is the
    /// chamfer's extent along that line.
    Chamfer(Anchor, Anchor),
    /// How far the second is to the left or right of the first, the zero of the set.
    OrdinateX(Anchor, Anchor),
    /// How far the second is above or below the first.
    OrdinateY(Anchor, Anchor),
}

impl Dimension {
    /// The dimension a drawing file calls `kind`, holding `anchors`. `None` for a kind this
    /// version does not measure or the wrong number of anchors. A hole callout measures the
    /// diameter of its circle.
    pub fn from_kind(kind: &str, anchors: &[Anchor]) -> Option<Dimension> {
        use Dimension as D;
        Some(match (kind, anchors) {
            ("length", [a]) => D::Length(a.clone()),
            ("diameter" | "hole_callout", [a]) => D::Diameter(a.clone()),
            ("radius", [a]) => D::Radius(a.clone()),
            ("distance", [a, b]) => D::Distance(a.clone(), b.clone()),
            ("horizontal", [a, b]) => D::Horizontal(a.clone(), b.clone()),
            ("vertical", [a, b]) => D::Vertical(a.clone(), b.clone()),
            ("angle", [a, b]) => D::Angle(a.clone(), b.clone()),
            ("chamfer", [a, b]) => D::Chamfer(a.clone(), b.clone()),
            ("ordinate_x", [a, b]) => D::OrdinateX(a.clone(), b.clone()),
            ("ordinate_y", [a, b]) => D::OrdinateY(a.clone(), b.clone()),
            _ => return None,
        })
    }

    /// What the dimension is attached to.
    pub fn anchors(&self) -> Vec<&Anchor> {
        use Dimension as D;
        match self {
            D::Length(a) | D::Diameter(a) | D::Radius(a) => vec![a],
            D::Distance(a, b)
            | D::Horizontal(a, b)
            | D::Vertical(a, b)
            | D::Angle(a, b)
            | D::Chamfer(a, b)
            | D::OrdinateX(a, b)
            | D::OrdinateY(a, b) => vec![a, b],
        }
    }
}

/// A dimension read off a view.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Millimetres, or degrees for an angle.
    pub value: f64,
    /// The angle of a chamfer, degrees.
    pub angle: Option<f64>,
    /// What each anchor stands for, in the view's own millimetres. For the diameter or
    /// radius of a cylinder it is the axis.
    pub shapes: Vec<Shape>,
}

/// Why a dimension has no value to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Unreadable {
    /// What it is attached to cannot be shown; the first anchor that cannot, and why.
    Anchor(Box<(Anchor, Found)>),
    /// The length of a silhouette in a faceted view is only as close as its mesh. Ask the
    /// exact view.
    Approximate,
    /// Everything is there but the dimension makes no sense for it (lines that are no
    /// longer parallel).
    Shapes,
}

impl ViewLines<'_> {
    /// The value of `dimension` (millimetres, or degrees for an angle).
    pub fn measure(
        &self,
        dimension: &Dimension,
        presence: &dyn Fn(&FeatureId) -> Presence,
    ) -> Result<f64, Unreadable> {
        Ok(self.read(dimension, presence)?.value)
    }

    /// The value of `dimension` and the shapes it was read from, which place its lines.
    pub fn read(
        &self,
        dimension: &Dimension,
        presence: &dyn Fn(&FeatureId) -> Presence,
    ) -> Result<Reading, Unreadable> {
        let of = Of {
            lines: *self,
            presence,
        };
        read(dimension, &vec![of; dimension.anchors().len()])
    }
}

/// One anchor's body in a view, and which of its features are built.
#[derive(Clone, Copy)]
pub struct Of<'a, 'p> {
    /// The body's lines.
    pub lines: ViewLines<'a>,
    /// Which features are built.
    pub presence: &'p dyn Fn(&FeatureId) -> Presence,
}

/// The value of `dimension` whose anchors may be on different bodies of one view: `of` has
/// one entry per anchor, in order.
pub fn read(dimension: &Dimension, of: &[Of<'_, '_>]) -> Result<Reading, Unreadable> {
    use Dimension as D;
    let anchors = dimension.anchors();
    if anchors.len() != of.len() {
        return Err(Unreadable::Shapes);
    }
    let mut shapes = Vec::with_capacity(2);
    for (anchor, on) in anchors.into_iter().zip(of) {
        match on.lines.find(anchor, on.presence) {
            Found::Shown { shape, .. } => shapes.push(shape),
            missing => return Err(Unreadable::Anchor(Box::new((anchor.clone(), missing)))),
        }
    }
    let faceted = of.iter().any(|o| o.lines.view.faceted);
    if let D::Length(Anchor::Outline { .. }) | D::Chamfer(Anchor::Outline { .. }, _) = dimension
        && faceted
    {
        return Err(Unreadable::Approximate);
    }
    if let D::Diameter(a @ (Anchor::Axis(face) | Anchor::Outline { face, .. }))
    | D::Radius(a @ (Anchor::Axis(face) | Anchor::Outline { face, .. })) = dimension
    {
        let (radius, axis) = cylinder(&of[0].lines, a, face, of[0].presence)?;
        let value = match dimension {
            D::Diameter(_) => 2.0 * radius,
            _ => radius,
        };
        return Ok(Reading {
            value,
            angle: None,
            shapes: vec![axis],
        });
    }
    let broken = |a: &Anchor| Unreadable::Anchor(Box::new((a.clone(), Found::Ambiguous)));
    let mut angle = None;
    let value = match (dimension, shapes.as_slice()) {
        (
            D::Length(a),
            [
                Shape::Line {
                    from,
                    to,
                    broken: b,
                },
            ],
        ) => {
            if *b {
                return Err(broken(a));
            }
            Some(distance(*from, *to))
        }
        (D::Diameter(_), [Shape::Circle { radius, .. }]) => Some(2.0 * radius),
        (D::Radius(_), [Shape::Circle { radius, .. }]) => Some(*radius),
        (D::Distance(..), [a, b]) => between(*a, *b),
        (D::Horizontal(..) | D::OrdinateX(..), [a, b]) => apart(*a, *b, 0),
        (D::Vertical(..) | D::OrdinateY(..), [a, b]) => apart(*a, *b, 1),
        (D::Angle(..), [a, b]) => angle_between(*a, *b),
        (
            D::Chamfer(a, _),
            [
                line @ Shape::Line {
                    from,
                    to,
                    broken: b,
                },
                along,
            ],
        ) => {
            if *b {
                return Err(broken(a));
            }
            angle = angle_between(*line, *along).filter(|t| (1e-6..90.0 - 1e-6).contains(t));
            angle.map(|t| distance(*from, *to) * t.to_radians().cos())
        }
        _ => None,
    };
    Ok(Reading {
        value: value.ok_or(Unreadable::Shapes)?,
        angle,
        shapes,
    })
}

/// The unit direction of a straight line.
fn direction(shape: Shape) -> Option<P2> {
    let Shape::Line { from, to, .. } = shape else {
        return None;
    };
    let length = distance(from, to);
    (length > 0.0).then(|| [(to[0] - from[0]) / length, (to[1] - from[1]) / length])
}

/// The radius of the cylinder `face` names and its axis on the sheet.
fn cylinder(
    lines: &ViewLines<'_>,
    anchor: &Anchor,
    face: &TopoName,
    presence: &dyn Fn(&FeatureId) -> Presence,
) -> Result<(f64, Shape), Unreadable> {
    let missing = |why| Unreadable::Anchor(Box::new((anchor.clone(), why)));
    let faces = resolve_face(lines.names, face, presence).entities();
    let mut radius = None;
    for id in &faces {
        let Some(Surface::Cylinder { radius: r, .. }) = lines.topology.face(*id).map(|f| f.surface)
        else {
            return Err(Unreadable::Shapes);
        };
        if (*radius.get_or_insert(r) - r).abs() > 1e-6 {
            return Err(missing(Found::Ambiguous));
        }
    }
    match (radius, lines.axis(&faces)) {
        (Some(radius), Found::Shown { shape, .. }) => Ok((radius, shape)),
        (_, other) => Err(missing(other)),
    }
}

fn angle_between(a: Shape, b: Shape) -> Option<f64> {
    let (u, v) = (direction(a)?, direction(b)?);
    let cos = (u[0] * v[0] + u[1] * v[1]).abs().min(1.0);
    Some(cos.acos().to_degrees())
}

/// How far apart two things are across (`axis` 0) or up (1): points, centres, and lines
/// square to that way.
fn apart(a: Shape, b: Shape, axis: usize) -> Option<f64> {
    let at = |s: Shape| match s {
        Shape::Point(p) | Shape::Circle { center: p, .. } => Some(p[axis]),
        Shape::Line { from, .. } => (direction(s)?[axis].abs() < 1e-6).then_some(from[axis]),
        Shape::Curve => None,
    };
    Some((at(b)? - at(a)?).abs())
}

fn between(a: Shape, b: Shape) -> Option<f64> {
    use Shape::{Circle, Line, Point};
    let point = |s: Shape| match s {
        Point(p) => Some(p),
        Circle { center, .. } => Some(center),
        _ => None,
    };
    // How far `p` is from the endless line along `line`.
    let off = |line: Shape, p: P2| {
        let d = direction(line)?;
        let Line { from, .. } = line else {
            return None;
        };
        Some(((p[0] - from[0]) * d[1] - (p[1] - from[1]) * d[0]).abs())
    };
    match (a, b) {
        (Line { .. }, Line { from, .. }) => {
            let (u, v) = (direction(a)?, direction(b)?);
            ((u[0] * v[1] - u[1] * v[0]).abs() < 1e-6).then(|| off(a, from))?
        }
        (Line { .. }, other) => off(a, point(other)?),
        (other, Line { .. }) => off(b, point(other)?),
        (a, b) => Some(distance(point(a)?, point(b)?)),
    }
}
