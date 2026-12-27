//! What a small model naturally writes, turned into what a command takes.
//!
//! Only where the meaning is not in doubt: a part or feature named where its id goes, a datum
//! plane written `"XY"` or `{"plane": "XY"}`, a length written `"15 mm"` or `"d / 2"` where a
//! plain number goes, and ids of the wrong shape. Names must match exactly one thing. What was
//! changed is told back to the model, and anything else is left for the command to refuse.

use std::collections::BTreeMap;

use collet_app_core::Session;
use collet_core::expr::{Expr, Scope};
use collet_core::units::Dim;
use collet_core::{ConstraintId, DocId, EntityId, FeatureId};
use collet_doc::{Part, Project, parameter_values};
use serde_json::{Map, Value, json};

const SKETCH: &str = "builtin/sketch";

/// One sketch that works, to show when a sketch call did not.
pub(crate) const SKETCH_EXAMPLE: &str = r#"{"plane": {"datum": "XY"}, "entities": [{"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}}, {"id": "e_c1", "circle": {"center": [20, 10], "radius": 5}}], "constraints": [{"id": "c_h1", "horizontal": ["e_a1"]}, {"id": "c_f1", "fix": ["e_a1.start"], "at": [0, 0]}], "dimensions": [{"id": "c_w1", "distance": {"of": ["e_a1"]}, "value": "width"}]}. `plane` is {"datum": "XY"}, {"datum": "XZ"} or {"datum": "YZ"} (not an id), or {"plane": "<id of a reference plane>"} or {"face": "<face name>"}. Coordinates and radius are plain numbers in mm; link a size to a parameter with a dimension."#;

/// Told to a model that looks at a part: the planes it cannot see in the tree.
pub(crate) const DATUM_PLANES: &str = "Every part already has the planes XY, XZ and YZ. They \
    are not features and have no id: a sketch sits on one with `\"plane\": {\"datum\": \"XY\"}` \
    in its definition. Do not make a plane for them.";

/// Why a call is refused before it is run: a sketch on a plane that does not exist, which
/// the command would take and the rebuild would then fail on.
pub(crate) fn refusal(session: &Session, command: &str, arguments: &Value) -> Option<String> {
    if let Some(why) = unknown_size(session, command, arguments) {
        return Some(why);
    }
    if command != "feature.create" || arguments["type"] != SKETCH {
        return None;
    }
    let id = arguments["definition"]["plane"]["plane"].as_str()?;
    let part = session
        .bus()
        .working()
        .project
        .parts()
        .find(|p| arguments["part"] == p.id.to_string())?;
    if part.features.iter().any(|f| f.id.to_string() == id) {
        return None;
    }
    Some(format!("there is no plane feature `{id}`. {DATUM_PLANES}"))
}

/// A circle's size that is still text after [`normalize`]: it could not be worked out, and the
/// command would only say that it wants a number.
fn unknown_size(session: &Session, command: &str, arguments: &Value) -> Option<String> {
    let entities = match command {
        "feature.create" if arguments["type"] == SKETCH => &arguments["definition"]["entities"],
        "sketch.add" => &arguments["entities"],
        _ => return None,
    };
    let project = &session.bus().working().project;
    let part = project
        .parts()
        .find(|p| arguments["part"] == p.id.to_string())?;
    let values = parameter_values(project, Some(part));
    entities.as_array()?.iter().find_map(|entity| {
        let text = entity["circle"]["radius"].as_str()?;
        let why = Expr::parse(text)
            .map_err(|e| e.to_string())
            .and_then(|e| e.eval_as(&values, Dim::LENGTH).map_err(|e| e.to_string()))
            .err()?;
        Some(format!(
            "circle radius `{text}`: {why}. A radius here is a number in mm, or an expression \
             whose parameters exist: make them with `parameter_set` first."
        ))
    })
}

/// The sketches of the part a call named, for a call whose sketch is not there.
pub(crate) fn sketches(session: &Session, arguments: &Value) -> Option<Value> {
    let project = &session.bus().working().project;
    let part = project
        .parts()
        .find(|p| arguments["part"] == p.id.to_string())?;
    let found = |id: &Value| part.features.iter().any(|f| *id == f.id.to_string());
    if found(&arguments["sketch"]) {
        return None;
    }
    let list: Vec<Value> = part
        .features
        .iter()
        .filter(|f| f.feature_type.as_str() == SKETCH)
        .map(|f| json!({"id": f.id.to_string(), "name": f.name}))
        .collect();
    if list.is_empty() {
        return Some(json!(
            "this part has no sketch yet: make one with feature_create, type builtin/sketch"
        ));
    }
    Some(json!(list))
}

