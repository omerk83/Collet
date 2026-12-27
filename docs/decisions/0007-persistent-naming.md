# ADR-0007: History-based structured names and queries; no geometric fallback

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §5](../architecture.md#5-persistent-naming).
Evidence: `spikes/naming-spike/` (our scheme on OCCT passes scenario 1; index references fail it;
SolidCraft's equivalent scheme passes too).

## Context

Features reference faces and edges of earlier features, and those references must survive
upstream edits. FreeCAD needed years to retrofit this. SolidCraft's history-based scheme works
but its contributors list weaknesses: nearest-geometry fallback that silently moves features,
names as ad hoc text, kernel-order tie-breaks, sequential feature numbers.

## Options

- **Indices** (`Face6`). Break on any topology change.
- **Geometric matching** (CadQuery selectors, nearest pick point). Silently changes meaning.
- **History-based names**: a face is named by the feature, role and source entities that created
  it, using the kernel's per-operation history.
- History-based names **plus queries** that store intent ("edges of this face").

## Decision

The last option. A `TopoName` is structured data: creating feature id, role, sources (sketch
entity, face, edge), optional piece qualifier. Edges and vertices are named by the faces that
meet there. One canonical text form with a formal grammar, used only at the file and message
boundary. Split pieces are told apart by neighbouring names, then by a feature-defined order,
never by kernel order. A selection is a `Ref` (a name plus a hint used only for explanation and
split tie-breaks) or a `Query`. Resolution outcomes are `Exact`, `Alias`, `Split`, `Suspended`
or `Lost`. **There is no nearest-entity outcome.**

## Consequences

- A lost reference is an explicit, visible state that the user or agent repairs by re-picking.
  This is less convenient than guessing and far safer.
- Sketch entity ids are the anchor of the scheme; sketch tools must preserve them.
- Operations without kernel history get derived, "unverified" names, counted by a ratchet.
- Role names are portable across kernels; piece qualifiers are not (ADR-0014).
- Invariants **N1–N6** in the architecture document are release gates, each with a test.
