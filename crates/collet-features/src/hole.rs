//! `builtin/hole`: holes at the points of a sketch (R10-11, task 11-3).
//!
//! ```json
//! {"points": {"sketch": "f_p"}, "kind": "counterbore", "size": "M6", "end": "through"}
//! ```
//!
//! Every point of the sketch is a hole. `kind` is `simple` (clearance hole), `counterbore`
//! (for a socket head screw), `countersink` (for a flat head screw), `tapped` (drilled at
//! the tap size; `thread: yes` also cuts the right-hand thread, to `thread_depth` or the whole
//! hole, and without it the size stays on the feature for the drawings)
//! or `pem` (the sheet hole for a self-clinching nut). `size` is M2 to M12, an inch size
//! `#2-56` to `1/2-13`, or `custom`, which takes `diameter` (and `bore_diameter` with
//! `bore_depth`, or `sink_diameter` with `sink_angle`).
//!
//! `fit` (`close`, `normal`, `loose`) sizes a clearance hole. `near_sink` and `far_sink`
//! (diameters, with `near_sink_angle` and `far_sink_angle`, 90 degrees if left out) add a
//! countersink where the hole enters and, for a through or up to next hole, where it leaves.
//!
//! `end` is `through` (the default, past the whole part), `up_to_next` (through the first
//! wall the hole meets and no further), `blind` with `depth`, `up_to_surface` (stops at the
//! plane of `to`, a list of one datum, plane feature or planar face, parallel to the sketch
//! and ahead of it) or `offset_from_surface` (stops `offset` short of it; negative goes past
//! it). Holes go into the material, against the sketch plane's normal, `flip: yes` reverses
//! that.
//!
//! For blind holes `point` adds the drill point below the depth: `flat` (the default, so old
//! files build as before), `118` or `135` degrees.
//!
//! For 3D printing: `teardrop: yes` gives a hole a 45 degree roof towards the print's up
//! direction, so it prints without support. `teardrop_up` names that direction (`+z` when
//! left out, or `-z`, `+x`, `-x`, `+y`, `-y`); a hole along it stays round. `teardrop_edge`
//! (a list of one straight edge) gives the direction instead, `teardrop_up` choosing which
//! way along it, and `teardrop_angle` turns the roof about the hole. `recess` (a length, counterbore only) sinks the
//! counterbore that much deeper and leaves it open. `plug` (a length, counterbore only) sinks the
//! counterbore that much deeper and makes a separate plug body to hide the screw head,
//! `plug_fit` (default 0.1 mm) smaller in radius than the counterbore. With `plug_closed`
//! `yes` there is no plug: the top `plug` of the counterbore is not cut, which leaves the
//! screw head in a closed pocket (to drop the screw in while a print is paused).
//!
//! Each round hole is a revolved cut; its faces are named after the point it sits at.
//!
//! `overrides` edits single holes: an object keyed by the point's entity id, each value with
//! any of the settings above except `points` and `flip` (those replace the feature's own for
//! that hole) and `skip: "yes"` (no hole at that point). A key that names no point of the
//! sketch any more is ignored with a warning, so the sketch can change under it.

use std::collections::BTreeMap;

use collet_core::EntityId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{BodyRef, Extent, FeatureError, FeatureKind, Freedom, ModelingApi, Param};
use collet_rebuild::{ParamKind, Plane, Sketch};
use collet_sketch::{Entity, Geom, P2, regions};
use serde_json::Value;

use crate::extrude::{combine, read_profile, read_to, up_to};
use crate::fields::{choice, expression, only, ordered};
use crate::plane::Base;
use crate::plane::line;
use crate::thread::{Groove, coarse_pitch, groove_tool};

mod callout;
mod sizes;

pub use callout::{HoleFacts, hole_facts};
pub use sizes::{HoleDims, hole_dims};

use sizes::{CUSTOM, FITS, Size, clearance, find, nominal, pitch, size_names};

/// The hole feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hole;

const KEYS: [&str; 31] = [
    "points",
    "kind",
    "size",
    "end",
    "depth",
    "to",
    "offset",
    "point",
    "diameter",
    "bore_diameter",
    "bore_depth",
    "sink_diameter",
    "sink_angle",
    "teardrop",
    "teardrop_up",
    "teardrop_edge",
    "teardrop_angle",
    "recess",
    "plug",
    "plug_fit",
    "plug_closed",
    "thread",
    "thread_depth",
    "flip",
    "fit",
    "near_sink",
    "near_sink_angle",
    "far_sink",
    "far_sink_angle",
    "overrides",
    "skip",
];
const KINDS: [&str; 5] = ["simple", "counterbore", "countersink", "tapped", "pem"];
const ENDS: [&str; 5] = [
    "through",
    "up_to_next",
    "blind",
    "up_to_surface",
    "offset_from_surface",
];
const POINTS: [&str; 3] = ["flat", "118", "135"];
const YES_NO: [&str; 2] = ["no", "yes"];
const UPS: [&str; 6] = ["+z", "-z", "+x", "-x", "+y", "-y"];

/// How far a hole starts above the face, so its cut leaves no sliver on the face.
const LEAD: f64 = 1.0;

/// How far past the sketch the material a hole is meant to meet must reach, so that a face
/// lying on the sketch does not count.
const TOUCH: f64 = 1e-3;

/// The radius gap of a plug in its counterbore when none is given.
const PLUG_FIT: &str = "0.1 mm";

