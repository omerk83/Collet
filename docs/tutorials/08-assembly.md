# 8. An assembly

[Tutorials](README.md)

Put a pin into the [mounting plate](01-first-part.md).

## The pin

1. **File > New…**, name it `Pin`, keep it in the same folder as `Plate`, **Create**.
2. **Top Plane > Sketch**, a **Circle** on the origin, diameter `20 mm`. **Exit**.
3. **Extruded Boss/Base**, depth `30 mm`, tick. **File > Save**.

## Assemble

4. **File > New Assembly…**, name it `Stack`, in the same folder.
5. **Insert Component** and pick `Plate`. The first component is fixed.
6. **Insert Component** again and pick `Pin`.
7. **Mate**: click the pin's round face, then the wall of the plate's centre bore. Keep
   **Concentric**, tick.
8. **Mate**: click the pin's bottom face, then the plate's bottom face. Set **Coincident** (press `Space` and choose **Bottom** to see the two faces), and
   **Alignment** to **Aligned** if the pin sits upside down. Tick.
9. Drag the pin with the right button: it still turns. **File > Save**.

## Check it

10. **Interference Detection > Calculate** lists overlaps: there are none.
11. **Bill of Materials** lists the two parts.

**Standard Part** and **Smart Fasteners** can
[put screws in the four holes](../manual/assemblies.md#standard-parts-and-smart-fasteners).

Next: [a drawing](09-drawing.md).
