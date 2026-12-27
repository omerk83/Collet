# Sketching

[Manual contents](README.md)

![A sketch with driving dimensions](images/sketch.png)

## Start and leave a sketch

1. Select **Front Plane**, **Top Plane**, **Right Plane**, a reference plane or a flat face.
2. On the **Sketch** tab click **Sketch** (or right-click the face). With nothing selected,
   Collet asks you to pick a plane.
3. To change a sketch later, right-click it in the tree and choose **Edit Sketch**. While it
   is open, everything made after it is rolled back, and a sketch cannot use it.
4. **Exit** keeps the sketch; **Cancel** puts the document back as it was. A whole sketch
   session is one undo step afterwards.

## Draw

On the Sketch tab, the other rectangle, slot and Convert tools are behind the small arrow
beside **Rect**, **Slot** and **Convert**.

| Tool | Notes |
|---|---|
| Line (`L`), Corner Rectangle, Center Rectangle, Circle, Centerpoint Arc, Point | As in SolidWorks |
| Ellipse, Spline | A spline passes through the points you click |
| Sketch Text | One font; optional bold. Extrudes to solid letters |
| Straight Slot, Centerpoint Straight Slot, Centerpoint Arc Slot | Arc slot: centre, one end, towards the other; **Reverse direction** goes clockwise |
| Polygon | Its construction circle goes through the corners; **Inscribed circle** also touches the sides |

While drawing, Collet infers as SolidWorks does: rest the pointer on a point to "wake" it,
then line up with it; lines snap level or plumb, to end points, midpoints and curves. Hold
`Ctrl` to turn inference off.

The corners and edges of the model that lie in the sketch plane (those of the face you are
sketching on, for one) snap too, and so do corners off the plane, where they fall on it. What you draw on them stays on them when the model changes.
One undo takes back the geometry and the ties together.

The first dimension of a sketch scales the rest of it to match, so a rough outline keeps its
proportions. It does not when the sketch is tied to the model or has text.

## Edit

**Trim Entities**, **Extend Entities**, **Offset Entities**, **Mirror Entities**, **Sketch
Fillet**, **Construction Geometry**, **Show Relations**. Drag geometry with no tool active.

- **Offset** also takes one ellipse or spline: the copy is one curve within about 0.001 mm of
  the true offset and follows the original; its distance dimension sets the gap. Trimming the
  copy or deleting the original makes it an ordinary spline.
- Ellipses and splines trim and extend and keep their exact shape.

## Use the model in a sketch

- **Convert Entities** projects straight or circular model edges onto the sketch.
- **Intersection Curve** draws the line or circle where a model face crosses the sketch.
- With no drawing tool active, click a model edge in a sketch on a face: it becomes a
  reference you can dimension or relate to. It follows the model.

## Dimensions and relations

- **Smart Dimension** adds length, distance, radius, diameter and angle dimensions. Click
  the geometry, then click where the dimension should go. Two
  concentric circles give the gap between them. Double-click a dimension to edit it.
- **Relations:** select entities and add horizontal, vertical, coincident, collinear,
  parallel, perpendicular, equal, tangent, concentric, midpoint, symmetric or fix (the
  `Alt` keys in [the shortcut table](getting-started.md#keyboard-shortcuts)).
- The status bar says **Under Defined**, **Fully Defined** or **Over Defined**, and the tree
  marks an under-defined sketch with `(-)`.

Type a value with units (`80 mm`, `1.5 in`), a parameter name (`wall * 2`), or start with `=`
to use another dimension. See [Equations](design-data.md#equations).

## Copy a sketch to another part

Select the sketch in the tree, `Ctrl+C`, go to the other document, select a plane or flat face,
`Ctrl+V`. Dimensions that used a parameter or another sketch keep their value as a number, and
links to model edges become construction geometry.

## 3D sketch

For frames, **3D Sketch** on the Sketch tab draws lines in space. There is no plane to pick.

- **Line**: click where it starts and where it ends; the next line starts from there. A click
  near the X, Y or Z direction follows that axis and adds the relation. A click on an existing
  point joins to it and ends the run. Other clicks land on the drawing plane (XY, YZ or ZX
  through the last point): press Tab to change it. Hold Ctrl to not snap. Esc stops.
- With no tool, click to select, drag a point or a line to move it, and press Delete to
  remove it. Relations hold while you drag.
- **Exit** keeps the sketch; **Cancel** discards what was done since entering it.

Select lines or points (Ctrl+click for more than one) and the left pane offers **Add
Relations** and **Add Dimension**. A new dimension takes the size measured now; type a new
value in its box and press Enter. Delete removes a relation or a dimension. A step that
leaves the sketch over defined says so, and Ctrl+Z takes it back.

**Structural Member** takes a 3D sketch as its path.