/// What one hole is: the feature's own settings, or those with an override laid over them.
#[derive(Clone)]
struct Spec {
    kind: String,
    /// The table row; `None` for a custom size.
    size: Option<&'static Size>,
    end: String,
    depth: Option<String>,
    to: Option<Base>,
    offset: Option<String>,
    point: String,
    diameter: Option<String>,
    bore_diameter: Option<String>,
    bore_depth: Option<String>,
    sink_diameter: Option<String>,
    sink_angle: Option<String>,
    teardrop: bool,
    teardrop_up: String,
    /// A straight edge the roof points along, instead of `teardrop_up`.
    teardrop_edge: Option<Selection>,
    /// Turns the roof about the hole from that direction.
    teardrop_angle: Option<String>,
    /// Sinks the counterbore this much deeper, open and with no plug.
    recess: Option<String>,
    plug: Option<String>,
    plug_fit: Option<String>,
    /// Leave the plug's room uncut, so that the pocket is closed.
    plug_closed: bool,
    /// Cut the thread of a tapped hole.
    thread: bool,
    thread_depth: Option<String>,
    fit: String,
    /// The countersink where the hole enters: its diameter and included angle.
    near_sink: Option<String>,
    near_sink_angle: Option<String>,
    /// The countersink where the hole leaves the part.
    far_sink: Option<String>,
    far_sink_angle: Option<String>,
}

struct Definition {
    points: crate::extrude::ProfileChoice,
    spec: Spec,
    overrides: BTreeMap<String, (Spec, bool)>,
    flip: bool,
}

/// Reads the hole settings in `object`; what it leaves out is taken from `base`, or from the
/// defaults when there is none. `at` prefixes error messages.
fn read_spec(object: &Object, base: Option<&Spec>, at: &str) -> Result<Spec, String> {
    let e = |m: String| format!("{at}{m}");
    let text = |key: &str, inherited: fn(&Spec) -> &Option<String>| {
        if object.contains_key(key) {
            expression(object, key).map(Some).map_err(e)
        } else {
            Ok(base.and_then(|b| inherited(b).clone()))
        }
    };
    let word = |key: &str, allowed: &[&'static str], default: &str| {
        let default = allowed.iter().find(|a| **a == default).copied();
        choice(object, key, allowed, default.unwrap_or(allowed[0]))
            .map(str::to_owned)
            .map_err(e)
    };
    let names = size_names();
    let size_default = base.map_or("M6", |b| b.size.map_or(CUSTOM, |s| s.name));
    let spec = Spec {
        kind: word("kind", &KINDS, base.map_or("simple", |b| &b.kind))?,
        size: find(&word("size", &names, size_default)?),
        end: word("end", &ENDS, base.map_or("through", |b| &b.end))?,
        depth: text("depth", |b| &b.depth)?,
        to: if object.contains_key("to") {
            read_to(object).map_err(e)?
        } else {
            base.and_then(|b| b.to.clone())
        },
        offset: text("offset", |b| &b.offset)?,
        point: word("point", &POINTS, base.map_or("flat", |b| &b.point))?,
        diameter: text("diameter", |b| &b.diameter)?,
        bore_diameter: text("bore_diameter", |b| &b.bore_diameter)?,
        bore_depth: text("bore_depth", |b| &b.bore_depth)?,
        sink_diameter: text("sink_diameter", |b| &b.sink_diameter)?,
        sink_angle: text("sink_angle", |b| &b.sink_angle)?,
        teardrop: word(
            "teardrop",
            &YES_NO,
            YES_NO[usize::from(base.is_some_and(|b| b.teardrop))],
        )? == "yes",
        teardrop_up: word("teardrop_up", &UPS, base.map_or(UPS[0], |b| &b.teardrop_up))?,
        teardrop_edge: match object.get("teardrop_edge") {
            None => base.and_then(|b| b.teardrop_edge.clone()),
            Some(Value::Array(list)) if list.len() == 1 => Some(
                Selection::from_json(&list[0]).map_err(|m| e(format!("teardrop_edge[0]: {m}")))?,
            ),
            Some(Value::Array(list)) if list.is_empty() => None,
            Some(_) => return Err(e("teardrop_edge: expected a list of one edge".to_owned())),
        },
        teardrop_angle: text("teardrop_angle", |b| &b.teardrop_angle)?,
        recess: text("recess", |b| &b.recess)?,
        plug: text("plug", |b| &b.plug)?,
        plug_fit: text("plug_fit", |b| &b.plug_fit)?,
        plug_closed: word(
            "plug_closed",
            &YES_NO,
            YES_NO[usize::from(base.is_some_and(|b| b.plug_closed))],
        )? == "yes",
        thread: word(
            "thread",
            &YES_NO,
            YES_NO[usize::from(base.is_some_and(|b| b.thread))],
        )? == "yes",
        thread_depth: text("thread_depth", |b| &b.thread_depth)?,
        fit: word("fit", &FITS, base.map_or("normal", |b| &b.fit))?,
        near_sink: text("near_sink", |b| &b.near_sink)?,
        near_sink_angle: text("near_sink_angle", |b| &b.near_sink_angle)?,
        far_sink: text("far_sink", |b| &b.far_sink)?,
        far_sink_angle: text("far_sink_angle", |b| &b.far_sink_angle)?,
    };
    let need = |missing: bool, what: &str| {
        if missing {
            Err(format!("{at}{what}"))
        } else {
            Ok(())
        }
    };
    need(
        spec.end == "blind" && spec.depth.is_none(),
        "depth: a blind hole needs a depth",
    )?;
    if matches!(spec.end.as_str(), "up_to_surface" | "offset_from_surface") && spec.to.is_none() {
        return Err(format!(
            "{at}to: {} needs a plane or planar face to stop at",
            spec.end
        ));
    }
    match spec.size {
        None => {
            need(
                spec.kind == "pem",
                "size: a PEM hole needs a screw size, not custom",
            )?;
            need(
                spec.diameter.is_none(),
                "diameter: a custom hole needs a diameter",
            )?;
            need(
                spec.kind == "counterbore"
                    && (spec.bore_diameter.is_none() || spec.bore_depth.is_none()),
                "bore_diameter, bore_depth: a custom counterbore needs both",
            )?;
            need(
                spec.kind == "countersink" && spec.sink_diameter.is_none(),
                "sink_diameter: a custom countersink needs a diameter",
            )?;
        }
        Some(size) => {
            if spec.kind == "pem" && size.pem.is_none() {
                return Err(format!("{at}size: there is no PEM nut in {}", size.name));
            }
        }
    }
    Ok(spec)
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS[..KEYS.len() - 1], "")?;
    let mut one = Object::new();
    if let Some(points) = definition.get("points") {
        one.insert("profile".to_owned(), points.clone());
    }
    let points = read_profile(&one).map_err(|e| e.replace("profile", "points"))?;
    let mut top = definition.clone();
    top.remove("overrides");
    top.remove("flip");
    top.remove("points");
    let spec = read_spec(&top, None, "")?;
    let mut overrides = BTreeMap::new();
    match definition.get("overrides") {
        None => {}
        Some(Value::Object(map)) => {
            for (id, value) in map {
                let at = format!("overrides.{id}: ");
                let Value::Object(object) = value else {
                    return Err(format!("{at}expected an object"));
                };
                // The settings of one hole: every key but the feature's own three.
                let allowed: Vec<&str> = KEYS
                    .iter()
                    .copied()
                    .filter(|k| !matches!(*k, "points" | "flip" | "overrides"))
                    .collect();
                only(object, &allowed, &at)?;
                let skip =
                    choice(object, "skip", &YES_NO, "no").map_err(|e| format!("{at}{e}"))? == "yes";
                let mut rest = object.clone();
                rest.remove("skip");
                overrides.insert(id.clone(), (read_spec(&rest, Some(&spec), &at)?, skip));
            }
        }
        Some(_) => return Err("overrides: expected an object keyed by point id".to_owned()),
    }
    Ok(Definition {
        points,
        spec,
        overrides,
        flip: choice(definition, "flip", &YES_NO, "no")? == "yes",
    })
}

