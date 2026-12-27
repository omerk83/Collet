# Open-source projects we could draw from

Status: 2026-11-13, requested by the owner after Part A. Method: cloned each repository and read it;
versions and licences from the repositories and crates.io on that date. **Nothing here was
built or run** (building third-party code in the work sandbox needs the owner's approval), so
quality claims are from reading only, unlike the SolidCraft evaluation.

## Summary

| Project | What it is | Licence | State (checked) | Verdict |
|---|---|---|---|---|
| **cadrs** (rvdende/cadrs) | Onshape-style parametric CAD in Rust, Bevy UI, own pure-Rust kernel behind a `Kernel` trait, MCP server | MIT OR Apache-2.0, no carve-outs found | v0.2.7; first commit 2026-09-30; 1,277 commits, 137 in the last week; one main author; about 805 k lines of Rust | **Strongest candidate found. Hands-on results: [cadrs.md](cadrs.md)** |
| Kerf (vul-os/kerf) | "37 domain" CAD workspace: Python server (FastAPI) + React/three.js browser UI, opencascade.js, planegcs, chat with 350+ tools | MIT | v0.1.9; all 221 commits dated 2026-08-09 to 08-12; none since; one author; about 800 k lines of Python | Not a base. Little to reuse |
| SolidCraft | See [solidcraft.md](solidcraft.md) | MIT OR Apache-2.0 except the UI crates | Very active | Code outside the UI crates may be copied with attribution |
| ezpz (KittyCAD) | Rust sketch constraint solver | MIT | 0.2.29, Aug 2026 | Fallback if our solver stalls |
| text-to-cad (earthtojake) | Agent harness for code-CAD, Python + JS | MIT | Active (commit 2026-11-13) | Not inspected in depth; possible source of agent prompts and evaluation cases |
| opencascade-rs / occt-sys | Rust bindings and a build crate for OCCT | LGPL-2.1 | OCCT 7.8.1, static build | Not usable as is (old OCCT, static linking, no history access); its build script is a reference for ours |
| Dune3D | C++/GTK parametric CAD on OCCT with SolveSpace's solver | GPL-3.0 | Active | Licence excludes code reuse. Ideas only |
| Chili3D | Browser CAD in TypeScript on OCCT (wasm) | AGPL-3.0 | Active | Excluded by licence |
| cadara | Rust CAD experiment | AGPL-3.0 | Last commit 2026-06 | Excluded by licence |
| CADmium | Rust + Svelte browser CAD | (not checked) | Last commit 2025-09 | Stale |

Smaller pieces that save real time and fit our stack and licence (crates.io, 2026-11-13):
`egui_ltreeview` 0.10.0 (feature tree widget, MIT), `transform-gizmo-egui` 0.11.0 (triad,
MIT OR Apache-2.0), `egui_code_editor` 0.5.0 (script editor, MIT), `egui-phosphor` 0.14.0
(icons, MIT OR Apache-2.0), `lib3mf` 0.1.7 (pure-Rust 3MF, MIT; young, compare with writing the
small subset we need).

## cadrs in more detail (read, not run)

What it has that we planned to build:

- Onshape-style UI and workflow: Part Studios, feature list, variable table, mate connectors.
- A kernel behind its own trait (`cadrs_kernel::Kernel`, about 45 methods defaulting to
  `Unsupported`), operations returning a `History` (generated / modified / deleted), names
  derived from it, a conformance suite (84 cases), determinism tests, and the kernel running in
  a separate process. This is very close to our ADR-0014. Earlier releases used OCCT; the
  current code is its own pure-Rust kernel only.
- Versions, branches (workspaces) and a document-level merge; peer-to-peer collaboration.
- Send to slicer, including OrcaSlicer (`cadrs_core/src/slicer.rs`).
- Assemblies, drawings, sheet metal, linear FEA, CAM, STEP/IGES/STL, an Onshape importer.
- An MCP server for external agents, and a headless scenario runner.

What it lacks or does differently from the brief:

- No scripted features (nothing like FeatureScript) and no in-app agent with plan, preview and
  accept/reject. Agents drive it from outside through MCP.
- Persistent naming falls back from the exact name to the same base name nearest the stored
  position, then to an entity exactly at that position (`cadrs_kernel/src/naming.rs`). That is
  milder than SolidCraft's fallback but still geometry-dependent, which ADR-0007 rules out.
- Storage is its own history log in RON files, not git and not one file per feature.
- Its kernel is six weeks old. Its own TODO lists remaining regressions against its former
  OCCT release (wrong part counts, small volume differences, slower rebuilds).
- UI is Bevy on the author's fork of Bevy, on a nightly Rust toolchain.
- One main author and very high commit volume, so the same upstream-drift problem as
  SolidCraft if forked.

Open questions only a build and run can answer: does it pass our scenario 1 and the eight
kernel benchmark cases, how good is the UI in practice, how separable are `cadrs_sketch`
(26 k lines) and `cadrs_kernel` (188 k lines).

## Kerf in more detail

- Browser application with a Python server, so it is outside the "desktop, native" brief.
- Its persistent face ids are hashes of surface normal, area and centroid
  (`kerf_cad_core/afr/persistent_face_id.py`); the file's own notes call this a simplified
  approach. A face whose area or centroid changes gets a new id, so it would not survive our
  scenario 1 (changing the plate width).
- Breadth over depth: 60 packages across unrelated domains written in four days.
- Reusable: the idea of a small fixed tool surface for the model, and its tool descriptions as
  reading material. No code.

## What this means for the plan

1. cadrs deserves a hands-on evaluation equal to SolidCraft's before more of Part B is built,
   because it is permissively licensed throughout, Onshape-style, and architecturally close.
   Possible outcomes: fork it; build on its kernel and sketch crates behind our interfaces
   (it would replace or join solidcore as the pure-Rust adapter); or continue as planned and
   borrow ideas.
2. Whatever the outcome, the work done so far in Part B (`collet-core`: ids, units, expressions)
   is small and reusable.
3. Kerf does not change anything.
