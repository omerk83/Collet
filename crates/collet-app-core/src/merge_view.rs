//! What the merge screen shows before a merge is accepted (15-3): the project on each side and
//! as merged, each built and compared with the current one, and the conflicts in words.

use std::collections::BTreeMap;

use collet_vcs::{Conflict, Files};
use serde_json::Value;

use crate::compare::Comparison;

/// The longest value a conflict shows; a longer one is a whole feature or list.
const LONG: usize = 60;

/// Which project of a merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeChoice {
    /// The current branch, as it is now.
    Mine,
    /// The branch merged in.
    Theirs,
    /// The result of the merge with the current choices.
    Merged,
}

/// One of the three projects, built.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeSide {
    /// What differs from the current project, with the bodies to draw.
    pub comparison: Comparison,
    /// How many features do not build.
    pub failing: usize,
}

/// A conflict and the words for it.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeConflict {
    /// What a [`collet_vcs::Resolution`] names.
    pub conflict: Conflict,
    /// Where it is, by the names of the things.
    pub place: String,
    /// The value on the current branch.
    pub mine: String,
    /// The value on the branch merged in.
    pub theirs: String,
}

/// A merge that has not happened yet.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeScreen {
    /// Every conflict, settled or not.
    pub conflicts: Vec<MergeConflict>,
    /// The current project.
    pub mine: MergeSide,
    /// The other branch's project.
    pub theirs: Result<MergeSide, String>,
    /// The merged project; an error if the choices make one that cannot be opened.
    pub merged: Result<MergeSide, String>,
}

impl MergeScreen {
    /// The side `choice` names.
    pub fn side(&self, choice: MergeChoice) -> Result<&MergeSide, &str> {
        match choice {
            MergeChoice::Mine => Ok(&self.mine),
            MergeChoice::Theirs => self.theirs.as_ref().map_err(String::as_str),
            MergeChoice::Merged => self.merged.as_ref().map_err(String::as_str),
        }
    }
}

/// The names of everything in the files that has an id and a name.
fn names_by_id(value: &Value, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(o) => {
            if let (Some(Value::String(id)), Some(Value::String(name))) =
                (o.get("id"), o.get("name"))
            {
                out.entry(id.clone()).or_insert_with(|| name.clone());
            }
            o.values().for_each(|v| names_by_id(v, out));
        }
        Value::Array(a) => a.iter().for_each(|v| names_by_id(v, out)),
        _ => {}
    }
}

fn file_name_of(files: &[&Files], path: &str) -> Option<String> {
    files.iter().find_map(|f| {
        let value: Value = serde_json::from_str(f.get(path)?).ok()?;
        value.get("name")?.as_str().map(str::to_owned)
    })
}

fn place(files: &[&Files], names: &BTreeMap<String, String>, conflict: &Conflict) -> String {
    let path = conflict.path.as_str();
    let mut words = Vec::new();
    if let Some((folder, _)) = path.split_once("/features/") {
        words.extend(file_name_of(files, &format!("{folder}/part.json")));
    }
    words.push(file_name_of(files, path).unwrap_or_else(|| path.to_owned()));
    for step in conflict.pointer.split('/').skip(1) {
        let step = step.replace("~1", "/").replace("~0", "~");
        words.push(names.get(&step).cloned().unwrap_or(step));
    }
    words.join(" > ")
}

fn shown(value: Option<&String>, names: &BTreeMap<String, String>) -> String {
    let Some(value) = value else {
        return "(deleted)".to_owned();
    };
    let mut text = match serde_json::from_str::<Value>(value) {
        Ok(Value::String(s)) => s,
        _ => value.clone(),
    };
    for (id, name) in names {
        text = text.replace(id, name);
    }
    if text.chars().count() > LONG || text.contains('\n') {
        "(edited)".to_owned()
    } else {
        text
    }
}

/// The conflicts in words, the names taken from the current project first.
pub(crate) fn describe(
    conflicts: Vec<Conflict>,
    mine: &Files,
    theirs: &Files,
) -> Vec<MergeConflict> {
    let files = [mine, theirs];
    let mut names = BTreeMap::new();
    for text in files.iter().flat_map(|f| f.values()) {
        if let Ok(value) = serde_json::from_str(text) {
            names_by_id(&value, &mut names);
        }
    }
    conflicts
        .into_iter()
        .map(|conflict| MergeConflict {
            place: place(&files, &names, &conflict),
            mine: shown(conflict.ours.as_ref(), &names),
            theirs: shown(conflict.theirs.as_ref(), &names),
            conflict,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflict_is_named_by_part_feature_and_field() {
        let files = Files::from([
            (
                "parts/a/part.json".to_owned(),
                r#"{"id":"p1","name":"Bracket","configurations":[{"id":"cfg_a","name":"Long"}]}"#
                    .to_owned(),
            ),
            (
                "parts/a/features/f1.extrude.json".to_owned(),
                r#"{"id":"f1","name":"Boss"}"#.to_owned(),
            ),
        ]);
        let conflict = |path: &str, pointer: &str| Conflict {
            path: path.to_owned(),
            pointer: pointer.to_owned(),
            base: None,
            ours: Some("\"12 mm\"".to_owned()),
            theirs: None,
        };
        let found = describe(
            vec![
                conflict("parts/a/features/f1.extrude.json", "/definition/depth"),
                conflict("parts/a/part.json", "/configurations/cfg_a"),
            ],
            &files,
            &files,
        );
        assert_eq!(found[0].place, "Bracket > Boss > definition > depth");
        assert_eq!(found[1].place, "Bracket > configurations > Long");
        assert_eq!(
            (found[0].mine.as_str(), found[0].theirs.as_str()),
            ("12 mm", "(deleted)")
        );
    }
}