/// The thread of one tapped hole, as written.
pub struct TappedHole {
    /// The radius of the hole itself: the tap size, or the custom diameter as written.
    pub radius: Result<f64, String>,
    /// The nominal radius and pitch of a standard size.
    pub nominal: Option<(f64, f64)>,
    /// How far the thread goes, as written.
    pub depth: Option<String>,
    /// True if the holes stop in the material.
    pub blind: bool,
}

/// The threads of a `builtin/hole` as written.
#[derive(Default)]
pub struct TappedHoles {
    /// Every hole without an override.
    pub most: Option<TappedHole>,
    /// The holes with settings of their own, by point id. A skipped hole is `None`.
    pub own: BTreeMap<String, Option<TappedHole>>,
}

/// The threads of a `builtin/hole` definition; none for other kinds of hole.
pub fn tapped_holes(definition: &Object) -> TappedHoles {
    let Ok(read) = read(definition) else {
        return TappedHoles::default();
    };
    let tapped = |spec: &Spec| {
        (spec.kind == "tapped").then(|| TappedHole {
            radius: match spec.size {
                Some(size) => Ok(size.tap / 2.0),
                None => Err(spec.diameter.clone().unwrap_or_default()),
            },
            nominal: spec
                .size
                .and_then(|size| nominal(size).zip(pitch(size)))
                .map(|(d, p)| (d / 2.0, p)),
            depth: spec.thread_depth.clone(),
            blind: spec.end == "blind",
        })
    };
    TappedHoles {
        most: tapped(&read.spec),
        own: read
            .overrides
            .iter()
            .map(|(id, (spec, skip))| (id.clone(), tapped(spec).filter(|_| !skip)))
            .collect(),
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The numbers of one hole, in millimetres.
struct Dims {
    /// The radius of the hole itself.
    r: f64,
    /// Counterbore radius and depth (the plug's room included).
    bore: Option<(f64, f64)>,
    /// Countersink radius and included angle in radians.
    sink: Option<(f64, f64)>,
}

fn positive(api: &mut dyn ModelingApi, key: &str, text: &str) -> Result<f64, FeatureError> {
    let value = api.length(text)?;
    if value <= 0.0 {
        return Err(FeatureError::invalid(format!(
            "{key}: must be more than zero"
        )));
    }
    Ok(value)
}

impl Spec {
    fn dims(&self, api: &mut dyn ModelingApi) -> Result<Dims, FeatureError> {
        // `read_spec` has checked that a custom size gives what its kind needs.
        let custom = |api: &mut dyn ModelingApi, key: &str, text: &Option<String>| {
            positive(api, key, text.as_deref().unwrap_or("0")).map(|d| d / 2.0)
        };
        let r = match self.size {
            None => custom(api, "diameter", &self.diameter)?,
            Some(size) => match self.kind.as_str() {
                "tapped" => size.tap / 2.0,
                "pem" => size.pem.unwrap_or(size.clearance) / 2.0,
                _ => clearance(size, &self.fit) / 2.0,
            },
        };
        let bore = if self.kind == "counterbore" {
            let (big, mut down) = match self.size {
                Some(size) => (size.bore / 2.0, size.bore_depth),
                None => (
                    custom(api, "bore_diameter", &self.bore_diameter)?,
                    positive(api, "bore_depth", self.bore_depth.as_deref().unwrap_or("0"))?,
                ),
            };
            if let Some(recess) = &self.recess {
                down += positive(api, "recess", recess)?;
            }
            if let Some(plug) = &self.plug {
                down += positive(api, "plug", plug)?;
            }
            if big <= r {
                return Err(FeatureError::invalid(
                    "bore_diameter: must be larger than the hole",
                ));
            }
            Some((big, down))
        } else {
            None
        };
        let sink = if self.kind == "countersink" {
            let (big, degrees) = match self.size {
                Some(size) => (size.sink / 2.0, size.sink_angle),
                None => (custom(api, "sink_diameter", &self.sink_diameter)?, 90.0),
            };
            let angle = match (self.size, &self.sink_angle) {
                (None, Some(text)) => api.angle(text)?,
                _ => degrees.to_radians(),
            };
            if big <= r || !(1e-3..std::f64::consts::PI - 1e-3).contains(&angle) {
                return Err(FeatureError::invalid(
                    "sink_diameter, sink_angle: the countersink must be larger than the hole and \
                     its angle between 0 and 180 degrees",
                ));
            }
            Some((big, angle))
        } else {
            None
        };
        Ok(Dims { r, bore, sink })
    }
}

/// The radius and half-angle tangent of an added countersink of diameter `text`, wider than
/// the mouth of radius `mouth` it sits on.
fn countersink(
    api: &mut dyn ModelingApi,
    key: &str,
    text: &str,
    angle: &Option<String>,
    mouth: f64,
) -> Result<(f64, f64), FeatureError> {
    let big = positive(api, key, text)? / 2.0;
    let angle = match angle {
        Some(angle) => api.angle(angle)?,
        None => std::f64::consts::FRAC_PI_2,
    };
    if big <= mouth || !(1e-3..std::f64::consts::PI - 1e-3).contains(&angle) {
        return Err(FeatureError::invalid(format!(
            "{key}: the countersink must be wider than the hole, with an angle between 0 and \
             180 degrees"
        )));
    }
    Ok((big, (angle / 2.0).tan()))
}

/// The outline of one hole in (radius, depth) coordinates, closed, ending on the axis. `tip`
/// is the included angle of a drill point below `depth`, in radians.
fn outline(dims: &Dims, depth: f64, tip: Option<f64>) -> Result<Vec<P2>, FeatureError> {
    let r = dims.r;
    let mut points = vec![[0.0, -LEAD]];
    if let Some((big, down)) = dims.bore {
        if depth <= down {
            return Err(FeatureError::invalid(format!(
                "depth: the counterbore is {down:.2} mm deep; the hole must be deeper"
            )));
        }
        points.extend([[big, -LEAD], [big, down], [r, down], [r, depth]]);
    } else if let Some((big, angle)) = dims.sink {
        let slope = (angle / 2.0).tan();
        let down = (big - r) / slope;
        if depth <= down {
            return Err(FeatureError::invalid(format!(
                "depth: the countersink is {down:.2} mm deep; the hole must be deeper"
            )));
        }
        points.extend([[big + LEAD * slope, -LEAD], [r, down], [r, depth]]);
    } else {
        points.extend([[r, -LEAD], [r, depth]]);
    }
    points.push([
        0.0,
        depth + tip.map_or(0.0, |angle| r / (angle / 2.0).tan()),
    ]);
    Ok(points)
}

/// The teardrop section of radius `r`: a circle with a 90 degree roof towards +x.
fn teardrop(r: f64) -> Vec<Geom> {
    let c = r * std::f64::consts::FRAC_1_SQRT_2;
    let apex = [r * std::f64::consts::SQRT_2, 0.0];
    vec![
        Geom::Arc {
            center: [0.0, 0.0],
            from: [c, c],
            to: [c, -c],
        },
        Geom::Line {
            from: [c, -c],
            to: apex,
        },
        Geom::Line {
            from: apex,
            to: [c, c],
        },
    ]
}

/// Where one hole goes: its centre on the sketch plane, the way in, and a direction across.
struct Place<'a> {
    feature: &'a Feature,
    id: &'a EntityId,
    origin: [f64; 3],
    axis: [f64; 3],
    across: [f64; 3],
}

impl Place<'_> {
    /// A sketch of `shapes` on the plane (`x`, `normal`) at the centre. Its entities are
    /// named after the point and a letter from `letter` on.
    fn section(
        &self,
        x: [f64; 3],
        normal: [f64; 3],
        letter: u8,
        shapes: Vec<Geom>,
    ) -> Result<(Sketch, Vec<collet_sketch::Region>), FeatureError> {
        let Some(plane) = Plane::new(self.origin, x, normal) else {
            return Err(FeatureError::invalid("a hole has no direction"));
        };
        let entities: Vec<Entity> = shapes
            .into_iter()
            .enumerate()
            .map(|(i, geom)| Entity {
                id: EntityId::parse(&format!("{}{}", self.id, (letter + i as u8) as char))
                    .expect("a point id and a letter make an id"),
                geom,
                construction: false,
                reference: None,
                follows: None,
            })
            .collect();
        let found = regions(&entities, 1e-6)
            .map_err(|e| FeatureError::invalid(format!("hole outline: {e}")))?;
        let sketch = Sketch {
            feature: self.feature.id.clone(),
            plane,
            entities,
            freedom: Freedom::default(),
            space: None,
        };
        Ok((sketch, found))
    }

    /// The solid of revolution of `outline`, about the hole's axis.
    fn turned(
        &self,
        api: &mut dyn ModelingApi,
        outline: &[P2],
        letter: u8,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let ring = (0..outline.len())
            .map(|i| Geom::Line {
                from: outline[i],
                to: outline[(i + 1) % outline.len()],
            })
            .collect();
        let (section, found) =
            self.section(self.across, cross(self.across, self.axis), letter, ring)?;
        let (first, last) = (outline[0], outline[outline.len() - 1]);
        let turn = Extent {
            from: 0.0,
            to: std::f64::consts::TAU,
        };
        api.revolve(&section, &found, [first, last], turn)
    }

    /// A teardrop prism of radius `r` from above the face down to `depth`, roof along `up`.
    fn drop(
        &self,
        api: &mut dyn ModelingApi,
        up: [f64; 3],
        r: f64,
        depth: f64,
        letter: u8,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let (section, found) = self.section(up, self.axis, letter, teardrop(r))?;
        let extent = Extent {
            from: -LEAD,
            to: depth,
        };
        api.extrude(&section, &found, extent)
    }

    /// Refuses a hole with no material ahead of it: its cutter starts a little behind the
    /// sketch, so one that points away from the part would still leave a dimple.
    fn enters(&self, api: &mut dyn ModelingApi, r: f64, depth: f64) -> Result<(), FeatureError> {
        let probe = [[0.0, TOUCH], [r, TOUCH], [r, depth], [0.0, depth]];
        let mut met = false;
        for body in self.turned(api, &probe, b'w')? {
            // A kernel that cannot tell lets the hole through.
            met |= !matches!(api.first_stretch(body, self.origin, self.axis), Ok(None));
        }
        if met {
            Ok(())
        } else {
            Err(FeatureError::invalid(format!(
                "points: the hole at {} meets nothing; reverse the direction",
                self.id
            )))
        }
    }

    /// How far along the axis a hole of radius `r` leaves the part: the first wall it meets,
    /// or the `last` one.
    fn exit(
        &self,
        api: &mut dyn ModelingApi,
        r: f64,
        long: f64,
        last: bool,
    ) -> Result<f64, FeatureError> {
        let probe = [[0.0, -LEAD], [r, -LEAD], [r, long], [0.0, long]];
        let bodies = self.turned(api, &probe, b'q')?;
        let mut passed = 0.0;
        loop {
            let origin = std::array::from_fn(|k| self.origin[k] + self.axis[k] * passed);
            let mut stretch = None;
            for body in &bodies {
                stretch = api.first_stretch(*body, origin, self.axis)?;
            }
            let Some((end, next)) = stretch else {
                return Err(FeatureError::invalid(
                    "far_sink: the hole meets nothing; reverse the direction",
                ));
            };
            match next {
                Some(next) if last => passed += next,
                _ => return Ok(passed + end),
            }
        }
    }

    /// The way the teardrop's roof points: the print direction `toward` as far as it lies
    /// across the hole, turned by `turn` radians, counter-clockwise seen from the side the
    /// hole enters. None when `toward` runs along the hole.
    fn up(&self, toward: [f64; 3], turn: f64) -> Option<[f64; 3]> {
        let along: f64 = (0..3).map(|i| toward[i] * self.axis[i]).sum();
        let across: [f64; 3] = std::array::from_fn(|i| toward[i] - along * self.axis[i]);
        let length = across.iter().map(|c| c * c).sum::<f64>().sqrt();
        (length > 0.05).then(|| {
            let up = across.map(|c| c / length);
            let side = cross(up, self.axis);
            std::array::from_fn(|i| up[i] * turn.cos() + side[i] * turn.sin())
        })
    }
}

