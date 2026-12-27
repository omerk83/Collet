# 0054: Width, symmetric, limit, hinge and slot mates

Status: decided by Claude (task 19-1), for the owner's review. Extends ADR-0047 and ADR-0048.

## Decision

- **Limits** are not a kind: a `distance` or `angle` mate carries `min` and `max` in place of
  `value`, as in SolidWorks. A range on the far side of a face is stored negated
  (`-(30 mm)` to `-(10 mm)`), like a flipped distance.
- **More than two elements** go in the mate's `more` list: width (other groove wall, other tab
  face), symmetric (the plane), hinge (two touching faces, then two limit faces), slot (the
  other end).
- **Width** centres the tab. SolidWorks' free, dimension and percent choices are not built.
- **Hinge** is one mate: concentric, faces in contact, and optional limits on the angle from
  one limit face to the other about the axis, so it cannot swing through to the other side.
- **Slot** takes the pin and the two rounded ends of the slot. It runs between the ends, or
  sits at a percentage (`value`). Slot-to-slot mates are not built.
- **In the solver** a range is zero inside and the distance outside otherwise. Ranges take no
  degree of freedom, so a part at its stop still reads as free, and a range that is not at an
  end is never called redundant.

A build before this one keeps these mates and reports the four new kinds as not solved by it.
It reads a limit mate as a distance or angle without a value, which it shows as lost.