/// `measure` given a face as text of JSON, or a name that starts with a feature's name.
pub(crate) fn measured(session: &Session, arguments: &mut Value) {
    let project = &session.bus().working().project;
    for key in ["a", "b"] {
        let Some(wanted) = arguments.get_mut(key) else {
            continue;
        };
        if let Some(parsed) = wanted
            .as_str()
            .filter(|text| text.starts_with('{'))
            .and_then(|text| serde_json::from_str(text).ok())
        {
            *wanted = parsed;
        }
        let name = match wanted {
            Value::Object(map) => map.values_mut().next(),
            other => Some(other),
        };
        let Some(Value::String(name)) = name else {
            continue;
        };
        let Some((head, rest)) = name.split_once('/') else {
            continue;
        };
        let mut named = project
            .parts()
            .flat_map(|p| p.features.iter())
            .filter(|f| f.name == head);
        if let (Some(feature), None) = (named.next(), named.next()) {
            *name = format!("{}/{rest}", feature.id);
        }
    }
}

/// What to do next, said with a result: parameters no size follows yet, and components that
/// nothing mates.
pub(crate) fn next_steps(session: &Session, command: &str, sent: &Value) -> Vec<String> {
    let project = &session.bus().working().project;
    let mut steps = Vec::new();
    if command == "view.add_standard" {
        steps.push("`dimension_part` dimensions the part in one step".to_owned());
    }
    if command == "feature.create"
        && sent["type"] != SKETCH
        && let Some(part) = project.parts().find(|p| sent["part"] == p.id.to_string())
    {
        let mut used = String::new();
        for feature in &part.features {
            used.push_str(&Value::Object(feature.definition.clone()).to_string());
        }
        let parameters = || part.parameters.iter().chain(&project.parameters);
        for parameter in parameters() {
            used.push(' ');
            used.push_str(&parameter.expr);
        }
        let words: Vec<&str> = used
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .collect();
        let unused: Vec<&str> = part
            .parameters
            .iter()
            .map(|p| p.name.as_str())
            .filter(|name| !words.contains(name))
            .collect();
        if !unused.is_empty() {
            steps.push(format!(
                "no size follows {} yet, so changing it changes nothing: put the name in a \
                 sketch dimension (`sketch_add`, `value`) or a feature input",
                unused.join(", ")
            ));
        }
    }
    if command == "component.insert"
        && let Some(assembly) = project
            .assemblies()
            .find(|a| sent["assembly"] == a.id.to_string())
        && assembly.components.len() > 1
        && assembly.mates.is_empty()
    {
        steps.push(
            "no mates yet: a position is not a mate, join the components with `mate_add`"
                .to_owned(),
        );
    }
    steps
}

/// Rewrites `arguments` of command `command` and returns what was changed, in words.
pub(crate) fn normalize(session: &Session, command: &str, arguments: &mut Value) -> Vec<String> {
    let mut notes = Vec::new();
    let Some(args) = arguments.as_object_mut() else {
        return notes;
    };
    let project = &session.bus().working().project;
    for key in ["definition", "pose", "a", "b", "model"] {
        if let Some(value) = args.get_mut(key) {
            from_text(key, value, &mut notes);
        }
    }
    drawing_names(project, args, &mut notes);
    drawing_slips(project, command, args, &mut notes);
    notes.extend(crate::lenient_assembly::normalize(session, command, args));
    if command == "feature.edit" {
        keys_to_set(args, &mut notes);
    }
    if command == "material.set" && args.contains_key("density") && !args.contains_key("name") {
        notes.push("the material is named `Custom`".to_owned());
        args.insert("name".into(), json!("Custom"));
    }

    notes.extend(part_by_name(session, arguments));
    let Some(args) = arguments.as_object_mut() else {
        return notes;
    };
    let part = args
        .get("part")
        .and_then(Value::as_str)
        .and_then(|id| project.parts().find(|p| p.id.to_string() == id));
    let Some(part) = part else {
        return notes;
    };

    // `id` is a feature's id only for the feature commands.
    let keys: &[&str] = if command.starts_with("feature.") {
        &["id", "before"]
    } else {
        &["sketch"]
    };
    for key in keys {
        if let Some(value) = args.get_mut(*key) {
            feature_name(part, value, *key == "sketch", &mut notes);
        }
    }

    let values = parameter_values(project, Some(part));
    match command {
        "feature.create" | "feature.edit" => {
            let feature_type = match command {
                "feature.create" => args.get("type").and_then(Value::as_str).map(str::to_owned),
                _ => args
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| part.features.iter().find(|f| f.id.to_string() == id))
                    .map(|f| f.feature_type.as_str().to_owned()),
            };
            if let Some(Value::Object(definition)) = args.get_mut("definition") {
                if feature_type.as_deref() == Some(SKETCH) {
                    unwrap_sketch(definition, &mut notes);
                    number_items(definition, true, &mut notes);
                    sketch_plane(part, definition, &mut notes);
                    sketch_items(definition, &values, &mut notes);
                } else if session.kinds().iter().any(|k| {
                    Some(k.type_name.as_str()) == feature_type.as_deref()
                        && k.params.iter().any(|p| p.key == "profile")
                        && k.params.iter().all(|p| p.key != "sketch")
                }) {
                    profile(definition, &mut notes);
                }
                if feature_type.as_deref() == Some("builtin/extrude") {
                    extrude(definition, &mut notes);
                }
                for value in definition.values_mut() {
                    references(part, value, &mut notes);
                }
            }
        }
        "sketch.add" | "sketch.move" => {
            number_items(args, false, &mut notes);
            sketch_items(args, &values, &mut notes);
        }
        _ => {}
    }
    notes
}

