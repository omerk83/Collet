//! The calling thread's half of the `collet` module: answers a script's requests with the
//! modelling API. Handles are small integers into tables kept here, so a script never holds
//! anything but numbers and plain data.

use std::collections::BTreeSet;

use collet_core::EntityId;
use collet_doc::{Feature, Selection};
use collet_rebuild::{
    BodyRef, BoolOp, ChamferSpec, Extent, FeatureError, Freedom, ModelingApi, Plane, Sketch,
};
use collet_sketch::{Entity as SketchEntity, Geom, regions};
use serde_json::{Value, json};

/// End points of sketch curves closer than this are the same point, in millimetres.
const SKETCH_TOLERANCE: f64 = 1e-7;

pub(crate) type Named = collet_rebuild::Entity;

pub(crate) struct Host<'a> {
    pub api: &'a mut dyn ModelingApi,
    feature: &'a Feature,
    bodies: Vec<BodyRef>,
    pub items: Vec<(BodyRef, Named)>,
    /// The first failure of the modelling API: the feature fails with it (keeping its kind) if
    /// the script then fails too.
    pub first_error: Option<FeatureError>,
}

type Reply = Result<Value, String>;

impl<'a> Host<'a> {
    pub fn new(api: &'a mut dyn ModelingApi, feature: &'a Feature) -> Self {
        Host {
            api,
            feature,
            bodies: Vec::new(),
            items: Vec::new(),
            first_error: None,
        }
    }

    pub fn body_handle(&mut self, body: BodyRef) -> usize {
        match self.bodies.iter().position(|b| *b == body) {
            Some(i) => i,
            None => {
                self.bodies.push(body);
                self.bodies.len() - 1
            }
        }
    }

    pub fn item_handle(&mut self, item: (BodyRef, Named)) -> usize {
        match self.items.iter().position(|i| *i == item) {
            Some(i) => i,
            None => {
                self.items.push(item);
                self.items.len() - 1
            }
        }
    }

    /// Answers one request. The reply is JSON text.
    pub fn call(&mut self, op: &str, args: &str) -> Result<String, String> {
        let args: Value = serde_json::from_str(args).map_err(|e| format!("{op}: {e}"))?;
        let reply = self.dispatch(op, &args).inspect_err(|message| {
            if self.first_error.is_none() {
                self.first_error = Some(FeatureError::invalid(message.clone()));
            }
        })?;
        Ok(reply.to_string())
    }

    fn api_error(&mut self, error: FeatureError) -> String {
        let message = error.message.clone();
        if self.first_error.is_none() {
            self.first_error = Some(error);
        }
        message
    }

