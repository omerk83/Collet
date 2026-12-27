# Scenario 6: send to slicer (3MF / STEP) and manual reload

**Setup.** A project with one part `Block` containing a 40 × 20 × 10 extruded block. Start
`collet-pilot --project <dir> --kernel mock` (or `--kernel occt` when testing STEP output).
OrcaSlicer must be installed on the machine for the live launch and reload steps.

**Steps**

1. Click `Tools`, hover `File sent to the slicer`. *Expect:* radio buttons
   `STEP (exact geometry)` and `3MF (mesh)` appear (`STEP (exact geometry)` is the default).
2. Click `3MF (mesh)` so the mock kernel can write a mesh without OCCT. *Expect:* `3MF (mesh)` is
   selected.
3. Click `File`, then `Send to Slicer` (or click `Print` on the quick bar). *Expect:* `blocked:
   without OrcaSlicer installed on the test machine, Send to Slicer opens the problem dialog
   reporting that no slicer was found.` On a machine with OrcaSlicer installed, Collet writes a
   3MF file with stable body names/order and launches OrcaSlicer with it.
4. Edit `Block` (`Edit feature` → `Depth` → `15 mm` → `OK`), then click `File` → `Send to Slicer`
   again. *Expect:* `blocked: depends on step 3.` On a machine with OrcaSlicer installed, Collet
   overwrites the same 3MF path with the updated 40 × 20 × 15 body keeping the same body name and
   order.
5. In OrcaSlicer, trigger reload from disk (manual step). *Expect:* `blocked: OrcaSlicer is an
   external desktop application and cannot be driven by collet-pilot.` When done by hand,
   OrcaSlicer reloads the updated 15 mm block without losing plate placement or object settings.

**Result.** Pass if steps 1–2 held in `collet-pilot` and steps 3–5 held on a machine with
OrcaSlicer installed (mark steps 3–5 `blocked` in headless pilot runs without OrcaSlicer). Attach
a screenshot from step 1.
