# Scenario 8: STEP round trip and kernel round trip

**Setup.** A project with one part `Block` containing a 40 × 20 × 10 extruded block. Start
`collet-pilot --project <dir> --kernel occt` for STEP steps (STEP requires OpenCASCADE; `mock`
and `solidcore` report an error).

**Steps**

1. `ui_tree` with `all: true` and filter `Kernel:`. *Expect:* the status bar shows
   `Kernel: occt ...` (or the active kernel id and version).
2. Click `File`, hover `Export`, verify `STEP…` is enabled; also verify `File` → `Import STEP…`
   is enabled. *Expect:* both menu entries are present and enabled.
3. Click `File` → `Export` → `STEP…` and save as `Block.step`. *Expect:* `blocked: collet-pilot
   cannot drive native OS file dialogs (rfd::FileDialog), and STEP export requires an OCCT build.`
   In the desktop window with OCCT, `Block.step` starts with `ISO-10303-21;` and undo history is
   unchanged (an export is not an edit).
4. Click `File` → `Import STEP…` and open `Block.step`. *Expect:* `blocked: native OS open dialog
   cannot be driven by collet-pilot, and STEP import requires an OCCT build.` In the desktop window
   with OCCT, one `Imported` feature named `Block` is added as one undo step, `Solid Bodies (2)`
   appears in the tree, and Ctrl+Z removes the imported feature cleanly.
5. Kernel round trip: switch kernels on the same project and compare `mass_properties`. *Expect:*
   `blocked: the window has no UI control to switch kernels at run time; switching kernels
   requires restarting Collet or collet-pilot with --kernel <occt|solidcore|mock> (or running
   collet-cli rebuild --project <dir> --kernel <name>).` When reopened with a second kernel, the
   status bar shows the new `Kernel: <id> <version>` and `mass_properties` matches 8000 mm³
   within tolerance.

**Result.** Pass if steps 1–2 held and steps 3–5 held with OCCT and a second kernel (or mark the
native-dialog / in-window-kernel-switch parts `blocked` in `collet-pilot`). Attach a screenshot
from step 2.
