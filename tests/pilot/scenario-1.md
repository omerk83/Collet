# Scenario 1 by hand

**Setup.** A project with one empty part named `Plate` (`collet-cli new <dir>`, then
`part.create` with name `Plate`). Start `collet-pilot --project <dir>`.

**Steps**

1. `ui_tree` with filter `Top Plane`. *Expect:* the plane is in the Features tree.
2. Click `Top Plane`, then the `Sketch` tab, then the `Sketch` button. *Expect:* the notice says
   `Editing Sketch1`; the ribbon shows sketch tools (`Corner Rectangle`, `Smart Dimension`).
3. Click `Corner Rectangle`; click sketch points (0.3, -0.2) and (26, 12) (use `ui_sketch_point`);
   press Escape. *Expect:* a rectangle; its corner sits on the origin.
4. Click `Smart Dimension`. Click the bottom line at (13, 0), then place at (13, -6); press
   Ctrl+A, type `30`, press Enter. Click the right line at (30, 7), place at (38, 7); Ctrl+A,
   type `15`, Enter. *Expect:* two dimensions; the status says `Fully defined`.
5. Click `Exit Sketch`, the `Features` tab, `Extruded Boss/Base`; click `Depth`, Ctrl+A,
   Backspace, type `7 mm`; take a screenshot; click `OK`. *Expect:* the preview shows before
   OK; `Extrude1` is in the tree.
6. `mass_properties`. *Expect:* volume 3150 mm³ (30 × 15 × 7), within 1e-6 relative.
7. Screenshot. *Expect:* the block is visible in the 3D view, no red error mark in the tree.

**Result.** Pass if every *Expect* held. Attach screenshots from steps 4, 5 and 7.
