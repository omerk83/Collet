//! Which of a sheet metal feature's fields do nothing here, so that the panel hides them as
//! SolidWorks does.

use super::Editing;
use crate::model::Model;

const BASE_FLANGE: &str = "builtin/base_flange";

/// The fields of the open panel that the feature will not read. A tab (a base flange after
/// the part's first) takes the sheet's values and is as thick as the sheet; a first base
/// flange from a closed sketch is a flat plate, which has no depth.
pub(super) fn unused(model: &Model) -> &'static [&'static str] {
    let Some(editing) = &model.editing else {
        return &[];
    };
    if editing.kind.type_name != BASE_FLANGE {
        return &[];
    }
    if is_tab(model, editing) {
        return &["thickness", "radius", "k_factor", "depth", "end", "flip"];
    }
    let closed = editing
        .kind
        .params
        .iter()
        .position(|p| p.key == "profile")
        .and_then(|at| editing.values[at]["sketch"].as_str())
        .is_some_and(|sketch| super::regions::is_closed(model, &editing.part, sketch));
    if closed {
        &["depth", "end", "flip"]
    } else {
        &[]
    }
}

/// True if a base flange of the part comes before the one being created or edited.
fn is_tab(model: &Model, editing: &Editing) -> bool {
    let Some(session) = &model.session else {
        return false;
    };
    let project = &session.bus().working().project;
    // A new feature is in the working copy too, once previewed, and is not its own base.
    let own = editing.feature.as_deref().or(editing.made.as_deref());
    project
        .parts()
        .filter(|p| p.id.as_str() == editing.part)
        .flat_map(|p| p.features.iter())
        .take_while(|f| Some(f.id.as_str()) != own)
        .any(|f| f.feature_type.as_str() == BASE_FLANGE && !f.suppressed)
}
