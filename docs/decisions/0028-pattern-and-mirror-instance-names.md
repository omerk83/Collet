# ADR-0028: Names of pattern and mirror instances

Status: decided by Claude (R9-1, block 4), for the owner's review.

## Context

Block 4 adds Linear Pattern, Circular Pattern and Mirror (R10-1, R10-5). Each copies the faces
of seed features. A fillet, a sketch or a mate (block 7) may later point at a face of one copy,
and that reference must survive edits to the pattern: a new spacing, a new count, a skipped
instance, a change upstream of the seed. Architecture §5 reserved the role `Instance` and the
shape `(feature, Instance, [Face(name), Index(k)])`, but not what `k` is, what happens to the
seed, to two-direction patterns, to skipped instances or to a count that goes down. SolidWorks
keeps a fillet on "instance 3" when the count grows and loses it when instance 3 goes away;
that is the behaviour wanted here.

The kernel check (R9-0, block-4-check.md) found that one boolean
with all instances as tools is exact on ten shapes, so a pattern is one transform per instance
and one boolean.

## Decision

1. **The seed keeps its names.** Instance 0 (the seed features themselves) is not renamed, so
   every reference made before the pattern existed stays `Exact`.
2. **A copied face is named** `(pattern, Instance, [Face(seed name), Index(i)])` for a
   one-direction pattern (linear or circular), and `(pattern, Instance, [Face(seed name),
   Index(i), Index(j)])` for a two-direction linear pattern. Text:
   `f_pat/instance/[f_cut/side/e_a1],#3` and `f_pat/instance/[f_cut/side/e_a1],#3,#1`.
   Edges and vertices follow from the faces, as everywhere (architecture §5).
3. **`i` and `j` are the instance's position in the pattern's own grid**, counted from the
   seed (1, 2, 3 … along direction 1; along direction 2 for `j`; around the axis for a
   circular pattern, in the direction the definition gives). They come from the definition
   only (N1), never from kernel order and never from a running count, so instance (3, 1) is the
   same instance when the count in either direction changes. In a two-direction pattern the
   copies on direction 1's row keep `j = 0` and the copies on direction 2's column keep `i = 0`,
   so `#3,#0` is written in full: the number of indices is fixed by the pattern's type, not by
   the instance.
4. **Mirror** names its copy `(mirror, Instance, [Face(seed name), Index(1)])`. A mirror of a
   mirror is a new feature with its own id, so the nesting tells them apart. Mirroring about
   several planes (later) gives the planes `Index(1)`, `Index(2)` … in the definition's order.
5. **Count goes down: the reference is `Lost`**, shown as every lost reference is. It is not
   moved to the nearest remaining instance (ADR-0007: no geometric fallback).
6. **A skipped instance is `Suspended`, not `Lost`.** The pattern publishes its skip list with
   its build result; resolution of a name whose `Instance` indices are on that list returns
   `Suspended`, so a fillet on a skipped instance waits (as for a suppressed feature) and comes
   back when the instance is un-skipped. Skip lists are stored by `(i, j)`, never by a running
   number.
7. **Patterned features, not only bodies.** Pattern of features re-applies the seed features'
   tool bodies at each instance's transform and joins or cuts all of them in **one boolean**
   (the operation of the seed: a cut seed gives a cut). Pattern of bodies (later) copies whole
   bodies with the same naming. The kernel's transform history (`BRepBuilderAPI_Transform`
   with copy) maps each seed face to its copy exactly, so no instance name is unverified.
8. **Merges.** Where a copy's face merges with another face (two coplanar caps that touch),
   the existing merge rule decides: the oldest name wins and the other becomes a former name.
   A copy never takes the seed's name.
9. **Nested patterns** (a pattern of a pattern) nest the names; the name depth limit (16) is far
   above any real use.

## Consequences

- N4 holds: spacing, angle and count edits keep every surviving instance `Exact`.
- A circular pattern from 6 to 8 instances keeps a fillet on instance 3 on instance 3, which
  moves from 180° to 135°. That is SolidWorks' behaviour; the agent and the property panel say
  which instance a reference names ("Instance 3 of CirPattern1").
- R10-1 needs one small addition to resolution: `Suspended` for skipped indices (6). No change
  to the name grammar: `#n` sources already exist.
- The corpus case **`pattern-fillet`** (added by R10-1, which needs the feature type to run):
  a cut seed patterned 6 times around an axis, a fillet on an edge of instance 3; edits: count
  6 → 8 (fillet `Exact`, still on instance 3), skip instance 3 (fillet `Suspended`), un-skip
  (`Exact` again), count 8 → 2 (fillet `Lost`). A second step: a two-direction linear pattern
  where direction 1's count changes and a reference to `#2,#1` stays `Exact`.
- Kernels without a transform history (solidcore today) skip the case with a message, as
  `turned-shaft` does.
