# ADR-0065: notes, symbols and the revision table on drawings

Status: accepted (2026-12-25, task 22-1)

## Decision

- **Record.** `drawings/<name>/annotations/<id>.json`: the sheet, a view if it moves with
  one, a kind, what it says, and if it points at something a `ViewAnchor` (ADR-0058). Kinds:
  note, datum, frame (geometric tolerance), finish, weld and revisions.
- **Commands.** `annotation.add`, `set`, `delete` and `list`. The handlers check what each
  kind needs: datum letters (not I, O or Q, each once), no datums on form tolerances, datums
  on orientation and runout, a position when there is nothing to point at.
- **Standards.** ASME Y14.5-2018 frames and datum features (no concentricity or symmetry,
  which it dropped), Y14.36 surface finish, AWS A2.4 weld symbols. Signs are drawn as lines,
  so no font has to carry them.
- **A leader whose feature is gone** is not moved: the symbol stays where it is without its
  leader, `annotation.list` says why and an export warns.
- **The revision table** is one annotation per sheet with its rows. It does not fill the
  title block's REV field, which stays a drawing property.

## Limits

- Frames are placed and follow the model; nothing checks that a tolerance stack-up makes
  sense.
- Weld symbols cover fillet, V, bevel, square and plug, with size, length, all-around, field
  and tail. No groove angles, root openings, contour or staggered welds.
- An annotation added without a position is placed clear of its view's lines, its view's
  dimensions and the view's other annotations (`clear_place`). It does not look at other views.
