//! A shorter tool list for a slow model.
//!
//! A model on a small computer reads the tool list at tens of tokens a second, and the whole
//! list is some 17,000 tokens. This drops the groups of tools a request does not speak of
//! and the parts of the schemas a model can do without. A group comes back as soon as the
//! person's words (or a follow-up from the checks) mention it, or once one of its tools has
//! been called, so the list only ever grows within a conversation. That matters: the list
//! is at the start of the prompt, and the server reads again from the first byte that
//! differs.

use serde_json::Value;

use crate::Tool;
use crate::provider::{Message, Role};
use crate::shapes;

/// Tools that are left out unless asked for: the start of their names, and the words (found
/// anywhere in what the person wrote, in lower case) that bring them in.
const GROUPS: &[(&[&str], &[&str])] = &[
    (
        &["configuration_"],
        &["configuration", "design table", "variant"],
    ),
    (&["print_"], &["print", "slice", "filament", "overhang"]),
    (
        &["frame_from_loads"],
        &[
            "frame", "load", "shelf", "bench", "rack", "stand", "weld", " kg",
        ],
    ),
    (&["drawing_export"], &["export", "pdf", "dxf", "print"]),
    (
        &["part_export"],
        &["export", "stl", "3mf", "step file", ".step"],
    ),
    (
        &["part_import_step", "step_faces", "step_compare"],
        &["import", "step file", ".step", "stp"],
    ),
    (
        &["appearance_", "body_"],
        &[
            "colour",
            "color",
            "appearance",
            "body",
            "bodies",
            "hide",
            "show",
        ],
    ),
    (
        &["property_", "part_template"],
        &["property", "properties", "template", "part number"],
    ),
    (
        &["material_"],
        &["material", "mass", "weigh", "gram", "density"],
    ),
    (
        &[
            "sketch_trim",
            "sketch_extend",
            "sketch_offset",
            "sketch_mirror",
            "sketch_fillet",
            "sketch_slot",
            "sketch_polygon",
            "sketch_move",
            "sketch_set_construction",
            "sketch_set_hidden",
            "sketch_convert_entities",
            "sketch_add_reference",
            "sketch_add_external_reference",
            "sketch_update_external_references",
            "sketch_set_external_reference",
        ],
        &[
            "trim",
            "extend",
            "offset",
            "mirror",
            "slot",
            "polygon",
            "hexagon",
            "construction",
            "move",
            "convert",
            "reference",
            "project",
        ],
    ),
    // The drawing tools a plain drawing does not need. Together they are longer than all
    // the rest of a short list, and a slow model reads every byte before its first word.
    (
        &["annotation_"],
        &[
            "annotation",
            "note",
            "datum",
            "gd&t",
            "surface finish",
            "weld",
            "revision",
            "feature control",
        ],
    ),
    (
        &["table_", "balloon_"],
        &["table", "balloon", "parts list", "bom", "assembly drawing"],
    ),
    (
        &[
            "sheet_add",
            "sheet_move",
            "sheet_delete",
            "sheet_set_field",
            "sheet_set_format",
        ],
        &["sheets", "second sheet", "title block", "sheet format"],
    ),
    (
        &[
            "drawing_property",
            "drawing_template",
            "drawing_title_block",
            "drawing_link",
            "drawing_rename",
            "drawing_delete",
            "drawing_set",
        ],
        &[
            "title block",
            "template",
            "property",
            "properties",
            "link",
            "rename",
            "delete",
        ],
    ),
    (&["view_set", "view_delete"], &["move", "delete", "remove"]),
    (&["dimension_set"], &["toleranc", " fit", "precision"]),
    // `dimension_add` does the same, one at a time.
    (&["dimension_add_many"], &[]),
    (DRAWING, DRAWING_WORDS),
    (
        &["script_"],
        &["script", "custom feature", "new feature type"],
    ),
    (
        &[
            "document_replace",
            "project_set_units",
            "plane_set_hidden",
            "rollback_set",
            "freeze_set",
            "feature_reorder",
            "feature_suppress",
            "feature_rename",
            "part_delete",
            "part_rename",
            "parameter_rename",
            "parameter_delete",
            "requirement_edit",
            "requirement_delete",
            "equations_list",
        ],
        &[
            "rename",
            "delete",
            "remove",
            "reorder",
            "suppress",
            "roll",
            "freeze",
            "equation",
            "restore",
            "put it back",
        ],
    ),
    (
        ASSEMBLY,
        &[
            "assembl",
            "component",
            " mate ",
            "mates",
            "mating",
            "interfer",
            "hinge",
            "together",
        ],
    ),
    (
        &["view_picture", "section_picture"],
        &["picture", "look", "view", "screenshot", "section"],
    ),
];

