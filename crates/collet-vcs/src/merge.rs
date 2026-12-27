//! The three-way merge at data level (ADR-0008, ADR-0021).
//!
//! Files are merged by name. A file changed on one side only is taken as it is. A file changed
//! on both sides is parsed as JSON and merged by key; lists whose elements carry an `id`
//! (sketch entities, constraints) are merged by that id, lists of plain strings (the feature
//! order of a part) as sets with an order check. Anything else that both sides changed
//! differently is a [`Conflict`], named by file and JSON pointer, which the caller settles with
//! a [`Resolution`] per conflict.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::{Files, Side};

/// A change both sides made differently, which only a person can settle.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// The file.
    pub path: String,
    /// The place in the file, a JSON pointer (`""` for the whole file).
    pub pointer: String,
    /// The text of the value in the common ancestor, if it existed.
    pub base: Option<String>,
    /// The value on our side (the branch being merged into), if it exists.
    pub ours: Option<String>,
    /// The value on their side (the branch merged in), if it exists.
    pub theirs: Option<String>,
}

/// How one conflict is settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// The file of the conflict.
    pub path: String,
    /// The pointer of the conflict.
    pub pointer: String,
    /// Which side's value wins.
    pub side: Side,
}

/// The outcome of a merge: the merged files and the conflicts that no resolution settled. With
/// conflicts left, `files` holds our side at those places.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    /// The merged files.
    pub files: Files,
    /// What is still in conflict.
    pub conflicts: Vec<Conflict>,
}

struct Ctx<'a> {
    path: &'a str,
    resolutions: &'a [Resolution],
    conflicts: Vec<Conflict>,
}

/// Merges `ours` and `theirs`, two descendants of `base`. `resolutions` settles conflicts found
/// by an earlier call.
pub fn merge_files(
    base: &Files,
    ours: &Files,
    theirs: &Files,
    resolutions: &[Resolution],
) -> Merged {
    let mut names: Vec<&String> = base
        .keys()
        .chain(ours.keys())
        .chain(theirs.keys())
        .collect();
    names.sort();
    names.dedup();
    let mut files = Files::new();
    let mut conflicts = Vec::new();
    for name in names {
        let (b, o, t) = (base.get(name), ours.get(name), theirs.get(name));
        let merged = if o == t || b == t {
            o.cloned()
        } else if b == o {
            t.cloned()
        } else {
            merge_file(name, b, o, t, resolutions, &mut conflicts)
        };
        if let Some(text) = merged {
            files.insert(name.clone(), text);
        }
    }
    Merged { files, conflicts }
}

fn merge_file(
    path: &str,
    base: Option<&String>,
    ours: Option<&String>,
    theirs: Option<&String>,
    resolutions: &[Resolution],
    conflicts: &mut Vec<Conflict>,
) -> Option<String> {
    let parse = |s: Option<&String>| s.map(|s| serde_json::from_str::<Value>(s));
    let (b, o, t) = (parse(base), parse(ours), parse(theirs));
    let json = |r: Option<Result<Value, _>>| match r {
        None => Some(None),
        Some(Ok(v)) => Some(Some(v)),
        Some(Err(_)) => None,
    };
    let (Some(b), Some(o), Some(t)) = (json(b), json(o), json(t)) else {
        // Not JSON: the whole file is the unit.
        return settle(path, "", base, ours, theirs, resolutions, conflicts);
    };
    let mut ctx = Ctx {
        path,
        resolutions,
        conflicts: Vec::new(),
    };
    let value = merge_value(b.as_ref(), o.as_ref(), t.as_ref(), "", &mut ctx);
    conflicts.append(&mut ctx.conflicts);
    value.map(|v| collet_doc::json::to_canonical(&v))
}

