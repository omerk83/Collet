# Features

[Manual contents](README.md)

## How every feature works

Start a feature from the **Features** tab or the **Insert** menu (sections **Boss/Base**,
**Cut**, **Features**, **Pattern/Mirror**, **Reference Geometry** and **Custom**). Related
tools share one button with an arrow, and the button keeps the tool you used last.

The property panel opens on the left. Fill the boxes (click in the view to pick), watch the
**Preview**, then OK (tick) or Cancel (cross). A number field takes units, parameter names and
expressions. Double-click a feature, or right-click **Edit feature**, to change it.

If a feature cannot be built, the panel says why and nothing changes. A feature that stops
building after an earlier edit stays in the tree, marked with its error.

## Bosses and cuts

All of these add to the body, cut from it, or make a new body. In the Onshape layout there is
one button per operation and you choose new, add, remove or intersect in the panel.

| Feature | What you give | Options |
|---|---|---|
| **Extruded Boss/Base**, **Extruded Cut** | A sketch | End condition: blind, through all, mid plane, up to next, up to surface, offset from surface; a second direction; draft angle; thin wall (one side, mid, two sides); region picking |
| **Revolved Boss/Base**, **Revolved Cut** | A sketch and a line of it as the axis | Angle up to 360°; forward, reverse, symmetric |
| **Swept Boss/Base**, **Swept Cut** | A profile sketch and a path sketch of lines and arcs that starts in the profile's plane | **Twist** angle, or a **Guide curve** (not both). Sharp corners are mitred |
| **Lofted Boss/Base**, **Lofted Cut** | Two to four profile sketches | **Centreline** sketch through them; ruled or smooth |
| **Helical Boss/Base**, **Helical Cut** | A sketch with a profile and an axis line | **Pitch**, **Turns**, **Hand**. For springs and thread forms |

Profiles may include ellipses, splines and sketch text. Curves of these kinds may meet other
curves only at their ends. Text inside an outline cuts the letters out.

## Hole

![The Hole panel](images/hole-panel.png)

A hole goes at every point of a sketch. On the panel's **Positions** tab, click a face: a sketch
opens on it with the **Point** tool, and **Exit** brings the panel back with your choices and the
new points. A sketch of points you drew earlier can be picked on the same tab instead.

- **Type:** simple, counterbore, countersink, tapped, or PEM (the sheet hole for a
  self-clinching nut).
