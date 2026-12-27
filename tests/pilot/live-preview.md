# Live preview (round 2, note 3)

**Setup.** A project with a part and one closed, dimensioned sketch (do `scenario-1.md` steps
1 to 4 first). Start the pilot on it.

**Steps**

1. Click `Exit Sketch`, the `Features` tab, `Extruded Boss/Base`. *Expect:* the property panel
   opens with a `Depth` field.
2. Screenshot. *Expect:* a translucent preview of the extrude is in the 3D view; the tree
   still shows no `Extrude1`.
3. Click `Depth`, Ctrl+A, Backspace, type `20 mm`, screenshot. *Expect:* the preview is
   taller than in step 2.
4. Press Escape (or click `Cancel`). *Expect:* the preview is gone, no `Extrude1`,
   `mass_properties` reports no body.

**Result.** Pass if every *Expect* held; screenshots of steps 2 and 3.