    fn dispatch(&mut self, op: &str, args: &Value) -> Reply {
        match op {
            "length" => {
                let v = self
                    .api
                    .length(text(args)?)
                    .map_err(|e| self.api_error(e))?;
                Ok(number(v)?)
            }
            "angle" => {
                let v = self.api.angle(text(args)?).map_err(|e| self.api_error(e))?;
                Ok(number(v)?)
            }
            "number" => {
                let v = self
                    .api
                    .number(text(args)?)
                    .map_err(|e| self.api_error(e))?;
                Ok(number(v)?)
            }
            "bodies" => {
                let list = self.api.bodies();
                Ok(Value::Array(
                    list.into_iter()
                        .map(|b| json!(self.body_handle(b)))
                        .collect(),
                ))
            }
            "plane_xy" => Ok(plane_json(&Plane::XY)),
            "plane" => {
                let (o, x, n) = (
                    vec3(&args["origin"])?,
                    vec3(&args["x"])?,
                    vec3(&args["normal"])?,
                );
                let plane = Plane::new(o, x, n)
                    .ok_or("plane: the direction vectors are zero or parallel")?;
                Ok(plane_json(&plane))
            }
            "plane_of" => {
                let item = self.item(args, "face")?;
                let plane = self.api.plane_of(item).map_err(|e| self.api_error(e))?;
                Ok(plane_json(&plane))
            }
            "extrude" => self.extrude(args),
            "revolve" => self.revolve(args),
            "boolean" => {
                let op = bool_op(args["op"].as_str().unwrap_or_default())?;
                let target = self.body(&args["target"])?;
                let tools = self.bodies_of(&args["tools"])?;
                let out = self
                    .api
                    .boolean(op, target, &tools)
                    .map_err(|e| self.api_error(e))?;
                Ok(Value::Array(
                    out.into_iter()
                        .map(|b| json!(self.body_handle(b)))
                        .collect(),
                ))
            }
            "add_body" => {
                let body = self.body(args)?;
                self.api.add_body(body).map_err(|e| self.api_error(e))?;
                Ok(Value::Null)
            }
            "fillet" | "chamfer" => {
                let items = self.edges(&args["items"])?;
                let size = args["size"].as_f64().ok_or("expected a number")?;
                let done = if op == "fillet" {
                    self.api.fillet(&items, size)
                } else {
                    self.api.chamfer(&items, size)
                };
                done.map_err(|e| self.api_error(e))?;
                Ok(Value::Null)
            }
            "fillet_each" | "chamfer_each" => {
                let list = args["items"].as_array().ok_or("expected a list of edges")?;
                let mut radii = Vec::with_capacity(list.len());
                let mut sizes = Vec::with_capacity(list.len());
                for entry in list {
                    let item = self.item(&entry["item"], "edge")?;
                    if op == "fillet_each" {
                        let r = entry["radius"].as_f64().ok_or("expected a radius")?;
                        radii.push((item, r));
                    } else {
                        sizes.push((item, chamfer_size(entry)?));
                    }
                }
                let done = if op == "fillet_each" {
                    self.api.fillet_each(&radii)
                } else {
                    self.api.chamfer_each(&sizes)
                };
                done.map_err(|e| self.api_error(e))?;
                Ok(Value::Null)
            }
            "draft" => {
                let faces = args["items"]
                    .as_array()
                    .ok_or("expected a list of faces")?
                    .iter()
                    .map(|v| self.item(v, "face"))
                    .collect::<Result<Vec<_>, _>>()?;
                let neutral = plane_from(&args["plane"])?;
                let angle = args["angle"].as_f64().ok_or("expected an angle")?;
                self.api
                    .draft(&faces, neutral, angle)
                    .map_err(|e| self.api_error(e))?;
                Ok(Value::Null)
            }
            "warn" => {
                self.api.warn(text(args)?.to_owned());
                Ok(Value::Null)
            }
            other => Err(format!("unknown host operation `{other}`")),
        }
    }

    fn body(&self, value: &Value) -> Result<BodyRef, String> {
        value
            .as_u64()
            .and_then(|i| self.bodies.get(i as usize).copied())
            .ok_or_else(|| "expected a body from this build".to_owned())
    }

    fn bodies_of(&self, value: &Value) -> Result<Vec<BodyRef>, String> {
        value
            .as_array()
            .ok_or("expected a list of bodies")?
            .iter()
            .map(|v| self.body(v))
            .collect()
    }

    fn item(&self, value: &Value, kind: &str) -> Result<(BodyRef, Named), String> {
        let item = value
            .as_u64()
            .and_then(|i| self.items.get(i as usize).copied())
            .ok_or_else(|| format!("expected a {kind} from this build"))?;
        let ok = matches!(
            (&item.1, kind),
            (Named::Face(_), "face") | (Named::Edge(_), "edge")
        );
        if ok {
            Ok(item)
        } else {
            Err(format!("expected a {kind}"))
        }
    }

    fn edges(&self, value: &Value) -> Result<Vec<(BodyRef, Named)>, String> {
        value
            .as_array()
            .ok_or("expected a list of edges")?
            .iter()
            .map(|v| self.item(v, "edge"))
            .collect()
    }

