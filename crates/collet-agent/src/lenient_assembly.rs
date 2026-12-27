//! What a small model writes for an assembly call, turned into what the command takes: names
//! where ids go, `"xy"` for the datum plane, one id where a chain of ids goes.

use collet_app_core::Session;
use collet_core::{ComponentId, DocId};
use collet_doc::{Assembly, Document};
use serde_json::{Map, Value, json};

fn is_assembly_command(command: &str) -> bool {
    command.starts_with("assembly.")
        || command.starts_with("component.")
        || command.starts_with("mate.")
}

/// Replaces a component's name by its id.
fn component(assembly: &Assembly, value: &mut Value, notes: &mut Vec<String>) {
    let Value::String(wanted) = value else {
        return;
    };
    if ComponentId::parse(wanted).is_ok() {
        return;
    }
    if let Some(found) = assembly.components.iter().find(|c| &c.name == wanted) {
        notes.push(format!("component `{wanted}` is `{}`", found.id));
        *value = json!(found.id.to_string());
    }
}

fn element(assembly: &Assembly, side: &mut Map<String, Value>, notes: &mut Vec<String>) {
    if let Some(Value::String(one)) = side.get("component") {
        let one = one.clone();
        side.insert("component".into(), json!([one]));
    }
    if let Some(Value::Array(chain)) = side.get_mut("component")
        && let Some(first) = chain.first_mut()
    {
        component(assembly, first, notes);
    }
    if let Some(Value::String(datum)) = side.get_mut("datum") {
        let meant = match datum.to_ascii_uppercase().trim_end_matches(" PLANE") {
            "XY" => Some("XY"),
            "XZ" => Some("XZ"),
            "YZ" => Some("YZ"),
            "ORIGIN" => Some("origin"),
            _ => None,
        };
        if let Some(meant) = meant
            && meant != datum
        {
            *datum = meant.to_owned();
        }
        side.entry("component").or_insert_with(|| json!([]));
    }
}

/// Rewrites the arguments of an assembly command and says what was changed.
pub(crate) fn normalize(
    session: &Session,
    command: &str,
    args: &mut Map<String, Value>,
) -> Vec<String> {
    let mut notes = Vec::new();
    if !is_assembly_command(command) {
        return notes;
    }
    let project = &session.bus().working().project;
    if let Some(Value::String(wanted)) = args.get("assembly")
        && DocId::parse(wanted).is_err()
    {
        let mut named = project.assemblies().filter(|a| &a.name == wanted);
        if let (Some(found), None) = (named.next(), named.next()) {
            notes.push(format!("assembly `{wanted}` is `{}`", found.id));
            args.insert("assembly".into(), json!(found.id.to_string()));
        }
    }
    if matches!(command, "component.insert" | "component.replace")
        && let Some(Value::String(wanted)) = args.get("document")
        && DocId::parse(wanted).is_err()
    {
        let mut named = project.documents.iter().filter(|d| {
            matches!(d, Document::Part(_) | Document::Assembly(_)) && d.name() == Some(wanted)
        });
        if let (Some(found), None) = (named.next(), named.next()) {
            notes.push(format!("`{wanted}` is `{}`", found.id()));
            args.insert("document".into(), json!(found.id().to_string()));
        }
    }
    let assembly = args
        .get("assembly")
        .and_then(Value::as_str)
        .and_then(|id| project.assemblies().find(|a| a.id.to_string() == id));
    let Some(assembly) = assembly else {
        return notes;
    };
    if let Some(value) = args.get_mut("component") {
        component(assembly, value, &mut notes);
    }
    if let Some(Value::Array(list)) = args.get_mut("components") {
        for value in list {
            component(assembly, value, &mut notes);
        }
    }
    for side in ["a", "b"] {
        if let Some(Value::Object(side)) = args.get_mut(side) {
            element(assembly, side, &mut notes);
        }
    }
    notes
}
