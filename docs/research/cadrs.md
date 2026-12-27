# cadrs: hands-on evaluation

Status: 2026-11-13, at cadrs commit `904942fb` (v0.2.7 + 15). "Ran" means built and run in this
session; "read" means from the source. The windowed application could **not** be built or seen
here (no GPU, no display libraries), so nothing below judges the UI. Test code:
`spikes/cadrs-eval/`.

## What it is (read)

Onshape-style parametric CAD in Rust by one main author (Rouan van der Ende) working with AI
assistance. MIT OR Apache-2.0 throughout; no separate licence on UI or assets was found. First
commit 2026-09-30, 1,277 commits, 137 in the last seven days, releases for Windows, macOS,
Linux and a browser build. About 805 k lines of Rust: `cadrs_app` (Bevy UI, 240 k),
`cadrs_kernel` (own B-rep kernel, 188 k), `cadrs_core` (document, features, rebuild, commands,
versions, 175 k), `cadrs_sketch` (26 k), plus drawings, sheet metal, CAM, FEA, PCB.

## Results (ran)

**Scenario 1** through its document commands and rebuild (`eval_scenario1.rs`):

| Step | Volume mm³ | Expected | Faces | Errors | Rebuild |
|---|---|---|---|---|---|
| base, W = 40 | 7180.2655 | 7180.2655 | 11 | none | 18 ms |
| W = 60 | 11180.2655 | 11180.2655 | 11 | none | 13 ms |
| W = 60, pocket moved before the hole and the fillet | 11116.2655 | 11116.2655 | 16 | none | 15 ms |

The fillet stores edge names as pairs of face names (`op` = feature id, `Side { region, curve }`
= sketch curve), the same scheme as ours and SolidCraft's.

**Kernel benchmark**, same eight cases as [kernels.md](kernels.md) (`eval_bench.rs`):

| Case | Volume mm³ | Rel. error vs closed form | Faces | Own STEP round trip | Mesh watertight | Build ms | OCCT reading its STEP (vol. rel., valid) |
|---|---|---|---|---|---|---|---|
| extrude | 7214.602 | 4e-16 | 7 | 0 / 7f | yes | 0.2 | 6e-11, yes |
| revolve | 38013.271 | 6e-16 | 6 | 0 / 6f | yes | 0.1 | 4e-11, yes |
| sweep3d | 2926.086 | n/a | 3 | 0 / 3f | yes | 17.4 | 2e-3, yes |
| loft-frustum | 21991.149 | 3e-15 | 3 | 3e-15 / 3f | yes | 0.3 | 8e-3, yes |
| loft-sq-circle-sq | 23557.304 | n/a | 6 | 5e-16 / 6f | yes | 2.5 | 1e-8, yes |
| fillet-on-boolean | 7173.222 | below the 7 digits of the reference | 12 | 1e-16 / 12f | yes | 8.8 | 6e-8, yes |
| shell | 2620.988 | 8e-12 | 19 | 0 / 19f | yes | 10.6 | 7e-8, yes |
| move-face | 9378.982 | 0 | 7 | 0 / 7f | yes | 3.0 | 3e-10, yes |

All eight pass. It keeps analytic surfaces (machine-precision volumes, 7 faces after move-face
where OCCT leaves 12), and it was the fastest kernel measured, ahead of OCCT. Sweep and smooth
loft volumes are not comparable across kernels (different path and interpolation). As with
solidcore, OCCT reads the cone loft and the sweep from its STEP with a small volume difference
(8e-3 and 2e-3), so some surfaces are not written the way OCCT expects.

**Its own tests**: kernel conformance 84/84, kernel + sketch + core library tests 781 passed, its
naming, merged-face and history tests pass. The kernel is gated against SMLib and OCCT as
oracles (`tools/smlib*`, `tools/occt_bench`).

## Architecture compared with ours (read)

