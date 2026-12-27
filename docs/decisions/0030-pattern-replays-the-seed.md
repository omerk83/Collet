# 0030: A pattern builds its seed feature again, once per copy

Status: accepted (2026-12-13, Claude; the owner approved the block 4 plan)

## Decision

`builtin/pattern` does not copy bodies. For copy `i` it asks `ModelingApi::replay(seed, motion, i)`,
which builds the earlier seed feature again in a mode where every tool body the seed makes
(extrude, revolve, sweep, loft) is moved by `motion` and named as copy `i` of its faces
(ADR-0028: `feature/instance/[face],#i`). The seed's own join or cut then runs as usual, so a
pattern of a cut cuts and a pattern of a boss joins. The seed itself is instance 0 and keeps
its names.

## Why

Features stay the unit: change the seed's sketch or depth and every copy follows. Naming
comes from the pattern's own index, never from kernel order. No second path past the
feature kinds.

## Limits of the first slice

- Copies are made one after another (one boolean each), not one boolean for all tools as
  ADR-0028 sketches. Names are the same either way.
- Seeds that make no new material (fillet, shell) are refused with a message. A pattern of a
  pattern is refused.
- A hole or rib is a seed like any other (issue 268). An "up to next" end, of an extrude, rib
  or hole, is found again for each copy, at the copy's own place.
- Directions and axes are datum ones or picked from the model (edge, reference axis, and for
  a linear pattern a flat face). Task 11-2 added the second direction (ADR-0032), skipped
  instances, equal spacing and the angle between instances. A cylindrical face is not yet an
  axis: its circular edge is.