/// The tools that also come when the project already has an assembly.
const ASSEMBLY: &[&str] = &["assembly_", "component_", "mate_"];

/// The words that bring the drawing tools.
const DRAWING_WORDS: &[&str] = &["drawing", "sheet", "title block", "balloon", "parts list"];

/// The tools that also come when the project already has a drawing and the person did not
/// say the word.
const DRAWING: &[&str] = &[
    "drawing_",
    "sheet_",
    "dimension_",
    "annotation_",
    "view_add",
    "view_set",
    "view_delete",
    "table_",
    "balloon_",
    "annotation_",
];

/// The tools that write sketches and features by hand. For a plain request they are held
/// back, so that a small model takes the shape tools.
const RAW: &[&str] = &["sketch_", "feature_create"];

/// Starts of words that ask for more than boxes, cylinders and round holes.
const MORE_THAN_SHAPES: &[&str] = &[
    "sketch",
    "fillet",
    "chamfer",
    "rounded",
    "radius",
    "revolv",
    "revolution",
    "turned",
    "shaft",
    "lathe",
    "pattern",
    "loft",
    "sweep",
    "swept",
    "shell",
    "hollow",
    "draft",
    "taper",
    "slot",
    "spline",
    "arc",
    "curve",
    "angle",
    "degree",
    "slop",
    "thread",
    "mirror",
    "symmetr",
    "rib",
    "gusset",
    "pocket",
    "counterbor",
    "countersink",
    "countersunk",
    "polygon",
    "hex",
    "triang",
    "trapez",
    "ellip",
    "cone",
    "conical",
    "frustum",
    "sphere",
    "dome",
    "torus",
    "coil",
    "spring",
    "helix",
    "flange",
    "offset",
    "thin",
    "wrap",
    "engrav",
    "bend",
    "groove",
    "keyway",
    "elbow",
    "split",
];

/// Inputs of a command that the short list leaves out unless their group's word was said.
const INPUTS: &[(&str, &str)] = &[("template", "template"), ("configuration", "configuration")];

/// What the person (or the checks) wrote, in lower case.
fn words(messages: &[Message]) -> String {
    let mut text = String::new();
    for message in messages.iter().filter(|m| m.role == Role::User) {
        for block in &message.content {
            if let Some(piece) = block["text"].as_str() {
                text.push_str(&piece.to_lowercase());
                text.push('\n');
            }
        }
    }
    text
}

/// True if a tool said that the project has `kind` (`assemblies` or `drawings`).
fn has(messages: &[Message], kind: &str) -> bool {
    messages
        .iter()
        .flat_map(|m| &m.content)
        .filter(|b| b["type"] == "tool_result")
        .any(|b| b["content"].to_string().contains(kind))
}

/// True if the tools that write sketches and features by hand have to come: the request
/// asks for more than the shape tools make, the project had features before the model made
/// any, a shape tool failed, or the model reached for them (`feature_schema` is the way to
/// ask).
fn needs_raw(messages: &[Message], words: &str, called: &[&str]) -> bool {
    let asked = words
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| MORE_THAN_SHAPES.iter().any(|stem| word.starts_with(stem)));
    if asked
        || called
            .iter()
            .any(|n| *n == "feature_schema" || RAW.iter().any(|r| n.starts_with(r)))
    {
        return true;
    }
    let mut uses: Vec<(&str, &str)> = Vec::new();
    let mut made = false;
    for block in messages.iter().flat_map(|m| &m.content) {
        if block["type"] == "tool_use" {
            let name = block["name"].as_str().unwrap_or_default();
            made |= shapes::NAMES.contains(&name);
            uses.push((block["id"].as_str().unwrap_or_default(), name));
        } else if block["type"] == "tool_result" {
            let name = uses
                .iter()
                .find(|(id, _)| block["tool_use_id"] == *id)
                .map_or("", |(_, name)| name);
            let failed = block["is_error"] == true && shapes::NAMES.contains(&name);
            let existing =
                !made && name == "model_tree" && block["content"].to_string().contains("builtin/");
            if failed || existing {
                return true;
            }
        }
    }
    false
}

