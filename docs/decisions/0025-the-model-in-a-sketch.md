# ADR-0025: A sketch can follow the model's edges (reference entities and `on_edge`)

Status: decided by Claude (R8-11), for the owner's review. The number is the next free one at the
time of writing; the reviewer renumbers if R8-12 took it.

## Context

the owner's round 6 note 12: use the model's geometry in a sketch (SolidWorks: dimension to an
edge, relate to it, Convert Entities). A sketch knew only its own entities and the origin.
The rules that bind this: references to geometry are names or queries, never indices and
never "nearest geometry" (HANDOFF §3); a command handler is pure and has no kernel; built-in
features use `ModelingApi` only.

## Decision

**A reference entity.** An entity of a sketch may carry `"reference": <selection>`, the JSON
of one `Selection::Ref` naming an edge or a vertex (the same text a fillet stores). Its
shape (`point`, `line`, `arc` or `circle`) is where the edge was last seen, projected into
the sketch plane. At each rebuild `builtin/sketch` resolves the selection with
`ModelingApi::select`, asks `ModelingApi::shape_of` for the edge's geometry in part
coordinates, and projects it onto the sketch plane. The solver holds a reference where it is
(`Owner::Internal` equations), so it has no degrees of freedom, is never reported as free,
and dimensions and relations may name it like any entity (`e_r1`, `e_r1.start`). A
reference is construction geometry, so no profile is made of it.

**Lost references.** If the selection finds nothing, finds several edges, or finds an edge
that is no longer that kind of shape, the entity stays where its shape is stored, the sketch
still builds and solves, a warning names it, and `Freedom.lost` lists it so the window draws
it in the brown of SolidWorks' dangling geometry, dashed. There is no nearest-edge
fallback (N2).

**What can be followed.** Straight edges, circles and circular arcs, and vertices. A circle
or arc is followed only when its axis is square to the sketch plane (otherwise it would be
an ellipse). Anything else is refused when it is picked, with a message; a reference that
turns into something else later is lost.

**Convert Entities.** A new relation `{"on_edge": [entity, reference]}`: the entity is the
same kind of shape as the reference and coincides with it (ends for a line, centre and ends
for an arc, centre and radius for a circle, the point itself). Convert Entities
(`sketch.convert_entities`) adds a real entity copied from the reference together with its
`on_edge`; the result is fully defined and follows the model. Removing the relation
(Delete in its mark's menu) frees the entity.

**Commands.** `sketch.add_reference` (`of`, `kind`, optional `shape`) returns the existing
reference to the same edge if there is one, so picking an edge twice makes one entity.
`sketch.convert_entities` (`references`). Both are plain edits of the sketch definition and
check only what a handler can know: that `of` names one edge or vertex. The kernel is asked
at rebuild. `sketch.add` accepts the same `reference` and `on_edge` keys, so the agent has
both.

**Window.** While no drawing tool is in use the 3D view picks edges and vertices of the
model. A click on one where no sketch entity is makes the reference silently and then: with
Convert Entities active, converts it; with Smart Dimension, takes it as a pick; otherwise
selects it, so the relation buttons see it.

## Consequences

- File format: two optional additions (`entities[].reference`, `constraints[].on_edge`). A
  sketch without them keeps its bytes; the schemas are regenerated.
- The stored shape of a reference is a fallback, not the truth: it is written when the
  reference is made (a placeholder when the agent gives none) and a lost edge keeps whatever
  was written. Nothing writes the followed shape back each rebuild (a rebuild would then
  change the file); a lost reference therefore returns to where it was made, not to where it
  was last seen.
- Not in this round: offset entities, silhouettes, intersection curves, ellipses, splines.
- SolidWorks keeps a sketch that uses the model "externally referenced" and shows the
  edge's colour on the model; Collet draws the reference in the sketch only.
