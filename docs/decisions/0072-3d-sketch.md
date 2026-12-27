# ADR-0072: The 3D sketch

Status: accepted (2026-12-26). Task 27-b of block 11.

## Its own feature type

`builtin/sketch3d`, as SolidWorks has a 3D Sketch beside the sketch. It has no plane; entities
are points, lines and arcs in part coordinates. `constraints` and `dimensions` have the same
shape and references as in a 2D sketch, so `sketch.add`, `sketch.move`, `sketch.remove`,
`sketch.set_dimension`, equations, design tables and unit conversion work on both
(`collet_doc::is_sketch`). There is no second set of commands.

## Its own solver

`collet_sketch::space`. The 2D solver is built around points with two coordinates and curves of
the plane; sharing it would have changed code whose results must not move. The new one has the
same method (Levenberg-Marquardt from the stored positions, group by group, lengths held while
lines turn, dimensions walked in steps if a line would flip) and the same diagnosis, with one
difference: a relation in space often has more rows than it takes away (two parallel lines:
three rows, two freedoms), so it counts as redundant only if none of its rows adds anything.

An arc is a centre, two ends and the normal of its plane, counter-clockwise about it, so that a
half circle is not ambiguous.

## What features see

The built sketch is a `collet_rebuild::Sketch` with `space: Some(entities)` and no 2D
entities. `Sketch::segments()` returns its straight lines (ADR-0071), with `up` the part's +Z,
or +X for a vertical line. Using it as a plane is an error; features that sweep a profile find
none in it.

## Not yet

The window draws lines and points, selects, drags and deletes them (`collet-ui`,
`sketch/space.rs`); it cannot yet add relations or dimensions by hand, or draw arcs. No relations to model vertices,
edges or reference planes, no splines, no fillet between two lines, no dimension of a point to
a plane other than the origin planes (use `distance` with a `direction`).

## In the window

A click lands on a point of the sketch, else along X, Y or Z from where the line starts (which
adds that relation), else on a drawing plane (XY, YZ or ZX through that start; Tab turns to the
next). A drag asks `collet_sketch::space::drag`: the grabbed point pinned to the pointer, and
where the relations do not allow that, the relations solved from the compromise.

The pane offers the relations and dimensions that fit the selection. A new dimension takes the
measured value, so adding one moves nothing; its value is typed in the pane. There is no
Smart Dimension tool or label placement in 3D yet.
