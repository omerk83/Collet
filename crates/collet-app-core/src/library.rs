//! The standard parts built into the application (task 19-2).

use std::sync::{Arc, OnceLock};

use collet_rebuild::FeatureSet;
pub use collet_script::library::StandardPart;

/// Every standard part. The scripts are part of the program, so a failure to read one is a
/// bug that the tests catch; the list is then empty.
pub fn standard_parts() -> &'static [StandardPart] {
    static PARTS: OnceLock<Vec<StandardPart>> = OnceLock::new();
    PARTS.get_or_init(|| collet_script::library::load().unwrap_or_default())
}

/// The standard part called `id`.
pub fn standard_part(id: &str) -> Option<&'static StandardPart> {
    standard_parts().iter().find(|p| p.id == id)
}

/// `set` and the standard parts' feature types.
pub(crate) fn with_library(mut set: FeatureSet) -> FeatureSet {
    for part in standard_parts() {
        set = set.with(Arc::new(part.script.clone()));
    }
    set
}
