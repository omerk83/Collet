//! STEP import unifies faces a file leaves split. Runs only in a build with OCCT.
#![cfg(occt)]

use collet_kernel_api::{ExchangeFormat, Extent, KernelAdapter, Plane, Profile};
use collet_kernel_occt::OcctKernel;

/// A body that goes out and comes back keeps its faces and stays valid. This guards the unify
/// pass on import; a file with split coplanar faces needs a hand-made STEP, not yet in the
/// repository (docs/plan/kernel-gaps.md, B7/B8).
#[test]
fn an_exported_box_comes_back_as_six_valid_faces() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let block = kernel
        .extrude(
            &Profile::rectangle(20.0, 10.0),
            &Plane::XY,
            &Extent::blind(5.0),
        )
        .expect("box")
        .bodies[0]
        .id;
    let bytes = kernel
        .export(ExchangeFormat::Step, &[block])
        .expect("export");
    let bodies = kernel.import(ExchangeFormat::Step, &bytes).expect("import");
    assert_eq!(bodies.len(), 1);
    let topology = kernel.topology(bodies[0]).expect("topology");
    assert_eq!(topology.faces.len(), 6);
    assert!(kernel.check(bodies[0]).expect("check").valid);
}
