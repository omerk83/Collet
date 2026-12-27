# 0055: Gear, rack and pinion, screw, cam and path mates

Status: decided by Claude (task 19-4), for the owner's review. Extends ADR-0047 and ADR-0054.

## Decision

- **Motion, not position.** Gear, rack and pinion, and screw mates tie how two things move.
  They count from where the parts are before a solve, so no phase is stored and adding one
  moves nothing by itself. A drag counts on from each step, so wheels go round and round.
- **What moves them.** Dragging a part or turning it from the keyboard carries the others.
  Typing a new pose places that part only, as SolidWorks does for its mechanical mates.
- **Value.** Gear: turns of the second for one turn of the first. Rack and pinion: the pitch
  diameter. Screw: travel per turn. The panel fills in the first two from the radii picked.
  "Reverse" is the mate's `anti_aligned`.
- **Cam and path** follow straight and circular edges (up to 16, in one plane), which is what
  the kernel reports. The pieces are joined end to end by the solver. A path may be open and
  stops at its ends. A cam must be closed, and its follower is a point, a ball or a roller.
- **Crossed cylinders** may now be tangent from outside, touching at a point. From inside
  their axes stay parallel.

## Limits

- Turning the carrier of a gear pair (a planetary arm) is not accounted for: each wheel's
  angle is measured in the assembly.
- Splines, ellipses and other curves cannot be a path or cam. That needs the kernel to report
  them.

A build before this one keeps these mates and reports them as not solved by it.
