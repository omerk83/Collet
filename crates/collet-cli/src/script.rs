//! Command scripts.
//!
//! A script is a JSON array of steps. Each step is one undo step:
//!
//! ```json
//! [
//!   {"command": "part.create", "params": {"name": "Bracket"}, "as": "part"},
//!   {"transaction": "Base block", "commands": [
//!     {"command": "feature.create", "params": {"part": "$part.id", "type": "builtin/sketch"}}
//!   ]},
//!   {"undo": true},
//!   {"redo": true}
//! ]
//! ```
//!
//! `"as": "name"` keeps a command's result. A later parameter whose whole value is the string
//! `$name` or `$name.field.field` is replaced by that result or the field inside it. Write `$$`
//! for a text that really starts with `$`. Inside a longer text, `${name.field}` is replaced by
//! the text found there: `"${extrude.id}/cap-end"` names a face of the feature kept as
//! `extrude`.

use std::collections::BTreeMap;

use collet_app_core::Session;
use collet_commands::{Actor, BusError};
use serde_json::{Value, json};

/// The outcome of a script.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// True if every step succeeded.
    pub ok: bool,
    /// One JSON object per executed command, undo or redo. The first failure is the last.
    pub steps: Vec<Value>,
}

pub(crate) type Variables = BTreeMap<String, Value>;

fn error(code: &str, message: impl std::fmt::Display) -> Value {
    json!({"code": code, "message": message.to_string()})
}

fn bus_error(e: &BusError) -> Value {
    let code = match e {
        BusError::Command(c) => c.code(),
        BusError::UnknownCommand(_) => "unknown_command",
        _ => "refused",
    };
    error(code, e)
}

/// The value `reference` (`name` or `name.field.field`) stands for.
fn lookup<'a>(reference: &str, variables: &'a Variables) -> Result<&'a Value, String> {
    let mut path = reference.split('.');
    let name = path.next().unwrap_or_default();
    let mut found = variables
        .get(name)
        .ok_or_else(|| format!("`${name}` is not defined"))?;
    for field in path {
        found = found
            .get(field)
            .ok_or_else(|| format!("`${reference}`: there is no `{field}`"))?;
    }
    Ok(found)
}

/// Replaces every `${name.field}` inside `text` by the text it stands for.
fn interpolate(text: &str, variables: &Variables) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find('}')
            .ok_or_else(|| format!("`{text}`: `${{` without `}}`"))?;
        let reference = &after[..end];
        match lookup(reference, variables)? {
            Value::String(found) => out.push_str(found),
            _ => return Err(format!("`${{{reference}}}` is not a text")),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Replaces `$name.field` and `${name.field}` references in `value`.
pub(crate) fn substitute(value: &Value, variables: &Variables) -> Result<Value, String> {
    match value {
        Value::String(text) => match text.strip_prefix('$') {
            Some(rest) if rest.starts_with('$') => Ok(Value::String(rest.to_owned())),
            _ if text.contains("${") => interpolate(text, variables).map(Value::String),
            Some(reference) => lookup(reference, variables).cloned(),
            None => Ok(value.clone()),
        },
        Value::Array(items) => items
            .iter()
            .map(|v| substitute(v, variables))
            .collect::<Result<_, _>>()
            .map(Value::Array),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| substitute(v, variables).map(|v| (k.clone(), v)))
            .collect::<Result<_, _>>()
            .map(Value::Object),
        other => Ok(other.clone()),
    }
}

/// Runs one `{"command", "params", "as"}` object. `in_transaction` says how.
fn command(
    session: &mut Session,
    step: &Value,
    variables: &mut Variables,
    in_transaction: bool,
) -> Value {
    let name = step
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = step.get("params").cloned().unwrap_or(Value::Null);
    let outcome = substitute(&params, variables)
        .map_err(|m| error("bad_reference", m))
        .and_then(|params| {
            let result = if in_transaction {
                session.execute(name, params)
            } else {
                session.run(Actor::Cli, name, params)
            };
            result.map_err(|e| bus_error(&e))
        });
    match outcome {
        Ok(result) => {
            if let Some(key) = step.get("as").and_then(Value::as_str) {
                variables.insert(key.to_owned(), result.clone());
            }
            json!({"command": name, "result": result})
        }
        Err(e) => json!({"command": name, "error": e}),
    }
}

