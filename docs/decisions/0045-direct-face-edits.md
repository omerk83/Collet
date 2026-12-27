# 0045 Direct edits of faces

Status: accepted (2026-12-23). Block 5, task 13-1.

## Decision

`builtin/move_face` (offset or translate, as SolidWorks' Move Face) and `builtin/delete_face`
work on any body, imported ones included.

- Delete: OpenCASCADE defeaturing. A warning is treated as failure, because a face that cannot
  be removed is otherwise silently kept.
- Offset: `BRepOffset_MakeOffset` with a per-face distance, neighbours extended to intersect.
- Translate, flat faces only: each face is offset by the part of the move along its normal. This
  also moves a rectangular pocket or rib correctly.
- Translate with a curved face: the faces are removed, the difference between the healed and
  the original body (the hole or boss) is moved, then cut or added again.

## Naming

No new rule. A moved or offset face is `Modified` from itself and keeps its name; a deleted face
leaves nothing, and references to it are reported lost.

## Limits

Rotating faces is not offered yet. A translated selection with a curved face must be a whole
hole, boss or slot that the faces around can close over.

A move refuses rather than loses or invents faces (issues 377 and 378): a hole or boss that would
leave the body is refused, as is a move that would bury a pocket. A move along a direction every
picked face runs along (a through hole along its axis) has that part dropped.
