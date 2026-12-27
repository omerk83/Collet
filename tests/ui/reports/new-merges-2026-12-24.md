# Newly merged features, by mouse and keyboard (2026-12-24)

Build: main at 8bf3e14, Xvfb, OpenCASCADE 8.0.1. PRs 394, 395, 398, 400, 401, 402.

| Check | Result |
|---|---|
| 3D print estimate: defaults, 0 and 100 % infill, 100 walls, out of range, text | Pass, refused with a message |
| Hole: sketch of two points, M6, normal and loose fit (6.6 and 7.0 mm) | Pass |
| Hole: near and far countersinks; diameter under the hole, angle 180 | Pass, refused |
| Hole left in its first direction, which points out of the body | **Cuts two 1 mm dimples, OK is green** (hole-into-air-dimple.png) |
| Freeze to here: edit, delete, move, suppress greyed; kept after restart; Unfreeze | Pass |
| Report: edit after Save for later, save again, send | Pass, one copy sent (fake server) |
| Centerpoint straight and arc slots; width 0, text, same two points | Pass, refused |
| Polygon, inscribed circle; 2 and 1000 sides | Pass, refused |
| Split by sketch: circle, overlapping rectangle | Pass, volumes match closed form |
| Split by sketch: outline outside the body, open line | Refused |
| Pattern of bodies, one pick after a split | Pass |
| Pattern of bodies, click a dot to skip an instance | **Adds the clicked body instead**, dots sit off the copies (body-pattern-dot-adds-body.png) |
| Pattern of a feature, click a dot | Pass |

Small things, not filed: double-click or Delete on a frozen feature does nothing and says
nothing; the open-outline message names the entity `e_t`; a mass estimate with walls, layers
and infill all 0 shows 0.0 g.

Not checked: Windows, arc slot with Reverse direction, far countersink on a slanted face.
