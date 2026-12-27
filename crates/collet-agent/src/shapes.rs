//! Simple shape tools for models that struggle to write sketches: `add_block`,
//! `add_cylinder`, `cut_hole` and `set_parameters`.
//!
//! Each one is a few ordinary registry commands (part, named parameters, sketch with
//! constraints and driving dimensions, extrude), so the tree holds real, editable features
//! and there is no new feature type. A size given as a number becomes a named parameter; a
//! size given as an expression drives the sketch dimension as it stands.

use collet_app_core::Session;
use collet_core::DocId;
use collet_core::expr::Expr;
use collet_core::units::Dim;
use collet_doc::parameter_values;
use serde_json::{Map, Value, json};

use crate::Tool;

/// The names of these tools.
pub(crate) const NAMES: [&str; 4] = ["add_block", "add_cylinder", "cut_hole", "set_parameters"];

/// The tools, in the order a model is shown them.
pub(crate) fn tools() -> Vec<Tool> {
    let size = |what: &str| json!({"type": "string", "description": what});
    let part =
        size("Part name or id. A new name makes a new part. Leave out if there is only one part.");
    let common = |extra: Value, required: &[&str]| {
        let mut properties = json!({"part": part});
        for (key, value) in extra.as_object().into_iter().flatten() {
            properties[key] = value.clone();
        }
        json!({"type": "object", "properties": properties, "required": required})
    };
    let place = |mut extra: Value| {
        extra["x"] = size("Position in mm or an expression (default 0).");
        extra["y"] = size("Position in mm or an expression (default 0).");
        extra["plane"] = json!({"type": "string", "enum": ["XY", "XZ", "YZ"]});
        extra["operation"] = json!({"type": "string", "enum": ["new", "join", "cut"]});
        extra
    };
    let tool = |name: &str, description: &str, input_schema: Value| Tool {
        name: name.into(),
        description: description.into(),
        input_schema,
        mutating: true,
    };
    vec![
        tool(
            "set_parameters",
            "Makes or changes named sizes of a part, several at once, e.g. \
             {\"part\":\"Cube\",\"values\":{\"side\":\"25 mm\"}}. Use the names the person asked \
             for, then give them to the shape tools.",
            common(
                json!({"values": {"type": "object", "description": "Name to expression."}}),
                &["values"],
            ),
        ),
        tool(
            "add_block",
            "Makes a box, as a sketch and an extrude you can edit. Sizes are numbers in mm or \
             parameter names/expressions. x, y is the lower corner, or the middle with \
             anchor center. Also for brackets, steps and other square-cornered parts: add \
             blocks one after another and they join. For other shapes call feature_schema, \
             which brings the sketch tools.",
            common(
                place(json!({
                    "width": size("Size along X."),
                    "depth": size("Size along Y."),
                    "height": size("Extrusion height."),
                    "anchor": {"type": "string", "enum": ["corner", "center"]},
                })),
                &["width", "depth", "height"],
            ),
        ),
        tool(
            "add_cylinder",
            "Makes a cylinder (or a tube with hole_diameter), as a sketch and an extrude you \
             can edit. x, y is the centre.",
            common(
                place(json!({
                    "diameter": size("Outer diameter."),
                    "height": size("Length."),
                    "hole_diameter": size("Makes a tube."),
                })),
                &["diameter", "height"],
            ),
        ),
        tool(
            "cut_hole",
            "Cuts a round hole at x, y into the part's body. Without depth it goes through \
             everything.",
            common(
                json!({
                    "diameter": size("Hole diameter."),
                    "x": size("Centre position (default 0)."),
                    "y": size("Centre position (default 0)."),
                    "depth": size("Leave out to go through."),
                    "plane": {"type": "string", "enum": ["XY", "XZ", "YZ"]},
                }),
                &["diameter", "x", "y"],
            ),
        ),
    ]
}

/// What a command made, so that it can be taken back if a later one fails.
enum Made {
    Part(Value),
    Parameter(Value, String),
    Feature(Value),
}

struct Build<'a> {
    session: &'a mut Session,
    part: Value,
    made: Vec<Made>,
}

/// A size: the expression a dimension holds and its value in millimetres.
struct Size {
    expr: String,
    value: f64,
}

