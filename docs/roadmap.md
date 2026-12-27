# Roadmap

Status: proposed in Part A, 2026-11-13. Complexity is relative effort for an AI model working in
sessions with a human reviewer: **S** about one session, **M** two to four, **L** five to ten,
**XL** more than ten. These are rough and will be wrong in places; the order matters more than
the sizes.

Ordering rule: build each seam with a test harness first, then the thinnest feature through all
layers, then widen. Phase 1 is Part B of the brief.

## Phase 0: decisions (Part A, done)

Research, kernel benchmark, naming spike, architecture, ADRs, this roadmap. Approved by the owner on
2026-11-13: Apache-2.0, own application, own sketch solver, per-edit history for manual work.

## Phase 1: MVP, a thin slice through every seam (Part B)

Detailed, session-sized tasks are in [HANDOFF.md §4](HANDOFF.md#4-next-steps). Since
2026-11-14 the order follows the owner's notes on the first Windows build
(plan/round-2.md): M7 (sketch mode) now, with the tool layer and MCP server
of M11 and the icon set pulled forward beside it. Milestones:

| # | Milestone | Size | Proves |
|---|---|---|---|
| M1 | Workspace, CI on Windows/Linux/macOS, `collet-core` (ids, units, expressions), `collet-doc` with the file format | M | Byte-identical round trip, schemas |
| M2 | `collet-commands`: registry, transactions, undo, journal; `collet-cli` | M | U1, U2 |
| M3 | `collet-kernel-api` + conformance suite; OCCT shim and adapter: extrude, revolve, boolean, fillet, chamfer, topology, tessellate, mass properties, STEP | L | Definition of done 8; history out of OCCT |
| M4 | `collet-naming` + `collet-rebuild` + built-in extrude, cut, revolve, fillet, chamfer, planes; naming corpus | L | Definition of done 1, headless; N1–N6 |
| M5 | `collet-sketch`: entities, MVP constraints, solver, diagnosis, profiles | L | Sketch status, determinism |
| **CP** | **Pivot checkpoint** (ADR-0001): solidcore adapter through conformance and corpus; SolidCraft re-evaluated; the owner decides continue, switch default kernel, or pivot | S | Go/no-go before UI spend |
| M6 | App shell: docking, viewport with picking and navigation presets, feature tree, ribbon, property panel generated from schemas, parameters table | L | Definition of done 1, by hand |
| M7 | Sketch mode UI | L | Draw, constrain, dimension, status colours |
| M8 | `collet-io`: STL, 3MF, STEP in and out; `collet-slicer` with OrcaSlicer | M | Definition of done 6 and 7 |
| M9 | `collet-vcs`: versions, history, restore, branch, compare with overlay; history panel | L | Definition of done 5 |
| M10 | `collet-script`: runtime, sandbox, `defineFeature`, generated panel, in-app editor; hex nut pocket example | L | Definition of done 4 |
| M11 | `collet-agent`: providers, tool layer, loop, sidebar with plan, tool log, preview Accept/Reject, Stop; `collet-mcp` | L | Definition of done 2 and 3 |
| M12 | `collet-plugin-host` + mass-properties sample plugin | M | Plugin seam |
| M13 | Scripted end-to-end runs of all eight scenarios, Windows installer, contributor docs | M | Release 0.1 |

M3 to M5 can be built without any UI and are where the judgment is. M6 onward is wider but
lower risk. The headless path (`collet-cli` + tool layer) means the agent (M11) can be developed
and tested before the UI is polished.

Not in the MVP even though the architecture allows it: merge UI (data merge is implemented and
tested, the conflict UI is phase 2), script registry, headless slicing.

## Block 2: rounds 4 and 5 (approved by the owner, 2026-11-15)

From the owner's notes on the round 3 Windows build. Detail and the research behind it: the Claude
doc "Collet roadmap, block 2"; task briefs in plan/round-4.md.

| Round | Task | What |
|---|---|---|
| 4 | R4-0 | Token diet: context packs in briefs, HANDOFF as an index, repository skills, `xtask check` |
| 4 | R4-1 | Windows zip built on every merge to main |
| 4 | R4-2 | Sketch selection the same for every item; SolidWorks or Onshape style; construction bug |
| 4 | R4-3 | Relations handled in the canvas (select, highlight, delete) |
| 4 | R4-4 | Inference lines and automatic relations while drawing |
| 4 | R4-5 | Smart Dimension: typing replaces, edit, driven dimensions, type lock, placement saved |
| 4 | R4-6 | Open takes `project.json` |
| 4 | R4-7 | Right-click in the 3D view |
| 4 | R4-8 | Reorder features by dragging in the tree |
| 4 | R4-9 | Test pilot: an agent clicks through the window and runs plain-language test scripts |
| 5 | R5-1 | Extrude and revolve pick closed regions in the sketch |
| 5 | R5-2 | Fillet and chamfer accept a face (all its edges) |
| 5 | R5-3 | Live preview rebuilt on every pick; stays a yellow tint on the new faces (the owner, 2026-11-15: no see-through body) |
| 5 | R5-4 | Revolve axis picked in the view |
| 5 | R5-5 | Solid Bodies folder: colour, hide, show, rename |
| 5 | R5-6 | Single-file format `.colletprt` (`.colletasm` reserved for assemblies), history inside; ADR |
| 5 | R5-7 | Layout A (classic SolidWorks layout plus agent dock) from the approved mock-ups |
| 5 | R5-8 | Agent in the window: plan, command cards, preview with Accept / Reject, Stop; runs pilot scripts |
| 5 | R5-9 | A sketch's drawing steps fold into one "Sketch" undo step on Exit (the owner, 2026-11-15) |

Assemblies with mates stay in phase 3; sketch tool buttons (trim, offset and the rest exist as
commands), the circumscribed polygon and more slot types are phase 2.

## Blocks 3 to 13 and the agent stages (approved by the owner, 2026-11-15)

Detail, risks and decisions: the Claude doc "Collet roadmap, block 3 onward"
((a private page)). Each block still needs its own plan
approved by the owner before its build work starts. Goal: first the owner's daily driver in place of
SolidWorks (parts, assemblies, printing), then a public open-source release after 1.0, when he
says so.

**Rule for every agent stage (the owner):** the agent builds features into the feature tree, never
standalone geometry, so a person can ask the agent to build something and then fine-tune it by
hand. One document, three ways to work: the engineer alone (no AI needed), the engineer and the
agent together, the agent alone. Unattended agent runs are off by default and allowed only
after the person switches them on in Settings, with a budget, always on a branch. Models:
Claude or local models.

| Block | Theme | What it adds |
|---|---|---|
| 3 | Finish the MVP (rounds 6 and 7, release 0.1) | STL, 3MF and STEP in and out; send to OrcaSlicer; versions panel (history, restore, branch, compare as a colour overlay plus a list of changed features); TypeScript scripted features (edited in VS Code or another outside editor, no editor in the window); plugin host; sketch tool buttons; local models through Ollama; a guide for writing Collet tools as one `.md` file (R7-8, `docs/writing-tools.md`); unsigned Windows installer. Plan: the Claude doc "Collet block 3 plan" ((a private page)); it starts after round 5 is merged |
| 4 | Part features 1 | Extrude end conditions, Shell, Draft, Hole Wizard, patterns, Mirror, reference geometry, Measure, section view, selection filters |
| 5 | Part features 2 | Kernel-limit report dialog and replay tool (detect and validity check start in block 4; plan: [plan/kernel-gaps.md](plan/kernel-gaps.md)); full round and face fillet; Sweep, Loft, Rib; splines and 3D sketches; multi-body tools; direct edits; Thicken |
| 6 | Design intent and data | Equations, configurations, design tables, materials, appearances, custom properties, templates, speed on long trees, printability checks, Blender connector |
| 7 | Assemblies | `.colletasm`, mates and a mate solver, in-context editing, interference, exploded views, bill of materials, standard parts |
| 8 | Drawings | Views with hidden lines, dimensions that follow the model, GD&T, title blocks, BOM and balloons, PDF and DXF |
| 9 | Public release | Installers for Windows, macOS and Linux; docs; script and plugin registry; sandbox for third-party scripts; the repository goes public only when the owner says so |
| 10 | Surfacing | Surface features, trim, knit, offset, curvature and zebra analysis |
| 11 | Sheet metal and weldments | Flanges, bends, flat pattern; structural members, cut list |
| 12 | Simulation | Static and modal FEA with benchmark cases, topology optimisation, CFD, motion |
| 13 | Rendering and routing | Built-in renderer beyond Blender; pipes, tubes, wiring |

| Stage | Name | What the agent can do | Lands in |
|---|---|---|---|
| A0 | Tools | An outside chat drives the open window over MCP | Done (rounds 2 and 3) |
| A1 | Copilot | Chat in the window, plan, command cards, preview with Accept or Reject, Stop | Block 2 (R5-8) |
| A2 | Eyes and hands | Sees pictures and sections, understands "this face", measures, repairs failed rebuilds, writes scripted features | Block 3 |
| A3 | Designer | Takes a spec (text, photo, sketch, PDF, STEP), writes requirements into the document, builds on a branch, proves each requirement | Blocks 4 to 6 |
| A4 | Ideation | Interviews for requirements, builds three concepts on branches side by side | Block 6 |
| A5 | Engineer | Iterates until checks pass (mass, printability, interference, stress), tunes parameters, reports | Block 6, growing in 7 and 12 |
| A6 | Suite | Assemblies, drawings, BOM, design review, several agents on branches in parallel | Blocks 7 and 8 onward |

Detailed plans for blocks 4 to 13 (approved by the owner, 2026-11-15, all recommended answers):
the Claude doc at (a private page) Drawings default to
**ASME** with **third-angle projection** (ISO and first angle are settings). The planner writes each block's task briefs just
before it starts, and each block still needs the owner's yes before its build work.

On 2026-12-25 the owner put Block 11 (sheet metal and weldments) before Block 10 (surfacing):
plan/block-11.md, plan/block-10.md.

Left out on purpose: CAM (a plugin later), PDM, mould tools, importing native SolidWorks files
(STEP only; the agent may rebuild a STEP part as features).

The phase 2 and phase 3 tables below are older; where they differ, the blocks above win.

## Phase 2: a usable modeller

| Item | Size | Notes |
|---|---|---|
| Sketch tools: slot, polygon, spline, trim/extend, offset, mirror, sketch fillet/chamfer, construction geometry, symmetric and midpoint constraints | L | Trim and offset must preserve entity ids |
| Extrude end conditions (up to face, mid-plane, draft), Shell, Draft, Hole wizard (as TypeScript standard library), Linear/Circular Pattern, Mirror | L | Patterns stress `Instance` names |
| Swept and Lofted Boss/Cut, Rib | L | Kernel robustness varies; lean on conformance tiers |
| Move Face, Delete Face, Move/Copy Body, Combine, Split, Thicken | L | Direct edits need composed history in the OCCT adapter |
| Reference axes, points, coordinate systems | M | |
| Multi-body workflows, body identity through splits | M | |
| Merge UI with per-feature conflict choice; sync to remotes; built-in LFS client | L | |
| Script packaging and a git-based registry; standard library of scripted features | M | |
| OBJ, IGES; DXF from sketches | M | |
| Shortcut editor, selection filters, section view, measure tool UI | M | |
| Headless slicing: print time and filament back to a panel and the agent | M | |
| Printability checks: overhang, wall thickness, bridging, bed fit | L | Mesh analysis; candidates for a plugin |
| solidcore adapter to full conformance; kernel migration rebuild UI | L | Depends on upstream stability |

## Phase 3: hardening and scale

| Item | Size | Notes |
|---|---|---|
| Third-party scripts in QuickJS compiled to WebAssembly under wasmtime | M | Transport change only (ADR-0009) |
| Out-of-process kernel host | M | Only if native crashes are seen in practice (ADR-0014) |
| Incremental rebuild beyond "from first changed feature": dependency-aware skipping | L | Needs exact dependency tracking from resolved references |
| Performance on long trees (hundreds of features), cache tuning, parallel tessellation | L | |
| Assemblies: instances, mates, in-context references | XL | Document model already reserves the type; mate solver is new work |
| Drawings: views, dimensions attached by `Selection`, PDF/DXF output | XL | Hidden-line removal through the kernel |
| Accessibility and localisation | M | |

## Phase 4: engineering modules (plugins)

| Item | Size | Notes |
|---|---|---|
| Materials database, studies document, loads and boundary conditions attached by `Selection` | L | Core data model, in the app |
| Meshing plugin (Gmsh) | M | GPL, separate process |
| Linear static and modal FEA plugin (CalculiX), result overlays, probes, NAFEMS benchmark cases | XL | Validation is most of the work |
| Topology optimisation plugin; result enters as a reference body | XL | |
| CFD plugin (OpenFOAM or SU2), streamlines and field overlays | XL | Case setup UX is the hard part |
| Rigid-body motion | XL | Depends on assemblies |

## Main risks

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Persistent naming breaks on cases the corpus does not cover (patterns, splits, direct edits) | High | High | Corpus grows with every feature; `Lost` is visible, never a silent wrong answer; ratchets |
| OCCT build and packaging on Windows costs more than planned | Medium | Medium | Do it first (M3), cache in CI, document exactly; fall back to prebuilt OCCT packages |
| Own sketch solver takes longer or behaves worse than PlaneGCS | Medium | High | Small MVP constraint set; PlaneGCS architecture; escape hatch behind the crate API (ADR-0006) |
| egui limits for chat and code editing | Medium | Medium | Thin UI over view-models; external editor path for scripts |
| Successor models erode invariants while adding features | High | High | Invariants named in HANDOFF, each with a test; layer check; ratchets; CLAUDE.md rules |
| SolidCraft overtakes the project's differentiators | Medium | Medium | Standing re-evaluation each phase (ADR-0001); solidcore adapter keeps the door open |
| Scope: the full SolidWorks feature list is years of work | Certain | Medium | Phases; quality gates per feature; scripted standard library so users and the agent can add features |
| Provider API changes break the agent | Medium | Low | Provider trait, recorded-response tests, re-check docs on each model change |
| QuickJS memory-safety bug exploited by a shared script | Low | High | Limits; the engine runs inside wasmtime (ADR-0065); warning before first run still to build |
