# 0031: Requirements are data of the part, checked at every rebuild

Status: accepted (2026-12-14, Claude; block 4 plan approved by the owner)

## Decision

A part keeps `requirements` in `part.json`: a list of `{id, name, kind, limit, density?}`.
Kinds in this slice: `mass_below` (grams, density g/cm3, PLA 1.24 by default), `volume_below`
and `volume_above` (mm3), `body_count`. Three commands change them (`requirement.add`,
`.edit`, `.delete`). Every rebuild report lists, per part, each requirement with the measured
number and `passed`. A part that does not build cleanly fails all of them, since its numbers
cannot be trusted. The check is a measurement of the rebuilt bodies, never a feature, so it
cannot change the model.

## Why

The designer agent (R10-12) proves each requirement by a number, and the requirements panel
(R10-9) shows pass or fail from the same report. Plain data keeps file round trip identity:
a part without requirements writes nothing new.

## Not yet

Wall thickness, distance between two references and bounding box (they need a measure
operation in the kernel API), the panel, and parameters as limits (limits are numbers).