fn settle(
    path: &str,
    pointer: &str,
    base: Option<&String>,
    ours: Option<&String>,
    theirs: Option<&String>,
    resolutions: &[Resolution],
    conflicts: &mut Vec<Conflict>,
) -> Option<String> {
    match resolutions
        .iter()
        .find(|r| r.path == path && r.pointer == pointer)
    {
        Some(r) if r.side == Side::Theirs => theirs.cloned(),
        Some(_) => ours.cloned(),
        None => {
            conflicts.push(Conflict {
                path: path.to_owned(),
                pointer: pointer.to_owned(),
                base: base.cloned(),
                ours: ours.cloned(),
                theirs: theirs.cloned(),
            });
            ours.cloned()
        }
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    v.map(|v| serde_json::to_string(v).unwrap_or_default())
}

fn conflict(
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    pointer: &str,
    ctx: &mut Ctx<'_>,
) -> Option<Value> {
    let (b, o, t) = (text(base), text(ours), text(theirs));
    let mut found = Vec::new();
    let chosen = settle(
        ctx.path,
        pointer,
        b.as_ref(),
        o.as_ref(),
        t.as_ref(),
        ctx.resolutions,
        &mut found,
    );
    ctx.conflicts.append(&mut found);
    chosen.and_then(|s| serde_json::from_str(&s).ok())
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn merge_value(
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    pointer: &str,
    ctx: &mut Ctx<'_>,
) -> Option<Value> {
    if ours == theirs || base == theirs {
        return ours.cloned();
    }
    if base == ours {
        return theirs.cloned();
    }
    // An optional list (configurations) is left out when it is empty. Removing its last
    // element on one side must still merge element by element with the other side.
    if let (Some(Value::Array(b)), Some(Value::Array(kept)), None)
    | (Some(Value::Array(b)), None, Some(Value::Array(kept))) = (base, ours, theirs)
    {
        let none: &[Value] = &[];
        let (o, t) = match ours {
            Some(_) => (kept.as_slice(), none),
            None => (none, kept.as_slice()),
        };
        if let Some(merged) = merge_arrays(b, o, t, pointer, ctx) {
            return (!merged.is_empty()).then_some(Value::Array(merged));
        }
    }
    match (ours, theirs) {
        (Some(Value::Object(o)), Some(Value::Object(t))) => {
            let empty = Map::new();
            let b = match base {
                Some(Value::Object(b)) => b,
                _ => &empty,
            };
            Some(Value::Object(merge_objects(b, o, t, pointer, ctx)))
        }
        (Some(Value::Array(o)), Some(Value::Array(t))) => {
            let b = match base {
                Some(Value::Array(b)) => b.as_slice(),
                _ => &[],
            };
            match merge_arrays(b, o, t, pointer, ctx) {
                Some(merged) => Some(Value::Array(merged)),
                None => conflict(base, ours, theirs, pointer, ctx),
            }
        }
        _ => conflict(base, ours, theirs, pointer, ctx),
    }
}

fn merge_objects(
    base: &Map<String, Value>,
    ours: &Map<String, Value>,
    theirs: &Map<String, Value>,
    pointer: &str,
    ctx: &mut Ctx<'_>,
) -> Map<String, Value> {
    let mut keys: Vec<&String> = ours.keys().collect();
    keys.extend(theirs.keys().filter(|k| !ours.contains_key(*k)));
    let mut out = Map::new();
    for key in keys {
        let at = format!("{pointer}/{}", escape(key));
        if let Some(v) = merge_value(base.get(key), ours.get(key), theirs.get(key), &at, ctx) {
            out.insert(key.clone(), v);
        }
    }
    out
}

/// How a list's elements are told apart: by their `id` field, or by their own value if they
/// are strings.
fn key_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("id").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    }
}

fn keyed(list: &[Value]) -> Option<Vec<(String, &Value)>> {
    let mut seen = std::collections::BTreeSet::new();
    list.iter()
        .map(|v| key_of(v).map(|k| (k, v)))
        .collect::<Option<Vec<_>>>()
        .filter(|l| l.iter().all(|(k, _)| seen.insert(k.clone())))
}