- **Size:** pick the **Standard** (ISO metric M2 to M20, or ANSI inch #2-56 to 3/4-10), or custom (tick **Custom dimensions** and type the sizes on the drawing). **Fit**: close,
  normal or loose.
- **End:** through, up to next, blind (flat, 118° or 135° drill point), up to surface, offset
  from surface. **Reverse direction** if the hole points out of the body.
- **Countersinks** on the near and far side.
- **Model thread** (tapped): cuts the thread, to **Thread depth** (empty: the whole hole).
  Without it the hole is drilled at the tap size.
- **For 3D printing:** **Teardrop** gives a horizontal hole a 45° roof (**Print up** sets the
  build direction, **Along edge** takes it from a straight edge
  instead, and **Turn** rotates it about the hole); **Sink deeper** sinks a counterbore further below
  the face and leaves it open. **Plug depth** sinks a counterbore and makes a separate plug body that
  hides the screw. **Close completely** makes no plug and closes the pocket over the screw head,
  to drop the screw in while the print is paused.
- **Positions** tab: change or remove one hole without touching the others.

Check inch and PEM dimensions against your shop's tables before you rely on them.

## Thread

Pick a cylindrical face: a shaft, or the wall of a hole. **Pitch** 0 takes the ISO coarse
pitch (M1.6 to M42; for an internal thread draw the bore at about the nominal size less one
pitch, such as 8.4 mm for M10). **Length** 0 threads the whole face; **Flip** starts a shorter
thread from the other end. The groove is real geometry, so a long fine thread takes a while.

## Fillet, Chamfer, Shell, Draft, Rib

- **Fillet:** pick edges, or a face for all its edges. A second set of edges can take a second
  radius.
- **Full Round** (Fillet arrow): pick the face to round and the two parallel faces beside it.
- **Face Fillet** (Fillet arrow): a round between two faces that consumes what lies between
  them. Works between two flat faces, or a flat face and a cylinder square to it.
- **Chamfer:** equal distance, two distances, or distance and angle.
- **Shell:** pick the faces to open and give the inward wall thickness.
- **Draft:** pick the neutral plane or face, the faces to tilt and the angle; **Flip** reverses
  the pull direction.
- **Rib:** thickens an open sketch into a wall up to the next faces. **Parallel** (default)
  fills from one straight line, in the sketch plane, for a gusset; **normal** runs a wall down
  from the sketch plane. **Thickness side** and **Flip material side** as in SolidWorks. No
  draft on a rib.

## Sheet metal

On the **Sheet Metal** tab (also Insert > Sheet Metal).

- **Base Flange/Tab:** the first wall. A closed sketch makes a flat plate (inner outlines are
  holes). An open sketch of lines and arcs makes a bent wall **Depth** long, with a bend in
  every corner; the lines are one face of it, and **Reverse thickness** puts the material on
  their other side. **Thickness**, **Bend radius** (inside) and **K-factor** set here are the
  sheet's. A second Base Flange, on a closed sketch, is a tab that takes the sheet's thickness.
- **Edge Flange:** pick one straight edge of the sheet. The flange bends towards the face the
  edge is on (**Reverse direction** bends the other way). **Flange length** is measured from
  the outer or inner virtual sharp. **Flange position**: material inside (default) or outside
  trim the sheet back; bend outside starts the bend at the edge. The flange runs the whole edge.

- **Miter Flange:** sketch the flange's profile (lines and arcs, not closed) on a plane square to
  one edge, starting at that edge, on the top or bottom face. Then pick the profile and the edges.
  The bend from the sheet is added for you, every edge gets the same wall, and walls that meet are
  mitred with the **Gap** between them.
- **Corner Relief:** pick the curved faces of the bends. Wherever two of them meet at a corner, a
  square or round notch of **Relief size** (empty: twice the thickness) is cut.
- **Closed Corner:** pick the inner curved face of the two edge flanges that leave a gap at a
  corner. Both walls run on to meet, mitred with the **Gap** between them. The flanges must be
  edge flanges with the bend outside.
- **Hem:** pick an edge. **Closed** (folded flat, 0.1 mm of air), **open** (with a **Gap**) or
  **rolled** (a curl of a **Radius** and **Angle**). The material stays inside the edge, or the
  fold starts at it.
- **Sketched Bend** and **Jog:** first sketch one straight line across the sheet, on a face of
  it. The bend (or the two bends of the jog, **Offset** apart) is centred on the line and goes
  towards that face. The side to the right of the line moves; the flat pattern stays as drawn.
  Where the line bends the sheet, its edges must be square to the line, with no hole in the bend.
- **Convert to Sheet Metal:** for a solid that already has round bends, modelled or imported
  from STEP. Pick the flat face that stays; **K-factor** places the neutral line and **Bend
  radius** (optional) is used by flanges added later. The thickness is read from the body,
  which is not changed. A body that cannot be laid flat is refused with the reason; sharp
  corners are not turned into bends.
- **Flatten** (also Tools > Flatten) shows the flat pattern and writes it to DXF.

Start a new sheet part with these features: a part built from extrudes flattens only if it has
one thickness and round bends, and needs converting first.

## Move Face and Delete Face

These edit a body directly, including an imported STEP body with no features of its own.

- **Move Face > Offset** pushes each picked face along its normal by **Distance** (drag the
  arrow or type; **Flip** pushes inwards).
- **Move Face > Translate** moves a whole hole, boss or pocket by ΔX, ΔY, ΔZ. Pick all its
  faces. Faces cannot be rotated.
- **Delete Face** removes faces and extends the neighbours to close the gap: take away a hole,
  a fillet or a boss.

## Patterns and mirror

- **Linear Pattern:** repeat a feature along X, Y or Z, or along a picked edge, axis or face
  normal; **Instances**, **Spacing** (or equal spacing over a whole distance), a second
  direction for a grid, and **Instances to skip** (click their dots).
- **Circular Pattern:** about X, Y, Z or a picked round edge or axis; total angle or angle
  between copies.
- **Mirror:** a feature or whole bodies about a plane or flat face. With bodies, **Merge
  solids** adds each image to its body where the two touch.
- **Repeat: bodies** in a pattern copies whole bodies; every copy is a new body.

The feature to repeat is an extrude, revolve, sweep, loft, helix, hole or rib. You cannot
pattern a pattern, or a fillet or shell alone.

## Bodies

- **Split:** cut the body along a plane or face, or along the closed outlines of a sketch.
- **Combine:** add, subtract or keep the common volume of bodies.
- **Move/Copy Bodies:** move and turn, with any number of copies.
- **Delete/Keep Body.**
- **Part** (insert part): bring in the bodies of another part of the project, linked to it.
  Bodies only, not sketches or parameters. **Opposite hand** brings them in
  mirrored in the XY, XZ or YZ plane, still linked.

Under **Solid Bodies** in the tree, hide, show, rename or colour each body and give it a
material.

## Reference geometry

**Reference Geometry** makes features you can sketch on and pattern about:

| Feature | Ways to define it |
|---|---|
| **Plane** | Offset, at an angle about an edge, three points, parallel through a point, normal to an edge, midway between two |
| **Axis** | Two planes, two points, a cylindrical face, an edge |
| **Point** | Vertex, centre of a round edge, middle of a face, distance along an edge |
| **Coordinate System** | On a plane, or an origin with X along an edge |

While a panel's plane box is picking, the planes are shown and can be clicked.

## The feature tree

Right-click a feature for **Edit feature**, **Rename** (`F2`), **Suppress**, **Move up**,
**Move down**, **Roll back to here**, **Freeze to here** and **Delete**. You can also drag
features to reorder them.

- **Rollback bar** (blue, at the bottom): drag it up to see or insert features earlier in the
  history. Features below it are greyed and left out of the view and exports. **Roll to end**
  restores them.
- **Freeze bar** (yellow): **Freeze to here** locks the features above. They cannot be edited,
  reordered, suppressed or deleted (renaming works), and keep the parameter values they had.
  A parameter change then rebuilds only what is below. **Unfreeze** removes the bar. It is
  saved with the part.

## Why your references survive edits

Collet names faces and edges by where they came from (this extrude, that sketch line), not by
number or position. An edit that keeps the source keeps the reference. If the source is gone,
the feature says it cannot find it; it never silently picks the nearest one.

## Weldments

Welded frames. The tools are on the **Weldments** tab. Draw the frame's lines
first, as a sketch or a [3D sketch](sketching.md#3d-sketch): one straight line per member.

- **Structural Member:** runs one profile along the lines of a sketch. **Size** is the profile:
  square or rectangular tube (SHS, RHS), round tube (CHS), equal angle (L), channel (UPE) or
  flat bar (FB), in ISO and European metric sizes. **Corner** is mitre (default), butt (which
  of the two runs through follows the order the lines were drawn) or none. **Rotation** turns
  the profile about the line. Where more than two lines end at one point, those members are
  left square and overlap, with a warning.
- **Trim/Extend:** pick end faces of members and one flat face; the ends are cut or lengthened
  to it. A round tube cannot be coped to another round tube.
- **End Cap:** pick end faces and a thickness; a plate closes each.
- **Gusset:** pick two flat faces that are not parallel; a triangular plate goes between them.
  Set the two leg lengths, the thickness and where it sits.
- **Weld Bead:** records a weld: pick the edges and give the leg size. It adds no material; the
  welded edges are drawn in orange, also where the model hides them.

For the saw list, add a [cut list](drawings.md#cut-list-of-a-welded-frame) to a drawing. To have
the agent propose a frame from the loads it must carry, see
[Frames from load points](agent.md#frames-from-load-points).