/// The names of the tools the model has called.
fn called(messages: &[Message]) -> Vec<&str> {
    messages
        .iter()
        .filter(|m| m.role == Role::Assistant)
        .flat_map(|m| &m.content)
        .filter(|b| b["type"] == "tool_use")
        .filter_map(|b| b["name"].as_str())
        .collect()
}

/// The tools of `tools` to send with `messages`, each made shorter. Tools this module does
/// not know are kept.
pub fn shorten(tools: &[Tool], messages: &[Message]) -> Vec<Tool> {
    let words = words(messages);
    let called = called(messages);
    let said = |any: &[&str]| any.iter().any(|w| words.contains(w));
    let assembled = has(messages, "assemblies");
    // Where the words brought the drawing tools, a drawing made later must not change
    // the list: the model would read the whole prompt again.
    let drawn = !said(DRAWING_WORDS) && has(messages, "drawings");
    // Only where there is something else to build with.
    let raw = !tools
        .iter()
        .any(|t| shapes::NAMES.contains(&t.name.as_str()))
        || needs_raw(messages, &words, &called);
    let mut short = tools
        .iter()
        .filter(|tool| raw || !RAW.iter().any(|r| tool.name.starts_with(r)))
        .filter(|tool| {
            (assembled && ASSEMBLY.iter().any(|n| tool.name.starts_with(n)))
                // Export waits for its own words.
                || (drawn
                    && tool.name != "drawing_export"
                    && DRAWING.iter().any(|n| tool.name.starts_with(n)))
                || called.contains(&tool.name.as_str())
                || GROUPS
                    .iter()
                    .find(|(names, _)| names.iter().any(|n| tool.name.starts_with(n)))
                    .is_none_or(|(_, any)| said(any))
        })
        .map(|tool| {
            let mut tool = tool.clone();
            // The same two sentences on forty tools; the system prompt says it once.
            if let Some(at) = tool.description.find(" One undo step") {
                tool.description.truncate(at);
            }
            for (input, word) in INPUTS {
                if !words.contains(word)
                    && let Some(properties) = tool.input_schema["properties"].as_object_mut()
                {
                    properties.remove(*input);
                }
            }
            prune(&mut tool.input_schema);
            tool
        })
        .collect::<Vec<_>>();
    // The shape tools first: a model takes what it reads first.
    short.sort_by_key(|t| !shapes::NAMES.contains(&t.name.as_str()));
    short
}

/// Takes out of a schema what says nothing to a model, and the definitions nothing refers to.
fn prune(schema: &mut Value) {
    strip(schema);
    loop {
        let text = schema.to_string();
        let Some(defs) = schema.get_mut("$defs").and_then(Value::as_object_mut) else {
            return;
        };
        let before = defs.len();
        defs.retain(|name, _| text.contains(&format!("\"#/$defs/{name}\"")));
        if defs.is_empty() {
            if let Some(object) = schema.as_object_mut() {
                object.remove("$defs");
            }
            return;
        }
        if defs.len() == before {
            return;
        }
    }
}

