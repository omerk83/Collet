# ADR-0029: Reference planes are features that publish a plane

Status: decided by Claude (R9-5, block 4), for the owner's review.

## Context

Block 4 adds SolidWorks' reference planes (Insert > Reference Geometry > Plane): offset from a
plane, at an angle about an edge, through three points, parallel through a point, normal to an
edge at a point, and midway between two planes. A sketch, a draft's neutral plane and later a
mirror must be able to use one, and it must follow the model when something upstream changes.
Until now a sketch sat on a datum (`XY`, `XZ`, `YZ`) or on a planar face only.

## Decision

1. **`builtin/plane` is a feature** in the tree, in order, like SolidWorks' Plane1. Its
   definition names its kind and its references: `plane` (a list whose entries are a datum
   `{"datum": "XY"}`, another plane or a sketch `{"plane": <feature id>}`, or a selection of a
   planar face), `edge`, `points` (vertex selections), `distance`, `angle`, `flip`. Each kind
   checks that it has what it needs when the definition is checked.
2. **It publishes a plane** through `ModelingApi::publish_plane`, kept as a sketch with nothing
   drawn, so every place that takes a sketch's plane takes a reference plane too, and a later
   feature waits, loses or follows it exactly as it does a sketch (`ModelingApi::feature_plane`).
   No new state in the rebuild engine and no file format change beyond the new feature type.
3. **A sketch sits on it** with `"plane": {"plane": <feature id>}` (new third form beside
   `datum` and a face selection). Files from before are unchanged.
4. **Origin and X come from the references only**: an offset or parallel plane keeps the
   reference plane's origin moved along the normal; an angle plane's origin is the reference
   origin's foot on the edge and its X runs along the edge; a three-point plane starts at the
   first point with X towards the second; a normal plane starts at the point with X square to
   the edge from the part's X (Y if the edge is near X). Nothing depends on the model's extent,
   so a sketch on the plane does not move when unrelated geometry changes.
5. **An edge's direction is taken the positive way** (its largest component positive, X before Y
   before Z when equal), never from the order the kernel lists its ends in. An angle plane turns
   right-handed about that direction; a normal plane's normal points along it. `flip` gives the
   other side. Without this, two kernels (or one kernel after an unrelated edit) could turn the
   plane the opposite way.
6. Scripts get `publish_plane` and `feature_plane` through the same API when the script host
   adds them (a later task); a built-in can do nothing a script cannot.

## Consequences

- The corpus case `ref-planes` builds on an offset, a mid and a three-point plane and follows a
  height change; the angle, parallel, normal and flip kinds are checked against closed forms in
  `collet-app-core/tests/ref_planes.rs`.
- The window does not draw reference planes or offer them as sketch planes yet; the property
  panel shows the inputs from the declaration (ADR-0015), but a datum or plane entry in a
  selection list has no picker. That is the follow-up task "Planes in the window".
- Axes, points and coordinate systems (R10-2) follow the same pattern: a feature that publishes
  a datum.