impl Build<'_> {
    fn execute(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.session
            .execute(command, params)
            .map_err(|e| format!("{command}: {e}"))
    }

    /// Takes back what was made, newest first.
    fn undo(&mut self) {
        while let Some(made) = self.made.pop() {
            self.take_back(made);
        }
    }

    fn take_back(&mut self, made: Made) {
        let (command, params) = match made {
            Made::Feature(id) => ("feature.delete", json!({"part": self.part, "id": id})),
            Made::Parameter(part, name) => {
                ("parameter.delete", json!({"part": part, "name": name}))
            }
            Made::Part(id) => ("part.delete", json!({"id": id})),
        };
        let _ = self.session.execute(command, params);
    }

    fn open_part(&mut self, given: &Value) -> Result<(), String> {
        let project = &self.session.bus().working().project;
        let wanted = given.as_str().map(str::trim).filter(|s| !s.is_empty());
        let found = match wanted {
            Some(w) => project
                .parts()
                .find(|p| p.id.to_string() == w || p.name.eq_ignore_ascii_case(w))
                .map(|p| p.id.to_string()),
            None => {
                let mut parts = project.parts();
                match (parts.next(), parts.next()) {
                    (Some(only), None) => Some(only.id.to_string()),
                    (None, _) => None,
                    _ => return Err("name the `part`; there is more than one".to_owned()),
                }
            }
        };
        if let Some(id) = found {
            self.part = json!(id);
            return Ok(());
        }
        if wanted.is_some_and(|w| DocId::parse(w).is_ok()) {
            return Err("there is no part with that id".to_owned());
        }
        let made = self.execute("part.create", json!({"name": wanted.unwrap_or("Part")}))?;
        self.part = made["id"].clone();
        self.made.push(Made::Part(self.part.clone()));
        Ok(())
    }

    fn part(&self) -> Option<&collet_doc::Part> {
        let id: DocId = self.part.as_str()?.parse().ok()?;
        self.session.bus().working().project.part(&id).map(|v| &**v)
    }

    fn has_parameter(&self, name: &str) -> bool {
        let project = &self.session.bus().working().project;
        self.part()
            .into_iter()
            .flat_map(|p| &p.parameters)
            .chain(&project.parameters)
            .any(|p| p.name == name)
    }

    fn evaluate(&self, expr: &str) -> Result<f64, String> {
        let project = &self.session.bus().working().project;
        let values = parameter_values(project, self.part());
        Expr::parse(expr)
            .ok()
            .and_then(|e| e.eval_as(&values, Dim::LENGTH).ok())
            .map(|q| q.value)
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                format!(
                    "`{expr}` is not a length here; make the name first with \
                     set_parameters {{\"values\":{{\"{expr}\":\"10 mm\"}}}}"
                )
            })
    }

    fn set(&mut self, name: &str, expr: &str) -> Result<(), String> {
        let existed = self.has_parameter(name);
        let part = self.part.clone();
        self.execute(
            "parameter.set",
            json!({"part": part, "name": name, "expr": expr}),
        )?;
        if !existed {
            self.made.push(Made::Parameter(part, name.to_owned()));
        }
        Ok(())
    }

    /// A parameter name that is not taken, from `stem`.
    fn free_name(&self, stem: &str) -> String {
        let mut name = stem.to_owned();
        let mut n = 2;
        while self.has_parameter(&name) {
            name = format!("{stem}{n}");
            n += 1;
        }
        name
    }

    /// The size in `value`: a plain number or length becomes a new parameter `stem`, and
    /// an expression with names is kept.
    fn size(&mut self, value: &Value, key: &str, stem: &str) -> Result<Size, String> {
        let text = expression(value).ok_or_else(|| format!("`{key}` is needed"))?;
        let value = self.evaluate(&text)?;
        if value <= 0.0 {
            return Err(format!("`{key}` must be more than 0"));
        }
        let expr = if has_name(&text) {
            text
        } else {
            let name = self.free_name(stem);
            self.set(&name, &text)?;
            name
        };
        Ok(Size { expr, value })
    }

    /// A position: any sign, zero when left out.
    fn position(&mut self, value: &Value) -> Result<Size, String> {
        let expr = expression(value).unwrap_or_else(|| "0 mm".to_owned());
        let value = self.evaluate(&expr)?;
        Ok(Size { expr, value })
    }

    /// Why one of these features does not build, if one does not.
    fn broken(&mut self, ids: &[&str]) -> Option<String> {
        let report = self.session.rebuild();
        report["parts"]
            .as_array()?
            .iter()
            .flat_map(|p| p["features"].as_array().into_iter().flatten())
            .find(|f| f["status"] != "built" && ids.iter().any(|id| f["id"] == *id))
            .map(|f| {
                f["message"]
                    .as_str()
                    .unwrap_or("it does not build")
                    .to_owned()
            })
    }

    /// Makes the extrude of `sketch` as the first of `ways` that builds.
    fn extrude(&mut self, sketch: &str, ways: Vec<Value>) -> Result<String, String> {
        let mut why = String::new();
        for mut way in ways {
            way["profile"] = json!({"sketch": sketch});
            let id = self.feature("extrude", way)?;
            match self.broken(&[sketch, &id]) {
                None => return Ok(id),
                Some(message) => {
                    why = message;
                    if let Some(made) = self.made.pop() {
                        self.take_back(made);
                    }
                }
            }
        }
        Err(why)
    }

    /// How many separate bodies the part has.
    fn bodies(&mut self) -> usize {
        let report = self.session.rebuild();
        report["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == self.part)
            .and_then(|p| p["bodies"].as_array())
            .map_or(0, Vec::len)
    }

    fn feature(&mut self, kind: &str, definition: Value) -> Result<String, String> {
        let made = self.execute(
            "feature.create",
            json!({"part": self.part, "type": format!("builtin/{kind}"), "definition": definition}),
        )?;
        let id = made["id"].as_str().unwrap_or_default().to_owned();
        self.made.push(Made::Feature(made["id"].clone()));
        Ok(id)
    }
}