fn failed(step: &Value) -> bool {
    step.get("error").is_some()
}

/// A script in progress: the results kept by `"as"` so far.
#[derive(Debug, Default)]
pub struct Script {
    variables: Variables,
}

impl Script {
    /// A script with nothing kept yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The results kept by `"as"`, by name.
    pub fn kept(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.variables.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Runs one step and appends what happened to `steps` (a transaction appends one object
    /// per command). Returns false if the step failed; an open transaction is then aborted.
    pub fn step(&mut self, session: &mut Session, step: &Value, steps: &mut Vec<Value>) -> bool {
        let variables = &mut self.variables;
        if step.get("command").is_some() {
            steps.push(command(session, step, variables, false));
        } else if let Some(label) = step.get("transaction").and_then(Value::as_str) {
            if let Err(e) = session.begin(Actor::Cli, label) {
                steps.push(json!({"transaction": label, "error": bus_error(&e)}));
                return false;
            }
            let commands = step.get("commands").and_then(Value::as_array);
            for inner in commands.into_iter().flatten() {
                steps.push(command(session, inner, variables, true));
                if steps.last().is_some_and(failed) {
                    break;
                }
            }
            if steps.last().is_some_and(failed) {
                let _ = session.abort();
            } else if let Err(e) = session.commit() {
                let _ = session.abort();
                steps.push(json!({"transaction": label, "error": bus_error(&e)}));
            }
        } else if step.get("undo").is_some() || step.get("redo").is_some() {
            let what = if step.get("undo").is_some() {
                "undo"
            } else {
                "redo"
            };
            let result = if what == "undo" {
                session.undo()
            } else {
                session.redo()
            };
            steps.push(match result {
                Ok(label) => json!({what: label}),
                Err(e) => json!({what: Value::Null, "error": error("refused", e)}),
            });
        } else {
            let e = error(
                "bad_script",
                "a step needs `command`, `transaction`, `undo` or `redo`",
            );
            steps.push(json!({"error": e}));
        }
        !steps.last().is_some_and(failed)
    }
}

/// Runs `script` against `session`. Stops at the first failure; an open transaction is
/// aborted. Nothing is saved here.
pub fn run(session: &mut Session, script: &Value) -> Report {
    let mut steps = Vec::new();
    let Some(list) = script.as_array() else {
        let e = error("bad_script", "a script is a JSON array of steps");
        return Report {
            ok: false,
            steps: vec![json!({"error": e})],
        };
    };
    let mut state = Script::new();
    for step in list {
        if !state.step(session, step, &mut steps) {
            break;
        }
    }
    let ok = !steps.iter().any(failed);
    Report { ok, steps }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references() {
        let mut variables = Variables::new();
        variables.insert("part".to_owned(), json!({"id": "d_x", "nested": {"n": 3}}));
        let input = json!({"a": "$part.id", "b": ["$part.nested.n", "$$5", "plain"], "c": "$part"});
        let output = substitute(&input, &variables).expect("resolves");
        assert_eq!(
            output,
            json!({"a": "d_x", "b": [3, "$5", "plain"], "c": {"id": "d_x", "nested": {"n": 3}}})
        );
        let inside = json!([
            "${part.id}/cap-end",
            "a ${part.id} b ${part.id}",
            "${part.nested.n}",
            "${part.id"
        ]);
        let inside = inside.as_array().expect("array");
        assert_eq!(substitute(&inside[0], &variables), Ok(json!("d_x/cap-end")));
        assert_eq!(substitute(&inside[1], &variables), Ok(json!("a d_x b d_x")));
        assert!(substitute(&inside[2], &variables).is_err(), "not a text");
        assert!(substitute(&inside[3], &variables).is_err(), "not closed");
        assert!(substitute(&json!("$nope"), &variables).is_err());
        assert!(substitute(&json!("$part.missing"), &variables).is_err());
    }
}
