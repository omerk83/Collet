# 0041: Offset curves that follow their source

Status: Decided by Claude (issue #250).

## Decision

The offset of one ellipse or spline is a spline entity that also says what it follows:

    {"id": "e_b", "spline": {"points": [...]}, "offset_of": {"of": "e_a", "distance": -2}}

`distance` is to the left of the source's direction, to the right if negative. A `distance`
dimension on the copy alone (`{"distance": {"of": ["e_b"]}}`) sets its size; the sign keeps
the side.

- The points are not unknowns. Each solve works them out from the source, holds them, and
  repeats while the source moves. They are a cache of the shape: features, drawing and export
  see an ordinary spline, so no kernel or `ModelingApi` change is needed.
- Only `.start` and `.end` of the copy can be joined to. Its through points are not stable:
  their number depends on the distance.
- The copy is within about 0.001 mm of the true offset (at most 200 points). A distance larger
  than the tightest bend, or not above zero, is refused.
- Trimming the copy, or removing its source, makes it an ordinary spline and drops the
  distance dimension. Mirroring copies the shape without the link.
- Lines, arcs and circles keep their own offset (new entities held by relations).

## Why

SolidWorks shows one offset curve with one dimension. The true offset is neither an ellipse
nor a spline, so there is no exact entity for it, and a free spline through dozens of points
invites dragging points that mean nothing. Storing the link and regenerating the points keeps
every reader of the file working from geometry it already understands.