/// A number or a text as an expression; a bare number is millimetres.
fn expression(value: &Value) -> Option<String> {
    let text = match value {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.trim().to_owned(),
        _ => return None,
    };
    if text.is_empty() {
        return None;
    }
    Some(if text.parse::<f64>().is_ok() {
        format!("{text} mm")
    } else {
        text
    })
}

/// True if the expression follows a parameter.
fn has_name(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_'))
        .any(|w| !matches!(w, "mm" | "cm" | "m" | "in" | "pi"))
}

/// The constraint that puts `point` at `at` from the origin along one axis.
fn place(id: &str, point: &str, axis: &str, at: &Size) -> (Option<Value>, Option<Value>) {
    if at.value.abs() < 1e-9 {
        // Horizontal position zero: the point is straight above or below the origin.
        let rule = if axis == "horizontal" {
            "vertical"
        } else {
            "horizontal"
        };
        return (Some(json!({"id": id, rule: ["origin", point]})), None);
    }
    let value = if at.value > 0.0 {
        at.expr.clone()
    } else {
        format!("-({})", at.expr)
    };
    let dimension = json!({
        "id": id,
        "distance": {"of": ["origin", point], "direction": axis},
        "value": value,
    });
    (None, Some(dimension))
}

/// A sketch point fixed to the origin in both directions, or by a distance in each.
fn locate(
    point: &str,
    x: &Size,
    y: &Size,
    constraints: &mut Vec<Value>,
    dimensions: &mut Vec<Value>,
) {
    if x.value.abs() < 1e-9 && y.value.abs() < 1e-9 {
        constraints.push(json!({"id": "c_o", "coincident": ["origin", point]}));
        return;
    }
    for (constraint, dimension) in [
        place("c_px", point, "horizontal", x),
        place("c_py", point, "vertical", y),
    ] {
        constraints.extend(constraint);
        dimensions.extend(dimension);
    }
}

fn plane(args: &Value) -> Result<&'static str, String> {
    match args["plane"]
        .as_str()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        None | Some("") | Some("XY") => Ok("XY"),
        Some("XZ") => Ok("XZ"),
        Some("YZ") => Ok("YZ"),
        Some(other) => Err(format!("`plane` \"{other}\" is not XY, XZ or YZ")),
    }
}

