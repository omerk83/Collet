# 7. Your own feature

[Tutorials](README.md)

Add a feature type of your own: a pocket that holds a hex nut, written as a script.

1. Open `Plate`. **File > Save As Folder…** and choose an empty folder. In that folder, make a
   folder named `scripts`.
2. Copy the example from [Custom features](../manual/custom-features.md#a-complete-example)
   into a new file `scripts/hex-nut-pocket.ts` and save it.
3. Collet asks before it runs a script it has not seen. Choose **Allow, and
   my later edits**.
4. A new icon appears at the right end of the **Features** tab; its tooltip says
   **Hex nut pocket**. The pocket goes in the middle of the face, where the plate has its
   bore, so first right-click the bore's cut (`Extrude2`) and suppress it. Then click the
   icon, pick the plate's top face, keep the sizes and tick.
5. In the file, change the default `acrossFlats` from `13 mm` to `10 mm` and save. New pockets
   start at the new size.
6. Right-click the feature: **Edit feature** changes its values like any other feature, and
   **Open script in editor** brings you back to the file.

You can also ask the [agent](10-agent.md) to write one: "Write a feature that cuts a keyhole
slot, then put one on this face."

Next: [an assembly](08-assembly.md).