/// `"part": "L Bracket"` is that part's id, if exactly one part has the name.
pub(crate) fn part_by_name(session: &Session, arguments: &mut Value) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(args) = arguments.as_object_mut()
        && let Some(Value::String(wanted)) = args.get("part")
        && DocId::parse(wanted).is_err()
    {
        let project = &session.bus().working().project;
        let mut named = project.parts().filter(|p| &p.name == wanted);
        if let (Some(part), None) = (named.next(), named.next()) {
            notes.push(format!("part `{wanted}` is `{}`", part.id));
            args.insert("part".into(), json!(part.id.to_string()));
        }
    }
    notes
}

/// An extrude's inputs written beside `id`, where `feature.edit` takes them under `set`.
fn keys_to_set(args: &mut Map<String, Value>, notes: &mut Vec<String>) {
    for key in ["direction", "depth", "end"] {
        let Some(value) = args.remove(key) else {
            continue;
        };
        let set = args.entry("set").or_insert_with(|| json!({}));
        if let Some(set) = set.as_object_mut() {
            notes.push(format!("`{key}` goes under `set`"));
            set.entry(key).or_insert(value);
        }
    }
}

/// What a view or a dimension is missing or says wrongly, where only one thing can be meant.
fn drawing_slips(
    project: &Project,
    command: &str,
    args: &mut Map<String, Value>,
    notes: &mut Vec<String>,
) {
    let drawing = args
        .get("drawing")
        .and_then(Value::as_str)
        .and_then(|id| id.parse::<DocId>().ok())
        .and_then(|id| project.drawing(&id));
    let shows = matches!(command, "drawing.create" | "view.add" | "view.add_standard");
    // A view of the only part there is, when neither it nor the drawing names one.
    if shows && !args.contains_key("model") && drawing.is_none_or(|d| d.model.is_none()) {
        let mut parts = project.parts();
        if let (Some(part), None, None) = (parts.next(), parts.next(), project.assemblies().next())
        {
            notes.push(format!("`model` is the only part, `{}`", part.name));
            args.insert("model".into(), json!({"document": part.id.to_string()}));
        }
    }
    if command == "view.add_standard"
        && let Some(drawing) = drawing
        && let [sheet] = drawing.sheets.as_slice()
    {
        if !args.contains_key("sheet") {
            args.insert("sheet".into(), json!(sheet.id.to_string()));
        }
        args.entry("position")
            .or_insert_with(|| json!([sheet.width * 0.3, sheet.height * 0.35]));
    }
    let hole = || {
        project
            .parts()
            .flat_map(|p| &p.features)
            .any(|f| f.feature_type.as_str() == "builtin/hole")
    };
    let mut kind_of = |one: &mut Map<String, Value>| {
        let held = one
            .get("anchors")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        let meant = match one.get("kind").and_then(Value::as_str) {
            Some("length") if held == 2 => "distance",
            // A callout is a hole feature's; a cut circle has a diameter.
            Some("hole_callout") if !hole() => "diameter",
            _ => return,
        };
        notes.push(format!("`kind` is \"{meant}\" here"));
        one.insert("kind".into(), json!(meant));
    };
    match command {
        "dimension.add" => kind_of(args),
        "dimension.add_many" => {
            if let Some(Value::Array(many)) = args.get_mut("dimensions") {
                many.iter_mut()
                    .filter_map(Value::as_object_mut)
                    .for_each(kind_of);
            }
        }
        _ => {}
    }
}

