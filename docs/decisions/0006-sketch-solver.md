# ADR-0006: Own sketch constraint solver in Rust

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §6](../architecture.md#6-sketch-constraint-solver).

## Context

The sketcher needs a geometric constraint solver with SolidWorks-style status (under, fully,
over-defined, and which constraint conflicts), smooth dragging, determinism, and stable entity
ids because persistent naming is anchored on them.

## Options

| Option | For | Against |
|---|---|---|
| PlaneGCS (FreeCAD) | Proven, good diagnosis | LGPL C++ tied to FreeCAD's build and Eigen; second C++ dependency; solution flips after dimension edits are a known annoyance |
| SolveSpace `slvs` | Small, proven | GPL-3.0, which would force the project licence |
| `ezpz` (Zoo, 0.2.29) | Rust, permissive | Young, built for KCL's needs, no entity-level status reporting we could verify |
| SolidCraft's `solidcraft-sketch` | Rust, 35 k lines, good | Not published; tracks a monorepo that changes daily |
| Own solver | Fits our entity ids, status reporting and determinism rules exactly; pure Rust | We must write and test it |

## Decision

Write `collet-sketch`: residuals with analytic derivatives, Levenberg–Marquardt with dogleg
fallback from the previous solution, stepping of large dimension changes, rejection of
orientation flips, decomposition into connected components, rank-revealing QR for degrees of
freedom and for naming redundant or conflicting constraints, soft drag constraints.

## Consequences

- This is real numerical work (rated L in the roadmap). The MVP constraint set is small and the
  architecture is PlaneGCS's, which is well understood.
- Tests: every residual's derivative against finite differences; a corpus of sketches with known
  degrees of freedom; determinism (same input, same output bits on one platform).
- If the solver proves a sink, `ezpz` or a PlaneGCS binding can sit behind the same crate API.
  Entity ids and constraint data are ours either way.
