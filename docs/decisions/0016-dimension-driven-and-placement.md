# ADR-0016: Driven dimensions and dimension placement in the sketch file format

Status: decided by Claude, 2026-11-15 (round 4, R4-5). The owner asked for both behaviours in his
round 3 notes; this records the file format.

## Context

the owner's round 3 notes ask for SolidWorks behaviour: a dimension that would over-define the
sketch can be made driven (a reference that shows the measured value), and a dimension stays
where it was placed after the file is reopened. Until now a dimension in a sketch's
`dimensions` list had `id`, its rule and `value`, and its place on the sheet was kept in the
window's memory only.

## Decision

Two optional keys on a dimension, both additive (ADR-0004: old files load and write back
byte-identically):

- `"driven": true`: a reference dimension. It has no `value`, is never given to the solver,
  and is drawn grey with the measured value. `false` is never written; any value other than
  `true` is refused when reading.
- `"at": [x, y]`: where the dimension's text is drawn, as an offset in millimetres from its
  anchor, rounded to 0.01 mm. Two finite numbers or the file is refused.

`sketch.set_dimension` takes optional `value`, `driven` and `at` (at least one). Making a
dimension driving again needs a `value`. "Make driven" in the window undoes the add and adds
the dimension again as driven, so the history has one step.

## Consequences

- The JSON Schemas do not change (sketch lists are untyped there); the reader in
  `collet-sketch/src/constraint.rs` is strict about both keys.
- The offset is in sketch millimetres, so a placement follows the geometry when the sketch
  changes size, as in SolidWorks.
- Not done: dragging a dimension's text to move it; the placement is set when it is created.
