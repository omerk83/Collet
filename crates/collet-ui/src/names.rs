//! Messages in the user's words: the ids in a message from the document or the solver are
//! replaced by the names on screen (`Line 2`, `D1`, `Extrude1 end face`).

use std::collections::HashMap;

use serde_json::Value;

use crate::Model;

/// What each id is called.
#[derive(Debug, Default)]
pub(crate) struct Names(HashMap<String, String>);

impl Names {
    /// The features of the model, and the entities and relations of the open sketch.
    pub(crate) fn of(model: &Model) -> Names {
        let mut names = Names::default();
        let parts = model
            .display
            .as_ref()
            .and_then(|d| d.report["parts"].as_array());
        for feature in parts
            .into_iter()
            .flatten()
            .filter_map(|p| p["features"].as_array())
            .flatten()
        {
            if let (Some(id), Some(name)) = (feature["id"].as_str(), feature["name"].as_str()) {
                names.0.insert(id.to_owned(), name.to_owned());
            }
        }
        let cached = model
            .sketch
            .editor
            .as_ref()
            .and_then(|e| e.cache.as_ref())
            .map(|(_, contents)| contents);
        // The entities of every built sketch, numbered within it; the open sketch, read
        // last, names its own.
        for feature in model
            .display
            .as_ref()
            .and_then(|d| d.report["parts"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|p| p["features"].as_array())
            .flatten()
        {
            names.sketch(&feature["sketch"]["entities"], &Value::Null, &Value::Null);
        }
        if let Some(held) = model.sketch.space.as_ref().and_then(|e| e.held()) {
            let (dimensions, relations): (Vec<_>, Vec<_>) = held
                .stored
                .iter()
                .cloned()
                .partition(|item| item.get("value").is_some());
            names.sketch(&Value::Null, &relations.into(), &dimensions.into());
        }
        if let Some(contents) = cached {
            names.sketch(
                &contents.entities,
                &contents.constraints,
                &contents.dimensions,
            );
        }
        names
    }

    fn sketch(&mut self, entities: &Value, constraints: &Value, dimensions: &Value) {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for entity in list(entities) {
            let kind = [
                ("line", "Line"),
                ("arc", "Arc"),
                ("circle", "Circle"),
                ("ellipse", "Ellipse"),
                ("spline", "Spline"),
                ("point", "Point"),
                ("text", "Text"),
            ]
            .into_iter()
            .find(|(key, _)| entity.get(key).is_some());
            if let (Some(id), Some((_, kind))) = (entity["id"].as_str(), kind) {
                let n = counts.entry(kind).or_insert(0);
                *n += 1;
                self.0.insert(id.to_owned(), format!("{kind} {n}"));
            }
        }
        for item in list(constraints) {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            let rule = item
                .as_object()
                .and_then(|o| o.keys().find(|k| !["id", "at"].contains(&k.as_str())))
                .map_or_else(|| "a".to_owned(), |k| k.replace('_', " "));
            self.0.insert(id.to_owned(), format!("the {rule} relation"));
        }
        for (position, item) in list(dimensions).iter().enumerate() {
            if let Some(id) = item["id"].as_str() {
                self.0.insert(
                    id.to_owned(),
                    crate::sketch::dimension::name_of(item, position),
                );
            }
        }
    }

    /// `text` with every id replaced by its name. An id with no name (something just
    /// removed) becomes the kind of thing it was.
    pub(crate) fn readable(&self, text: &str) -> String {
        let text = &self.topology(text);
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let mut out = String::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let end = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            if end == 0 {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                rest = &rest[c.len_utf8()..];
                continue;
            }
            let (word, after) = rest.split_at(end);
            rest = after;
            let Some(name) = self.name(word) else {
                out.push_str(word);
                continue;
            };
            // Ids are written in backticks; a name needs none.
            let quoted = out.ends_with('`');
            if quoted {
                out.pop();
            }
            out.push_str(&name);
            // `/cap-end` of a face name, or `.start` of a point.
            if let Some(role) = rest.strip_prefix('/') {
                let end = role
                    .find(|c: char| !(is_word(c) || c == '-'))
                    .unwrap_or(role.len());
                let face = match &role[..end] {
                    "cap-end" => "end face".to_owned(),
                    "cap-start" => "start face".to_owned(),
                    other => format!("{} face", other.replace('-', " ")),
                };
                out.push(' ');
                out.push_str(&self.readable(&face));
                rest = &role[end..];
            } else if let Some(point) = rest.strip_prefix('.') {
                let end = point.find(|c| !is_word(c)).unwrap_or(point.len());
                if end > 0 {
                    out.push_str("'s ");
                    out.push_str(&point[..end]);
                    out.push_str(" point");
                    rest = &point[end..];
                }
            }
            if quoted {
                rest = rest.strip_prefix('`').unwrap_or(rest);
            }
        }
        // A path into the file format means nothing on screen.
        match out.find("entities[") {
            Some(at) => match out[at..].find(": ") {
                Some(colon) => format!("{}{}", &out[..at], &out[at + colon + 2..]),
                None => out,
            },
            None => out,
        }
    }

