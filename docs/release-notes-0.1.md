# Collet 0.1 Release Notes

Collet 0.1 is the first end-to-end release of the parametric CAD modeller.

## What is in 0.1

- **Core modelling & persistent naming:** OpenCASCADE 8.0.1 primary kernel (with optional
  `solidcore` and `mock` kernels), history-based persistent naming (no index references, no
  nearest-geometry fallback), `Extruded Boss/Base`, `Extruded Cut`, `Revolved Boss/Base`,
  `Revolved Cut`, `Fillet`, `Chamfer`, rollback bar, feature reordering, suppression, and
  `Solid Bodies` hide/rename/colour.
- **Sketcher & equations:** built-in constraint solver with dragging, inference, construction
  geometry, `Line`, `Corner Rectangle`, `Circle`, `Centerpoint Arc`, `Point`, `Trim Entities`,
  `Extend Entities`, `Offset Entities`, `Mirror Entities`, `Sketch Fillet`, `Straight Slot`,
  `Polygon`, `Convert Entities` (model reference edges), `Smart Dimension`, `=` equations
  between dimensions (with `Σ` mark and safe deletion prompt), and named parameters with units.
- **Versions & history:** git-backed project history in the `Versions` panel — named versions,
  branches, switching, three-way data merge with conflict resolution, visual 3D comparison
  overlay, and non-destructive restore as one undo step. Single-file `.colletprt` parts plus
  folder projects.
- **Export, STEP & slicer:** STL (binary and ASCII) and 3MF export with selectable detail
  (`Draft`, `Standard`, `Fine`), STEP export and import (on OpenCASCADE), and `Send to Slicer`
  (STEP or 3MF) for OrcaSlicer.
- **Agent & MCP:** built-in `Agent` sidebar supporting Claude (Anthropic API) and local models
  (Ollama) with OS keychain key storage, live proposal preview, `Accept`/`Reject`/`Stop agent`,
  per-card `Undo`, and `collet-mcp` for driving an open window from external chats.
- **Scripted features & plugins:** sandboxed TypeScript feature scripts in `<project>/scripts/`
  (QuickJS, deterministic math, auto-reload on save, generated property panels, `hex-nut-pocket`
  example) and JSON-RPC plugin host (`Tools > Plugins…`) with the sample mass-properties plugin.
- **Interface:** light and dark themes, SolidWorks and Onshape toolbar layouts, SolidWorks /
  Onshape / Blender navigation presets, command palette (`Ctrl+Shift+P`), and customizable
  keyboard shortcuts (`Tools > Customize > Keyboard…`).

## What does not work yet

### Sketching & equations
- `Convert Entities` covers straight and circular model edges only (no ellipses, splines,
  silhouettes, intersection curves, or offset-entities from model edges); a circle or arc seen
  at an angle to the sketch plane is refused or lost.
- Picking model edges as sketch references requires no drawing tool to be active; a lost
  reference returns to where it was made rather than where it was last seen.
- Parameters cannot reference sketch dimensions (parameters evaluate before the feature tree),
  and driven (reference) dimensions cannot be used in equations.
- Equations are edited on the dimension mark, not in the `Parameters` panel; renaming a sketch
  rewrites references only in the same part (not in saved agent text), and two sketches with
  the same name make `D1@Name` ambiguous.
- Sketch edit tools (`Trim Entities`, `Sketch Fillet`, etc.) name new dimensions but do not
  rewrite equations if they delete a referenced dimension.
- `Collinear` is not offered for a line plus a point or for arcs; when two inference crossings
  exist along a free axis, only the nearest is chosen.
- The `(-)` under-defined mark in the tree covers under-defined sketches only, not over-defined
  ones.

### Features, bodies & kernels
- Revolve axis must be picked from the panel list (not by clicking a line in the 3D view);
  datum axes, model-edge axes, thin-feature revolve, and "up to" end conditions are not yet
  supported.
- A fillet that runs off a face stays impossible on OpenCASCADE; chamfer failures report a
  generic reason; boolean results are not yet validated with `BRepCheck_Analyzer`.
- On `solidcore`, concave fillets that the kernel leaves unrounded are refused as unsupported,
  and STEP import/export is not supported.
- Files created before body-tagged picks may swap body keys on a split; if a dimension edit
  makes the other half of a split larger, the body key follows the larger half.
- Switching kernels at run time has no in-window UI (requires restarting with `--kernel` or
  running `collet-cli rebuild --kernel ...`).

### Viewport, Evaluate & UI
- The `Evaluate` ribbon tab is a placeholder (no Measure dialog yet); status-bar Measure does
  not yet report single-face area/radius, line-edge-to-plane, edge-to-edge, or cones/spheres/tori.
- Feature preview overlays show faces only (no edges), and leaving a property panel input
  briefly shows the pre-feature model.
- Sketch lines in the 3D view are drawn without depth testing (visible through bodies) and do
  not extend Zoom-to-fit bounds; hovering a tree row temporarily replaces the selection highlight.
- Datum planes and origin are drawn and pickable for the first part only; the origin is not yet
  a selectable feature reference.
- Mouse gestures are not implemented.

### Scripted features & plugins
- `revolve` is not yet exposed to scripts (`ModelingApi` in `collet-script`), and the `**`
  operator still uses the platform C math library.
- Script `group` metadata is ignored (all script buttons append to the `Features` tab), an open
  property-panel preview does not refresh if the script file changes underneath it, and a script
  that fails to load at project open leaves its features as `unknown_type` (error shown in the
  status line).
- `script_feature_write` does not dry-run `build()` before a feature is placed; errors surface
  on rebuild after `feature_create`.

### Agent, MCP & test pilot
- In `collet-mcp`, the tool list and descriptions are fixed when a client connects (they do not
  update if a window opens or closes later), one project is served per server instance, unknown
  feature types are accepted as `unknown_type`, and MCP tools do not yet expose moments of
  inertia, bounding boxes, or a full face/edge name listing of a body.
- `collet-pilot` opens the window without settings or a `--provider` flag (so the in-window
  Agent panel stays `Not connected`), cannot drive native OS file dialogs (`File > Open`,
  `File > Export`, `File > Import STEP`), and panics when closing the floating `Agent settings`
  window (`Harness::run` repaint loop).

### Packaging & slicer
- `File > Send to Slicer` requires OrcaSlicer installed locally, and OrcaSlicer still requires a
  manual reload step after re-sending an updated part.
- The Windows installer (`collet-setup-*.exe`, Inno Setup, per user, no administrator rights) is
  unsigned, so Windows SmartScreen warns on the first run ("More info", then "Run anyway"). It
  was built and test-installed (install, start, rebuild the sample, uninstall) on one
  Windows PC only; there is no automatic update.