/// A drawing or the part it shows, given by name: the commands take ids.
fn drawing_names(project: &Project, args: &mut Map<String, Value>, notes: &mut Vec<String>) {
    if let Some(Value::String(wanted)) = args.get("drawing")
        && DocId::parse(wanted).is_err()
    {
        let mut named = project.drawings().filter(|d| &d.name == wanted);
        if let (Some(drawing), None) = (named.next(), named.next()) {
            notes.push(format!("drawing `{wanted}` is `{}`", drawing.id));
            args.insert("drawing".into(), json!(drawing.id.to_string()));
        }
    }
    let Some(model) = args.get_mut("model") else {
        return;
    };
    // `"model": "Plate"` or `{"document": "Plate"}`.
    let wanted = model
        .as_str()
        .or_else(|| model["document"].as_str())
        .map(str::to_owned);
    let Some(wanted) = wanted else {
        return;
    };
    let id = if DocId::parse(&wanted).is_ok() {
        Some(wanted.clone())
    } else {
        let parts = project
            .parts()
            .filter(|p| p.name == wanted)
            .map(|p| p.id.to_string());
        let assemblies = project
            .assemblies()
            .filter(|a| a.name == wanted)
            .map(|a| a.id.to_string());
        let mut named = parts.chain(assemblies);
        match (named.next(), named.next()) {
            (Some(id), None) => Some(id),
            _ => None,
        }
    };
    if let Some(id) = id {
        let meant = json!({"document": id});
        if *model != meant {
            notes.push(format!("`model` is written {meant}"));
            *model = meant;
        }
    }
}

/// An object or a list sent as its JSON text.
fn from_text(key: &str, value: &mut Value, notes: &mut Vec<String>) {
    if let Some(parsed) = value
        .as_str()
        .filter(|text| text.trim_start().starts_with(['{', '[']))
        .and_then(|text| serde_json::from_str(text).ok())
    {
        notes.push(format!("`{key}` is sent as it is, not as text"));
        *value = parsed;
    }
}

/// The datum plane a word means: `XY`, `xz plane`, ...
fn datum(word: &str) -> Option<&'static str> {
    let word = word.trim().to_ascii_uppercase();
    match word.strip_suffix("PLANE").unwrap_or(&word).trim() {
        "XY" => Some("XY"),
        "XZ" => Some("XZ"),
        "YZ" => Some("YZ"),
        _ => None,
    }
}

/// Replaces a feature's name by its id, if exactly one feature of the part has it. Where a
/// sketch is meant and the part has only one, a made-up id such as `f_sketch1` or
/// `sketch_base` is that one.
fn feature_name(part: &Part, value: &mut Value, sketch: bool, notes: &mut Vec<String>) {
    let Some(wanted) = value.as_str() else {
        return;
    };
    if part.features.iter().any(|f| f.id.to_string() == wanted) {
        return;
    }
    // `sketch_1`, `sketch1` and `f_sketch1` are `Sketch1`, if only one feature reads so.
    let read = wanted.strip_prefix("f_").unwrap_or(wanted);
    let exact = part.features.iter().any(|f| f.name == wanted);
    let named: Vec<_> = part
        .features
        .iter()
        .filter(|f| f.name == wanted || (!exact && squash(&f.name) == squash(read)))
        .collect();
    let found = match named.as_slice() {
        [one] => Some(*one),
        [] if sketch && squash(read).contains("sketch") => {
            let mut sketches = part
                .features
                .iter()
                .filter(|f| f.feature_type.as_str() == SKETCH);
            sketches.next().filter(|_| sketches.next().is_none())
        }
        _ => None,
    };
    if let Some(feature) = found {
        notes.push(format!(
            "`{wanted}` is `{}` (\"{}\"): use the id a result gives",
            feature.id, feature.name
        ));
        *value = json!(feature.id.to_string());
    }
}

