# 0043: Print checks on the mesh, print time from a headless OrcaSlicer

Status: accepted (2026-12-23, Claude; Block 6 plan task 15-4, approved by the owner)

## Decision

Two effect commands, neither changes the document.

- `print.check` measures the display mesh of the visible bodies.
  - **Overhang:** triangles that face down more steeply than a limit, measured from vertical
    (default 45°). What rests on a body's lowest level is on the bed and does not count.
  - **Wall thickness:** from sample points, straight into the material to the next surface. It
    counts when the two surfaces are within 60° of opposite. A thin spot smaller than the
    sample spacing (about 1/100 of the body's size, at least 0.2 mm) can be missed.
  - **Bed fit:** the box around all visible bodies as modelled, also after a quarter turn.
- `print.slice_estimate` writes a 3MF to `<project>/.collet/slicer/estimate/` and runs the
  installed OrcaSlicer with `--slice 0 --export-3mf`, then reads print time and filament from
  `Metadata/slice_info.config`, or from the G-code comments. Presets are the user's own; none
  are shipped (ADR-0012). The command line cannot follow a preset's `inherits` without the
  app's data folders, so Collet flattens each one (parents and `include` templates read from
  the installed OrcaSlicer and its data folder), drops the `compatible_*` lists, and fills an
  unchosen slot with a small default of its own. A printer with relative extrusion and no
  `G92 E0` in its layer G-code gets one. The slicer runs in a temporary folder with its own
  `--datadir`; its `result.json` gives the reason of a failure. The process has a time limit (default 300 s, at most 1800) and
  is stopped at it.

Release builds of OrcaSlicer from 2.5.4 keep vendor profiles packed in `<vendor>.opc`, a
binary format of their own. Collet does not read it: when a parent is in no JSON file and
packed profiles exist, the saved preset is handed to OrcaSlicer with a copy of them in the
run's own data folder, and OrcaSlicer resolves it. Print host settings (address, API key,
password, token) are removed from every preset Collet writes.

## Quick printed mass

`print.mass_estimate` needs no slicer: each mesh triangle carries a layer of its area (walls
where upright, tops and bottoms where flat), mitres at edges correct the overlap, and infill
fills the rest at its percentage. Measured against closed forms for a block, an L and a
cylinder; a slicer differs by the gap fill, seams and supports it adds.

## Requirements (15-4b)

A part's requirements (ADR-0031) also take `overhang_below` (mm², 45°, as modelled),
`wall_above` (mm), `footprint_below` and `height_below` (mm), `print_time_below` (minutes) and
`filament_below` (grams). The geometric ones are measured on the visible bodies at every
rebuild. Slicing is too slow for that: time and filament come from the last
`print.slice_estimate` in this session, only while the bodies are the ones that were sliced,
and are not saved in the file. Until then they read "not measured" and fail.

A wall requirement is sampled like the check, so "met" does not prove there is no thinner
spot. An exact version waits for a minimum-distance operation in the kernel.

## Why

A kernel wall-thickness operation does not exist, and the mesh answers within the tessellation
tolerance without one. Command-line flags and output keys were taken from OrcaSlicer's wiki and
public descriptions of its CLI on 2026-12-23, then checked against OrcaSlicer 2.5.3 on Linux
(`cargo test -p collet-slicer --test real_orca` with `COLLET_ORCA` set).

## Not yet

- The run on Windows with the user's own presets is to be repeated (docs/to-check.md).
- Bridges are reported as overhangs.
- Closing the window during a run leaves the slicer to finish by itself; nothing stops it then.
