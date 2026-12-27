# ADR-0030: Axes, points and coordinate systems are features that publish a plane

Status: decided by Grok (R10-2, block 4), for the owner's review.

## Context

Block 4 adds SolidWorks' Axis, Point and Coordinate System (Insert > Reference Geometry).
`builtin/plane` already publishes a plane through `ModelingApi::publish_plane` (ADR-0029). The
modeling API has no `publish_axis` or `publish_point`; later features that need a direction or
an origin already take a plane (`feature_plane`). The window must draw the three new types and
hide them with the same Planes command as the datum planes.

## Decision

1. **Each is a feature** (`builtin/axis`, `builtin/point`, `builtin/csys`) that **publishes a
   plane** via `publish_plane`, the same as a reference plane. No new kernel operation and no
   file-format change beyond the feature types.
2. **An axis** is the published plane's origin plus its X direction (canonical, as ADR-0029).
   Kinds: intersection of two planes; two vertices; the axis of a round edge on a cylindrical
   or conical face; a straight or round edge.
3. **A point** is the published plane's origin (XY of the part). Kinds: a vertex; the centre of
   a round edge; the middle of a face (the mean of the ends of its edges); a point on an edge
   at a distance from the canonical start.
4. **A coordinate system** is the published plane as XY. Kinds: copy a plane; origin at a
   vertex with X along an edge (Y square to X from the part's axes).
5. **The window** draws an axis as a line, a point as a dot, a csys as an origin triad. They
   show and hide with the datum planes (`plane.set_hidden` on XY/XZ/YZ). A sketch may sit on a
   plane or a csys, not on an axis or a point.

## Consequences

- Closed-form tests in `collet-app-core/tests/ref_datums.rs`; corpus `ref-datums` follows an
  upstream height change from a sketch on a csys.
- Where this differs from SolidWorks: a cylinder axis is taken from a round edge on the face
  (the kernel does not expose a face axis on `ModelingApi`); a face-centre point is the mean of
  edge endpoints, not a kernel UV centre.