fn operation(args: &Value, has_body: bool) -> Result<&'static str, String> {
    match args["operation"]
        .as_str()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("") => Ok(if has_body { "join" } else { "new" }),
        Some("new") => Ok("new"),
        Some("join" | "add") => Ok("join"),
        Some("cut" | "remove") => Ok("cut"),
        Some(other) => Err(format!("`operation` \"{other}\" is not new, join or cut")),
    }
}

fn block(build: &mut Build, args: &Value) -> Result<(Value, Size), String> {
    let width = build.size(&args["width"], "width", "block_width")?;
    let depth = build.size(&args["depth"], "depth", "block_depth")?;
    let height = build.size(&args["height"], "height", "block_height")?;
    let mut x = build.position(&args["x"])?;
    let mut y = build.position(&args["y"])?;
    if args["anchor"]
        .as_str()
        .is_some_and(|a| a.eq_ignore_ascii_case("center") || a.eq_ignore_ascii_case("centre"))
    {
        for (at, size) in [(&mut x, &width), (&mut y, &depth)] {
            at.value -= size.value / 2.0;
            at.expr = format!("({}) - ({}) / 2", at.expr, size.expr);
        }
    }
    let (x0, y0) = (x.value, y.value);
    let (x1, y1) = (x0 + width.value, y0 + depth.value);
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let entities: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let mut constraints: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("c_j{i}"),
                   "coincident": [format!("e_a{}.end", i + 1),
                                  format!("e_a{}.start", (i + 1) % 4 + 1)]})
        })
        .collect();
    constraints.extend([
        json!({"id": "c_h1", "horizontal": ["e_a1"]}),
        json!({"id": "c_v2", "vertical": ["e_a2"]}),
        json!({"id": "c_h3", "horizontal": ["e_a3"]}),
        json!({"id": "c_v4", "vertical": ["e_a4"]}),
    ]);
    let mut dimensions = vec![
        json!({"id": "c_w", "distance": {"of": ["e_a1"]}, "value": width.expr}),
        json!({"id": "c_d", "distance": {"of": ["e_a2"]}, "value": depth.expr}),
    ];
    locate("e_a1.start", &x, &y, &mut constraints, &mut dimensions);
    Ok((
        json!({"plane": {"datum": plane(args)?}, "entities": entities,
               "constraints": constraints, "dimensions": dimensions}),
        height,
    ))
}

/// The sketch of a circle of `diameter` centred at x, y, with a bore if given.
fn circle(
    build: &mut Build,
    args: &Value,
    diameter: Size,
    bore: Option<Size>,
) -> Result<Value, String> {
    let x = build.position(&args["x"])?;
    let y = build.position(&args["y"])?;
    let centre = [x.value, y.value];
    let mut entities = vec![json!({"id": "e_c1",
        "circle": {"center": centre, "radius": diameter.value / 2.0}})];
    let mut constraints = Vec::new();
    let mut dimensions = vec![json!({"id": "c_dia", "diameter": {"of": ["e_c1"]},
        "value": diameter.expr})];
    if let Some(bore) = bore {
        if bore.value >= diameter.value {
            return Err("`hole_diameter` must be smaller than `diameter`".to_owned());
        }
        entities.push(json!({"id": "e_c2",
            "circle": {"center": centre, "radius": bore.value / 2.0}}));
        constraints.push(json!({"id": "c_cc", "concentric": ["e_c1", "e_c2"]}));
        dimensions.push(json!({"id": "c_bore", "diameter": {"of": ["e_c2"]},
            "value": bore.expr}));
    }
    locate("e_c1.center", &x, &y, &mut constraints, &mut dimensions);
    Ok(
        json!({"plane": {"datum": plane(args)?}, "entities": entities,
              "constraints": constraints, "dimensions": dimensions}),
    )
}

fn set_parameters(build: &mut Build, args: &Value) -> Result<Value, String> {
    let parsed;
    let values = match &args["values"] {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).unwrap_or_default();
            parsed.as_object()
        }
        other => other.as_object(),
    }
    .filter(|v| !v.is_empty())
    .ok_or("`values` is an object such as {\"side\": \"25 mm\"}")?;
    for (name, value) in values {
        let expr = expression(value).ok_or_else(|| format!("`{name}` needs an expression"))?;
        build.set(name, &expr)?;
    }
    Ok(json!({"parameters": values.keys().collect::<Vec<_>>()}))
}

