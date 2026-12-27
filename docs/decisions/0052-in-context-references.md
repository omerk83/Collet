# 0052: In-context references are captured, not live

Status: decided by Claude (task 18-2), for the owner's review.

## Context

A sketch of a part edited inside an assembly may use an edge or vertex of a neighbour, and
follow it. A part is rebuilt from its own file: the engine reads no other file, commands are pure
(ADR-0048), and the part must still open without the assembly.

## Options

- **Live:** the rebuild opens the assembly and the neighbour. Rebuilds then depend on other
  files and on poses that may depend on this part, and a part alone would not build.
- **Captured:** the part stores the neighbour's shape, in its own coordinates, with where it came
  from. Whoever has the assembly open refreshes it.

## Decision

Captured. A sketch entity's `reference` is either a selection of the part's own model, as
before, or:

```json
{"external": {
  "assembly": "d_q4a7m2xk",
  "own": ["cmp_plate"],
  "component": ["cmp_bracket"],
  "element": {"edge": {"between": ["f_x/cap-end", "f_x/side/e_a1"]}},
  "shape": {"circle": {"center": [10, 5, 0], "axis": [0, 0, 1], "radius": 3}},
  "locked": false
}}
```

`element` is that of ADR-0049 without its component. `shape` is in this part's coordinates, so
the two poses are already worked into it. The sketch projects it as it does its own edges; a
point entity on a circle or arc takes its centre.

- **Update:** the assembly session reads the neighbours again and returns the shapes that moved;
  `sketch.update_external_references` writes them, one undo step in the part. A part edited out of
  context keeps the last shapes, as SolidWorks does.
- **Lock:** a locked reference is skipped by updates.
- **Break:** the entity loses its `reference` and stays where it is as ordinary geometry.
- **Lost:** if the neighbour's edge is gone, the last shape stays and the update reports it.
  Nothing is searched for.

Because a rebuild never follows the link, two parts that reference each other cannot loop; each
update is one pass.

## A sketch on a neighbour's face

The sketch's `plane` may be `{"external": {…}}` with a face as `element` and
`{"plane": {"origin", "normal"}}` as `shape`. It lies as a sketch on a face of the part itself
does: `(0, 0)` is the part's origin projected onto the face, X horizontal. Update and lock work
as for an entity, with `entity` left out. There is no break: edit the sketch's plane instead.

## Not in this record

Up to a neighbour's face, and a layout sketch in the assembly document, use the same capture and
come after.
