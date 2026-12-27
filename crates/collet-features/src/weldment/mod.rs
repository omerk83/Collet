//! Welded frames (weldments).

mod bead;
mod end_cap;
mod frame;
mod gusset;
mod member;
mod profiles;
mod trim;

pub use bead::{BEAD_TYPE, WeldBead};
pub use end_cap::EndCap;
pub use frame::{FrameLoad, FramePlan, FrameSpec, MemberCheck, plan_frame};
pub use gusset::Gusset;
pub use member::{MEMBER_TYPE, StructuralMember, member_size};
pub use profiles::{flat_sides, section_reach};
pub use trim::TrimExtend;

use collet_doc::{Object, Selection};
use collet_rebuild::{BodyRef, Entity, FeatureError, ModelingApi};
use serde_json::Value;

/// A list of face selections under `key`, at least one.
fn face_list(definition: &Object, key: &str) -> Result<Vec<Selection>, String> {
    match definition.get(key) {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("{key}[{i}]: {e}")))
            .collect(),
        Some(Value::Array(_)) | None => Err(format!("{key}: pick a face")),
        Some(_) => Err(format!("{key}: expected a list of face selections")),
    }
}

/// Exactly one face selection under `key`.
fn one_face(definition: &Object, key: &str) -> Result<Selection, String> {
    match <[Selection; 1]>::try_from(face_list(definition, key)?) {
        Ok([one]) => Ok(one),
        Err(_) => Err(format!("{key}: pick one face")),
    }
}

/// The one face `selection` names now.
fn resolve_face(
    api: &mut dyn ModelingApi,
    selection: &Selection,
    key: &str,
) -> Result<(BodyRef, Entity), FeatureError> {
    let selected = api.select(selection)?;
    match selected.items[..] {
        [item @ (_, Entity::Face(_))] => Ok(item),
        [] => Err(FeatureError::lost(format!(
            "{key}: the selected face no longer exists"
        ))),
        _ => Err(FeatureError::invalid(format!(
            "{key}: this must select exactly one face"
        ))),
    }
}

/// Refuses a face that is not the end of a member: its name does not come from a member's
/// `xstart` or `xend`, or from an end that Trim/Extend made (`e_t<n>x`).
fn require_end(
    api: &mut dyn ModelingApi,
    face: (BodyRef, Entity),
    key: &str,
) -> Result<(), FeatureError> {
    let drawn = api.face_rim(face)?.drawn;
    let is_end = drawn.is_some_and(|entity| {
        let name = entity.as_str();
        let trimmed = name
            .strip_prefix("e_t")
            .and_then(|rest| rest.strip_suffix('x'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        name.ends_with("xstart") || name.ends_with("xend") || trimmed
    });
    if is_end {
        return Ok(());
    }
    Err(FeatureError::invalid(format!(
        "{key}: pick the end face of a member, not one of its sides"
    )))
}
