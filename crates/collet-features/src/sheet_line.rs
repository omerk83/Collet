//! Bending a sheet along a line drawn on one of its faces: what the sketched bend and the jog
//! share. The material the bend takes comes out of the sheet, centred on the line, so the
//! flat pattern stays the sheet as it was drawn.

use collet_doc::{Feature, Object};
use collet_rebuild::{
    BodyRef, BoolOp, Extent, FeatureError, ModelingApi, P3, Plane, Sketch, Transform, V3,
};
use collet_sketch::{Geom, Segment};

use crate::edge_wall::drawn;
use crate::fields::{object, only, string};
use crate::sheet::{Sheet, line, region};
use collet_core::FeatureId;

/// The sketch of a `profile` key.
pub(crate) fn read_line(definition: &Object) -> Result<FeatureId, String> {
    let profile = object(definition, "profile")?;
    only(profile, &["sketch"], "profile: ")?;
    FeatureId::parse(string(profile, "sketch").map_err(|e| format!("profile.{e}"))?)
        .map_err(|e| format!("profile.sketch: {e}"))
}

/// The frame of a bend line: `x` towards the side that moves, `y` out of the face the line is
/// drawn on, and the line itself along the plane's normal.
pub(crate) struct Frame {
    pub(crate) plane: Plane,
    /// How far the sheet reaches along the line, from the origin.
    pub(crate) span: Extent,
    /// The sheet's body.
    pub(crate) body: BodyRef,
}

fn sub(a: P3, b: P3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The one line of the sketch.
fn only_line(sketch: &Sketch) -> Result<([f64; 2], [f64; 2]), FeatureError> {
    let mut lines = sketch.entities.iter().filter(|e| !e.construction);
    match (lines.next().map(|e| &e.geom), lines.next()) {
        (Some(Geom::Line { from, to }), None) => Ok((*from, *to)),
        _ => Err(FeatureError::invalid(
            "profile: draw one straight line across the sheet",
        )),
    }
}

/// Where the line of sketch `id` lies on the sheet. The part's one body is the sheet, and the
/// line is drawn on one of its faces. The side to the right of the line, seen from that face,
/// moves; `other` moves the left side instead.
pub(crate) fn frame(
    api: &mut dyn ModelingApi,
    id: &FeatureId,
    other: bool,
) -> Result<Frame, FeatureError> {
    let sketch = api.sketch(id)?;
    let (from, to) = only_line(&sketch)?;
    let plane = sketch.plane;
    let flipped = Plane {
        normal: [-plane.normal[0], -plane.normal[1], -plane.normal[2]],
        ..plane
    };
    let up = if api.material_behind(&plane) {
        plane.normal
    } else if api.material_behind(&flipped) {
        flipped.normal
    } else {
        return Err(FeatureError::invalid(
            "profile: draw the line on a flat face of the sheet",
        ));
    };
    let (a, b) = (plane.point(from, 0.0), plane.point(to, 0.0));
    let along = sub(b, a);
    let right = cross(along, up);
    let sign = if other { -1.0 } else { 1.0 };
    let x = [sign * right[0], sign * right[1], sign * right[2]];
    let cross_plane = Plane::new(a, x, cross(x, up))
        .ok_or_else(|| FeatureError::invalid("profile: the line has no length"))?;
    let [body] = api.bodies()[..] else {
        return Err(FeatureError::invalid("a sheet part has one body"));
    };
    let (low, high) = api
        .part_bounds()
        .ok_or_else(|| FeatureError::kernel("the sheet cannot be measured"))?;
    let mut span = Extent {
        from: f64::INFINITY,
        to: f64::NEG_INFINITY,
    };
    for i in 0..8 {
        let corner: P3 = std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] });
        let at = dot(sub(corner, cross_plane.origin), cross_plane.normal);
        span.from = span.from.min(at - 1.0);
        span.to = span.to.max(at + 1.0);
    }
    Ok(Frame {
        plane: cross_plane,
        span,
        body,
    })
}

/// Cuts a strip `width` wide out of the sheet along the line and puts `wall` there, moving the
/// far side by `motion`. `wall` is drawn across the line, its near end at `x = -width / 2`.
pub(crate) fn replace_strip(
    api: &mut dyn ModelingApi,
    feature: &Feature,
    frame: &Frame,
    sheet: Sheet,
    width: f64,
    wall: Vec<Segment>,
    motion: &Transform,
) -> Result<(), FeatureError> {
    let (half, low) = (width / 2.0, -sheet.thickness);
    let strip = vec![
        line("e_cuta", [-half, low], [half, low])?,
        line("e_cutb", [half, low], [half, 0.0])?,
        line("e_cutc", [half, 0.0], [-half, 0.0])?,
        line("e_cutd", [-half, 0.0], [-half, low])?,
    ];
    let sketch = drawn(feature, frame.plane);
    let before = volume(api, frame.body)?;
    let tool = api.extrude(&sketch, &[region(strip)], frame.span)?;
    let pieces = api.boolean(BoolOp::Subtract, frame.body, &tool)?;
    let [first, second] = pieces[..] else {
        return Err(FeatureError::invalid(
            "profile: the line must cross the whole sheet, with flat material to bend on both \
             sides of it",
        ));
    };
    let mut side = |body| {
        api.centre(body)
            .map(|c| dot(sub(c, frame.plane.origin), frame.plane.x))
            .ok_or_else(|| FeatureError::kernel("the sheet cannot be measured"))
    };
    let (fixed, moving) = if side(first)? < side(second)? {
        (first, second)
    } else {
        (second, first)
    };

    // The wall is as wide as the cut through the sheet: the same on both sides, or the strip
    // was not a rectangle and a bend of this kind would change the outline.
    let x = frame.plane.x;
    let back = [-x[0], -x[1], -x[2]];
    let along = frame.plane.normal;
    let near = api.end_faces(fixed, frame.plane.point([-half, 0.0], 0.0), x, along);
    let far = api.end_faces(moving, frame.plane.point([half, 0.0], 0.0), back, along);
    let removed = before - volume(api, fixed)? - volume(api, moving)?;
    let ([(from, to)], [(a, b)]) = (&near[..], &far[..]) else {
        return Err(not_square());
    };
    let (from, to) = (*from, *to);
    let strip_volume = width * sheet.thickness * (to - from);
    if (from - a).abs() > 1e-6
        || (to - b).abs() > 1e-6
        || (removed - strip_volume).abs() > 1e-6 * strip_volume.max(1.0)
    {
        return Err(not_square());
    }

    let moving = api.move_body(moving, motion)?;
    // The end faces' distances run from the line's plane, as an extrude's do.
    let made = api.extrude(&sketch, &[region(wall)], Extent { from, to })?;
    // The first piece is the sheet's body as it was; the union goes into it, so that the
    // body stays the same one for what comes later.
    let (target, other) = if fixed == first {
        (fixed, moving)
    } else {
        (moving, fixed)
    };
    let mut tools = vec![other];
    tools.extend(made);
    let joined = api.boolean(BoolOp::Union, target, &tools)?;
    if joined.len() != 1 {
        return Err(FeatureError::kernel("the bend did not join both sides"));
    }
    Ok(())
}

fn not_square() -> FeatureError {
    FeatureError::invalid(
        "profile: where the line bends the sheet, its edges must be square to the line, with no \
         hole or slot in the bend",
    )
}

fn volume(api: &mut dyn ModelingApi, body: BodyRef) -> Result<f64, FeatureError> {
    api.volume(body)
        .ok_or_else(|| FeatureError::kernel("the sheet cannot be measured"))
}
