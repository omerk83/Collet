# ADR-0023: Whether a plane or the origin is drawn is kept in `part.json`, by datum name

Status: decided by Claude (R8-7), for the owner's review.

## Context

the owner's round 6 notes ask for the three planes and the origin in the 3D view as SolidWorks has
them, with Hide and Show. The state must survive closing the project, be one undo step, and go
through the command registry (ADR-0018 does the same for bodies).

## Decision

`part.json` gets an optional `datums` object. Keys are `XY`, `XZ`, `YZ` (as a sketch names its
plane) and `origin`; the value keys are `shown` (a plane; true, left out when false) and
`hidden` (the origin; true, left out when false). An entry that
says nothing is removed, so a part with no such state keeps its bytes. Unknown keys inside an
entry are kept (ADR-0004). No format bump: the key is optional and additive.

Meaning: a part with no body always draws all its datums; once it has a body, each plane is
hidden unless `shown` is true, and the origin stays drawn unless `hidden` is true (the review
changed this from the first version, which hid the origin too: SolidWorks keeps the origin on
screen). Each stored flag is the opposite of that datum's default.

One command, `plane.set_hidden` (`part`, `planes` list, `hidden`), is one undo step for any
number of datums, so View > Hide/Show > Planes is one step. The build report carries
`shown_datums` for the window.

## Consequences

- The window draws and picks the datums of the first part only; several parts would overlap
  at the same origin.
- Hiding in a part with no body has no visible effect until the part has a body.
