//! Reading the fields of a feature definition.

use collet_doc::Object;
use serde_json::Value;

/// Fails if `object` has a key that is not in `known`.
pub fn only(object: &Object, known: &[&str], at: &str) -> Result<(), String> {
    match object.keys().find(|k| !known.contains(&k.as_str())) {
        Some(key) => Err(format!("{at}unknown key `{key}`")),
        None => Ok(()),
    }
}

/// A required string field.
pub fn string<'a>(object: &'a Object, key: &str) -> Result<&'a str, String> {
    match object.get(key) {
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(format!("{key}: expected text")),
        None => Err(format!("{key}: missing")),
    }
}

/// An expression field. A JSON number is accepted and means the same as its text.
pub fn expression(object: &Object, key: &str) -> Result<String, String> {
    match object.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(_) => Err(format!("{key}: expected an expression such as \"10 mm\"")),
        None => Err(format!("{key}: missing")),
    }
}

/// An optional field that must be one of `allowed`; `default` if absent.
pub fn choice<'a>(
    object: &'a Object,
    key: &str,
    allowed: &[&'a str],
    default: &'a str,
) -> Result<&'a str, String> {
    match object.get(key) {
        None => Ok(default),
        Some(Value::String(text)) if allowed.contains(&text.as_str()) => Ok(text),
        Some(_) => Err(format!("{key}: expected one of {}", allowed.join(", "))),
    }
}

/// A required object field.
pub fn object<'a>(object: &'a Object, key: &str) -> Result<&'a Object, String> {
    match object.get(key) {
        Some(Value::Object(inner)) => Ok(inner),
        Some(_) => Err(format!("{key}: expected an object")),
        None => Err(format!("{key}: missing")),
    }
}

/// The same object with its keys in `order`; keys not in `order` are dropped (call [`only`]
/// first).
pub fn ordered(mut object: Object, order: &[&str]) -> Object {
    let mut out = Object::new();
    for key in order {
        if let Some(value) = object.remove(*key) {
            out.insert((*key).to_owned(), value);
        }
    }
    out
}
