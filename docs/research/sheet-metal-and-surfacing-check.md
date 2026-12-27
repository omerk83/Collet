# Kernel check for Block 11 (sheet metal) and Block 10 (surfacing)

2026-12-25, tasks 25-0 and 28-0. OpenCASCADE 8.0.1 through Python (`cadquery-ocp==8.0.1.1.0`).
No product code. Rerun: `spikes/sheet-metal-check/unfold.py`, `spikes/surfacing-check/surfaces.py`;
the output of this run is in `results.txt` beside each.

## TL;DR

- **Sheet metal is go.** Our own unfolding is exact on every case tried.
- **Surfacing is go, with checks of our own:** some operations report success on a wrong result.

## Unfolding (25-0)

| Tried | Result |
|---|---|
| L at 30, 90 and 135 degrees, U, Z, hem (180), hat (4 bends) | Flat length and area match `straights + angle x (r + K t)` to about 1e-7 |
| The same parts after a STEP round trip (no feature data) | Same |
| K = 0.33, 0.44, 0.50 | Same |
| Tray: four flanges on one base | Area matches |
| Hole drilled at 45 degrees across a bend | One hole in the flat, correctly lengthened (8.0 x 11.26). No closed form compared |
| Closed tube | Refused: needs a rip |

Not tried: corner reliefs, closed corners, a flat pattern that overlaps itself (the script
measures overlap; no case makes it happen), conical and lofted bends (refused by design),
thickness detection on an import, K varying by bend.

One lesson for the real code: a prism can make a left-handed cylinder, and the first version
silently laid Z and hat parts over themselves. Tests must include both bend directions and
compare area, not only that it unfolds.

## Surfaces (28-0)

47 cases, not the twenty per operation the November outline asked for. The rest belong to the
tasks that build each operation.

| Operation | Result |
|---|---|
| Extruded, revolved, lofted, ruled | Correct |
| Offset, thicken | Correct within the surface's limits. **Past them, silent:** a half cylinder offset inward past its radius returns a "valid" surface on the far side of the axis |
| Thicken past the radius, inward | Builds a solid that fails the validity check |
| Trim by plane or surface | Correct, including a tool that stops short or only touches |
| Untrim, extend plane and cylinder | Correct |
| Extend a spline surface | Not tried (`GeomLib.ExtendSurfToLength`) |
| Knit | Correct. Gaps close only when the tolerance covers them, and the gap stays in the volume |
| Cut a solid with a surface | Correct. A surface that stops inside leaves one body, with no error |
| Filled, boundary | Position is good. A G2 patch inside a cylinder: 0.12 degrees off. **Silent:** a tangent cap on a cylinder rim reports success while 90 degrees off |
| STEP of a lone surface and an open shell | Correct |

OpenCASCADE quirk: `BRepOffsetAPI_MakeFilling` refuses `GeomAbs_G2`; `GeomAbs_C1` gives the
curvature condition.

Not tried: replace face (no single OpenCASCADE call, so it is our own composition), untrim of a
spline surface, large or imported models, names after trim and knit.

## What the build must do

1. After offset and thicken, refuse a distance past the smallest inward radius.
2. After filled and boundary, read the reported errors and fail above a limit.
3. A cut or trim that changes nothing is an error.
4. Knit reports the free edges and the largest gap it closed.