/// A name without case, spaces and punctuation.
fn squash(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// `{"sketch": {"plane": ..., "entities": ...}}`: the sketch wrapped once more.
fn unwrap_sketch(definition: &mut Map<String, Value>, notes: &mut Vec<String>) {
    if !definition.get("sketch").is_some_and(Value::is_object) {
        return;
    }
    let Some(Value::Object(inner)) = definition.remove("sketch") else {
        return;
    };
    notes.push("`plane`, `entities` and the rest go straight in `definition`".to_owned());
    for (key, value) in inner {
        definition.entry(key).or_insert(value);
    }
}

/// Items without an id: `e_1`, `e_2`, ... and `c_1`, ... in the order sent, which is how a
/// model that left them out goes on to refer to them. A sketch that is added to names its own,
/// so there only when the call refers to one that is missing.
fn number_items(map: &mut Map<String, Value>, new: bool, notes: &mut Vec<String>) {
    lists(map, notes);
    let needed = new || {
        let refers = ["constraints", "dimensions"]
            .iter()
            .filter_map(|key| map.get(*key))
            .map(Value::to_string)
            .collect::<String>();
        refers.contains("\"e_1\"") || refers.contains("\"e_1.")
    };
    if !needed {
        return;
    }
    let mut taken: Vec<String> = ["entities", "constraints", "dimensions"]
        .iter()
        .filter_map(|key| map.get(*key)?.as_array())
        .flatten()
        .filter_map(|item| Some(item.get("id")?.as_str()?.to_owned()))
        .collect();
    let mut constraints = 0;
    for key in ["entities", "constraints", "dimensions"] {
        let Some(Value::Array(items)) = map.get_mut(key) else {
            continue;
        };
        for (i, item) in items.iter_mut().enumerate() {
            let Some(item) = item.as_object_mut() else {
                continue;
            };
            let (prefix, n) = if key == "entities" {
                ("e", i + 1)
            } else {
                constraints += 1;
                ("c", constraints)
            };
            match item.get("id") {
                Some(Value::String(_)) => {}
                _ => {
                    let id = new_id(prefix, &n.to_string(), &taken);
                    notes.push(format!("an item without `id` is `{id}`"));
                    taken.push(id.clone());
                    item.insert("id".into(), json!(id));
                }
            }
        }
    }
}

/// `distance` for `depth`, and other words for the three directions.
fn extrude(definition: &mut Map<String, Value>, notes: &mut Vec<String>) {
    if !definition.contains_key("depth")
        && let Some(depth) = definition.remove("distance")
    {
        notes.push("the extrude takes `depth`, not `distance`".to_owned());
        definition.insert("depth".into(), depth);
    }
    for key in ["symmetric", "both_sides"] {
        let Some(value) = definition.get(key) else {
            continue;
        };
        let on = *value == json!(true) || *value == json!("yes");
        if on || *value == json!(false) || *value == json!("no") {
            definition.remove(key);
            if on {
                definition.insert("direction".into(), json!("symmetric"));
            }
            notes.push(format!("`{key}` is `direction`: \"symmetric\""));
        }
    }
    let Some(Value::String(given)) = definition.get("direction") else {
        return;
    };
    let meant = match squash(given).as_str() {
        "normal" | "positive" | "forwards" => "forward",
        "negative" | "backward" | "backwards" | "reversed" | "opposite" => "reverse",
        "both" | "bothsides" | "midplane" => "symmetric",
        _ => return,
    };
    notes.push(format!("`direction` \"{given}\" is \"{meant}\""));
    definition.insert("direction".into(), json!(meant));
}

/// The shapes a constraint or dimension gets written in: one point where a list goes,
/// `{"of": [...]}` for a constraint, and `value` inside a dimension's `of`.
fn shapes(map: &mut Map<String, Value>, notes: &mut Vec<String>) {
    const RELATIONS: [&str; 13] = [
        "coincident",
        "on",
        "horizontal",
        "vertical",
        "parallel",
        "perpendicular",
        "collinear",
        "equal",
        "tangent",
        "concentric",
        "midpoint",
        "symmetric",
        "fix",
    ];
    if let Some(Value::Array(items)) = map.get_mut("constraints") {
        for item in items.iter_mut().filter_map(Value::as_object_mut) {
            for kind in RELATIONS {
                let Some(value) = item.get_mut(kind) else {
                    continue;
                };
                let mut at = None;
                let meant = match value {
                    Value::String(one) => Some(json!([one])),
                    Value::Object(body) => {
                        at = body.get("at").cloned();
                        match ["of", "entity", "point", "points", "entities"]
                            .iter()
                            .find_map(|key| body.get(*key))
                        {
                            Some(Value::String(one)) => Some(json!([one])),
                            of => of.filter(|v| v.is_array()).cloned(),
                        }
                    }
                    _ => None,
                };
                if let Some(meant) = meant {
                    notes.push(format!("`{kind}` takes a list: {meant}"));
                    *value = meant;
                    if let Some(at) = at {
                        item.entry("at").or_insert(at);
                    }
                }
            }
        }
    }
    let Some(Value::Array(items)) = map.get_mut("dimensions") else {
        return;
    };
    for item in items.iter_mut().filter_map(Value::as_object_mut) {
        for kind in ["distance", "radius", "diameter", "angle"] {
            let Some(body) = item.get_mut(kind) else {
                continue;
            };
            if body.is_array() || body.is_string() {
                let of = match body.take() {
                    Value::String(one) => json!([one]),
                    list => list,
                };
                *body = json!({"of": of});
                notes.push(format!("`{kind}` is written {{\"of\": [...]}}"));
            }
            let Some(body) = body.as_object_mut() else {
                continue;
            };
            let inside: Vec<(&str, Value)> = ["value", "name", "driven", "at"]
                .into_iter()
                .filter_map(|key| Some((key, body.remove(key)?)))
                .collect();
            if let Some(of) = body.get_mut("of")
                && of.is_string()
            {
                notes.push(format!("`of` takes a list: [{of}]"));
                *of = json!([of.take()]);
            }
            for (key, value) in inside {
                notes.push(format!("`{key}` goes beside `{kind}`, not inside it"));
                item.entry(key).or_insert(value);
            }
        }
    }
}

/// A profile feature's sketch under `sketch`, or as a bare string under `profile`.
fn profile(definition: &mut Map<String, Value>, notes: &mut Vec<String>) {
    if !definition.contains_key("profile")
        && let Some(sketch) = definition.remove("sketch")
    {
        notes.push("the sketch goes under `profile`, as {\"sketch\": ...}".to_owned());
        definition.insert("profile".into(), sketch);
    }
    if let Some(value) = definition.get_mut("profile")
        && value.is_string()
    {
        notes.push("`profile` is written {\"sketch\": ...}".to_owned());
        *value = json!({"sketch": value.take()});
    }
}

/// `{"plane": "XY"}` is the datum plane; a feature's name under `plane`, `sketch` or `seed`
/// is its id. Goes through the whole definition.
fn references(part: &Part, value: &mut Value, notes: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if map.len() == 1
                && let Some(name) = map.get("plane").and_then(Value::as_str).and_then(datum)
            {
                notes.push(format!(
                    "the datum plane {name} is written {{\"datum\": \"{name}\"}}"
                ));
                *map = Map::from_iter([("datum".to_owned(), json!(name))]);
                return;
            }
            for (key, inner) in map.iter_mut() {
                if matches!(key.as_str(), "plane" | "sketch" | "seed") && inner.is_string() {
                    feature_name(part, inner, key == "sketch", notes);
                } else {
                    references(part, inner, notes);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| references(part, v, notes)),
        _ => {}
    }
}

/// The ways a sketch's plane gets written.
fn sketch_plane(part: &Part, definition: &mut Map<String, Value>, notes: &mut Vec<String>) {
    let Some(plane) = definition.get_mut("plane") else {
        return;
    };
    // `{"plane": {"plane": "XY"}}`: one wrapper too many.
    while let Some(inner) = plane
        .as_object()
        .filter(|m| m.len() == 1)
        .and_then(|m| m.get("plane").or_else(|| m.get("datum")))
        .filter(|v| v.is_object())
    {
        *plane = inner.clone();
    }
    let word = plane.as_str().map(str::to_owned).or_else(|| {
        let map = plane.as_object().filter(|m| m.len() == 1)?;
        let word = map.get("plane").or_else(|| map.get("datum"))?;
        word.as_str().map(str::to_owned)
    });
    let Some(word) = word else {
        return;
    };
    let meant = if let Some(name) = datum(&word) {
        json!({"datum": name})
    } else {
        let mut id = json!(word);
        feature_name(part, &mut id, false, notes);
        if id.as_str().is_none_or(|id| FeatureId::parse(id).is_err()) {
            return;
        }
        json!({"plane": id})
    };
    if *plane != meant {
        notes.push(format!("the sketch plane is written {meant}"));
        *plane = meant;
    }
}

/// A length written as text: its value in millimetres.
fn length(text: &str, values: &dyn Scope) -> Option<f64> {
    let quantity = Expr::parse(text).ok()?.eval_as(values, Dim::LENGTH).ok()?;
    Some(quantity.value).filter(|v| v.is_finite())
}

/// True if the expression follows a parameter or another name, so that it should stay linked.
fn has_name(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_'))
        .any(|w| !matches!(w, "mm" | "cm" | "m" | "in" | "pi"))
}

/// An id of the right shape made from a wrong one, not yet taken.
fn new_id(prefix: &str, wrong: &str, taken: &[String]) -> String {
    let mut stem: String = wrong
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    if stem.is_empty() {
        stem.push('x');
    }
    let mut id = format!("{prefix}_{stem}");
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{prefix}_{stem}{n}");
        n += 1;
    }
    id
}