    /// The selections of a `select` parameter, resolved: handles to the faces or edges.
    pub fn select(
        &mut self,
        definition: Option<&Value>,
    ) -> Result<(Vec<usize>, usize), FeatureError> {
        let mut handles = Vec::new();
        let mut lost = 0;
        let list = match definition {
            None | Some(Value::Null) => return Ok((handles, lost)),
            Some(Value::Array(list)) => list,
            Some(_) => return Err(FeatureError::invalid("expected a list of selections")),
        };
        for (i, item) in list.iter().enumerate() {
            let selection = Selection::from_json(item)
                .map_err(|e| FeatureError::invalid(format!("[{i}]: {e}")))?;
            let selected = self.api.select(&selection)?;
            lost += selected.lost;
            for entry in selected.items {
                handles.push(self.item_handle(entry));
            }
        }
        Ok((handles, lost))
    }

    fn extrude(&mut self, args: &Value) -> Reply {
        let sketch = self.sketch(&args["sketch"])?;
        let found =
            regions(&sketch.entities, SKETCH_TOLERANCE).map_err(|e| format!("sketch: {e}"))?;
        let found: Vec<_> = found.into_iter().filter(|r| r.depth % 2 == 0).collect();
        let (from, to) = (
            args["from"].as_f64().ok_or("extrude: expected numbers")?,
            args["to"].as_f64().ok_or("extrude: expected numbers")?,
        );
        let operation = args["op"].as_str().unwrap_or("new");
        let targets = self.api.bodies();
        let swept = self
            .api
            .extrude(&sketch, &found, Extent { from, to })
            .map_err(|e| self.api_error(e))?;
        let handles: Vec<usize> = swept.iter().map(|b| self.body_handle(*b)).collect();
        self.combine(operation, targets, swept)
            .map_err(|e| self.api_error(e))?;
        Ok(json!(handles))
    }

    fn revolve(&mut self, args: &Value) -> Reply {
        let sketch = self.sketch(&args["sketch"])?;
        let found =
            regions(&sketch.entities, SKETCH_TOLERANCE).map_err(|e| format!("sketch: {e}"))?;
        let found: Vec<_> = found.into_iter().filter(|r| r.depth % 2 == 0).collect();
        let axis = [vec2(&args["axis"][0])?, vec2(&args["axis"][1])?];
        let (from, to) = (
            args["from"].as_f64().ok_or("revolve: expected numbers")?,
            args["to"].as_f64().ok_or("revolve: expected numbers")?,
        );
        let operation = args["op"].as_str().unwrap_or("new");
        let targets = self.api.bodies();
        let swept = self
            .api
            .revolve(&sketch, &found, axis, Extent { from, to })
            .map_err(|e| self.api_error(e))?;
        let handles: Vec<usize> = swept.iter().map(|b| self.body_handle(*b)).collect();
        self.combine(operation, targets, swept)
            .map_err(|e| self.api_error(e))?;
        Ok(json!(handles))
    }

    /// Puts what a sweep made into the part, as the built-in features do.
    fn combine(
        &mut self,
        operation: &str,
        targets: Vec<BodyRef>,
        swept: Vec<BodyRef>,
    ) -> Result<(), FeatureError> {
        let api = &mut *self.api;
        let op = match operation {
            "join" => Some(BoolOp::Union),
            "cut" => Some(BoolOp::Subtract),
            "intersect" => Some(BoolOp::Intersect),
            "none" => return Ok(()),
            _ => None,
        };
        match op {
            None => swept.into_iter().try_for_each(|b| api.add_body(b)),
            Some(BoolOp::Union) if targets.is_empty() => {
                swept.into_iter().try_for_each(|b| api.add_body(b))
            }
            Some(_) if targets.is_empty() => Err(FeatureError::invalid(format!(
                "op: there is no body to {operation}"
            ))),
            Some(BoolOp::Union) => match targets[..] {
                [target] => api.boolean(BoolOp::Union, target, &swept).map(|_| ()),
                _ => Err(FeatureError::invalid(
                    "op: the part has several bodies; joining needs to know which one",
                )),
            },
            // As a built-in cut: one that takes nothing away is an error, not a success.
            Some(BoolOp::Subtract) => collet_rebuild::cut(api, targets, &swept),
            Some(op) => targets
                .into_iter()
                .try_for_each(|t| api.boolean(op, t, &swept).map(|_| ())),
        }
    }

