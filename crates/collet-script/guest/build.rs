fn main() {
    // The engine's own stack, in the module's memory. The host's limit on the call stack stops a
    // script long before this fills.
    println!("cargo:rustc-link-arg=-zstack-size=4194304");
    println!("cargo:rerun-if-changed=build.rs");
}
