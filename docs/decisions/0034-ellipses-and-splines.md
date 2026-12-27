# 0034: Ellipses and splines in sketches

Status: Decided by Claude (task 12-1).

## Decision

- **Ellipse**: `{"ellipse": {"center", "major", "minor"}}`, the centre and the ends of the two
  axes. The solver keeps the axes at a right angle, so it has five degrees of freedom and each
  axis is dimensioned as an ordinary distance from the centre. `major` need not be the longer.
- **Spline**: `{"spline": {"points": [[x, y], ...], "closed": bool}}`, the points it passes
  through (SolidWorks' Spline). The curve is the natural cubic spline (open) or the periodic
  cubic spline (closed), parameterised by chord length. `collet_sketch::curve::spline_beziers`
  gives it as exact cubic Bézier spans, which is what the kernel must be built from, so the
  sketch and the solid are the same curve.
- **References**: `.center`, `.major`, `.minor`; `.p1`, `.p2`, ... and, when open, `.start`
  and `.end`. The number is the point's place in the list. No command inserts or removes a
  point, and `sketch.move` keeps their count. A command that does will have to store the
  points' names beside them (absent meaning 1 to n), because references are never indices
  that shift.
- A point may lie `on` an ellipse or a spline. A line or circle may be `tangent` to an ellipse.
  A spline is `tangent` to a line, arc, circle or spline only at a point they share (made
  `coincident` first): SolidWorks' tangency at an end or through point. Spline equations take
  their derivatives by central differences.
- Offset of one ellipse or spline is a linked curve: see ADR-0041.
- Trim and extend of lines, arcs and circles cut against ellipses and splines, joining `on`
  them, or `coincident` with an open spline's end.
- A trimmed ellipse or spline is the same entity with `"trim": [from, to]`: parameter angles
  for an ellipse, spans from the first point for a spline. Nothing else changes, so the shape
  is exactly kept and extending brings it back. Its `.start` and `.end` are the cut ends
  (solver unknowns tied to the curve at the two parameters); a trimmed spline's through
  points are all `.p1`, `.p2`, .... Cutting out the middle makes a second entity with the
  same points, held `coincident` with the first.
- In features a trimmed spline is its exact Bezier spans. An elliptical arc has no exact
  Bezier form and the kernel takes no elliptical arc, so it is given as spans of at most a
  thirty-second of a turn, which differ from it by about one part in a billion. Such a face
  is a spline surface, not an elliptical cylinder. An exact arc needs a `ModelingApi` change.
- Mirroring a trimmed curve copies the range but does not tie the copy's ends.
- Features refuse a non-construction ellipse or spline by name. Task 12-1b (kernel) lifts it.
- Not done: an elliptical arc drawing tool, spline tangent handles, scripting
  (`ctx.sketch()` has no ellipse or spline).

## Why

Through-points splines are what an agent and a user can state exactly; control-point splines
and handles can be added as a second entity kind without changing this one. A natural cubic
needs no tangent data, converts exactly to a B-spline, and is computed by the sketch crate, so
no kernel is needed to draw or test it.