fn strip(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("format");
            if map.get("default").is_some_and(Value::is_null) {
                map.remove("default");
            }
            // Keys under `properties` are names of inputs, not keywords of a schema.
            for (key, inner) in map.iter_mut() {
                match (key.as_str(), inner) {
                    ("properties" | "$defs", Value::Object(named)) => {
                        named.values_mut().for_each(strip);
                    }
                    (_, inner) => strip(inner),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(strip),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(name: &str) -> Tool {
        Tool {
            name: name.into(),
            description: "Does it. One undo step in the window's history.".into(),
            input_schema: json!({"type": "object", "properties": {
                "format": {"type": "string", "format": "x", "default": null},
                "template": {"anyOf": [{"$ref": "#/$defs/T"}]}},
                "$defs": {"T": {"$ref": "#/$defs/U"}, "U": {"type": "string"}}}),
            mutating: true,
        }
    }

    fn names(tools: &[Tool]) -> Vec<&str> {
        tools.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn a_group_comes_with_its_word_or_once_it_was_called() {
        let tools = [
            tool("feature_create"),
            tool("print_check"),
            tool("report_step"),
        ];
        let plain = [Message::user("A 20 mm cube")];
        assert_eq!(
            names(&shorten(&tools, &plain)),
            ["feature_create", "report_step"]
        );
        let asked = [Message::user("Can it be Printed?")];
        assert_eq!(shorten(&tools, &asked).len(), 3);
        let used = [
            Message::user("cube"),
            Message {
                role: Role::Assistant,
                content: vec![json!({"type": "tool_use", "name": "print_check"})],
            },
        ];
        assert_eq!(shorten(&tools, &used).len(), 3);
    }

    #[test]
    fn drawing_tools_wait_for_a_drawing() {
        let tools = [
            tool("dimension_add"),
            tool("view_add"),
            tool("balloon_add"),
            tool("view_picture"),
            tool("feature_create"),
        ];
        let plain = [Message::user("A plate with these dimensions")];
        assert_eq!(names(&shorten(&tools, &plain)), ["feature_create"]);
        let asked = [Message::user("Make a drawing of it")];
        assert_eq!(
            names(&shorten(&tools, &asked)),
            ["dimension_add", "view_add", "feature_create"]
        );
        let listed = [Message::user("A drawing with a parts list")];
        assert!(names(&shorten(&tools, &listed)).contains(&"balloon_add"));
        let open = [
            Message::user("Move the front one"),
            Message {
                role: Role::User,
                content: vec![json!({"type": "tool_result", "content": "{\"drawings\":[]}"})],
            },
        ];
        assert_eq!(shorten(&tools, &open).len(), 4);
    }

    #[test]
    fn sketch_tools_wait_until_the_shape_tools_are_not_enough() {
        let tools = [
            tool("feature_create"),
            tool("feature_schema"),
            tool("sketch_add"),
            tool("add_block"),
        ];
        let plain = "Model an L bracket: a profile 50 mm wide, legs 5 mm thick, extruded 30 mm";
        let short = |messages: &[Message]| names(&shorten(&tools, messages)).join(" ");
        assert_eq!(short(&[Message::user(plain)]), "add_block feature_schema");
        assert!(short(&[Message::user("A block with a 2 mm fillet")]).contains("feature_create"));
        let turn = |name: &str, failed: bool, content: &str| {
            [
                Message::user(plain),
                Message {
                    role: Role::Assistant,
                    content: vec![json!({"type": "tool_use", "id": "1", "name": name})],
                },
                Message {
                    role: Role::User,
                    content: vec![json!({"type": "tool_result", "tool_use_id": "1",
                                         "is_error": failed, "content": content})],
                },
            ]
        };
        assert!(!short(&turn("add_block", false, "builtin/extrude")).contains("sketch_add"));
        assert!(short(&turn("add_block", true, "no")).contains("sketch_add"));
        assert!(short(&turn("feature_schema", false, "")).contains("sketch_add"));
        assert!(short(&turn("model_tree", false, "builtin/sketch")).contains("sketch_add"));
    }

    #[test]
    fn a_drawing_made_does_not_change_the_list() {
        let tools = [
            tool("drawing_create"),
            tool("drawing_export"),
            tool("view_add"),
            tool("add_block"),
        ];
        let asked = Message::user("A plate, then a drawing of it");
        let made = [
            asked.clone(),
            Message {
                role: Role::User,
                content: vec![json!({"type": "tool_result",
                                     "content": "{\"path\":\"drawings/plate\"}"})],
            },
        ];
        assert_eq!(
            names(&shorten(&tools, &[asked])),
            names(&shorten(&tools, &made))
        );
    }

    #[test]
    fn schemas_lose_only_what_says_nothing() {
        let short = &shorten(&[tool("feature_create")], &[Message::user("x")])[0];
        assert_eq!(short.description, "Does it.");
        assert_eq!(
            short.input_schema,
            json!({"type": "object", "properties": {"format": {"type": "string"}}})
        );
        let kept = &shorten(&[tool("feature_create")], &[Message::user("template")])[0];
        assert!(kept.input_schema["$defs"]["U"].is_object());
    }
}
