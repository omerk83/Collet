# 2. A turned knob

[Tutorials](README.md)

A round knob, 40 mm across and 15 mm high, with eight grip flutes and a shaft bore.

![The finished knob](images/knob.png)

## The body

1. **File > New…**, name it `Knob`, **Create**.
2. **Front Plane > Sketch**. With **Line**, draw a rectangle from the origin: 20 mm to the
   right, 15 mm up, back to the left and down to the origin.
3. **Smart Dimension** the bottom `20 mm` and the right side `15 mm`. **Exit**.
4. With the sketch selected, click **Revolved Boss/Base**. Pick the left, upright line as the
   **Axis**, keep **360 deg**, tick.
5. Turn to the **Front** view. Click **Chamfer**, click the top outline line (the edge, not
   the top face, which would chamfer the bottom too), set the distance to `2 mm`, tick.

## One flute, then eight

6. **Top Plane > Sketch**. Draw a **Circle**: click the rim at 3 o'clock for its
   centre, and give it a diameter of `6 mm`. **Exit**.
7. **Extruded Cut**, end condition **Through All**, tick. If nothing is cut, turn on
   **Reverse direction**.
8. Select the cut in the tree and click **Circular Pattern** (under the pattern button's
   arrow). Keep the **Z** axis, set **Instances** `8`, **Angle** `360 deg`, tick.

## Shaft bore

9. **Top Plane > Sketch**, a **Circle** on the origin with diameter `8 mm`, **Exit**.
10. **Extruded Cut**, **Blind**, depth `10 mm`, tick. Turn the view to see it from below.

Next: [a bracket](03-bracket.md).
