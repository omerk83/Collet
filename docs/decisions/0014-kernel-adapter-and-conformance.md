# ADR-0014: Handle-based kernel adapter with capability flags and a conformance suite

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §7](../architecture.md#7-kernel-adapter-interface).

## Context

Users must be able to swap kernels. The UI, agent and scripts must know what the active kernel
supports. Features are stored kernel-neutrally. Persistent naming needs per-operation history
from the kernel.

## Options

- **A generic geometry abstraction** (traits for surfaces, curves, shells) that kernels
  implement. Leaks every kernel's data model and is never finished.
- **An operation-level adapter**: the app asks for "extrude this profile", "fillet these edges",
  and gets back opaque body handles, a neutral topology description and a neutral history.
- **An exchange-format boundary** (talk to kernels through STEP). Loses history, so no naming.

## Decision

The operation-level adapter. `KernelAdapter` takes neutral inputs (profiles with entity tags,
planes, handles) and returns `OpOutput { bodies, history, warnings }`. History is neutral: per
result face, its origins (input face, profile segment, cap, input edge, offset) and change
(kept, modified, split, merged, generated), with a level (`Exact`, `Derived`, `None`).
`Capabilities` lists, per operation, support, history level and limits, plus exchange formats
and threading. A generic conformance suite in `collet-kernel-api` has eight tiers (primitives,
booleans, blends and direct edits, history, exchange, tessellation, robustness, determinism). An
adapter passes when every case for every capability it claims passes.

## Consequences

- Handles never reach the document. Every argument and result is plain data, so an adapter can
  be hosted in a child process later without changing callers.
- Honest limits: two kernels give the same model but not the same topology (seam edges, loft
  face counts, split faces after local operations). Role names are portable; piece qualifiers
  are not. Switching kernels is an explicit migration rebuild with a report, never silent. The
  part records the kernel and version of its last rebuild, and caches are keyed by kernel.
- Capability flags drive ribbon enablement, the agent's tool list and script API errors without
  trial and error.
- The OCCT adapter must compose history across multi-step operations (for example a local prism
  followed by face unification).
