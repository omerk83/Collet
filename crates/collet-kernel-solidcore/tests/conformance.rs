//! The conformance suite on solidcore.
#![cfg(feature = "solidcore")]

use collet_kernel_api::conformance;
use collet_kernel_solidcore::SolidcoreKernel;

#[test]
fn solidcore_passes_what_it_claims() {
    let started = std::time::Instant::now();
    let report = conformance::run(&mut || Box::new(SolidcoreKernel::new()));
    println!("{report}");
    for (name, took) in &report.timings {
        println!("  {:>8.1} ms  {name}", took.as_secs_f64() * 1e3);
    }
    println!("took {:?}", started.elapsed());
    assert!(report.failed.is_empty(), "{report}");
}

#[test]
fn solidcore_renumbered_passes_the_same() {
    let report = conformance::run(&mut || {
        Box::new(collet_kernel_api::shuffle::Shuffled::new(
            Box::new(SolidcoreKernel::new()),
            5,
        ))
    });
    assert!(report.failed.is_empty(), "{report}");
    assert!(
        report.passed.iter().any(|name| name.starts_with("revolve")),
        "{report}"
    );
}
