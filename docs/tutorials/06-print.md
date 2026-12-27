# 6. From model to 3D print

[Tutorials](README.md)

Check the [bracket](03-bracket.md) and send it to a slicer. Slicing needs
[OrcaSlicer](https://github.com/OrcaSlicer/OrcaSlicer) installed; the check does not.

## Check

1. Open `Bracket`. **Tools > Evaluate > Check for 3D Printing…**.
2. Set the up direction, the steepest overhang, the thinnest wall and your build volume.
   Click **Check**.
3. As modelled, nothing needs support. Set the up direction to **-Z** (upside down), check
   again and compare.

## Estimate and export

4. **Tools > Evaluate > Mass Properties…**, then scroll down to **3D print estimate**: a mass
   from walls, layers and infill without a slicer.
5. **File > Send to Slicer** opens the part in OrcaSlicer. Or **File > Export > 3MF…** for any
   other slicer.
6. After a change in Collet, send it again and reload it in the slicer.

Next: [your own feature](07-script.md).
