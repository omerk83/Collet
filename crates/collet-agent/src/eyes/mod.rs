//! The agent's eyes (R6-6): pictures of the model, the person's selection and measurements.
//!
//! Everything here is read-only: no command, no undo step. The pictures are drawn by the same
//! renderer as the window's 3D view, off screen, from the meshes of the last build. They
//! need a graphics adapter (hardware or software); without one the tool says so.

mod gpu;
mod measure;
mod section;

use collet_app_core::{DisplayBody, Session};
use collet_viewport::{BodyGeometry, Bounds, Camera, StandardView};
use glam::DVec3;
use serde_json::{Value, json};

use crate::{Image, ToolResult};

pub(crate) use measure::measure;

/// The size of a picture when the call gives none, and the limits of one.
const DEFAULT_SIZE: [u32; 2] = [800, 600];
const MIN_SIDE: u32 = 64;
const MAX_SIDE: u32 = 2048;

/// The bodies that are drawn: not hidden, of `part` if one is named.
fn shown(session: &mut Session, part: Option<&str>) -> Vec<DisplayBody> {
    session
        .display()
        .bodies
        .into_iter()
        .filter(|b| !b.hidden && part.is_none_or(|p| b.part == p))
        .collect()
}

fn size_of(arguments: &Value) -> Result<[u32; 2], ToolResult> {
    let side = |key: &str, default: u32| match arguments.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| (u64::from(MIN_SIDE)..=u64::from(MAX_SIDE)).contains(n))
            .map(|n| n as u32)
            .ok_or_else(|| {
                ToolResult::error(
                    "invalid_params",
                    format!(
                        "`{key}` must be a whole number of pixels from {MIN_SIDE} to {MAX_SIDE}"
                    ),
                )
            }),
    };
    Ok([
        side("width", DEFAULT_SIZE[0])?,
        side("height", DEFAULT_SIZE[1])?,
    ])
}

fn part_of(arguments: &Value) -> Result<Option<String>, ToolResult> {
    match arguments.get("part") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(part)) => Ok(Some(part.clone())),
        Some(_) => Err(ToolResult::error(
            "invalid_params",
            "`part` must be a part id",
        )),
    }
}

/// How the camera looks: a standard view by name, or a direction `[x, y, z]` (the way the
/// camera looks, in model space).
fn orient(camera: &mut Camera, arguments: &Value, default: &str) -> Result<String, ToolResult> {
    let bad = || {
        ToolResult::error(
            "invalid_params",
            "`view` is one of front, back, left, right, top, bottom, isometric, or a \
             direction `[x, y, z]` the camera looks along (Z is up)",
        )
    };
    match arguments.get("view").unwrap_or(&Value::Null) {
        Value::Null => {
            let view = StandardView::parse(default).ok_or_else(bad)?;
            camera.look(view);
            Ok(view.name().to_owned())
        }
        Value::String(name) => {
            let view = StandardView::parse(name).ok_or_else(bad)?;
            camera.look(view);
            Ok(view.name().to_owned())
        }
        Value::Array(direction) => {
            let numbers: Vec<f64> = direction.iter().filter_map(Value::as_f64).collect();
            let [x, y, z] = numbers[..] else {
                return Err(bad());
            };
            let forward = DVec3::new(x, y, z);
            if !forward.is_finite() || forward.length() < 1e-9 {
                return Err(bad());
            }
            camera.look_along(forward);
            Ok(format!("direction [{x}, {y}, {z}]"))
        }
        _ => Err(bad()),
    }
}

/// Draws `bodies` and gives the picture as PNG.
fn picture(
    bodies: &[BodyGeometry],
    camera: &mut Camera,
    size: [u32; 2],
) -> Result<(Image, Option<Bounds>), ToolResult> {
    let gpu = gpu::get().map_err(|e| ToolResult::error("no_graphics", e))?;
    let (png, bounds) = gpu
        .draw(bodies, camera, size)
        .map_err(|e| ToolResult::error("render_failed", e))?;
    Ok((
        Image {
            media_type: "image/png".to_owned(),
            data: png,
        },
        bounds,
    ))
}

