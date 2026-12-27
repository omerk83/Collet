# ADR-0002: OCCT 8.0.1 as the primary kernel; solidcore as an experimental second adapter

Status: accepted by the owner, 2026-11-13. Evidence: [research/kernels.md](../research/kernels.md),
`spikes/kernel-bench/`.

## Context

The kernel decides what features are possible, how reliable they are, and how good STEP exchange
is. Kernels are pluggable (ADR-0014), but one must be the default that everything is tested on.

## Options

| Option | For | Against |
|---|---|---|
| OCCT 8.0.1 | Decades of use on real parts; reference open-source STEP; `Generated`/`Modified` history on every builder; widest operation set; fastest in our benchmark | C++ build and DLL packaging; LGPL-2.1 (dynamic linking required); can throw or crash |
| solidcore | Apache-2.0, safe Rust, exact history as data, passed all 8 cases | Weeks old, API 0.0.x, not on crates.io, 20–70× slower as measured, STEP export loses analytic surfaces on some cases, unknown robustness tail |
| SMLib C++ via FFI | Apache-2.0 | No STEP, no direct edits, no draft, no history, not accepting contributions, VS 2019 pinned |
| truck, monstertruck, vcad | Rust | Not capable enough (brep-bench) |
| popkern | - | AGPL, incompatible with the recommended licence |

## Decision

OCCT 8.0.1 is the primary kernel, behind our own C++ shim and `cxx`, **dynamically linked** on
every platform. solidcore is a second adapter marked experimental, pinned to a commit. Manifold
is a mesh helper, added only when a feature needs it. We do not use the `opencascade` crate
(old bundled OCCT, no history access).

## Consequences

- One crate (`collet-kernel-occt`) contains all C++. CI caches the OCCT build (30–60 min cold).
- We ship OCCT's licence and keep its DLLs replaceable.
- The shim catches every C++ exception at the boundary. If native crashes matter in practice,
  the adapter moves to a child process (possible because of ADR-0014).
- Naming never depends on OCCT's enumeration order or float noise (ADR-0007, invariant N1).
- The default can be revisited with data: conformance suite and naming corpus run on both.

## Addition, 2026-11-13 (the owner)

The kernel choice is delegated, on the condition that solidcore can be switched in by the pivot
checkpoint (ADR-0001). Therefore the solidcore adapter is **part of the MVP up to the
checkpoint**, not a later item: it is built right after the OCCT adapter (task T10b), must run
the same conformance suite and naming corpus, and nothing above `collet-kernel-api` may assume
OCCT. The kernel is selected at run time by a setting and a CLI flag.

## Addition, 2026-11-13 (after the cadrs evaluation)

cadrs's pure-Rust kernel passed all eight benchmark cases and was the fastest measured
([research/cadrs.md](../research/cadrs.md)), but the application crashed in the owner's hands on a
feature reorder, and the kernel is six weeks old. It does not change the primary kernel. It is a
candidate for a second experimental adapter alongside solidcore (its `Kernel` trait has the
same shape as our `KernelAdapter`), to be compared by the conformance suite at the pivot
checkpoint. Whichever of the two is cheaper to wrap is done first in T10b.

## Addition, 2026-11-13 (as built, at the checkpoint)

- The shim is plain C compiled with the `cc` crate, not `cxx`: one entry point that exchanges
  flat arrays of numbers. The interface is small enough that a generated bridge buys nothing.
- The solidcore adapter exists (`collet-kernel-solidcore`, pinned to `510e41d`, behind the
  cargo feature `solidcore`) and the kernel is chosen at run time (`--kernel`,
  `KernelChoice`). It passes the conformance cases it claims and scenario 1 with the same
  names as OCCT. The condition above is met.
- "Exact history as data" in the comparison table is wrong for solidcore as a library: the
  layer it offers applications does not report history. The adapter derives it from exact
  coincidence and marks it as derived, so names on solidcore are unverified. It is also 4 to
  26 times slower per operation than OCCT in our measurements. Details and numbers:
  [research/solidcore-adapter.md](../research/solidcore-adapter.md).
- The cadrs kernel was not wrapped; solidcore was done first as planned and one second kernel
  is enough to prove the boundary.