/// Merges lists whose elements have keys. `None` if the lists are not keyed or the order was
/// changed on both sides in different ways.
fn merge_arrays(
    base: &[Value],
    ours: &[Value],
    theirs: &[Value],
    pointer: &str,
    ctx: &mut Ctx<'_>,
) -> Option<Vec<Value>> {
    let (b, o, t) = (keyed(base)?, keyed(ours)?, keyed(theirs)?);
    let index = |l: &[(String, &Value)]| -> BTreeMap<String, Value> {
        l.iter().map(|(k, v)| (k.clone(), (*v).clone())).collect()
    };
    let (bm, om, tm) = (index(&b), index(&o), index(&t));
    // Order of the keys all three lists share decides which list is the template.
    let common: Vec<&String> = b
        .iter()
        .map(|(k, _)| k)
        .filter(|k| om.contains_key(*k) && tm.contains_key(*k))
        .collect();
    let order = |l: &[(String, &Value)]| -> Vec<String> {
        l.iter()
            .filter(|(k, _)| common.contains(&k))
            .map(|(k, _)| k.clone())
            .collect()
    };
    let (bo, oo, to) = (order(&b), order(&o), order(&t));
    let template_is_ours = if oo == to || to == bo {
        true
    } else if oo == bo {
        false
    } else {
        return None;
    };
    let (first, second) = if template_is_ours { (&o, &t) } else { (&t, &o) };
    let mut keys: Vec<&String> = first.iter().map(|(k, _)| k).collect();
    keys.extend(
        second
            .iter()
            .map(|(k, _)| k)
            .filter(|k| !first.iter().any(|(f, _)| f == *k)),
    );
    let mut out = Vec::new();
    for key in keys {
        let at = format!("{pointer}/{}", escape(key));
        if let Some(v) = merge_value(bm.get(key), om.get(key), tm.get(key), &at, ctx) {
            out.push(v);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn part(configurations: Value) -> Files {
        let mut part = json!({"id": "p", "name": "Bracket"});
        if !configurations.is_null() {
            part["configurations"] = configurations;
        }
        Files::from([("part.json".to_owned(), part.to_string())])
    }

    fn configurations(merged: &Merged) -> Value {
        let part: Value = serde_json::from_str(&merged.files["part.json"]).expect("JSON");
        part["configurations"].clone()
    }

    fn long(depth: &str, color: &str) -> Value {
        json!({"id": "cfg_a", "name": "Long", "color": color,
               "features": {"f1": {"values": {"depth": depth}}}})
    }

    #[test]
    fn configurations_merge_by_id() {
        // Each side adds one and edits another key of the shared one.
        let base = part(json!([long("10 mm", "#000000")]));
        let ours = part(json!([long("12 mm", "#000000"), {"id": "cfg_b", "name": "B"}]));
        let theirs = part(json!([long("10 mm", "#ffffff"), {"id": "cfg_c", "name": "C"}]));
        let merged = merge_files(&base, &ours, &theirs, &[]);
        assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
        assert_eq!(
            configurations(&merged),
            json!([long("12 mm", "#ffffff"), {"id": "cfg_b", "name": "B"},
                   {"id": "cfg_c", "name": "C"}])
        );
    }

    #[test]
    fn one_value_of_a_configuration_changed_twice_is_one_conflict() {
        let side = |d| part(json!([long(d, "#000000")]));
        let merged = merge_files(&side("10 mm"), &side("12 mm"), &side("14 mm"), &[]);
        let pointers: Vec<_> = merged
            .conflicts
            .iter()
            .map(|c| c.pointer.as_str())
            .collect();
        assert_eq!(pointers, ["/configurations/cfg_a/features/f1/values/depth"]);
    }

    #[test]
    fn removing_the_last_configuration_merges_with_an_added_one() {
        let base = part(json!([long("10 mm", "#000000")]));
        let none = part(Value::Null);
        let added = part(json!([long("10 mm", "#000000"), {"id": "cfg_b", "name": "B"}]));
        for (ours, theirs) in [(&none, &added), (&added, &none)] {
            let merged = merge_files(&base, ours, theirs, &[]);
            assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
            assert_eq!(
                configurations(&merged),
                json!([{"id": "cfg_b", "name": "B"}])
            );
        }
        // Removed on one side, edited on the other: that one element is the conflict.
        let edited = part(json!([long("12 mm", "#000000")]));
        let merged = merge_files(&base, &none, &edited, &[]);
        assert_eq!(merged.conflicts[0].pointer, "/configurations/cfg_a");
    }
}
