//! Scripted agent provider loaded from a JSON file for `collet-pilot --agent-script`.
//!
//! No network and no API key: each turn replays canned text and tool calls so pilot scripts
//! (scenarios 2 and 3) can exercise the in-window Agent panel end to end.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use collet_agent::provider::{Provider, ProviderError, ProviderFactory, Reply, Request, Stop};
use serde_json::{Value, json};

/// One scripted tool call inside a step.
#[derive(Debug, Clone)]
struct ScriptCall {
    id: String,
    name: String,
    arguments: Value,
}

/// One scripted model reply inside a turn.
#[derive(Debug, Clone)]
struct ScriptStep {
    text: String,
    calls: Vec<ScriptCall>,
    delay_ms: u64,
}

/// A factory that hands out scripted turns loaded from JSON, in order.
#[derive(Debug, Clone)]
pub struct FileScriptFactory {
    turns: Arc<Mutex<VecDeque<Vec<ScriptStep>>>>,
}

impl FileScriptFactory {
    /// Loads a scripted agent file from `path`.
    ///
    /// Accepts either `{"turns": [[step, ...], ...]}` for multi-turn scripts or `[step, ...]`
    /// as shorthand for a single turn.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("reading agent script `{}`: {e}", path.display()))?;
        let value: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parsing agent script `{}`: {e}", path.display()))?;
        Self::from_json(&value)
    }

    /// Parses a scripted agent definition from JSON.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let raw_turns: Vec<&Value> = if value.is_array() {
            vec![value]
        } else if let Some(turns) = value.get("turns").and_then(Value::as_array) {
            turns.iter().collect()
        } else {
            return Err("agent script must be a JSON array of steps or {\"turns\": [...]}".into());
        };

        let mut turns = VecDeque::new();
        for (ti, turn_val) in raw_turns.iter().enumerate() {
            let steps_arr = turn_val
                .as_array()
                .ok_or_else(|| format!("turn {ti} must be an array of steps"))?;
            let mut steps = Vec::with_capacity(steps_arr.len());
            for (si, step_val) in steps_arr.iter().enumerate() {
                let obj = step_val
                    .as_object()
                    .ok_or_else(|| format!("turn {ti} step {si} must be an object"))?;
                let text = obj
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let delay_ms = obj.get("delay_ms").and_then(Value::as_u64).unwrap_or(0);
                let mut calls = Vec::new();
                if let Some(raw_calls) = obj.get("calls") {
                    let arr = raw_calls
                        .as_array()
                        .ok_or_else(|| format!("turn {ti} step {si} `calls` must be an array"))?;
                    for (ci, call_val) in arr.iter().enumerate() {
                        let cobj = call_val.as_object().ok_or_else(|| {
                            format!("turn {ti} step {si} call {ci} must be an object")
                        })?;
                        let id = cobj
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("c{}_{}", si + 1, ci + 1));
                        let name = cobj
                            .get("name")
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                format!("turn {ti} step {si} call {ci} is missing `name`")
                            })?
                            .to_owned();
                        let arguments = cobj.get("arguments").cloned().unwrap_or_else(|| json!({}));
                        calls.push(ScriptCall {
                            id,
                            name,
                            arguments,
                        });
                    }
                }
                steps.push(ScriptStep {
                    text,
                    calls,
                    delay_ms,
                });
            }
            turns.push_back(steps);
        }
        Ok(Self {
            turns: Arc::new(Mutex::new(turns)),
        })
    }
}

impl ProviderFactory for FileScriptFactory {
    fn name(&self) -> String {
        "Scripted (pilot)".to_owned()
    }

    fn ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn make(&self) -> Result<Box<dyn Provider>, String> {
        let steps = self
            .turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .ok_or_else(|| "the agent script has no more turns".to_owned())?;
        Ok(Box::new(FileScriptProvider {
            steps: VecDeque::from(steps),
        }))
    }
}

struct FileScriptProvider {
    steps: VecDeque<ScriptStep>,
}

impl Provider for FileScriptProvider {
    fn complete(
        &mut self,
        request: &Request<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Reply, ProviderError> {
        let Some(step) = self.steps.pop_front() else {
            return Ok(Reply::say("(script ended)"));
        };
        if step.delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(step.delay_ms));
        }
        if !step.text.is_empty() {
            on_text(&step.text);
        }
        let results = collect_tool_results(request);
        if step.calls.is_empty() {
            return Ok(Reply {
                content: if step.text.is_empty() {
                    Vec::new()
                } else {
                    vec![json!({"type": "text", "text": step.text})]
                },
                stop: Stop::EndTurn,
            });
        }
        let mut content = Vec::new();
        if !step.text.is_empty() {
            content.push(json!({"type": "text", "text": step.text}));
        }
        for call in step.calls {
            let args = substitute(&call.arguments, &results);
            content.push(json!({
                "type": "tool_use",
                "id": call.id,
                "name": call.name,
                "input": args,
            }));
        }
        Ok(Reply {
            content,
            stop: Stop::ToolUse,
        })
    }
}

/// Maps each earlier `tool_use_id` in `request.messages` to its parsed JSON result payload.
fn collect_tool_results(request: &Request<'_>) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    for msg in request.messages {
        for block in &msg.content {
            if block["type"] != "tool_result" {
                continue;
            }
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            let parsed = match &block["content"] {
                Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
                other => other.clone(),
            };
            // Tool results wrap the command output in `{"result": ...}`; expose `result` if
            // present so `$t1.id` and `$t1.parts.0.id` both work directly.
            let payload = parsed.get("result").cloned().unwrap_or(parsed);
            map.insert(id.to_owned(), payload);
        }
    }
    map
}

/// Replaces string placeholders of the form `"$<call_id>.<path>"` inside `value`.
fn substitute(value: &Value, results: &HashMap<String, Value>) -> Value {
    match value {
        Value::String(s) => resolve_placeholder(s, results).unwrap_or_else(|| value.clone()),
        Value::Array(items) => Value::Array(items.iter().map(|v| substitute(v, results)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, results)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

fn resolve_placeholder(text: &str, results: &HashMap<String, Value>) -> Option<Value> {
    let rest = text.strip_prefix('$')?;
    let mut parts = rest.split('.');
    let call_id = parts.next()?;
    let mut current = results.get(call_id)?;
    for segment in parts {
        if let Ok(index) = segment.parse::<usize>() {
            current = current.get(index)?;
        } else {
            current = current.get(segment)?;
        }
    }
    Some(current.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use collet_agent::provider::{Message, Role};

    #[test]
    fn placeholder_resolves_ids_and_nested_paths() {
        let msg = Message {
            role: Role::User,
            content: vec![
                json!({
                    "type": "tool_result",
                    "tool_use_id": "t1",
                    "content": json!({"result": {"id": "p_abc"}}).to_string()
                }),
                json!({
                    "type": "tool_result",
                    "tool_use_id": "m1",
                    "content": json!({"result": {"parts": [{"id": "p_existing"}]}}).to_string()
                }),
            ],
        };
        let req = Request {
            system: "",
            tools: &[],
            messages: &[msg],
        };
        let map = collect_tool_results(&req);
        let input = json!({"part": "$t1.id", "existing": "$m1.parts.0.id", "literal": "5 mm"});
        let out = substitute(&input, &map);
        assert_eq!(out["part"], "p_abc");
        assert_eq!(out["existing"], "p_existing");
        assert_eq!(out["literal"], "5 mm");
    }
}
