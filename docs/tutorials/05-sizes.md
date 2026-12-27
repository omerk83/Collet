# 5. One design, several sizes

[Tutorials](README.md)

Give the [mounting plate](01-first-part.md) named sizes and a second, thicker variant.

## Parameters

1. Open `Plate`. In the **Parameters** panel, under the part, type `thickness` and `12 mm`,
   then **Add**.
2. Double-click the extrude, type `thickness` in **Depth**, tick.
3. Change `thickness` in the panel to `15 mm`: the plate follows. Set it back to `12 mm`.

## Equations

4. Right-click the first sketch, **Edit Sketch**. Double-click the `50 mm` dimension, type
   `=`, click the 80 mm dimension, then type `-30` and press `Enter`. **Exit**.
5. **Tools > Equations…** lists what drives what.

## Configurations

6. Under **Configurations** at the top of the tree, click **Add configuration**. It makes
   `Config1`: right-click it, **Rename**, and call it `Thick`. Double-click it to make it
   active.
7. Double-click the extrude. Set the **Configurations** drop-down to **This configuration**,
   type `20 mm` in **Depth**, tick.
8. Double-click **Default** and then **Thick** to switch between them.
9. **Insert > Design Table…** shows the same as a table you can export to Excel.

Next: [from model to 3D print](06-print.md).
