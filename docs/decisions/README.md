# Architecture decision records

One short record per major decision: context, options, decision, consequences. All were written
in Part A (2026-11-13) and were **accepted by the owner on 2026-11-13**, with two additions: a pivot checkpoint (ADR-0001)
and per-edit history for manual work (ADR-0008). To change a decision, add a
new ADR that supersedes the old one; do not edit history out of an accepted ADR.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-build-own-application.md) | Build our own application; do not fork SolidCraft | Accepted |
| [0002](0002-kernel-occt-primary.md) | OCCT 8.0.1 as primary kernel, solidcore as experimental second adapter | Accepted |
| [0003](0003-stack-rust-egui-wgpu.md) | Rust + egui + wgpu, one process | Accepted |
| [0004](0004-document-model-and-file-format.md) | Data as source of truth; one JSON file per feature; random stable ids | Accepted |
| [0005](0005-command-bus-and-undo.md) | One command bus; snapshot undo; one agent turn is one transaction | Accepted |
| [0006](0006-sketch-solver.md) | Own Rust sketch solver | Accepted |
| [0007](0007-persistent-naming.md) | History-based structured names and queries; no geometric fallback | Accepted |
| [0008](0008-versioning-git.md) | Git through libgit2, hidden behind a version model; feature-level merge | Accepted |
| [0009](0009-scripting-typescript-quickjs.md) | TypeScript on QuickJS for scripted features | Accepted |
| [0010](0010-plugins-out-of-process.md) | Plugins are separate processes speaking JSON-RPC | Accepted |
| [0011](0011-agent-architecture.md) | Agent as a client of the command bus; provider trait; MCP from the same tool layer | Accepted |
| [0012](0012-slicer-integration.md) | Model 3MF at a fixed path, slicer adapter, process-level integration only | Accepted |
| [0013](0013-project-licence.md) | Apache-2.0 | Accepted |
| [0014](0014-kernel-adapter-and-conformance.md) | Handle-based kernel adapter with capability flags and a conformance suite | Accepted |
| [0015](0015-feature-inputs-declared-once.md) | A feature type declares its inputs once; the property panel is made from that | Accepted (the owner, 2026-11-15) |
| [0016](0016-dimension-driven-and-placement.md) | Driven dimensions and dimension placement in the sketch file format | Decided by Claude (R4-5) |
| [0017](0017-colletprt-single-file.md) | A part is one `.colletprt` file (a deterministic zip of the project tree) | Accepted (the owner's block 2 decision; built in R5-6) |
| [0018](0018-body-looks-in-the-part-file.md) | Body name, colour and visibility live in `part.json` by the body's key | Decided by Claude (R5-5) |
| [0019](0019-step-import-feature.md) | STEP import is a feature that keeps the file in the part and names faces from geometry | Decided by Claude (R6-2) |
| [0020](0020-agent-eyes-draw-with-the-viewport.md) | The agent crate draws pictures with the viewport renderer; its tools stay read-only | Decided by Claude (R6-6) |
| [0021](0021-history-in-the-colletprt.md) | Version history layout inside the `.colletprt` (a bare git repository in `history/`) and the data-level merge | Decided by Claude (R6-4) |
| [0022](0022-a-pick-belongs-to-one-body.md) | A selection may name the body it was picked on; a split body's key goes to the largest piece | Decided by Claude (R8-3) |
| [0023](0023-datum-visibility-in-the-part-file.md) | Whether a plane or the origin is drawn is kept in `part.json` | Decided by Claude (R8-7) |
| [0024](0024-sketch-visibility-in-the-part-file.md) | Whether a sketch is shown in the view is kept in `part.json` | Decided by Claude (R8-8) |
| [0025](0025-the-model-in-a-sketch.md) | A sketch entity may follow a model edge or vertex (`reference`), and `on_edge` ties converted geometry to it | Decided by Claude (R8-11) |
| [0026](0026-equations-between-dimensions.md) | A dimension has a name, and an expression may use another dimension | Decided by Claude (R8-12) |
| [0027](0027-plain-parameters-take-project-units.md) | A plain parameter takes the project unit where it is used | Decided with issue 107 |
| [0028](0028-pattern-and-mirror-instance-names.md) | Pattern and mirror copies are named by the seed face and the instance's grid position; a skipped instance is `Suspended`, a removed one `Lost` | Decided by Claude (R9-1) |
| [0029](0029-reference-planes-are-features.md) | A reference plane is a feature that publishes a plane; a sketch may sit on it; edge directions are taken the positive way, never in kernel order | Decided by Claude (R9-5) |
| [0030](0030-axes-points-and-coordinate-systems.md) | Axes, points and coordinate systems are features that publish a plane (line, origin, or triad in the view) | Decided by Grok (R10-2) |
| [0032](0032-two-direction-pattern-names.md) | Two-direction pattern names: one index on the first row, two elsewhere | Decided by Claude (task 11-2) |
| [0033](0033-rib.md) | A rib is a thin wall swept up to the next faces | Decided by Claude (task 12-4) |
| [0034](0034-ellipses-and-splines.md) | Ellipses are centre and axis ends; splines pass through their points (natural or periodic cubic) | Decided by Claude (12-1) |
| [0035](0035-curve-profiles.md) | Ellipses and splines in profiles meet other curves end to end only | Decided by Claude (12-1b) |
| [0036](0036-linked-parts.md) | A feature can build from another part of the project, live | Decided by Claude |
| [0039](0039-configurations.md) | A configuration is a named set of overrides in `part.json` | Decided by Claude (14-0) |
| [0040](0040-materials.md) | A material is a snapshot stored in the part; the library is our own small table | Decided by Claude (14-0) |
| [0041](0041-linked-offset-curves.md) | The offset of an ellipse or spline is a spline that follows its source | Decided by Claude (issue 250) |
| [0042](0042-auto-save-and-crash-recovery.md) | Auto-save a copy of the document and offer it after a crash; only Save writes the files | Decided by Claude (#106) |
| [0043](0043-print-checks.md) | Print checks on the mesh; print time from a headless OrcaSlicer with a time limit | Decided by Claude (15-4a) |
| [0044](0044-gltf-export-and-blender.md) | Rendering through a glTF export and a separate GPL Blender add-on | Decided by Claude (16-4) |
| [0045](0045-direct-face-edits.md) | Move, offset and delete face | Decided by Claude (13-1) |
| [0046](0046-freeze-bar.md) | Freeze bar with saved parameter values | Decided by Claude (14-4) |
| [0047](0047-mate-solver.md) | Our own mate solver in `collet-mate`; alignment is stored; conflicts are attributed by adding mates in order | Decided by Claude (17-0) |
| [0048](0048-assembly-file.md) | `.colletasm`: the same package as a part, one file per component and mate, relative links | Decided by Claude (17-0) |
| [0049](0049-geometry-through-components.md) | A mate names geometry as a component path beside the part's own name | Decided by Claude (17-0) |
| [0050](0050-sub-assemblies.md) | Sub-assemblies are rigid unless set flexible; flexible poses are kept by the parent | Decided by Claude (17-0) |
| [0051](0051-versions-across-files.md) | Assemblies use current part files and say which changed | Decided by Claude (17-0) |
| [0052](0052-in-context-references.md) | In-context references are captured into the part, not followed live | Decided by Claude (18-2) |
| [0053](0053-agent-assemblies.md) | The agent reads mate status and faces, fails on overlaps, and builds one part per conversation | Decided by Claude (19-3) |
| [0054](0054-advanced-and-mechanical-mates.md) | Limits are `min` and `max` on distance and angle; further elements of a mate go in `more` | Decided by Claude (19-1) |
| [0055](0055-motion-and-outline-mates.md) | Gear, rack and screw mates tie movement, not position; cam and path follow straight and round edges | Decided by Claude (19-4) |
| [0056](0056-standard-parts.md) | Standard parts are built-in scripts, linked as part files; fasteners are inserts and mates | Decided by Claude (19-2) |
| [0057](0057-assembly-mesh-cache.md) | Assembly parts are drawn from a mesh cache; geometry is built on demand | Decided by Claude (19-5) |
| [0058](0058-drawing-views-and-attachment.md) | Drawing lines carry their source from hidden-line removal; dimensions hold names | Decided by Claude (20-0) |
| [0059](0059-drawing-output-libraries.md) | PDF with pdf-writer, DXF with dxf, text in Liberation Sans | Decided by Claude (20-0) |
| [0060](0060-drawing-views.md) | One hidden-line pass over every body, tidied in 2D; threads drawn as symbols | Decided by Claude (20-2) |
| [0061](0061-drawing-file.md) | The drawing file, sheet formats and title blocks | Decided by Claude (20-1) |
| [0064](0064-drawing-tables-and-balloons.md) | Tables and balloons store what they point at, never what they say | Decided by Claude (22-2) |
| [0065](0065-scripts-in-webassembly.md) | Scripts run in QuickJS inside WebAssembly | Decided by Claude (24-2) |
| [0066](0066-packages-from-a-registry.md) | Packages come from a registry of files, and run only once allowed | Decided by Claude (24-1) |
| [0067](0067-sheet-formats-and-drawing-presets.md) | Sheet formats are edited on the sheet and saved as files; drawing presets are the person's | Decided by Claude (the owner's request) |
| [0068](0068-document-units.md) | A document's units can change at any time without changing a size | Decided by Claude |
| [0069](0069-sheet-metal.md) | Sheet metal is ordinary solids plus our own unfolding | Proposed (25-0) |
| [0070](0070-surface-bodies.md) | A surface body is a body of its own kind | Proposed (28-0) |
| [0071](0071-structural-members.md) | Structural members, and how a sketch gives lines in space | Decided by Claude (27-a) |
| [0072](0072-3d-sketch.md) | The 3D sketch: its own feature type and solver | Decided by Claude (27-b) |
