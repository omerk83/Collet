# Measure, export and print

[Manual contents](README.md)

## Measure and mass

- **Tools > Evaluate > Measure…:** select faces, edges or vertices. Distance can be
  **Normal**, **Center to center** or **Minimum**, with ΔX, ΔY, ΔZ.
- **Tools > Evaluate > Mass Properties…:** volume, area, centre of mass and mass with the
  part's material. With several parts, the panel's title names the part it shows.
- The **Details** panel and the status bar give quick readings of the selection.

## Check for 3D printing

**Tools > Evaluate > Check for 3D Printing…** looks at the visible bodies.

![Check for 3D Printing](images/print-check.png)

- Set the direction that is up on the bed, the steepest overhang your printer manages (from
  vertical, 45° by default), the thinnest wall it prints and its build volume. The printer is
  remembered.
- **Check** says whether the part fits, how much area needs support and where, and the thinnest
  wall. Walls are sampled, so a very small thin spot can be missed. Bridges are reported as
  overhangs.
- **Estimate print time** slices the part with your installed OrcaSlicer without opening it.
  Give your printer, process and filament preset files (JSON, in OrcaSlicer's data folder
  under `user`), or leave them empty for a generic 250 mm printer, 0.2 mm layers and PLA. It
  is stopped after 5 minutes. **This has not yet been confirmed to work on Windows.**
- **Quick mass estimate without a slicer:** **Mass Properties > 3D print estimate**, from wall
  lines, line width, top and bottom layers, layer height and infill. It counts no supports or
  brim.

## Export and import

Set the mesh tolerance under **Tools > Options > Files and export**: **Draft** (0.2 mm),
**Standard** (0.05 mm, default) or **Fine** (0.01 mm).

| **File > Export** | What you get |
|---|---|
| STL (binary) or STL (ASCII) | A mesh of the visible bodies up to the rollback bar |
| 3MF | A mesh, one named object per body |
| glTF for Blender (`.glb`) | One object per body with materials and colours |
| STEP | Exact geometry |

On an [assembly](assemblies.md#share-it), these write every component where it sits.

**File > Import STEP…** brings the solids of a `.step` or `.stp` file in as one **Imported**
feature. Edit it with [Move Face and Delete Face](features.md#move-face-and-delete-face), or
ask the [agent](agent.md) to rebuild it as features.

## Send to a slicer

**File > Send to Slicer** (or **Print** on the quick bar) writes the part with stable body names
and opens it in OrcaSlicer, which must be installed. Choose **STEP** (default) or **3MF** under
**Files and export**. After sending an updated part, reload it in OrcaSlicer.

## Blender

Export **glTF for Blender…** and use **File > Import > glTF 2.0** in Blender. The separate
`collet-blender` add-on (GPL-3.0) imports with a studio setup and reloads when you export again,
keeping your materials and placement. The add-on has not been tried on Windows or on Blender
4.2 and newer.

## Command line

`collet-cli` works without the window, for scripts and batch jobs:

    collet-cli new <folder>                      a new project folder
    collet-cli tree --project <folder>           the parts and features
    collet-cli run <script.json> --project <folder> [--dry-run]
    collet-cli rebuild --project <folder>        build and report every feature
    collet-cli export --project <folder> --out part.stl|.3mf|.glb
    collet-cli commands                          every command with its inputs

A script for `run` is a list of the same commands the window uses; see `samples/` in the
repository.