    fn sketch(&self, value: &Value) -> Result<Sketch, String> {
        let plane = plane_from(&value["plane"])?;
        let list = value["entities"].as_array().ok_or("sketch: no entities")?;
        let mut seen = BTreeSet::new();
        let mut entities = Vec::new();
        for item in list {
            let id_text = item["id"].as_str().ok_or("sketch: entity without id")?;
            let id = EntityId::parse(id_text).map_err(|e| format!("sketch: {e}"))?;
            if !seen.insert(id_text.to_owned()) {
                return Err(format!("sketch: two entities are called `{id_text}`"));
            }
            let geom = match item["geom"].as_str() {
                Some("line") => Geom::Line {
                    from: vec2(&item["from"])?,
                    to: vec2(&item["to"])?,
                },
                Some("circle") => Geom::Circle {
                    center: vec2(&item["center"])?,
                    radius: item["radius"].as_f64().ok_or("sketch: circle radius")?,
                },
                _ => return Err("sketch: unknown entity".to_owned()),
            };
            entities.push(SketchEntity {
                id,
                geom,
                construction: item["construction"] == json!(true),
                reference: None,
                follows: None,
            });
        }
        Ok(Sketch {
            feature: self.feature.id.clone(),
            plane,
            entities,
            freedom: Freedom::default(),
            space: None,
        })
    }
}

fn text(value: &Value) -> Result<&str, String> {
    value.as_str().ok_or_else(|| "expected text".to_owned())
}

fn number(v: f64) -> Reply {
    serde_json::Number::from_f64(v)
        .map(Value::Number)
        .ok_or_else(|| "the value is not a finite number".to_owned())
}

fn bool_op(word: &str) -> Result<BoolOp, String> {
    match word {
        "union" | "join" => Ok(BoolOp::Union),
        "subtract" | "cut" => Ok(BoolOp::Subtract),
        "intersect" => Ok(BoolOp::Intersect),
        _ => Err("boolean: op is union, subtract or intersect".to_owned()),
    }
}

fn vec2(value: &Value) -> Result<[f64; 2], String> {
    match value
        .as_array()
        .map(|v| v.iter().map(Value::as_f64).collect::<Vec<_>>())
    {
        Some(v) if v.len() == 2 && v.iter().all(Option::is_some) => {
            Ok([v[0].unwrap_or(0.0), v[1].unwrap_or(0.0)])
        }
        _ => Err("expected [x, y]".to_owned()),
    }
}

fn vec3(value: &Value) -> Result<[f64; 3], String> {
    match value
        .as_array()
        .map(|v| v.iter().map(Value::as_f64).collect::<Vec<_>>())
    {
        Some(v) if v.len() == 3 && v.iter().all(Option::is_some) => Ok([
            v[0].unwrap_or(0.0),
            v[1].unwrap_or(0.0),
            v[2].unwrap_or(0.0),
        ]),
        _ => Err("expected [x, y, z]".to_owned()),
    }
}

/// One distance, two distances, or a distance and an angle (radians).
fn chamfer_size(entry: &Value) -> Result<ChamferSpec, String> {
    let distance = entry["distance"].as_f64().ok_or("expected a distance")?;
    match (entry["distance2"].as_f64(), entry["angle"].as_f64()) {
        (None, None) => Ok(ChamferSpec::Distance(distance)),
        (Some(second), None) => Ok(ChamferSpec::TwoDistances(distance, second)),
        (None, Some(angle)) => Ok(ChamferSpec::DistanceAngle(distance, angle)),
        (Some(_), Some(_)) => Err("chamferEach: give `distance2` or `angle`, not both".to_owned()),
    }
}

fn plane_json(plane: &Plane) -> Value {
    json!({"origin": plane.origin, "x": plane.x, "normal": plane.normal})
}

fn plane_from(value: &Value) -> Result<Plane, String> {
    Plane::new(
        vec3(&value["origin"])?,
        vec3(&value["x"])?,
        vec3(&value["normal"])?,
    )
    .ok_or_else(|| "plane: the direction vectors are zero or parallel".to_owned())
}
