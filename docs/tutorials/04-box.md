# 4. A box with a lid

[Tutorials](README.md)

Two parts in one project: a shelled box and a lid with a lip that fits inside it.

| Box | Lid, upside down |
|---|---|
| ![The box](images/box.png) | ![The lid](images/box-lid.png) |

## The box

1. **File > New…**, name it `Box`, **Create**.
2. **Top Plane > Sketch**, **Center Rectangle** on the origin, `60 mm` by `40 mm`. **Exit**.
3. **Extruded Boss/Base**, depth `25 mm`, tick.
4. Click **Shell**, click the top face, set **Thickness** to `2 mm`, tick.

## The lid

5. **Insert > New part**. The new part is called `Part1`. Both parts show together, so the
   lid you draw now sits inside the box.
6. Click **Top Plane** under `Part1` (the tree has one for each part), then **Sketch** and the
   same 60 x 40 rectangle. **Exit**. Extrude it `3 mm`.
7. Click its top face, **Sketch**, **Center Rectangle** on the origin, `55.6 mm` by
   `35.6 mm`. That leaves 0.2 mm all round inside the 2 mm wall. **Exit**.
8. **Extruded Boss/Base**, depth `3 mm`, tick.
9. **File > Save**.

**Try:** change the box's shell to `3 mm`. The lid does not follow; change its lip to match.
[Edit in Context](../manual/assemblies.md#design-a-part-in-the-assembly) can tie them together.

Next: [one design, several sizes](05-sizes.md).
