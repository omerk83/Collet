# 0047: Our own mate solver, in `collet-mate`

Status: decided by Claude (task 17-0), for the owner's review. Built in task 17-2.

## Context

Assemblies need a 3D solver for rigid bodies: it places components so that mates hold, counts
the freedom left, and says which mates repeat or contradict each other. It must give the same
result for the same file, and it must not move things it need not.

## Options

- **SolveSpace's library.** GPL-3: cannot be linked into the app.
- **OndselSolver** (FreeCAD's assembly solver, LGPL-2.1, C++). It has more joint types (gears,
  rack, screw). It would put C++ outside `collet-kernel-occt` or inside it, where it does not
  belong, and it is a second dynamic library to build on Windows.
- **Our own**, on the same method as the sketch solver (ADR-0006).

## Spike

`spikes/mate-solver/`: the method below in 100 lines of Python (`mate_spike.py`), and the same
mechanisms in OndselSolver through FreeCAD 26.3 (`ondsel_compare.py`).

| Mechanism | Spike: worst error, freedoms | OndselSolver: result code, worst gap |
|---|---|---|
| Hinge | 5e-10, 1 | 0, 0 mm |
| Two hinges on one axis | 7e-11, 1, second found redundant | 0, 0 mm |
| Two hinges 5 mm apart (impossible) | 2.5 mm, not solved | **0 (success), 5 mm** |
| Four-bar linkage | 3e-11, 1 | 0, 3e-14 mm |

Both take a few steps and a few milliseconds at this size. From a start with all four-bar links
on one line (a singular pose) OndselSolver reported success with a 24 mm gap; the spike solved
it from that start. So a borrowed solver would still need our own check of every result and our
own attribution of conflicts.

## Decision

Our own solver, in a new crate `collet-mate`. It depends on `collet-core`,
`collet-kernel-api` (for `Transform` and vector types) and `collet-sketch` (its derivative
numbers and small dense linear algebra, made public). It knows nothing about documents,
kernels or names.

**Input** (`Problem`): bodies, each with a pose and a `fixed` flag, and mates in the order the
assembly lists them. A mate joins two elements, each a body index and a shape in that body's
own coordinates: point, line, plane, circle, cylinder or sphere. It has a kind (coincident,
parallel, perpendicular, tangent, concentric, distance, angle, lock), a value where the kind
has one, and an **alignment** (aligned or anti-aligned). The alignment is stored with the mate,
so a solve never flips a part to the other side by chance.

**Output** (`Solution`): the pose of each body and whether it moved; the freedoms left; per
body fixed, fully defined, under-defined or over-defined; per mate satisfied, redundant,
conflicting (with the earlier mates it conflicts with) or unsupported (a combination of shapes
that the kind cannot join, with a sentence saying why).

**Method.**

- Unknowns per free body: a rotation step about the middle of its mated geometry, and a
  translation. Lengths and angles are put on one scale (the size of the assembly).
- Damped Newton (Levenberg-Marquardt). Damping keeps the change from the start pose small, so
  parts stay where they are put unless a mate says otherwise.
- Connected groups of bodies are solved on their own; fixed bodies cut the graph.
- Freedoms are `6 x free bodies - rank` of the Jacobian. A mate is redundant when it adds no
  rank to the mates before it and is met. Sharing some rank with another mate is normal and
  is not reported: a four-bar linkage has three extra equations, and only the end face that
  closes its loop adds nothing at all. Redundant is information, not an error.
- When a group cannot be solved, mates are added one at a time in order. One that cannot be
  met is left out and reported as conflicting, so the others stay satisfied and nothing jumps.
- A solved pose is not touched again: solving a solved assembly changes no bytes.
- No randomness. A retry from a turned start uses fixed angles.

**Dragging** moves a point of a body toward a target within the freedoms the mates leave.

**Not in this task:** width, symmetric, limit, hinge, slot (19-1), gear, rack, screw, cam,
path (19-4), and tangency of cylinders whose axes are not parallel.

## Consequences

- A distance to a cylinder or circle is measured to its axis or centre.
- Cylinder to cylinder tangency keeps the axes parallel.
- A mate's direction test assumes exact kernel data; mates to spline faces are refused.
