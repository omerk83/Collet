# ADR-0071: Structural members, and how a sketch gives lines in space

Status: accepted (2026-12-26). Task 27-a of block 11.

## Lines in space

A frame is built on straight lines in space, whatever drew them. The one place that says what
those are is `Sketch::segments()` in `collet-rebuild`: a list of `Segment3 { entity, from, to,
up }` in part coordinates, in the order drawn, construction geometry and curves left out. `up` is
the direction a profile's height points; for a 2D sketch it is the sketch's normal.

Features ask only `segments()`. The 3D sketch (27-b) makes its lines come out of the same call:
it publishes a `Sketch` whose `segments()` returns them, choosing `up` as the part's +Z, or +X
for a vertical line. It adds what `Sketch` needs for that; no member code changes.

## The member

`builtin/structural_member` makes one body per line, from a profile of the library, centred on
the line, height along `up`, width square to both.

- A member is an extrude made longer than its line at both ends and then cut back by two
  blocks. No new kernel operation, and no new `ModelingApi` method.
- Every face is named after the line: `side/e_<line>x<n>` for the sides, `e_<line>xstart` and
  `xend` for the ends. So members of one feature never share a face name, and no name depends
  on the body order or on the kernel's.
- Corners, where exactly two lines end at one point: miter on the bisector, butt (which member
  runs through goes by drawing order, never by id), or none. More than two lines at a point
  are left square, with a warning. A line ending on the middle of another runs to its axis.
- Sharpest corner cut: 5 degrees.

## Profiles

SHS and RHS (EN 10219), CHS (ISO 4200 sizes), equal angles (EN 10056-1), UPE channels
(EN 10365), flat bar. Areas are tested against the published tables. One designation string
(`SHS 40x40x3`) is the whole choice, so a cut list can print it as it is.

## Trim/extend, end caps, gussets

Each is its own feature, as in SolidWorks, and works from faces, so none needs to know what a
member is.

- `builtin/trim_member` moves end faces along their member to the plane of a flat face: the end
  is pushed out past it, then cut back by a block. A member's end keeps the entity name
  `e_<line>xstart` or `xend`, under the trim feature, so whatever reads ends by name finds
  them. A trimmed end may be slanted.
- `builtin/end_cap` extrudes the outer outline of an end face (new `ModelingApi::face_rim`).
- `builtin/gusset` is a triangle in the plane square to the line where two faces' planes cross.

## Cut list

A drawing table of kind `cut_list` on a view of the part (ADR-0064). It stores nothing about
the members. The lengths and end angles are read from the built bodies: a member's ends are the
faces from `e_<line>xstart` and `...xend` (under whichever feature cut them last), and its
section is placed from two of its flat sides, or its cylinder. So a later cut is in the length.
Items are grouped by designation, length (0.01 mm) and end angles (0.01 degree). Balloons on
that view number cut list items by body.

## Frame from load points (task 27-e)

`frame_from_loads` is an agent tool, not a feature: `collet_features::plan_frame` turns loads
into parameters, a 3D sketch and one structural member, which the tool makes with registry
commands. The person edits those; nothing remembers the loads. A model left to draw and size a
frame itself gets the arithmetic wrong, so the planner does both, with a fixed hand calculation
(S235 to 157 MPa, sag span/300, posts as cantilevers with factor 3) that the tool states in its
answer. It is a first proposal, not a strength analysis (Block 12).

## Not yet

No trim to a round tube (cope), no pierce points other than the centre, no curved members, no
user profiles, no inset end caps.
