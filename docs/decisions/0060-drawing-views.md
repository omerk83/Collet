# 0060: A view is one hidden-line pass over every body, tidied in 2D, with threads as symbols

Status: decided by Claude (task 20-2), for the owner's review.

## Decision

- **One pass for all bodies.** `KernelAdapter::project` takes the bodies of a part, or every
  component of an assembly with its placement, so that they hide one another. A line names its
  body by place in that list. Anchors are found per body, in its own coordinates.
- **Directions** (`collet-drawing::views`). Third angle by default, first angle as a drawing
  setting. A diagonal projected view is the pictorial view from that corner. An auxiliary view
  looks square to a straight edge of its parent and is placed above it (right of an upright
  one), or on the other side when flipped.
- **The projection is kept whole; the sheet gets a tidied copy** (`collet-drawing::draw`).
  Visible lines cover tangent (phantom) lines, which cover hidden ones, stretch by stretch for
  straight lines and arcs. Other curves are removed only when they are the same points.
- **Centre marks** go on circles of cylinders and cones seen face on that are drawn and go at
  least half way round; **centre lines** on such faces seen from the side.
- **Threads are never modelled for a view.** The part is built with thread features suppressed
  and tapped holes at tap size, and the ASME simplified symbol is drawn from the features'
  settings: dashed root (crest, in a hole) lines from the side, a dashed circle end on, a line
  where a thread stops short. A threaded view takes milliseconds instead of about a minute.
- **Views are made on a worker with its own kernel** (`Session::submit_drawing`), because the
  exact algorithm cannot be stopped and every kernel call waits for it.

## Limits

- Thread symbols only in views square to or along the thread's axis; a slanted view shows the
  plain cylinder. A thread feature that picks its face by query, not by name, has no symbol.
- A symbol hidden behind another body is judged by whether any line of its face is visible.
- A mirrored through hole starts its thread at the image of the original's mouth (issue #529). A
  pattern that turns a copy end for end, such as a circular one about an axis square to the hole,
  may still be drawn from the wrong end.
- A feature that depends on the edges of a modelled thread is not built for the view.

## Exploded views (task 22-2)

A view of an assembly has `exploded`. It is drawn from the same built model with each component
moved by the assembly's explode steps (`assembly.explode`), so nothing is built twice and names
hold: a dimension or balloon attaches as on any view. It is set on a named view, and the views
taken from it (projected, auxiliary, detail) show the same. It is not sectioned or broken out. An explode line runs from
the middle of each moved component, one stretch a step, drawn as a centre line (and left out
where centre lines are off), and a dimension between two moved components reads the distance as drawn.
