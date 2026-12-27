# ADR-0024: Whether a sketch is shown in the view is kept in `part.json`

Status: decided by Claude (R8-8), for the owner's review. The number is the next free one; the
reviewer renumbers if another task took it.

## Context

the owner's round 6 notes: sketches should be visible in the 3D view and be shown and hidden like
bodies. SolidWorks shows a sketch until a feature uses it and hides it after, and a person can
override that either way. The choice must survive saving, be one undo step, and go through
the command registry (ADR-0018 does the same for bodies).

## Decision

`part.json` gets an optional `sketches` object keyed by the sketch feature's id. Each value
is `{"hidden": true|false}`; both are written, because `false` is a choice (show a sketch a
feature uses). A sketch without an entry follows the default: hidden if another feature's
definition names its id, else shown. Unknown keys inside an entry are kept. A part with no
choices has no `sketches` key and keeps its bytes. No format bump.

Command `sketch.set_hidden` (`part`, `feature`, optional `hidden`; leaving `hidden` out removes
the entry and goes back to the default). Deleting the feature removes its entry; undo brings
it back.

The rebuild report gives each sketch feature a resolved `hidden` flag, so the window and the
agent read the same answer.

## Consequences

- "Used by a feature" is read from the definitions (the quoted id appears), not from kernel
  data, so it follows the rule that references are by id.
- View > Hide/Show > Sketches is a display setting of the window, not saved in the part.
