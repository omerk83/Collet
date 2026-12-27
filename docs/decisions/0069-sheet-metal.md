# 0069. Sheet metal is ordinary solids plus our own unfolding

Status: proposed by Claude (25-0). Nothing is built.

## Context

OpenCASCADE has no sheet-metal module. The check
([research](../research/sheet-metal-and-surfacing-check.md)) unfolded solids exactly by walking the
faces of one side and unrolling each cylindrical bend at the radius r + K t.

## Decision

- A sheet part is an ordinary solid made by features (base flange, edge flange and so on).
  Thickness, inside radius and K are parameters; presets are the user's.
- The flat pattern is computed, never stored as the model. It is a new kernel adapter
  operation that returns 2D curves, because it needs each face's surface and pcurves, which
  the adapter's topology does not expose. Only `collet-kernel-occt` sees OpenCASCADE types.
- Names come from the features, as for any solid: each flat-pattern curve carries the name of
  the face or edge it came from. Unfolding adds no names and never depends on face order.
- Only planes and cylinders unfold. Anything else, a closed loop or an overlapping flat is an
  error that says why.
- A converted or imported solid uses the same unfolding; its bends are recognised from the
  geometry at conversion and stored in that feature.

## Consequences

- One unfolding path for our own and imported parts.
- Curves across a bend that are not straight along or around it become splines in the flat;
  DXF export must handle them.
- The kernel files have one owner at a time, so this queues for them.
