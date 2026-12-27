# ADR-0065: Scripts run in QuickJS inside WebAssembly

Status: accepted, 2026-12-25 (task 24-2). Follows [ADR-0009](0009-scripting-typescript-quickjs.md).

## Context

A project file or package from someone else can carry scripts. QuickJS is C and has had
memory-safety bugs. Run natively, such a bug is a bug in Collet's own process.

## Decision

- **Every script** runs in QuickJS compiled to `wasm32-wasip1`, inside wasmtime: project
  scripts, packages and the standard parts alike. There is one path, so nothing depends on
  deciding which script to trust.
- Each evaluation gets a new instance. The module reaches one function of the host's,
  `host_call`. The WASI calls its C library links against are our own stubs: no files, no
  environment, the clock at zero, random bytes all zero. `wasmtime-wasi` is not used.
- Limits: the step count stays as it was, counted in the module. Fuel stops what never counts
  a step (a loop inside a built-in). The heap limit stays, and the instance's memory is capped
  as well. Recursion is bounded by the WebAssembly call stack.
- The module is built from `crates/collet-script/guest` by `cargo xtask guest` and committed
  (`guest.wasm`, 1.2 MB), so building Collet needs neither wasi-sdk nor the wasm target. A
  test fails when the module and its sources differ.
- wasmtime 48.0 (the long-term support line, Apache-2.0 with LLVM exception), with Cranelift
  and without the default features.

## What changes for existing scripts

Nothing in the language or in the `collet` module, and results are the same. Two limits differ:

- A script may recurse further than before (about 2000 plain calls, was about 350).
- A script can no longer catch the error of recursing too deeply: the feature fails.

## Costs

- About 10 MB more in each program that runs scripts, and about 2.5 minutes more on a clean
  build on four cores.
- The module is compiled at the first script of a run, about 0.4 s.
- Script code itself runs two to three times slower. Features spend their time in the kernel.

## Consequences

- An engine bug reaches only the memory of one instance. What is left to trust is wasmtime,
  whose security releases we have to follow.
- Updating QuickJS means `cargo update` in the guest's folder and `cargo xtask guest`.
- Not done here: the warning before a script from someone else first runs. It belongs to the
  window and to whatever records where a script came from.
