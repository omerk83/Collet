# 1. Your first part: a mounting plate

[Tutorials](README.md)

An 80 x 50 x 12 mm plate with rounded corners, four counterbored holes and a centre bore.

![The finished plate](images/plate.png)

## The plate

1. **File > New…**. In **New part**, type `Plate` as the **Name** and click **Create**.
2. Click **Top Plane** in the tree, open the **Sketch** tab and click **Sketch**.
3. Choose **Center Rectangle**, click the origin, then a corner.
4. **Smart Dimension**: click a long side, click where the dimension goes, type `80 mm`. Do the
   same for a short side with `50 mm`. Click **Exit**.
5. With the sketch selected, on the **Features** tab click **Extruded Boss/Base**, set
   **Depth** to `12 mm` and click the green tick.

## Round the corners

6. The view still looks straight down. Drag with the middle button to tilt it so that the
   upright edges show (the **Isometric** view shows only three of the four).
   Click **Fillet**, click the four upright edges, turning the view for the hidden one, set
   the radius to `6 mm`, tick.

## Holes

7. Click **Hole**. On the **Type** tab choose **C'bore** (counterbore) and size **M5**.
8. On the **Positions** tab click the top face. A sketch opens with the **Point** tool: click
   four points near the corners.
9. **Smart Dimension** each point so it is 10 mm from the two edges beside it, then **Exit**
   and tick.

## Centre bore

10. Click the top face, **Sketch**, **Circle**: click the origin, then drag out. Dimension it
    `20 mm`. **Exit**.
11. Click **Extruded Cut**, set the end condition to **Through All**, tick.

## Save and check

12. **File > Save**. **Tools > Evaluate > Mass Properties…** shows the volume. Set **Material**
    at the top of the tree to see a true mass.

**Try:** double-click the extrude in the tree and change the depth. The holes follow.

Next: [a turned knob](02-knob.md).