/// The extrudes to try for a solid. One that lands on the part's body joins it, also when
/// `new` was asked for: a model that writes it means one solid. Where they do not meet,
/// the result is a body of its own.
fn solid_ways(height: &Size, operation: &str, has_body: bool) -> Vec<Value> {
    let way = |operation: &str| json!({"depth": height.expr, "operation": operation});
    match operation {
        "new" if has_body => vec![way("join"), way("new")],
        "join" => vec![way("join"), way("new")],
        other => vec![way(other)],
    }
}

fn shape(build: &mut Build, name: &str, args: &Value) -> Result<Value, String> {
    let has_body = build.part().is_some_and(|p| {
        p.features
            .iter()
            .any(|f| !collet_doc::is_sketch(f.feature_type.as_str()))
    });
    let (sketch, ways) = match name {
        "add_block" => {
            let (sketch, height) = block(build, args)?;
            let ways = solid_ways(&height, operation(args, has_body)?, has_body);
            (sketch, ways)
        }
        "add_cylinder" => {
            let diameter = build.size(&args["diameter"], "diameter", "diameter")?;
            let height = build.size(&args["height"], "height", "height")?;
            let bore = match &args["hole_diameter"] {
                Value::Null => None,
                given => Some(build.size(given, "hole_diameter", "hole_diameter")?),
            };
            let ways = solid_ways(&height, operation(args, has_body)?, has_body);
            (circle(build, args, diameter, bore)?, ways)
        }
        _ => {
            if !has_body {
                return Err("there is no body to cut yet; make it with add_block first".to_owned());
            }
            let diameter = build.size(&args["diameter"], "diameter", "hole_diameter")?;
            let ways: Vec<Value> = match &args["depth"] {
                // Both ways from the sketch plane, or the one side that has material.
                Value::Null => vec![
                    json!({"end": "through_all", "end2": "through_all"}),
                    json!({"end": "through_all"}),
                    json!({"end": "through_all", "direction": "reverse"}),
                ],
                given => {
                    let depth = build.size(given, "depth", "hole_depth")?;
                    vec![
                        json!({"depth": depth.expr}),
                        json!({"depth": depth.expr, "direction": "reverse"}),
                    ]
                }
            };
            let ways = ways
                .into_iter()
                .map(|mut w| {
                    w["operation"] = json!("cut");
                    w
                })
                .collect();
            (circle(build, args, diameter, None)?, ways)
        }
    };
    let before = build.bodies();
    let sketch_id = build.feature("sketch", sketch)?;
    let extrude_id = build.extrude(&sketch_id, ways)?;
    let mut faces = Map::new();
    if name != "cut_hole" {
        faces.insert("bottom".into(), json!(format!("{extrude_id}/cap-start")));
        faces.insert("top".into(), json!(format!("{extrude_id}/cap-end")));
    }
    if name != "add_block" {
        faces.insert("side".into(), json!(format!("{extrude_id}/side/e_c1")));
    }
    let bodies = build.bodies();
    let mut done = json!({"part": build.part, "sketch": sketch_id, "feature": extrude_id,
                          "faces": faces, "bodies": bodies});
    if bodies > before.max(1) {
        done["note"] = json!(format!(
            "the part now has {bodies} separate bodies: this one does not touch the others. \
             For one solid, remove it with feature_delete {{\"id\":\"{extrude_id}\"}} and add \
             it again at an x, y where they meet"
        ));
    }
    Ok(done)
}

/// Runs shape tool `name` inside the transaction open on `session`. A failure takes back
/// everything this call made.
pub(crate) fn run(session: &mut Session, name: &str, args: &Value) -> Result<Value, String> {
    let mut build = Build {
        session,
        part: Value::Null,
        made: Vec::new(),
    };
    let done = build.open_part(&args["part"]).and_then(|()| {
        if name == "set_parameters" {
            set_parameters(&mut build, args).map(|mut v| {
                v["part"] = build.part.clone();
                v
            })
        } else {
            shape(&mut build, name, args)
        }
    });
    if done.is_err() {
        build.undo();
    }
    done
}
