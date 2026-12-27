# 0058: Drawing lines come from hidden-line removal with their sources; dimensions hold names

Status: decided by Claude (task 20-0), for the owner's review.

## Context

A drawing is only useful if its dimensions follow the model. Every line of a view therefore has
to be traced to something the model names. OpenCASCADE's usual output
(`HLRBRep_HLRToShape`) is new edges with no link to the model.

## Decision

- **Read the algorithm's own data.** `HLRBRep_Data` holds, per line, the curve it works on and
  its visible and hidden stretches; `HLRTopoBRep_Data` records which pieces it cut each model
  edge into and which silhouettes it made on each face. So every line is either *an edge* or
  *the outline of a face*, by the kernel's bookkeeping. Nothing is matched by position
  (`shim/hlr.hpp`, `KernelAdapter::project`).
- **A dimension stores an anchor, as text** (`collet-drawing`):
  `edge (…)`, `vertex <…>`, `centre (…)`, `axis <face>` or `outline <face> <side>`.
  The names are the model's persistent names (ADR-0007). A cylinder or cone has two outlines
  in a view, so the side is the direction from the axis to the outline when it was attached;
  an outline is taken only if it still lies within 60° of it, and if the axis has turned
  further than that the dimension is ambiguous. A torus is offered only along its axis (inner,
  outer). Free-form silhouettes are not offered at all.
- **Finding it again has five answers:** shown, not in this view, ambiguous, suspended, lost.
  Only "shown" is measured. There is no nearest-line fallback.
- **Values come from the model**, not from the drawn points: radii and centres from the
  topology, silhouettes from their surfaces. The drawn points say only how far a silhouette
  reaches, so its length is not offered from a faceted view.
- **Two methods.** Exact (`HLRBRep_Algo`) by default. Faceted (`HLRBRep_PolyAlgo`, on a mesh of
  a copy of the body) for bodies with helical faces. Both report sources.

## Measured (cloud sandbox, 4 cores, OCCT 8.0.1 release libraries)

| Part | Exact, per view | Faceted, per view |
|---|---|---|
| The corpus without the three below (54 parts) | under 50 ms, mostly under 5 ms | |
| Plate with 100 holes | 7 to 220 ms | about 3 s |
| Plate with 400 holes | 0.02 to 4 s | 24 to 29 s |
| `coil` | 4 to 7 s | 3 to 5 s |
| `hole-thread` (modelled thread) | 17 s and more | 0.6 to 1.6 s |
| `thread` (modelled thread) | about 74 s | 4 to 6 s |

Across the 57 corpus parts, four views each, every line had a source and no straight or
face-on circular edge was drawn short (`crates/collet-cli/tests/drawing_corpus.rs`).

So the plan's fallback ("faceted on screen") is right only for free-form and helical bodies.
On parts made of planes and cylinders the exact method is much faster.

## Limits

- Nothing can be attached to a free-form silhouette (sweeps, lofts, extruded splines), to a
  torus seen from the side, or to one of two curved edges between the same two faces.
- A straight edge or silhouette cut into pieces with a gap has no length (ambiguous);
  distances to it still read.
- An axis has a length only when the face ends square to it.
- A cylinder whose axis turns about 90° in one edit leaves its outline dimension ambiguous;
  one turned nearly 180° reads as the same axis line.
- The exact method cannot be cancelled, and like every OpenCASCADE call it holds the kernel
  lock. A slow view must never be waited for on the window thread.
- One body at a time: one body of a part does not hide another's lines yet.

## Consequences

- Task 20-2 projects all bodies (and assembly components) in one call, with the source saying
  which; drops hidden lines that lie under visible ones; works off the window thread.
- Drawings should show threads the drafting way (ASME Y14.6 simplified) from the hole's data,
  not by projecting the modelled helix.
- Section views (21-2) cut the body first; the new edges need names from the cut's history.
