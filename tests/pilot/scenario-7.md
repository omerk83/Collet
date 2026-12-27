# Scenario 7: mesh export (STL binary, STL ASCII, 3MF) and checks

**Setup.** A project with one part `Block` containing a 40 × 20 × 10 extruded block. Start
`collet-pilot --project <dir> --kernel mock` (or `--kernel occt` for curved geometry).

**Steps**

1. Click `Tools`, hover `Export detail`. *Expect:* radio buttons `Draft (0.2 mm)`,
   `Standard (0.05 mm)`, and `Fine (0.01 mm)` appear (`Standard (0.05 mm)` is the default). Click
   `Fine (0.01 mm)`.
2. Click `File`, hover `Export`. *Expect:* the submenu shows `STL (binary)…`, `STL (ASCII)…`,
   `3MF…`, and `STEP…`.
3. Click `STL (binary)…` and save as `block.stl`. *Expect:* `blocked: collet-pilot cannot drive
   native OS file dialogs (rfd::FileDialog); see docs/pilot.md §Limits.` In the desktop window,
   the notice says `Exported 1 bodies to ...block.stl` and the file is a valid binary STL.
4. Click `File` → `Export` → `STL (ASCII)…` and save as `block-ascii.stl`. *Expect:* `blocked:
   native OS save dialog cannot be driven by collet-pilot.` In the desktop window, the file starts
   with `solid` and the notice says `Exported 1 bodies to ...`.
5. Click `File` → `Export` → `3MF…` and save as `block.3mf`. *Expect:* `blocked: native OS save
   dialog cannot be driven by collet-pilot.` In the desktop window, the file is a valid ZIP/3MF
   (`PK` header) and the notice says `Exported 1 bodies to ...`.
6. Outside the window (or via `collet-cli export --project <dir> --out <file> --format stl|stl-ascii|3mf`),
   verify each exported mesh is closed (watertight), consistently wound, and has volume within
   tolerance of the B-rep (`8000 mm³` for the 40 × 20 × 10 block). *Expect:* all three formats
   pass watertightness, winding, and volume checks.

**Result.** Pass if steps 1–2 and 6 held (and steps 3–5 held in the desktop window, or marked
`blocked` in `collet-pilot` due to native save dialogs). Attach screenshots from steps 1 and 2.
