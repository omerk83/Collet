# 0046 Hole fit, near side and far side countersinks

Status: accepted (the owner, 2026-12-24, UI refinement plan).

## Decision

- `fit` (`close`, `normal`, `loose`) sizes a clearance hole. `normal` is what Collet has always
  drilled, so files without the key build the same. Metric close and loose are ISO 273 fine and
  coarse. Inch close is the socket head cap screw close fit (ASME B18.3); loose is ASME B18.2.8.
- `near_sink` / `far_sink` (diameters, with `..._angle`, 90 degrees if left out) are separate
  cones cut after the hole, so the hole's own faces keep their names when a countersink is
  switched on or off. They are named after the point with the letters `j..` and `m..`.
- `far_sink` applies to through (past the last wall) and up to next holes. The exit is measured
  as the farthest point of the wall along the axis, so it is exact only for a face square to
  the hole.
