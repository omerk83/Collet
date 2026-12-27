# ADR-0018: How a body looks and is called is kept in `part.json`, by the body's key

Status: decided by Claude (R5-5), for the owner's review.

## Context

the owner's note "Other 2": bodies appear in the tree as SolidWorks shows them, in a Solid Bodies
folder, where a body can be hidden, given a colour and renamed. A body is not a document of its
own: the rebuild makes it from the features, and its identity is the key the rebuild already
uses, the feature that added it and which of that feature's bodies it is (`BodyKey`). The
looks must survive closing the project, must be one undo step each, must go through the
command registry (the agent and scripts set them too), and must never be tied to kernel order.

## Options

- **A `bodies` object in `part.json`**, keyed by `<feature id>/<slot>`. Small, diffable, merged
  with the part. Entries exist only for bodies that differ from the default.
- **A field on the feature that added the body.** One file per feature is the merge unit
  (ADR-0004), so two people colouring two bodies of one feature would conflict, and a later
  feature that modifies the body could not hold the look.
- **A new document file per part (`bodies.json`).** One more file to load, migrate and keep
  consistent with `part.json`, for a few lines of data.

## Decision

`part.json` gets an optional `bodies` object. Each key is `<feature id>/<slot>` (slot counted
from 0 in the order the feature added its bodies). Each value has the optional keys
`name` (text), `color` (`#rrggbb`) and `hidden` (true; left out when false). An entry that says
nothing is removed, so a part with no looks has no `bodies` key and keeps its bytes. Unknown
keys inside an entry are kept (as everywhere in ADR-0004).

Three commands, each one undo step: `body.set_appearance` (colour, or none for the default),
`body.set_hidden` and `body.rename` (a name, or none for the feature's name). All name the
body by `part`, `feature` and `slot`; none takes an index into a mesh.

The name shown in the folder is the given name, else the name of the feature that made the
body, with `[n]` after it for the second and later bodies of that feature (`Cut[2]`).
Deleting a feature removes the looks of its bodies; undo brings them back with it.

No format bump: the key is optional and additive, so a file without it loads as before and a
file with it round-trips byte-identical. An older build that does not know the key keeps it in
`extra` and writes it back.

The view receives the colour and visibility with each body. A hidden body is left out of what
the view draws, so it is neither drawn nor picked. It stays in the model: later features still
work on it and the report still measures it.

## Consequences

- A body's look follows its slot. If a feature starts adding its bodies in another order (a
  split that makes the pieces in a different order after an edit), the look stays with the slot,
  not with the piece. This is the same rule the rebuild uses for the body's identity; naming a
  body by geometry would be the nearest-geometry fallback the project forbids.
- A look on a body whose feature is behind the rollback bar is kept and applies when the bar
  moves on.
- The colour menu offers eight colours; the command takes any `#rrggbb`. A full colour picker is
  a later change and needs no format change.
