//! Comparing two versions of a project (R6-5): what changed, as a list, and as colours on the
//! bodies.
//!
//! The list is made from the two projects alone (parts, features, parameters, by id; names and
//! values only for the words). The colours come from building both and matching bodies by the
//! feature that made them and their slot: a body only the newer version has is added, a body
//! only the older one has is removed, a body in both whose mesh differs is changed.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_doc::{Feature, Parameter, Part, Project};
use serde_json::Value;

use crate::modeling::DisplayBody;

/// Colour of a body only the newer version has (sRGB).
pub const ADDED: [f32; 3] = [0.20, 0.70, 0.35];
/// Colour of a body only the older version has.
pub const REMOVED: [f32; 3] = [0.85, 0.25, 0.25];
/// Colour of a body both have, with a different shape.
pub const CHANGED: [f32; 3] = [0.95, 0.65, 0.15];

/// How a thing differs between the two versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// Only the newer version has it.
    Added,
    /// Only the older version has it.
    Removed,
    /// Both have it; something about it differs.
    Changed,
}

/// What a change is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// A part.
    Part,
    /// A feature of a part.
    Feature,
    /// A parameter of the project or of a part.
    Parameter,
}

/// One line of the list of changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Added, removed or changed.
    pub kind: ChangeKind,
    /// What kind of thing.
    pub scope: Scope,
    /// The part it is in; empty for a part itself and for the project's parameters.
    pub part: String,
    /// Its name (the newer one if it was renamed).
    pub name: String,
    /// What differs, in words; empty for added and removed things.
    pub detail: String,
    /// For a feature, its id, so that the list can select it.
    pub id: String,
}

/// The result of comparing two versions.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// Parts, features and parameters that differ.
    pub changes: Vec<Change>,
    /// The bodies of both builds with the colours of the overlay; unchanged bodies keep
    /// their own look.
    pub bodies: Vec<DisplayBody>,
    /// How many bodies are added, removed and changed.
    pub counts: (usize, usize, usize),
}

fn short(value: &Value) -> String {
    let text = match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if text.chars().count() > 40 {
        let cut: String = text.chars().take(37).collect();
        format!("{cut}...")
    } else {
        text
    }
}

fn parameters(out: &mut Vec<Change>, part: &str, old: &[Parameter], new: &[Parameter]) {
    let find = |list: &[Parameter], id: &collet_core::ParamId| -> Option<Parameter> {
        list.iter().find(|p| &p.id == id).cloned()
    };
    let change = |kind, name: &str, detail: String| Change {
        kind,
        scope: Scope::Parameter,
        part: part.to_owned(),
        name: name.to_owned(),
        detail,
        id: String::new(),
    };
    for p in new {
        match find(old, &p.id) {
            None => out.push(change(ChangeKind::Added, &p.name, format!("= {}", p.expr))),
            Some(before) if before.name != p.name || before.expr != p.expr => {
                let detail = if before.name == p.name {
                    format!("{} -> {}", before.expr, p.expr)
                } else {
                    format!("was {} = {}; now = {}", before.name, before.expr, p.expr)
                };
                out.push(change(ChangeKind::Changed, &p.name, detail));
            }
            Some(_) => {}
        }
    }
    for p in old {
        if find(new, &p.id).is_none() {
            out.push(change(
                ChangeKind::Removed,
                &p.name,
                format!("= {}", p.expr),
            ));
        }
    }
}

fn feature_detail(old: &Feature, new: &Feature, moved: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if old.name != new.name {
        parts.push(format!("renamed from {}", old.name));
    }
    if old.suppressed != new.suppressed {
        parts.push(
            if new.suppressed {
                "suppressed"
            } else {
                "unsuppressed"
            }
            .to_owned(),
        );
    }
    if old.feature_type != new.feature_type {
        parts.push(format!(
            "type {} -> {}",
            old.feature_type.as_str(),
            new.feature_type.as_str()
        ));
    }
    let keys: std::collections::BTreeSet<&String> =
        old.definition.keys().chain(new.definition.keys()).collect();
    for key in keys {
        let (a, b) = (old.definition.get(key), new.definition.get(key));
        if a != b {
            parts.push(format!(
                "{key}: {} -> {}",
                a.map_or_else(|| "none".to_owned(), short),
                b.map_or_else(|| "none".to_owned(), short)
            ));
        }
    }
    if moved {
        parts.push("moved in the order".to_owned());
    }
    parts.join("; ")
}

