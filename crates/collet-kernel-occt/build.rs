//! Compiles the C++ shim and links OpenCASCADE, if `OCCT_ROOT` points at an OCCT 8
//! installation (the folder that holds `include/opencascade` and `lib`). Without it the crate
//! still builds, with no kernel in it, so that the rest of the workspace does not need OCCT.
//!
//! OCCT is linked dynamically (LGPL): its libraries must be found at run time, through
//! `LD_LIBRARY_PATH`, `DYLD_LIBRARY_PATH` or `PATH`, or by sitting next to the executable.

use std::path::PathBuf;

/// The OCCT toolkits the shim uses, dependents first.
const TOOLKITS: [&str; 21] = [
    "TKHLR",
    "TKDESTEP",
    "TKXCAF",
    "TKLCAF",
    "TKXSBase",
    "TKFillet",
    "TKOffset",
    "TKBool",
    "TKBO",
    "TKPrim",
    "TKMesh",
    "TKShHealing",
    "TKTopAlgo",
    "TKGeomAlgo",
    "TKBRep",
    "TKGeomBase",
    "TKG3d",
    "TKG2d",
    "TKMath",
    "TKernel",
    "TKDE",
];

fn main() {
    println!("cargo::rerun-if-env-changed=OCCT_ROOT");
    println!("cargo::rerun-if-env-changed=OCCT_LIB_DIR");
    println!("cargo::rerun-if-changed=shim/shim.cpp");
    println!("cargo::rerun-if-changed=shim/curves.hpp");
    println!("cargo::rerun-if-changed=shim/helix.hpp");
    println!("cargo::rerun-if-changed=shim/direct.hpp");
    println!("cargo::rerun-if-changed=shim/assembly.hpp");
    println!("cargo::rerun-if-changed=shim/sweep_shaping.hpp");
    println!("cargo::rerun-if-changed=shim/turns.hpp");
    println!("cargo::rerun-if-changed=shim/hlr.hpp");
    println!("cargo::rerun-if-changed=shim/local.hpp");
    println!("cargo::rerun-if-changed=shim/query.hpp");
    println!("cargo::rerun-if-changed=shim/unfold.hpp");
    let Some(root) = std::env::var_os("OCCT_ROOT").map(PathBuf::from) else {
        println!("cargo::warning=OCCT_ROOT is not set: building without the OpenCASCADE kernel");
        return;
    };
    let include = root.join("include").join("opencascade");
    assert!(
        include.join("Standard_Version.hxx").exists(),
        "OCCT_ROOT is `{}` but `{}` has no OCCT headers",
        root.display(),
        include.display()
    );
    // Windows installs put the import libraries deeper; OCCT_LIB_DIR names the folder.
    let lib = std::env::var_os("OCCT_LIB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("lib"));

    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include(&include)
        .file("shim/shim.cpp")
        .warnings(false)
        .compile("collet_occt_shim");

    println!("cargo::rustc-link-search=native={}", lib.display());
    for toolkit in TOOLKITS {
        println!("cargo::rustc-link-lib=dylib={toolkit}");
    }
    println!("cargo::rustc-cfg=occt");
}
