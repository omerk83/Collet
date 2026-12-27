//! The cut that built-in features and scripts share.

use collet_kernel_api::BoolOp;

use crate::{BodyRef, FeatureError, ModelingApi};

/// The message of a cut that takes no material away. A pattern leaves out a copy that says
/// this, as long as another copy cuts.
pub const CUTS_NOTHING: &str = "operation: the cut does not touch the part";

/// Subtracts `tools` from each of `targets`. As in SolidWorks, a cut that removes nothing,
/// or everything, is an error. Where the kernel cannot tell a volume, neither is checked.
pub fn cut(
    api: &mut dyn ModelingApi,
    targets: Vec<BodyRef>,
    tools: &[BodyRef],
) -> Result<(), FeatureError> {
    let total = |api: &mut dyn ModelingApi, bodies: &[BodyRef]| {
        bodies
            .iter()
            .try_fold(0.0, |sum, body| Some(sum + api.volume(*body)?))
    };
    let before = total(api, &targets);
    let mut left = Vec::new();
    for target in targets {
        left.extend(api.boolean(BoolOp::Subtract, target, tools)?);
    }
    if left.is_empty() {
        return Err(FeatureError::invalid(
            "operation: the cut would remove the whole body",
        ));
    }
    if let (Some(before), Some(after)) = (before, total(api, &left)) {
        // Above the noise of measuring the same solid twice.
        if before - after <= before * 1e-11 + 1e-7 {
            return Err(FeatureError::invalid(CUTS_NOTHING));
        }
    }
    Ok(())
}
