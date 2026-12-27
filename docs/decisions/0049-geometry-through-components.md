# 0049: How a mate names geometry through components

Status: decided by Claude (task 17-0), for the owner's review. Built in tasks 17-1 and 17-2.

## Context

A mate points at a face, edge, vertex or datum of one copy of a part. The part's names
(ADR-0007) say why a face exists inside the part, not which copy it is on.

## Options

- **A prefix inside the name text.** Changes the grammar, every parser and N5.
- **A component path beside the part's own name.** The name stays as it is.

## Decision

An element of a mate (and later an in-context reference, 18-2) is:

```json
{"component": ["cmp_sub", "cmp_bolt"], "edge": {"between": ["f_x/cap-end", "f_x/side/e_a1"]},
 "body": {"feature": "f_x", "slot": 0}}
```

- `component` is the chain of component ids from the assembly that owns the mate down to the
  part. Ids are random and belong to one copy.
- Exactly one of `face`, `edge`, `vertex` (the name form of ADR-0007, with `body` as in
  ADR-0022) or `datum` (`XY`, `XZ`, `YZ`, `origin`) or `feature` (a reference plane, axis or
  point feature of the part, by id).
- No queries: a mate joins exactly one thing to one thing. No hint selects geometry.

The name is resolved in the component's own part, at the component's configuration.

- **Lost** (the face is gone): the mate is shown as dangling, left out of the solve, and waits
  for repair. It is never moved to another face.
- **Split** (several pieces share the name): used only if all pieces lie on the same plane,
  cylinder or line, so that the choice does not matter. Otherwise it counts as lost.

The solver receives only the shape in part coordinates: point, line, plane, circle, cylinder
or sphere, read from what the kernel reports for that entity. A cone or torus gives its axis.
A spline face or curve cannot be mated.

Component patterns (18-3) will need ids for pattern copies; that record is written there.