| Our decision | cadrs |
|---|---|
| Every change is a command; snapshot undo (ADR-0005) | Same: `Command` trait, `History` keeps document snapshots |
| Kernel behind a trait with per-operation history (ADR-0014) | Same idea: `Kernel` trait, `OpResult { bodies, history }`, about 45 optional methods; only its own kernel implements it now (OCCT was removed) |
| Names from history: feature id + role + sketch curve; edges by face pairs (ADR-0007) | Same scheme. Resolution: exact name, else same base name nearest the stored position, else an entity exactly at the stored position, else `Lost`. Split pieces are ordered by centroid. Milder than SolidCraft's fallback, still geometry-dependent |
| Kernel isolation as a later option | Already runs the kernel in a child process |
| Versions, branches, feature-level merge on git (ADR-0008) | Versions, workspaces (branches) and a document merge on its own history log; RON files, not git, not one file per feature; peer-to-peer sync |
| Scripted features in TypeScript (ADR-0009) | None. `FeatureKind` is a closed enum of 38 variants |
| In-app agent with plan, preview, accept/reject (ADR-0011) | None. An MCP server lets external agents drive the running app |
| Out-of-process plugins (ADR-0010) | None found |
| Slicer adapter (ADR-0012) | Has send-to-slicer for OrcaSlicer, PrusaSlicer, Bambu Studio, Cura and others; mesh file to its own folder |
| egui UI | Bevy UI on the author's fork of Bevy |
| Stable Rust | The workspace pins nightly for build speed; kernel, sketch and core use no nightly features |

## Separability (read)

- `cadrs_kernel` depends only on nalgebra, serde, uuid, rayon, rustc-hash and spade. It can be a
  pinned git dependency behind our `KernelAdapter` with little glue, since its API already has
  our shape.
- `cadrs_sketch` depends on `cadrs_kernel` (name types only), slotmap, earcutr, nalgebra, uuid
  and ttf-parser. Usable as a dependency or as a vendored copy.
- `cadrs_core` pulls in CAM, FEA, PCB, drawings and rendering crates; it is the application's
  model, not a library to build on piecemeal.

## Risks

- Six weeks old, one main author. Its TODO lists open regressions against its former OCCT
  release on real documents (differing part counts, small volume differences, slower rebuilds).
- 137 commits a week upstream: a fork drifts quickly, as with SolidCraft.
- About 805 k lines we did not write; the largest file is 15 k lines.
- UI unseen by me. The owner can judge it in minutes at https://cadrs.net or with the Windows release.

## Options

1. **Fork cadrs** and add what the brief needs on top: an agent sidebar with plan, preview and
   accept/reject on its command layer; scripted features (open the feature enum with a scripted
   variant); the plugin host; our stricter naming rules; the OrcaSlicer reload flow. Gains the
   whole modeller, sketcher, UI, assemblies and drawings today. Costs: owning a large young code
   base, a Bevy UI, and upstream drift; our file-format and git-versioning design would be
   replaced by cadrs's own unless rebuilt.
2. **Our application on cadrs crates**: `cadrs_kernel` as the primary pure-Rust adapter (no C++
   build, fastest, exact history) with OCCT kept as a later adapter, and `cadrs_sketch` instead
   of writing a solver. Keeps every Part A foundation and removes the two riskiest pieces of
   Part B. We still build the UI and feature set ourselves.
3. **Continue as planned** on OCCT and treat cadrs as prior art.

Recommendation: option 1 if the owner likes the application when trying it; otherwise option 2.
Option 3 no longer makes sense: at minimum the kernel and sketch crates should be reused.

## Fork feasibility notes (read)

- **Scripted features**: `FeatureKind::Extrude` is matched at 54 places in 18 non-test files, so
  one new `Scripted` variant means touching about that many dispatch points once. After that,
  scripted features need no further enum changes.
- **Agent turn as one undo step**: `Command` + `History` snapshot the document per command; no
  grouping of several commands into one undo entry was found in `command.rs`. A transaction
  wrapper around `History` is needed for "one agent turn = one undo step" and for preview with
  accept/reject.
- **Agent tools**: the MCP bridge in the app is about 3,600 lines (`cadrs_app/src/mcp.rs`). An
  in-app agent would reuse those handlers rather than the MCP transport.
- **File format**: documents are RON text (`version: 5`, one file per document, UUID ids), so
  they are readable and diffable, though coarser than one file per feature.
- **Toolchain**: the repository's `.cargo/config.toml` assumes the `mold` linker and nightly
  flags on Linux; kernel, sketch and core build without them.

## Outcome (the owner, 2026-11-13)

The owner tried the application: it crashed when he reordered the feature tree. Decision: **do not
fork, do not make its kernel primary; use cadrs for ideas.** We continue as planned on OCCT.
Consequences recorded elsewhere: `cadrs_kernel` may be added as a second experimental adapter
beside solidcore and judged by the conformance suite at the pivot checkpoint (ADR-0002);
feature reordering is a must-pass case in the naming corpus from the start (HANDOFF T14).