/// The unit vector a `teardrop_up` word names.
fn axis_direction(word: &str) -> [f64; 3] {
    let sign = if word.starts_with('-') { -1.0 } else { 1.0 };
    let mut out = [0.0; 3];
    match &word[1..] {
        "x" => out[0] = sign,
        "y" => out[1] = sign,
        _ => out[2] = sign,
    }
    out
}

/// The unit direction of an edge from `from` to `to`, turned to agree with `toward`. An
/// edge has no direction of its own to rely on, so one square to `toward` points the way
/// its first component is positive.
fn along(from: [f64; 3], to: [f64; 3], toward: [f64; 3]) -> [f64; 3] {
    let step: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let length = step
        .iter()
        .map(|c| c * c)
        .sum::<f64>()
        .sqrt()
        .max(f64::MIN_POSITIVE);
    let dir = step.map(|c| c / length);
    let mut lead: f64 = (0..3).map(|i| dir[i] * toward[i]).sum();
    if lead.abs() < 1e-9 {
        lead = dir.into_iter().find(|c| c.abs() > 1e-9).unwrap_or(1.0);
    }
    if lead < 0.0 { dir.map(|c| -c) } else { dir }
}

impl FeatureKind for Hole {
    fn type_name(&self) -> &str {
        "builtin/hole"
    }

