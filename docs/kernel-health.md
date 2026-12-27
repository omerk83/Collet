# Kernel health

Each operation on a fixed set of shapes, checked against closed forms, on OpenCASCADE 8.0.1.
Rerun with `cargo test -p collet-kernel-occt --test stress -- --nocapture`. The test fails on a
wrong or invalid solid and on any change of the list of refusals.

First run, 2026-12-23: 36 cases, no wrong and no invalid answers, 8 refusals.

| Refused | Plan |
|---|---|
| Fillet: boss against the plate side (runs off a face) | Blend built as our own tool solid (cross-section along the edge), then a boolean |
| Fillet: concave edge, floor narrower than the radius | Same |
| Fillet: convex edge, side lower than the radius | Same |
| Fillet: radius equal to the face | Same |
| Fillet: both edges of a wall at half its thickness | Recognise it and do the full round |
| Chamfer wider than the face | Same tool-solid route as fillet |
| Shell with no open face, or a blend running into the opened face | Built: offset inner solid cut from the body, the opening drawn out through the opened face |
| Cut with a helix that runs out of the part at both ends: came back unchanged or empty, no error | Built: faces winding several turns are cut into pieces before a boolean and before meshing (`shim/turns.hpp`) |
| Editing after a cancelled thread preview froze the window; a fine thread (M10 x 0.25, 30 mm) spent most of its time joining edge pieces | Faces are cut into pieces of 4 knot spans, not 2; the edge pieces of a split face stay unjoined; a cancelled build starts no further kernel step; mass is measured once per body. About 2.5 times faster |
| Shell thicker than the part | Correct refusal; stays |

## Swept blends (`collet-kernel-api/src/blend/`)

Where OpenCASCADE refuses a blend, its cross-section is swept along the edge and cut or joined.
Covered, each against a closed form: run-off fillets and chamfers, a radius as large as the
face, edges and round edges ending on faces that are not square to them, a full round from two
edges, and face fillets (two flat faces, or a flat face and a cylinder square to it) across a
chamfer. `tests/blend_agrees.rs` compares it with OpenCASCADE's own blend: 887 blends agree with it to
1e-6 (1e-5 beside cylinders) and 265 more build where OpenCASCADE refuses. Straight edges between a flat face and a cylinder are covered too. Not covered: blends that meet at a corner,
faces that are not flat or square cylinders, and variable radius.
Since 11-4 the OpenCASCADE adapter falls back to it when a Fillet or Chamfer is refused
(corpus case `fillet-run-off`), so the run-off rows above now build. 
Still to add to the table: variable radius over two blends, up to next on curved targets,
face fillet.

Split faces (two faces on one plane): STEP imports and booleans join them. Move Face now joins
them too (draft next to such a seam crashed). Two collinear sketch lines still give two faces:
shell opens only the picked one; draft tilts both, since one cannot tilt alone.