/// Entity, constraint and dimension lists: ids of the right shape, plain numbers where the
/// entities take them, and a dimension where a circle's size was given as an expression.
fn sketch_items(map: &mut Map<String, Value>, values: &dyn Scope, notes: &mut Vec<String>) {
    lists(map, notes);
    shapes(map, notes);
    let mut taken: Vec<String> = ["entities", "constraints", "dimensions"]
        .iter()
        .filter_map(|key| map.get(*key)?.as_array())
        .flatten()
        .filter_map(|item| Some(item.get("id")?.as_str()?.to_owned()))
        .collect();
    let mut renamed = BTreeMap::new();
    let mut used = Vec::new();
    for key in ["entities", "constraints", "dimensions"] {
        let Some(Value::Array(items)) = map.get_mut(key) else {
            continue;
        };
        for item in items {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let (prefix, good) = if key == "entities" {
                ("e", EntityId::parse(id).is_ok())
            } else {
                ("c", ConstraintId::parse(id).is_ok())
            };
            if !good {
                let better = new_id(prefix, id, &taken);
                notes.push(format!("id `{id}` became `{better}`"));
                if key == "entities" {
                    renamed.insert(id.to_owned(), better.clone());
                }
                taken.push(better.clone());
                item["id"] = json!(better);
            }
            // Nothing refers to a constraint by its id, so a second one can have another.
            if key != "entities"
                && let Some(id) = item["id"].as_str().map(str::to_owned)
            {
                if used.contains(&id) {
                    let better = new_id("c", &id[2..], &taken);
                    notes.push(format!("the second `{id}` became `{better}`"));
                    taken.push(better.clone());
                    item["id"] = json!(better);
                } else {
                    used.push(id);
                }
            }
        }
    }
    for key in ["constraints", "dimensions"] {
        if let Some(Value::Array(items)) = map.get_mut(key) {
            for item in items.iter_mut().filter_map(Value::as_object_mut) {
                for (name, value) in item.iter_mut() {
                    if name != "id" && name != "value" {
                        rename(value, &renamed);
                    }
                }
            }
        }
    }

    let mut linked: Vec<(String, &str, String)> = Vec::new();
    if let Some(Value::Array(entities)) = map.get_mut("entities") {
        for entity in entities.iter_mut().filter_map(Value::as_object_mut) {
            let id = entity.get("id").and_then(Value::as_str).map(str::to_owned);
            for (kind, body) in entity.iter_mut() {
                let Value::Object(body) = body else {
                    continue;
                };
                if kind == "circle" {
                    circle_size(body, id.as_deref(), values, &mut linked, notes);
                }
                for point in ["from", "to", "center", "at", "major", "minor"] {
                    if let Some(Value::Array(pair)) = body.get_mut(point) {
                        for number in pair {
                            if let Some(mm) = number.as_str().and_then(|t| length(t, values)) {
                                notes.push(format!("{number} is {mm}"));
                                *number = json!(mm);
                            }
                        }
                    }
                }
            }
        }
    }
    fix_positions(map, values, notes);
    for (entity, kind, expression) in linked {
        let dimensions = map
            .entry("dimensions")
            .or_insert_with(|| json!([]))
            .as_array_mut();
        let Some(dimensions) = dimensions else {
            continue;
        };
        let sized = dimensions.iter().any(|d| {
            ["radius", "diameter"]
                .iter()
                .any(|k| d[k]["of"][0] == json!(entity))
        });
        if sized {
            continue;
        }
        let id = new_id("c", &format!("size{entity}"), &taken);
        taken.push(id.clone());
        notes.push(format!(
            "added the {kind} dimension `{id}` = `{expression}` on `{entity}`"
        ));
        dimensions.push(json!({"id": id, kind: {"of": [entity]}, "value": expression}));
    }
}

