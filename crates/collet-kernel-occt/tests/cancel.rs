//! A long boolean can be stopped from another thread. Runs only in a build with OCCT.
#![cfg(occt)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use collet_kernel_api::{BoolOp, Extent, KernelAdapter, KernelError, Loop, Plane, Profile};
use collet_kernel_occt::OcctKernel;

#[test]
fn a_heavy_boolean_cancelled_from_another_thread_keeps_no_body() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let block = kernel
        .extrude(
            &Profile::rectangle(60.0, 60.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block");
    let target = block.bodies[0].id;
    let mut tools = Vec::with_capacity(60 * 60);
    for row in 0..60 {
        for column in 0..60 {
            let hole = Profile::of(Loop::circle(
                [column as f64 + 0.5, row as f64 + 0.5],
                0.3,
                0,
            ));
            let made = kernel
                .extrude(&hole, &Plane::XY, &Extent::blind(10.0))
                .expect("hole");
            tools.push(made.bodies[0].id);
        }
    }
    let before = kernel.body_count();

    let flag = Arc::new(AtomicBool::new(false));
    kernel.set_cancel_flag(Some(&flag));
    let flag_in_thread = Arc::clone(&flag);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        flag_in_thread.store(true, Ordering::Relaxed);
    });

    let started = Instant::now();
    let error = kernel
        .boolean(BoolOp::Subtract, target, &tools)
        .expect_err("the boolean should stop");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "cancel took {:?}",
        started.elapsed()
    );
    assert!(matches!(error, KernelError::Cancelled), "{error}");
    assert_eq!(kernel.body_count(), before);

    kernel.set_cancel_flag(None);
    let again = kernel
        .extrude(
            &Profile::rectangle(10.0, 10.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("the kernel still builds");
    let mass = kernel.mass_properties(again.bodies[0].id).expect("mass");
    assert!((mass.volume - 1000.0).abs() < 1e-6, "{}", mass.volume);
    assert_eq!(kernel.body_count(), before + 1);
}

#[test]
fn a_cancelled_build_starts_nothing_more_but_can_still_release() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let square = Profile::rectangle(10.0, 10.0);
    let made = kernel
        .extrude(&square, &Plane::XY, &Extent::blind(10.0))
        .expect("block");
    let flag = AtomicBool::new(true);
    kernel.set_cancel_flag(Some(&flag));
    let refused = kernel
        .extrude(&square, &Plane::XY, &Extent::blind(10.0))
        .expect_err("nothing more is built");
    assert!(matches!(refused, KernelError::Cancelled), "{refused}");
    kernel.release(made.bodies[0].id);
    assert_eq!(kernel.body_count(), 0);
}

/// The window opens and closes documents while a worker is deep in the kernel.
#[test]
fn a_kernel_opens_and_closes_while_another_is_working() {
    let mut busy = OcctKernel::new().expect("kernel");
    let block = busy
        .extrude(
            &Profile::rectangle(60.0, 60.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block");
    let mut tools = Vec::with_capacity(30 * 30);
    for row in 0..30 {
        for column in 0..30 {
            let hole = Profile::of(Loop::circle(
                [column as f64 * 2.0 + 0.5, row as f64 * 2.0 + 0.5],
                0.3,
                0,
            ));
            let made = busy
                .extrude(&hole, &Plane::XY, &Extent::blind(10.0))
                .expect("hole");
            tools.push(made.bodies[0].id);
        }
    }
    let working = AtomicBool::new(true);
    thread::scope(|scope| {
        scope.spawn(|| {
            busy.boolean(BoolOp::Subtract, block.bodies[0].id, &tools)
                .expect("cut");
            working.store(false, Ordering::SeqCst);
        });
        thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        drop(OcctKernel::new().expect("second kernel"));
        let waited = started.elapsed();
        assert!(waited < Duration::from_millis(500), "waited {waited:?}");
        assert!(working.load(Ordering::SeqCst), "the cut finished first");
    });
}