fn box_json(bounds: Option<Bounds>) -> Value {
    bounds.map_or(
        Value::Null,
        |b| json!({"min": b.min.to_array(), "max": b.max.to_array()}),
    )
}

/// `view_picture`: the model seen from a standard view or a direction.
pub(crate) fn view_picture(session: &mut Session, arguments: &Value) -> ToolResult {
    let (size, part) = match (size_of(arguments), part_of(arguments)) {
        (Ok(size), Ok(part)) => (size, part),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    let mut camera = Camera::default();
    let view = match orient(&mut camera, arguments, "isometric") {
        Ok(view) => view,
        Err(e) => return e,
    };
    let bodies = shown(session, part.as_deref());
    if bodies.is_empty() {
        return ToolResult::error("nothing_to_show", "there is no body to draw yet");
    }
    let geometry: Vec<BodyGeometry> = bodies
        .iter()
        .map(|b| {
            BodyGeometry::of(&b.mesh)
                .with_colour(b.colour)
                .with_face_colours(b.face_colours.clone())
        })
        .collect();
    match picture(&geometry, &mut camera, size) {
        Ok((image, bounds)) => ToolResult::ok(json!({
            "view": view,
            "size": size,
            "bodies": bodies.len(),
            "bounds_mm": box_json(bounds),
            "note": "Z is up; X to the right in the Front view. The picture is attached.",
        }))
        .with_image(image),
        Err(e) => e,
    }
}

/// `section_picture`: the model cut by a plane, the part on the side the normal points to
/// taken away, seen from that side.
pub(crate) fn section_picture(session: &mut Session, arguments: &Value) -> ToolResult {
    let (size, part) = match (size_of(arguments), part_of(arguments)) {
        (Ok(size), Ok(part)) => (size, part),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    let plane = match section::Plane::parse(arguments.get("plane")) {
        Ok(plane) => plane,
        Err(e) => return ToolResult::error("invalid_params", e),
    };
    let bodies = shown(session, part.as_deref());
    if bodies.is_empty() {
        return ToolResult::error("nothing_to_show", "there is no body to draw yet");
    }
    let mut camera = Camera::default();
    // Seen from the side that was cut away, looking at the cut.
    camera.look_along(-plane.normal);
    let view = if arguments.get("view").is_some_and(|v| !v.is_null()) {
        match orient(&mut camera, arguments, "isometric") {
            Ok(view) => view,
            Err(e) => return e,
        }
    } else {
        "along the cut".to_owned()
    };
    let mut kept = 0;
    let geometry: Vec<BodyGeometry> = bodies
        .iter()
        .filter_map(|b| {
            let cut = section::cut(&b.mesh, &plane);
            (!cut.triangles.is_empty()).then(|| {
                kept += 1;
                BodyGeometry::of(&cut).with_colour(b.colour)
            })
        })
        .collect();
    if geometry.is_empty() {
        return ToolResult::error(
            "nothing_to_show",
            "the plane takes away everything: move it or turn its normal around",
        );
    }
    match picture(&geometry, &mut camera, size) {
        Ok((image, bounds)) => ToolResult::ok(json!({
            "view": view,
            "size": size,
            "bodies": kept,
            "plane": {"point": plane.point.to_array(), "normal": plane.normal.to_array()},
            "bounds_mm": box_json(bounds),
            "note": "The side the normal points to is taken away; the cut is not capped, so \
                     the inside of the far walls shows dark.",
        }))
        .with_image(image),
        Err(e) => e,
    }
}

/// `selection`: what the person has selected in the window's 3D view.
pub(crate) fn selection(items: Option<&[Value]>) -> ToolResult {
    match items {
        Some(items) => ToolResult::ok(json!({
            "count": items.len(),
            "items": items,
            "note": "`name` and `reference` are what feature inputs and `measure` take.",
        })),
        None => ToolResult::ok(json!({
            "count": 0,
            "items": [],
            "note": "No window is attached, so nobody has a selection.",
        })),
    }
}
