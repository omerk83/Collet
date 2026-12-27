//! Walls bent from a straight edge of a sheet: what the edge flange and the hem share.

use collet_doc::{Feature, Selection};
use collet_rebuild::{
    BodyRef, BoolOp, Entity, Extent, FeatureError, FlatEdge, FlatSide, Freedom, ModelingApi, Plane,
    Sketch, V3,
};
use collet_sketch::Segment;

use crate::sheet::{Sheet, arc, line, region};

/// The one edge the selections stand for now.
pub(crate) fn picked(
    api: &mut dyn ModelingApi,
    selections: &[Selection],
) -> Result<(BodyRef, Entity), FeatureError> {
    let mut found = Vec::new();
    for selection in selections {
        for item in api.select(selection)?.items {
            if !matches!(item.1, Entity::Edge(_)) {
                return Err(FeatureError::invalid("edge: pick an edge"));
            }
            found.push(item);
        }
    }
    found.sort();
    found.dedup();
    match found[..] {
        [one] => Ok(one),
        [] => Err(FeatureError::lost("edge: the edge no longer exists")),
        _ => Err(FeatureError::invalid("edge: pick one edge")),
    }
}

/// Of the two faces at an edge, the sheet's face and the cut side: the cut side reaches back
/// exactly the thickness.
pub(crate) fn sides(edge: &FlatEdge, thickness: f64) -> Result<(FlatSide, FlatSide), FeatureError> {
    let cut = |side: &FlatSide| (side.reach - thickness).abs() < 1e-6;
    let [a, b] = edge.faces;
    match (cut(&a), cut(&b)) {
        (false, true) => Ok((a, b)),
        (true, false) => Ok((b, a)),
        (true, true) => Err(FeatureError::invalid(
            "edge: cannot tell the sheet's face from its side; both are as wide as the sheet is \
             thick",
        )),
        (false, false) => Err(FeatureError::invalid(format!(
            "edge: this is not an edge of the sheet; no face here is {thickness} mm wide"
        ))),
    }
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The plane across the edge: `x` points out of the sheet and `y` towards the side the flange
/// bends to. The origin is the edge's end from which its length runs along the normal.
pub(crate) fn across(edge: &FlatEdge, out: V3, up: V3) -> Result<(Plane, f64), FeatureError> {
    let along = cross(out, up);
    let run: f64 = (0..3).map(|k| (edge.to[k] - edge.from[k]) * along[k]).sum();
    let origin = if run >= 0.0 { edge.from } else { edge.to };
    let plane = Plane::new(origin, out, along)
        .ok_or_else(|| FeatureError::kernel("a face without a normal"))?;
    Ok((plane, run.abs()))
}

/// How a wall lies in the plane across its edge.
pub(crate) struct Shape {
    pub(crate) sheet: Sheet,
    pub(crate) angle: f64,
    /// Where the bend starts, from the edge (negative: inside the sheet).
    pub(crate) start: f64,
    /// The straight part after the bend.
    pub(crate) straight: f64,
    /// Bend towards the other face of the sheet.
    pub(crate) reverse: bool,
}

impl Shape {
    /// The outline: the sheet's picked face is `y = 0` and its material `-t <= y <= 0`.
    pub(crate) fn outline(&self) -> Result<Vec<Segment>, FeatureError> {
        let Sheet {
            thickness, radius, ..
        } = self.sheet;
        let outer = radius + thickness;
        let (sin, cos) = self.angle.sin_cos();
        let x0 = self.start;
        // Reversed, the picture is mirrored about the middle of the sheet.
        let at = |x: f64, y: f64| {
            if self.reverse {
                [x, -thickness - y]
            } else {
                [x, y]
            }
        };
        let around = |r: f64| (x0 + r * sin, radius - r * cos);
        let along = |(x, y): (f64, f64)| (x + self.straight * cos, y + self.straight * sin);
        let (ix, iy) = around(radius);
        let (ox, oy) = around(outer);
        let (ex, ey) = along((ix, iy));
        let (fx, fy) = along((ox, oy));
        let ccw = !self.reverse;
        let center = at(x0, radius);
        let mut segments = vec![
            arc("e_inbend", center, at(x0, 0.0), at(ix, iy), ccw)?,
            line("e_in", at(ix, iy), at(ex, ey))?,
            line("e_end", at(ex, ey), at(fx, fy))?,
            line("e_out", at(fx, fy), at(ox, oy))?,
            arc("e_outbend", center, at(ox, oy), at(x0, -thickness), !ccw)?,
            line("e_root", at(x0, -thickness), at(x0, 0.0))?,
        ];
        if self.straight <= 1e-9 {
            segments.retain(|s| !["e_in", "e_out"].contains(&s.entity.as_str()));
        }
        Ok(segments)
    }

    /// What is taken off the sheet so that the wall starts inside the old edge.
    pub(crate) fn trim(&self) -> Result<Option<Vec<Segment>>, FeatureError> {
        if self.start > -1e-9 {
            return Ok(None);
        }
        let (a, b, low) = (self.start, 1.0, -self.sheet.thickness);
        Ok(Some(vec![
            line("e_trima", [a, low], [b, low])?,
            line("e_trimb", [b, low], [b, 0.0])?,
            line("e_trimc", [b, 0.0], [a, 0.0])?,
            line("e_trimd", [a, 0.0], [a, low])?,
        ]))
    }
}

/// A sketch that no sketch feature published: the features of a sheet draw their own.
pub(crate) fn drawn(feature: &Feature, plane: Plane) -> Sketch {
    Sketch {
        feature: feature.id.clone(),
        plane,
        entities: Vec::new(),
        freedom: Freedom::default(),
        space: None,
    }
}

/// Trims the sheet back if the wall starts inside the old edge, and joins the wall on.
pub(crate) fn attach(
    api: &mut dyn ModelingApi,
    sketch: &Sketch,
    shape: &Shape,
    body: BodyRef,
    run: f64,
) -> Result<(), FeatureError> {
    let extent = Extent { from: 0.0, to: run };
    let mut body = body;
    if let Some(outline) = shape.trim()? {
        let tool = api.extrude(sketch, &[region(outline)], extent)?;
        let left = api.boolean(BoolOp::Subtract, body, &tool)?;
        let [one] = left[..] else {
            return Err(FeatureError::invalid(
                "length: trimming the sheet for this wall would cut it apart; use bend outside",
            ));
        };
        body = one;
    }
    let made = api.extrude(sketch, &[region(shape.outline()?)], extent)?;
    let joined = api.boolean(BoolOp::Union, body, &made)?;
    if joined.len() != 1 {
        return Err(FeatureError::kernel("the wall did not join the sheet"));
    }
    Ok(())
}