/// `{"c_w": {...}}`: items keyed by their ids.
fn keyed_by_id(map: &Map<String, Value>) -> Option<Value> {
    let keyed = !map.is_empty()
        && map
            .iter()
            .all(|(id, item)| (id.starts_with("e_") || id.starts_with("c_")) && item.is_object());
    keyed.then(|| {
        map.iter()
            .map(|(id, item)| {
                let mut item = item.clone();
                item["id"] = json!(id);
                item
            })
            .collect()
    })
}

/// A list sent as text or as its one item, and an entity's id written inside its shape.
fn lists(map: &mut Map<String, Value>, notes: &mut Vec<String>) {
    for key in ["entities", "constraints", "dimensions"] {
        let Some(value) = map.get_mut(key) else {
            continue;
        };
        if let Some(parsed) = value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .filter(|v| v.is_array() || v.is_object())
        {
            notes.push(format!("`{key}` is a list, not text"));
            *value = parsed;
        }
        if let Some(keyed) = value.as_object().and_then(keyed_by_id) {
            notes.push(format!("`{key}` is a list, each with its `id`"));
            *value = keyed;
        }
        if value.is_object() {
            notes.push(format!("`{key}` is a list"));
            *value = json!([value.take()]);
        }
    }
    let Some(Value::Array(entities)) = map.get_mut("entities") else {
        return;
    };
    for entity in entities.iter_mut().filter_map(Value::as_object_mut) {
        let inner = entity
            .values_mut()
            .filter_map(Value::as_object_mut)
            .find_map(|body| body.remove("id"));
        if let Some(id) = inner {
            notes.push("an entity's `id` goes beside its shape".to_owned());
            entity.entry("id").or_insert(id);
        }
    }
}