    /// `text` with every whole face, edge or vertex name in it put in words.
    fn topology(&self, text: &str) -> String {
        let named = |id: &str| self.0.get(id).cloned();
        let ends = |c: char| c.is_whitespace() || c == '`';
        let mut out = String::new();
        for piece in text.split_inclusive(ends) {
            let word = piece.trim_end_matches(ends);
            let bare = word.trim_end_matches([':', ';', ',', '.']);
            let looks =
                bare.starts_with("f_") || bare.starts_with("(f_") || bare.starts_with("<f_");
            match collet_app_core::readable::topology_name(bare, &named).filter(|_| looks) {
                Some(name) => {
                    // Ids are written in backticks; a name needs none.
                    if out.ends_with('`') {
                        out.pop();
                    }
                    out.push_str(&name);
                    out.push_str(&word[bare.len()..]);
                    let after = &piece[word.len()..];
                    out.push_str(after.strip_prefix('`').unwrap_or(after));
                }
                None => out.push_str(piece),
            }
        }
        out
    }

    /// What `id` is called on screen.
    pub(crate) fn name(&self, word: &str) -> Option<String> {
        if let Some(name) = self.0.get(word) {
            return Some(name.clone());
        }
        let (prefix, suffix) = word.split_once('_')?;
        // Minted ids: a letter, then eight of lowercase letters and digits.
        let minted = suffix.len() == 8
            && suffix
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        let kind = match prefix {
            "e" => "a removed entity",
            "c" => "a removed relation",
            "f" => "a feature",
            _ => return None,
        };
        minted.then(|| kind.to_owned())
    }
}

/// `text` as the user should read it.
pub(crate) fn readable(model: &Model, text: &str) -> String {
    Names::of(model).readable(text)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn stored_names_of_faces_and_edges_are_put_in_words() {
        let mut names = Names::default();
        names
            .0
            .insert("f_p03hz1vd".to_owned(), "Extrude1".to_owned());
        names.0.insert("e_a1b2c3d4".to_owned(), "Line 2".to_owned());
        assert_eq!(
            names.readable("Face: f_p03hz1vd/side/e_a1b2c3d4"),
            "Face: Extrude1 side face (Line 2)"
        );
        assert_eq!(
            names.readable("(f_p03hz1vd/cap-end|f_p03hz1vd/side/e_a1b2c3d4)"),
            "edge between Extrude1 side face (Line 2) and Extrude1 end face"
        );
        assert_eq!(
            names.readable("waits for `f_p03hz1vd/cap-start`, then stops."),
            "waits for Extrude1 start face, then stops."
        );
    }

    #[test]
    fn ids_become_the_names_on_screen() {
        let mut names = Names::default();
        names.sketch(
            &json!([{"id": "e_a", "line": {}}, {"id": "e_b", "line": {}}]),
            &json!([{"id": "c_t", "tangent": ["e_a", "e_b"]}]),
            &json!([{"id": "c_d", "distance": ["e_a"]}]),
        );
        names.0.insert("f_x".to_owned(), "Extrude1".to_owned());
        assert_eq!(
            names.readable("`e_a` and `e_b.start` do not meet"),
            "Line 1 and Line 2's start point do not meet"
        );
        assert_eq!(
            names.readable("`c_d`: the distance is -5"),
            "D1: the distance is -5"
        );
        assert_eq!(
            names.readable("`c_t` adds nothing"),
            "the tangent relation adds nothing"
        );
        assert_eq!(
            names.readable("Face: f_x/cap-end"),
            "Face: Extrude1 end face"
        );
        assert_eq!(
            names.readable("`e_vruyram8` is gone"),
            "a removed entity is gone"
        );
        assert_eq!(
            names.readable("sketch `Sketch1`: entities[0].text: the string is empty"),
            "sketch `Sketch1`: the string is empty"
        );
    }
}