    fn label(&self) -> &str {
        "Hole"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let length = |key: &str, label: &str, help: &str, default: &str| {
            let default = default.to_owned();
            Param::new(key, label, help, ParamKind::Length { default }).optional()
        };
        let angle = |key: &str, label: &str, help: &str| {
            let default = "90 deg".to_owned();
            Param::new(key, label, help, ParamKind::Angle { default }).optional()
        };
        vec![
            Param::new(
                "points",
                "Hole positions",
                "A sketch with a point where each hole goes. To change one hole, add `overrides`: \
                 an object keyed by the point's entity id, each value holding any of the other \
                 settings, or `skip: \"yes\"`.",
                ParamKind::Profile,
            ),
            Param::new(
                "kind",
                "Type",
                "Clearance hole, counterbore, countersink, tapped (drilled at the tap size) or PEM (the \
                 sheet hole for a self-clinching nut).",
                ParamKind::Choice {
                    options: words(&KINDS),
                    default: KINDS[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "size",
                "Size",
                "Screw size, ISO metric or unified inch, or custom dimensions.",
                ParamKind::Choice {
                    options: words(&size_names()),
                    default: "M6".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "end",
                "End",
                "Through the whole part, through the first wall (up to next), blind to a depth, or \
                 up to a plane or face (optionally short of it).",
                ParamKind::Choice {
                    options: words(&ENDS),
                    default: ENDS[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "depth",
                "Depth",
                "How deep a blind hole goes.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            )
            .optional()
            .when("end", &["blind"]),
            Param::new(
                "to",
                "Face/Plane",
                "Up to surface and offset from surface: the planar face or plane to stop at, \
                 parallel to the sketch.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            )
            .optional()
            .when("end", &["up_to_surface", "offset_from_surface"]),
            Param::new(
                "offset",
                "Offset distance",
                "Offset from surface: how far short of the surface the hole stops (negative: past it).",
                ParamKind::Length {
                    default: "1 mm".to_owned(),
                },
            )
            .optional()
            .when("end", &["offset_from_surface"]),
            Param::new(
                "point",
                "Drill point",
                "Blind holes: flat bottom, or the point of a 118 or 135 degree drill below the depth.",
                ParamKind::Choice {
                    options: words(&POINTS),
                    default: POINTS[0].to_owned(),
                },
            )
            .optional()
            .when("end", &["blind"])
            .when("teardrop", &["no"])
            .when("kind", &["simple", "counterbore", "tapped", "pem"]),
            length("diameter", "Diameter", "Custom size: the hole's diameter.", "6 mm")
            .when("size", &[CUSTOM]),
            length(
                "bore_diameter",
                "Counterbore diameter",
                "Custom counterbore: its diameter.",
                "11 mm",
            )
            .when("size", &[CUSTOM])
            .when("kind", &["counterbore"]),
            length(
                "bore_depth",
                "Counterbore depth",
                "Custom counterbore: its depth.",
                "6 mm",
            )
            .when("size", &[CUSTOM])
            .when("kind", &["counterbore"]),
            length(
                "sink_diameter",
                "Countersink diameter",
                "Custom countersink: its diameter at the face.",
                "12 mm",
            )
            .when("size", &[CUSTOM])
            .when("kind", &["countersink"]),
            Param::new(
                "sink_angle",
                "Countersink angle",
                "Custom countersink: its included angle.",
                ParamKind::Angle {
                    default: "90 deg".to_owned(),
                },
            )
            .optional()
            .when("size", &[CUSTOM])
            .when("kind", &["countersink"]),
            Param::new(
                "fit",
                "Fit",
                "Clearance holes: close, normal or loose around the screw.",
                ParamKind::Choice {
                    options: words(&FITS),
                    default: "normal".to_owned(),
                },
            )
            .optional()
            .when("kind", &["simple", "counterbore", "countersink"]),
            length(
                "near_sink",
                "Near side diameter",
                "A countersink where the hole enters: its diameter. Empty: none.",
                "",
            )
            .when("kind", &["simple", "counterbore", "tapped", "pem"]),
            angle(
                "near_sink_angle",
                "Near side angle",
                "Its included angle; 90 degrees when left empty.",
            )
            .when("kind", &["simple", "counterbore", "tapped", "pem"]),
            length(
                "far_sink",
                "Far side diameter",
                "A countersink where a through or up to next hole leaves the part, on a face \
                 square to the hole: its diameter. Empty: none.",
                "",
            )
            .when("end", &["through", "up_to_next"]),
            angle(
                "far_sink_angle",
                "Far side angle",
                "Its included angle; 90 degrees when left empty.",
            )
            .when("end", &["through", "up_to_next"]),
            Param::new(
                "teardrop",
                "Teardrop",
                "For 3D printing: a 45 degree roof towards +Z on a hole that is not vertical.",
                ParamKind::Choice {
                    options: words(&YES_NO),
                    default: YES_NO[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "teardrop_up",
                "Print up",
                "The direction the print is built in, which the roof points to.",
                ParamKind::Choice {
                    options: words(&UPS),
                    default: UPS[0].to_owned(),
                },
            )
            .optional()
            .when("teardrop", &["yes"]),
            Param::new(
                "teardrop_edge",
                "Along edge",
                "A straight edge the roof points along, instead of Print up; Print up picks \
                 which way along it.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            )
            .optional()
            .when("teardrop", &["yes"]),
            // The panel fills a new hole with the default: no turn, not the sinks' 90.
            Param::new(
                "teardrop_angle",
                "Turn",
                "Turns the roof about the hole from that direction, counter-clockwise seen \
                 from where the hole enters.",
                ParamKind::Angle {
                    default: "0 deg".to_owned(),
                },
            )
            .optional()
            .when("teardrop", &["yes"]),
            length(
                "recess",
                "Sink deeper",
                "Counterbore: sink the screw head this much below the face, with no plug.",
                "",
            )
            .when("kind", &["counterbore"]),
            length(
                "plug",
                "Plug depth",
                "Counterbore: sink it this much deeper and make a plug body that hides the screw.",
                "",
            )
            .when("kind", &["counterbore"]),
            length(
                "plug_fit",
                "Plug fit",
                "The gap around the plug, on the radius; 0.1 mm when left empty.",
                "",
            )
            .when("kind", &["counterbore"]),
            Param::new(
                "plug_closed",
                "Close completely",
                "With a plug depth: no plug body; the pocket for the screw head is closed over.",
                ParamKind::Choice {
                    options: words(&YES_NO),
                    default: YES_NO[0].to_owned(),
                },
            )
            .optional()
            .when("kind", &["counterbore"]),
            Param::new(
                "thread",
                "Model thread",
                "Tapped: yes cuts the thread itself; otherwise the hole is at the tap size.",
                ParamKind::Choice {
                    options: words(&YES_NO),
                    default: YES_NO[0].to_owned(),
                },
            )
            .optional()
            .when("kind", &["tapped"]),
            length(
                "thread_depth",
                "Thread depth",
                "How far in the thread goes; the whole hole when left empty.",
                "",
            )
            .when("kind", &["tapped"])
            .when("thread", &["yes"]),
            Param::new(
                "flip",
                "Reverse direction",
                "Holes go against the sketch plane's normal; yes turns them round.",
                ParamKind::Choice {
                    options: words(&YES_NO),
                    default: YES_NO[0].to_owned(),
                },
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        // The sketch is only read for its points; its closed regions are not used.
        let sketch = api.sketch(&d.points_sketch()?)?;
        let at: Vec<(EntityId, P2)> = sketch
            .entities
            .iter()
            .filter_map(|e| match e.geom {
                Geom::Point { at } => Some((e.id.clone(), at)),
                _ => None,
            })
            .collect();
        if at.is_empty() {
            return Err(FeatureError::invalid(
                "points: the sketch has no point to put a hole at",
            ));
        }
        // Far enough to leave the part from wherever the sketch lies.
        let reach = api.part_bounds().map(|(lo, hi)| {
            let across = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f64>().sqrt();
            across * 2.0 + 10.0
        });
        let plane = sketch.plane;
        // The way a hole goes, as a sign along the sketch normal.
        let sign = if d.flip { 1.0 } else { -1.0 };
        let axis = plane.normal.map(|c| c * sign);
        for key in d.overrides.keys() {
            if !at.iter().any(|(id, _)| id.to_string() == *key) {
                api.warn(format!(
                    "overrides: the sketch has no point `{key}` any more"
                ));
            }
        }
        let targets = api.bodies();
        let mut cuts = Vec::new();
        let mut plugs = Vec::new();
        if d.spec.plug.is_some() && d.spec.kind != "counterbore" {
            api.warn("plug: only a counterbore hole takes a plug".to_owned());
        }
        if d.spec.teardrop && d.spec.kind == "countersink" {
            api.warn("teardrop: a countersink stays round".to_owned());
        }
        let mut vertical = false;
        for (id, point) in &at {
            let (spec, skip) = match d.overrides.get(&id.to_string()) {
                Some((spec, skip)) => (spec, *skip),
                None => (&d.spec, false),
            };
            if skip {
                continue;
            }
            let place = Place {
                feature,
                id,
                origin: plane.point(*point, 0.0),
                axis,
                across: plane.x,
            };
            let dims = spec.dims(api)?;
            let needs_body =
                || FeatureError::invalid(format!("end: {} needs a body to go through", spec.end));
            let depth = match spec.end.as_str() {
                "through" => reach.ok_or_else(needs_body)?,
                "up_to_next" => {
                    // A long plain cylinder shows where the first wall ends.
                    let long = reach.ok_or_else(needs_body)?;
                    let probe = [[0.0, -LEAD], [dims.r, -LEAD], [dims.r, long], [0.0, long]];
                    let mut stretch = None;
                    for body in place.turned(api, &probe, b'p')? {
                        stretch = api.first_stretch(body, place.origin, axis)?;
                    }
                    let Some((end, next)) = stretch else {
                        return Err(FeatureError::invalid(
                            "end: up to next found nothing ahead of the hole; reverse the \
                             direction",
                        ));
                    };
                    // Just out of the wall, and well short of the next one.
                    end + next.map_or(LEAD, |next| ((next - end) / 2.0).min(LEAD))
                }
                "blind" => api.length(spec.depth.as_deref().unwrap_or("0"))?,
                _ => {
                    let to = spec.to.as_ref().expect("read checked `to`");
                    let offset = (spec.end == "offset_from_surface")
                        .then_some(spec.offset.as_deref())
                        .flatten();
                    up_to(api, &sketch, sign, to, offset)?
                }
            };
            if depth <= 0.0 {
                return Err(FeatureError::invalid("depth: must be more than zero"));
            }
            if reach.is_some() {
                // The widest the hole cuts, so that one over an older hole still counts.
                let mut wide = dims.bore.or(dims.sink).map_or(dims.r, |(big, _)| big);
                if let Some(text) = &spec.near_sink {
                    wide = wide.max(api.length(text)? / 2.0);
                }
                place.enters(api, wide, depth)?;
            }
            // A closed pocket begins under the plug's depth instead of above the face.
            let closed = match (&spec.plug, dims.bore) {
                (Some(plug), Some(_)) if spec.plug_closed => Some(api.length(plug)?),
                _ => None,
            };
            if closed.is_some() && (spec.teardrop || spec.near_sink.is_some()) {
                return Err(FeatureError::invalid(
                    "plug_closed: a closed pocket takes no teardrop or near side countersink",
                ));
            }
            let up = if spec.teardrop && dims.sink.is_none() {
                let mut toward = axis_direction(&spec.teardrop_up);
                if let Some(selection) = &spec.teardrop_edge {
                    let (from, to) = line(selection, "teardrop_edge", api)?;
                    toward = along(from, to, toward);
                }
                let turn = match &spec.teardrop_angle {
                    Some(text) => api.angle(text)?,
                    None => 0.0,
                };
                let up = place.up(toward, turn);
                vertical |= up.is_none();
                up
            } else {
                None
            };
            if let Some(up) = up {
                cuts.extend(place.drop(api, up, dims.r, depth, b'a')?);
                if let Some((big, down)) = dims.bore {
                    if depth <= down {
                        return Err(FeatureError::invalid(format!(
                            "depth: the counterbore is {down:.2} mm deep; the hole must be deeper"
                        )));
                    }
                    cuts.extend(place.drop(api, up, big, down, b'e')?);
                }
            } else {
                let tip = (spec.end == "blind")
                    .then(|| spec.point.parse::<f64>().ok().map(f64::to_radians))
                    .flatten();
                let mut section = outline(&dims, depth, tip)?;
                if let Some(top) = closed {
                    for point in &mut section {
                        if point[1] == -LEAD {
                            point[1] = top;
                        }
                    }
                }
                cuts.extend(place.turned(api, &section, b'a')?);
            }
            if spec.thread && spec.kind == "tapped" {
                // How far the part reaches along the hole: no turns are cut in the air past it.
                let far = api.part_bounds().map(|(lo, hi)| {
                    (0..8)
                        .map(|corner| {
                            (0..3)
                                .map(|k| {
                                    let p = if corner >> k & 1 == 0 { lo[k] } else { hi[k] };
                                    (p - place.origin[k]) * axis[k]
                                })
                                .sum::<f64>()
                        })
                        .fold(0.0, f64::max)
                });
                let pitch = spec
                    .size
                    .and_then(pitch)
                    .or_else(|| coarse_pitch(2.0 * dims.r, false))
                    .ok_or_else(|| {
                        FeatureError::invalid("thread: no standard pitch fits this hole")
                    })?;
                // In a blind hole the last turn stops short of the bottom.
                let most = if spec.end == "blind" {
                    depth - pitch
                } else {
                    far.map_or(depth, |far| far.min(depth))
                };
                let long = match spec.thread_depth.as_deref() {
                    Some(text) => positive(api, "thread_depth", text)?.min(most),
                    None => most,
                };
                if long <= 0.0 {
                    return Err(FeatureError::invalid(
                        "thread: the hole is too shallow for a turn of its thread",
                    ));
                }
                let groove = Groove {
                    origin: place.origin,
                    axis,
                    radius: dims.r,
                    span: (0.0, long),
                    outer: false,
                    pitch,
                    left: false,
                };
                cuts.extend(groove_tool(api, &feature.id, &format!("{id}t"), &groove)?);
            }
            if let Some(text) = &spec.near_sink {
                if dims.sink.is_some() {
                    api.warn("near_sink: a countersink hole already has one".to_owned());
                } else {
                    let mouth = dims.bore.map_or(dims.r, |(big, _)| big);
                    let (big, slope) =
                        countersink(api, "near_sink", text, &spec.near_sink_angle, mouth)?;
                    let cone = [
                        [0.0, -LEAD],
                        [big + LEAD * slope, -LEAD],
                        [0.0, big / slope],
                    ];
                    cuts.extend(place.turned(api, &cone, b'j')?);
                }
            }
            if let Some(text) = &spec.far_sink {
                if matches!(spec.end.as_str(), "through" | "up_to_next") {
                    let (big, slope) =
                        countersink(api, "far_sink", text, &spec.far_sink_angle, dims.r)?;
                    let long = reach.ok_or_else(needs_body)?;
                    let exit = place.exit(api, dims.r, long, spec.end == "through")?;
                    let cone = [
                        [0.0, exit + LEAD],
                        [big + LEAD * slope, exit + LEAD],
                        [0.0, exit - big / slope],
                    ];
                    cuts.extend(place.turned(api, &cone, b'm')?);
                } else {
                    api.warn("far_sink: only a hole that goes through has a far side".to_owned());
                }
            }
            if let (Some(_), Some((big, _)), None) = (&spec.plug, dims.bore, closed) {
                let thick = api.length(spec.plug.as_deref().unwrap_or("0"))?;
                let fit = api.length(spec.plug_fit.as_deref().unwrap_or(PLUG_FIT))?;
                let r = big - fit;
                if fit < 0.0 || r <= 0.0 {
                    return Err(FeatureError::invalid(
                        "plug_fit: must be between zero and the counterbore radius",
                    ));
                }
                let disc = [[0.0, 0.0], [r, 0.0], [r, thick], [0.0, thick]];
                plugs.extend(place.turned(api, &disc, b'u')?);
            }
        }
        if vertical {
            api.warn(
                "teardrop: a hole along the print direction needs no teardrop; it is round"
                    .to_owned(),
            );
        }
        if !cuts.is_empty() {
            combine(api, "cut", targets, cuts)?;
        }
        plugs.into_iter().try_for_each(|plug| api.add_body(plug))
    }
}

impl Definition {
    fn points_sketch(&self) -> Result<collet_core::FeatureId, FeatureError> {
        Ok(self.points.sketch_id().clone())
    }
}