/// `fix` holds a point where it is drawn: `at` is that position, if it was left out or is not
/// two numbers.
fn fix_positions(map: &mut Map<String, Value>, values: &dyn Scope, notes: &mut Vec<String>) {
    let entities = map.get("entities").cloned().unwrap_or_default();
    let drawn = |reference: &str| -> Option<Value> {
        if reference == "origin" {
            return Some(json!([0.0, 0.0]));
        }
        let (id, point) = reference.split_once('.').unwrap_or((reference, ""));
        let entity = entities.as_array()?.iter().find(|e| e["id"] == id)?;
        let at = match point {
            "start" => &entity["line"]["from"],
            "end" => &entity["line"]["to"],
            "center" => &entity["circle"]["center"],
            "" => &entity["point"]["at"],
            _ => return None,
        };
        let at = match (point, at.is_null()) {
            ("start", true) => &entity["arc"]["from"],
            ("end", true) => &entity["arc"]["to"],
            ("center", true) => &entity["arc"]["center"],
            _ => at,
        };
        at.is_array().then(|| at.clone())
    };
    if let Some(Value::Array(dimensions)) = map.get_mut("dimensions") {
        for item in dimensions.iter_mut().filter_map(Value::as_object_mut) {
            named_place(item, notes);
        }
    }
    let Some(Value::Array(constraints)) = map.get_mut("constraints") else {
        return;
    };
    for item in constraints.iter_mut().filter_map(Value::as_object_mut) {
        named_place(item, notes);
        let Some(fixed) = item.get("fix") else {
            continue;
        };
        let reference = fixed.as_str().or_else(|| fixed[0].as_str());
        let Some(reference) = reference.map(str::to_owned) else {
            continue;
        };
        let given: Option<Vec<f64>> = item.get("at").and_then(Value::as_array).map(|pair| {
            pair.iter()
                .filter_map(|v| v.as_f64().or_else(|| length(v.as_str()?, values)))
                .collect()
        });
        let meant = match given.as_deref() {
            Some([x, y]) => Some(json!([x, y])),
            // Something else was asked for: the command says what `at` takes.
            _ if item.contains_key("at") => None,
            _ => drawn(&reference),
        };
        if let Some(meant) = meant
            && item.get("at") != Some(&meant)
        {
            notes.push(format!("`fix` holds `{reference}` at {meant}"));
            item.insert("at".into(), meant);
        }
    }
}

/// `at` takes two numbers. Where a point is named there instead: a `fix` of one point at
/// another is a coincidence of the two, and any other constraint has no use for it.
fn named_place(item: &mut Map<String, Value>, notes: &mut Vec<String>) {
    let Some(Value::String(at)) = item.get("at") else {
        return;
    };
    let at = at.clone();
    if at.trim_start().starts_with('[') {
        if let Ok(pair) = serde_json::from_str::<Value>(&at) {
            item.insert("at".into(), pair);
        }
        return;
    }
    let point = item
        .get("fix")
        .and_then(|f| f.as_str().or_else(|| f[0].as_str()))
        .map(str::to_owned);
    match point {
        Some(point) if at == point => {
            item.remove("at");
        }
        Some(point) if at == "origin" || at.starts_with("e_") => {
            item.remove("fix");
            item.remove("at");
            item.insert("coincident".into(), json!([at, point]));
            notes.push(format!("`{point}` at `{at}` is `coincident`"));
        }
        Some(_) => {}
        None => {
            item.remove("at");
            notes.push(format!("`at` takes [x, y]; \"{at}\" was left out"));
        }
    }
}

/// `radius` or `diameter` of a circle, as a number; an expression with a name is also noted
/// down, to be kept as a dimension.
fn circle_size(
    body: &mut Map<String, Value>,
    id: Option<&str>,
    values: &dyn Scope,
    linked: &mut Vec<(String, &'static str, String)>,
    notes: &mut Vec<String>,
) {
    let (kind, share) = if body.contains_key("radius") {
        ("radius", 1.0)
    } else if body.contains_key("diameter") {
        ("diameter", 0.5)
    } else {
        return;
    };
    let given = body[kind].clone();
    let size = match &given {
        Value::String(text) => length(text, values),
        other => other.as_f64(),
    };
    let Some(size) = size else {
        return;
    };
    if given.is_string() || kind == "diameter" {
        notes.push(format!("circle {kind} {given} is radius {}", size * share));
        body.remove(kind);
        body.insert("radius".into(), json!(size * share));
    }
    if let (Some(text), Some(id)) = (given.as_str(), id)
        && has_name(text)
    {
        linked.push((id.to_owned(), kind, text.to_owned()));
    }
}

/// Follows renamed entity ids in references such as `line1.end`.
fn rename(value: &mut Value, renamed: &BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            let (entity, point) = match text.split_once('.') {
                Some((entity, point)) => (entity, Some(point)),
                None => (text.as_str(), None),
            };
            if let Some(better) = renamed.get(entity) {
                *text = match point {
                    Some(point) => format!("{better}.{point}"),
                    None => better.clone(),
                };
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| rename(v, renamed)),
        Value::Object(map) => map.values_mut().for_each(|v| rename(v, renamed)),
        _ => {}
    }
}
