//! A feature the kernel could not build: what to put in a report of it
//! (docs/plan/kernel-gaps.md, section 6).
//!
//! The report is the ordinary one ([`crate::report`]): the person reads it and decides to
//! send it. With the project files it is enough to reproduce the failure without a window:
//! `collet-cli rebuild --project <folder>`.

/// Whether a failed feature's message says the kernel refused, not that the definition is
/// wrong or a reference was lost.
pub fn is_kernel_limit(message: &str) -> bool {
    const OPERATIONS: [&str; 14] = [
        "Extrude",
        "Revolve",
        "Sweep",
        "Loft",
        "Boolean",
        "Fillet",
        "Chamfer",
        "Shell",
        "Draft",
        "FullRound",
        "Split",
        "Transform",
        "Import",
        "Check",
    ];
    message.starts_with("the kernel ")
        || OPERATIONS
            .iter()
            .any(|op| message.contains(&format!("{op} failed: ")))
}

/// The title and the text a report of the failure starts with.
pub fn report(feature: &str, feature_type: &str, message: &str) -> (String, String) {
    let kind = feature_type
        .trim_start_matches("builtin/")
        .replace('_', " ");
    (
        format!("Kernel limit: {kind} failed"),
        format!(
            "Collet could not build \"{feature}\" ({feature_type}).\n\n{message}\n\n\
             What I was trying to make:\n"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_of_the_kernel_is_a_limit_and_a_wrong_definition_is_not() {
        assert!(is_kernel_limit(
            "Fillet failed: the fillet could not be built"
        ));
        assert!(is_kernel_limit("the kernel does not support shell"));
        assert!(!is_kernel_limit(
            "radius: `-1 mm` is -1 mm; it must be more than zero"
        ));
        assert!(!is_kernel_limit(
            "edges: none of the selected edges exists any more"
        ));
    }

    #[test]
    fn the_report_names_the_feature_and_its_reason() {
        let (title, text) = report("Round corner", "builtin/face_fillet", "Fillet failed: x");
        assert_eq!(title, "Kernel limit: face fillet failed");
        assert!(text.contains("Round corner") && text.contains("Fillet failed: x"));
    }
}