fn features(out: &mut Vec<Change>, old: &Part, new: &Part) {
    let order = |part: &Part| -> Vec<collet_core::FeatureId> {
        part.features.iter().map(|f| f.id.clone()).collect()
    };
    let (old_order, new_order) = (order(old), order(new));
    // A feature moved if the features both versions share are in another order.
    let shared_old: Vec<_> = old_order.iter().filter(|i| new_order.contains(i)).collect();
    let shared_new: Vec<_> = new_order.iter().filter(|i| old_order.contains(i)).collect();
    let reordered = shared_old != shared_new;
    let all = |part: &Part| -> Vec<Arc<Feature>> {
        part.features
            .iter()
            .chain(part.detached.iter())
            .cloned()
            .collect()
    };
    let (old_all, new_all) = (all(old), all(new));
    let by_id = |list: &[Arc<Feature>]| -> BTreeMap<String, Arc<Feature>> {
        list.iter()
            .map(|f| (f.id.to_string(), Arc::clone(f)))
            .collect()
    };
    let (old_by, new_by) = (by_id(&old_all), by_id(&new_all));
    let change = |kind, f: &Feature, detail: String| Change {
        kind,
        scope: Scope::Feature,
        part: new.name.clone(),
        name: f.name.clone(),
        detail,
        id: f.id.to_string(),
    };
    for f in &new_all {
        match old_by.get(&f.id.to_string()) {
            None => out.push(change(
                ChangeKind::Added,
                f,
                f.feature_type.as_str().to_owned(),
            )),
            Some(before) => {
                let moved = reordered
                    && old_order.iter().position(|i| *i == f.id)
                        != new_order.iter().position(|i| *i == f.id)
                    && shared_position(&shared_old, &f.id) != shared_position(&shared_new, &f.id);
                let detail = feature_detail(before, f, moved);
                if !detail.is_empty() {
                    out.push(change(ChangeKind::Changed, f, detail));
                }
            }
        }
    }
    for f in &old_all {
        if !new_by.contains_key(&f.id.to_string()) {
            out.push(change(
                ChangeKind::Removed,
                f,
                f.feature_type.as_str().to_owned(),
            ));
        }
    }
}

fn shared_position(list: &[&collet_core::FeatureId], id: &collet_core::FeatureId) -> Option<usize> {
    list.iter().position(|i| *i == id)
}

/// The things that differ between two projects: parts, features and parameters, matched by
/// id.
pub fn diff_projects(old: &Project, new: &Project) -> Vec<Change> {
    let mut out = Vec::new();
    parameters(&mut out, "", &old.parameters, &new.parameters);
    for part in new.parts() {
        match old.part(&part.id) {
            None => out.push(Change {
                kind: ChangeKind::Added,
                scope: Scope::Part,
                part: String::new(),
                name: part.name.clone(),
                detail: String::new(),
                id: part.id.to_string(),
            }),
            Some(before) => {
                if before.name != part.name {
                    out.push(Change {
                        kind: ChangeKind::Changed,
                        scope: Scope::Part,
                        part: String::new(),
                        name: part.name.clone(),
                        detail: format!("renamed from {}", before.name),
                        id: part.id.to_string(),
                    });
                }
                parameters(&mut out, &part.name, &before.parameters, &part.parameters);
                features(&mut out, before, part);
            }
        }
    }
    for part in old.parts() {
        if new.part(&part.id).is_none() {
            out.push(Change {
                kind: ChangeKind::Removed,
                scope: Scope::Part,
                part: String::new(),
                name: part.name.clone(),
                detail: String::new(),
                id: part.id.to_string(),
            });
        }
    }
    out
}

fn key(body: &DisplayBody) -> (String, String, u32) {
    (body.part.clone(), body.feature.clone(), body.slot)
}

/// The overlay: the bodies of `new` (changed and unchanged) and those only `old` has, with
/// the colours of this module on what differs. Returns them with the counts of added,
/// removed and changed bodies.
pub fn overlay(
    old: Vec<DisplayBody>,
    new: Vec<DisplayBody>,
) -> (Vec<DisplayBody>, (usize, usize, usize)) {
    let old_by: BTreeMap<_, _> = old.iter().map(|b| (key(b), b)).collect();
    let new_keys: std::collections::BTreeSet<_> = new.iter().map(key).collect();
    let (mut added, mut removed, mut changed) = (0, 0, 0);
    let mut out = Vec::with_capacity(new.len());
    for mut body in new {
        match old_by.get(&key(&body)) {
            None => {
                body.colour = Some(ADDED);
                body.face_colours.clear();
                added += 1;
            }
            Some(before) if before.mesh != body.mesh || before.hidden != body.hidden => {
                body.colour = Some(CHANGED);
                body.face_colours.clear();
                changed += 1;
            }
            Some(_) => {}
        }
        out.push(body);
    }
    for mut body in old {
        if !new_keys.contains(&key(&body)) {
            body.colour = Some(REMOVED);
            body.face_colours.clear();
            body.hidden = false;
            removed += 1;
            out.push(body);
        }
    }
    (out, (added, removed, changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(feature: &str, triangles: usize) -> DisplayBody {
        DisplayBody {
            part: "p".into(),
            feature: feature.into(),
            slot: 0,
            colour: None,
            face_colours: Vec::new(),
            hidden: false,
            mesh: collet_kernel_api::Mesh {
                triangles: vec![[0, 0, 0]; triangles],
                ..Default::default()
            },
            faces: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
        }
    }

    #[test]
    fn overlay_colours_added_removed_and_changed_bodies() {
        let old = vec![body("a", 1), body("b", 1), body("c", 1)];
        let new = vec![body("a", 1), body("b", 2), body("d", 1)];
        let (bodies, counts) = overlay(old, new);
        assert_eq!(counts, (1, 1, 1));
        let colour = |f: &str| {
            bodies
                .iter()
                .find(|b| b.feature == f)
                .expect("a body")
                .colour
        };
        assert_eq!(colour("a"), None);
        assert_eq!(colour("b"), Some(CHANGED));
        assert_eq!(colour("c"), Some(REMOVED));
        assert_eq!(colour("d"), Some(ADDED));
    }
}
