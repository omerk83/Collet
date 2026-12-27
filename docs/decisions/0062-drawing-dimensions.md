# 0062: Dimensions are stored as anchors and read from the views

Status: decided by Claude (task 21-1), for the owner's review.

## Decision

- **Record.** `drawings/<name>/dimensions/<id>.json`: the view, a kind, the anchors
  (ADR-0058), where the text sits relative to the view's position, and how it is written
  (precision, prefix, suffix, reference, tolerance). The value is never stored.
- **Kinds:** length, distance, horizontal, vertical, angle, diameter, radius, chamfer,
  ordinate_x, ordinate_y, hole_callout. Diameter and radius also take the outline or axis of a
  cylinder seen from the side. A chamfer holds the slanted line and the line its angle is read
  from, and reads "extent × angle".
- **Reading** is an application command (`dimension.list`), like the title block: it builds the
  model and projects the views. `dimension.anchors` lists what a view offers, so the agent and
  the command line can dimension without a mouse. A window reads from the views its worker
  made (`read_dimensions`).
- **A dimension that cannot be read** shows `?` and says why (lost, not in this view,
  ambiguous, suspended). It is never moved to another line.
- **Hole callouts** take their numbers from the hole feature's settings, not from the drawn
  circle, and count the holes of that feature (patterns and mirrors included) that are alike.
- **Fits** are ISO 286-1 tables for D to H, JS, K, M, N, P, R and S, IT5 to IT11, up to 500 mm.
  They are checked against well-known values; worth a spot check against a handbook before 1.0.
- **Units and figures** follow the drawing project's units and ASME Y14.5: millimetres drop
  trailing zeros, inches keep three places and no leading zero.

- **On the sheet** a dimension is the shared `Item` list (lines, arrowheads, text), from
  `Session::sheet_dimension_items`, so the window, PDF, DXF and print draw the same thing. An
  angle reads the corner its text is in.
- **Automatic placement.** A dimension with no `position` is placed each time it is read: of a
  set of candidate places (rows beside the view, rays from a circle's centre), the one whose
  text covers the fewest lines and other texts. Hand-placed dimensions never move.

- **Model dimensions** (`dimension.model`, then `dimension.add_many` as one step): hole
  callouts, one diameter for each round face and one radius for each size of arc a feature
  made (only circles seen face on), extrude depths, and the driving line-length and
  line-to-line distances of extruded sketches. Lines are picked by the face names the sketch
  entities gave; a value only rules out a line that does not show the dimension at true size.

## Limits

- Model dimensions come from holes, round faces, extrudes, revolves and sweeps. Loft, rib
  and other sketch dimensions, a revolve's angle and a path's bend radius are not brought in,
  and two views can each be offered the same one.
- An automatic place can change when the model or the other dimensions change, and it is the
  best of the candidates, so a crowded view may still need a hand.
- A distance between two parallel lines is only read while they stay parallel.
- A thread class other than 6H or 2B is typed into the suffix or prefix.
- `dimension.list` builds on the calling thread.

## A placed dimension follows its geometry (2026-12-25, #588)

A position given by hand is stored with `measured`, the box round what was measured then.
When that box has changed, the text stays as far past the same side of it, or from its middle
if it was between the sides. Without `measured` (older files) it stays put. The window fills it
from what was picked; for other callers the session reads it before running the command.
