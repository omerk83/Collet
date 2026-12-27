//! The OpenCASCADE adapter against the conformance suite. Runs only in a build with OCCT.
#![cfg(occt)]

use collet_kernel_api::{Extent, KernelAdapter, Plane, Profile, conformance};
use collet_kernel_occt::OcctKernel;

#[test]
fn a_box_has_its_volume() {
    let mut kernel = OcctKernel::new().expect("kernel");
    assert_eq!(kernel.info().id, "occt");
    assert_eq!(kernel.info().version, "8.0.1");
    let out = kernel
        .extrude(
            &Profile::rectangle(10.0, 10.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("extrudes");
    let mass = kernel.mass_properties(out.bodies[0].id).expect("mass");
    assert!((mass.volume - 1000.0).abs() < 1e-9, "{}", mass.volume);
    // A call that makes no sense is an error, not a crash.
    assert!(kernel.fillet(out.bodies[0].id, &[]).is_err());
    assert!(
        kernel
            .extrude(
                &Profile::rectangle(0.0, 10.0),
                &Plane::XY,
                &Extent::blind(10.0)
            )
            .is_err()
    );
    assert_eq!(kernel.body_count(), 1);
}

#[test]
fn occt_passes_what_it_claims() {
    let report = conformance::run(&mut || Box::new(OcctKernel::new().expect("kernel")));
    println!("{report}");
    for (name, took) in &report.timings {
        println!("  {:>8.1} ms  {name}", took.as_secs_f64() * 1e3);
    }
    assert!(report.failed.is_empty(), "{report}");
    assert!(
        report.passed.iter().any(|name| name.starts_with("shell")),
        "{report}"
    );
}

#[test]
fn occt_renumbered_passes_the_same() {
    // The wrapper the corpus uses for invariant N1 must pass every operation through.
    let report = conformance::run(&mut || {
        Box::new(collet_kernel_api::shuffle::Shuffled::new(
            Box::new(OcctKernel::new().expect("kernel")),
            5,
        ))
    });
    assert!(report.failed.is_empty(), "{report}");
    assert!(
        report.passed.iter().any(|name| name.starts_with("revolve")),
        "{report}"
    );
    assert!(
        report.passed.iter().any(|name| name.starts_with("shell")),
        "{report}"
    );
}
