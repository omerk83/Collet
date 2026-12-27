# ADR 0037: twisted and guided sweeps, centreline lofts

Date: 2026-12-23. Status: accepted.

A sweep takes one of `twist` (an angle, end to end) or `guide` (a sketch chain beside the path).

- Twist: `BRepOffsetAPI_MakePipeShell` with an auxiliary spine, a curve one unit from the path that
  turns by the twist in a rotation-minimising frame. Right-handed about the direction of travel.
- Guide: a scale law along the path, the distance to the guide (in the plane square to the path)
  over its value at the start. The profile grows about the path. It does not rotate to follow the
  guide, and the guide must run beside the whole path.
- Faces are named as for a plain sweep (`side/<entity>`, `cap-start`, `cap-end`).
- A sweep path is followed where it is drawn (`SweepPath::from`). Before this it started at the
  profile plane's origin whatever the sketch said, so a profile drawn away from the origin was
  swept along a slanted first piece.

- Centreline loft: `BRepOffsetAPI_MakePipeShell` along the centreline with every section added.
  Named as a loft (`side/<first section entity>`).

Not supported: twist and guide together, a guide that turns the profile, end tangency on lofts
(`BRepOffsetAPI_ThruSections` has no end conditions), a ruled loft with a centreline.
