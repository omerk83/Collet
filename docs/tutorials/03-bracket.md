# 3. A bracket with a gusset

[Tutorials](README.md)

An L bracket, 40 mm wide, with a rib in the corner and two screw holes.

![The finished bracket](images/bracket.png)

## The L

1. **File > New…**, name it `Bracket`, **Create**.
2. **Front Plane > Sketch**. With **Line**, draw an L from the origin: 60 right, 6 up, 54
   left, 39 up, 6 left and back down to the origin. Dimension the 60, 6, 54 and 39 mm lines only; the
   other two follow. **Exit**.
3. **Extruded Boss/Base**, end condition **Mid Plane**, depth `40 mm`, tick.

## The gusset

4. **Front Plane > Sketch**. Draw one **Line** from the upright leg, 36 mm above the bottom, to
   the top of the flat leg, 42 mm from the left. Placing the ends by eye is close enough.
   **Exit**.
5. Click **Rib**, set **Thickness** to `5 mm`, tick. If the rib goes the wrong way, turn on
   **Flip material side**.

## Holes

6. Click **Hole**, **Simple**, size **M6**, end **Through** (both are already set). Switch to
   the **Isometric** view. On **Positions** click the top of the flat leg and place one point.
   Dimension it 45 mm from the upright face's outer side. For the 12 mm, click the point, then
   the origin, and place the number to the side. **Exit**, tick.
7. Select the hole in the tree and click **Mirror**. For **Mirror plane** click **Front Plane**,
   tick.

Next: [a box with a lid](04-box.md).
