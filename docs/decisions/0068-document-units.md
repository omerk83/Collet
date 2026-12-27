# 0068: Choosing a document's units

Status: decided by Claude on 2026-12-25, for the owner's review.

## Context

The project file has had units since the start, but nothing could change them, so an inch part
could not be made. A plain number in a length field is stored as typed and read in the
document's units.

## Decision

- `project.set_units` sets them; the status bar offers MMGS, IPS, CGS and MKS, as SolidWorks
  does. What new documents start in is the person's setting (`units.json`, Tools > Options >
  Units).
- Changing units never changes a size (issue 647). Every stored length or angle that was read
  in the old units is rewritten to say so: `40` becomes `40 mm`, a plain parameter in a field
  becomes `w * 1 mm`, the plain side of `D1 - 20` becomes `20 mm`. Geometry is stored in
  millimetres and does not change. Parameters are not rewritten, because the same plain number
  can be a length in one place and a count in another. SolidWorks shows converted values; this
  keeps what the person typed.
- Which keys of a built-in feature's definition hold lengths and angles is a list in
  `collet_doc::units`; a test compares it with every built-in feature's inputs. A part with a
  custom feature is refused: what its numbers mean is known only to its script.
- Everything the window shows as a length, area, volume, mass or inertia is converted from the
  stored millimetres and grams (`collet_core::shown`, issue 656). Inch and foot documents read
  mass in pounds, metre documents in kilograms. Command results and the agent's reports stay in
  millimetres and grams. Printer settings (bed, line width, layer height, thinnest wall asked
  for) and metric standard-part lengths stay in millimetres.
