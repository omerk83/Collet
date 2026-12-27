# Handoff

Written for an engineer or AI model who has never seen this project and must continue it.
Last updated: 2026-11-13, Part B built up to the pivot checkpoint: M1 to M5 done, both kernel
adapters done, scenario 1 passes on both. **the owner decided at the checkpoint to continue on OpenCASCADE
(checkpoint.md). Before M6: OCCT on Windows and in CI, the corpus runner
and the N6 ratchet.** Update this file at every
milestone; update section 1 and section 4 in the same commit as the work they describe.

Read in this order: this file, then the context pack in your task brief (or
PLANNER.md for planning), then only the architecture section and the ADR for
whatever you are about to touch. SUMMARY.md is background. Sections 1, 3 and 5 are
the ones build threads need; section 4 lists the next milestones.

## 1. Project state

**Part A is approved (the owner, 2026-11-13). Part B is in progress** (see PROGRESS.md for the
current task). cadrs and Kerf were evaluated and are sources of ideas only
([research/cadrs.md](research/cadrs.md), [research/reuse-survey.md](research/reuse-survey.md)).
Decided: Apache-2.0; build our
own application with a pivot checkpoint after M5 (ADR-0001); OCCT primary with solidcore
switchable by that checkpoint (ADR-0002); own sketch solver; every committed manual edit is a
history entry, an agent turn is one entry (ADR-0008); repository stays private until the owner says
otherwise; the project is named Collet (crate prefix `collet-`, repository
github.com/omerk83/Collet).

| Area | State | Where |
|---|---|---|
| SolidCraft evaluation | Done (built, run, read) | [research/solidcraft.md](research/solidcraft.md) |
| Kernel comparison and benchmark | Done, 8 cases × 3 kernels | [research/kernels.md](research/kernels.md), `spikes/kernel-bench/` |
| Persistent-naming proof | Done: scheme passes scenario 1 on OCCT; index references fail | `spikes/naming-spike/naming_spike.py` |
| Prior art | Done; some sections from documentation only, marked | [research/prior-art.md](research/prior-art.md) |
| OrcaSlicer integration | Designed from source reading; GUI behaviour unverified | [research/orcaslicer.md](research/orcaslicer.md) |
| Architecture | Proposed | [architecture.md](architecture.md) |
| Decisions | 14 ADRs, proposed | [decisions/](decisions/README.md) |
| Roadmap | Proposed | [roadmap.md](roadmap.md) |
| Rust workspace, layer check, CI | Done (T1). CI: Linux and Windows on every push, macOS weekly and on demand (private-repository minutes) | `Cargo.toml`, `xtask/`, `.github/workflows/ci.yml` |
| `collet-core` | Done (T2): ids, units, expressions, parameter tables | `crates/collet-core` |
| `collet-commands` | Done (T4, T17): registry, bus, undo, journal, 16 built-in commands; U1 and U2 property-tested | `crates/collet-commands` |
| `collet-app-core`, `collet-cli` | `Session`, kernel choice at run time, rebuild report, the headless runner (T5, T14) | `crates/collet-app-core`, `crates/collet-cli` |
| `collet-viewport`, `collet-ui`, `collet-app` | The window (T18): camera, navigation presets, wgpu renderer into a texture, docked panels, binary `collet`. Tested headless only | `crates/collet-viewport`, `crates/collet-ui`, `crates/collet-app`, decision-log.md |
| `collet-kernel-api` | Adapter trait, neutral types, capabilities, mock prism kernel, conformance suite (32 cases) with fault tests, `Shuffled` renumbering wrapper (T7, T8) | `crates/collet-kernel-api` |
| `collet-kernel-occt` | OpenCASCADE 8.0.1 adapter (T6, T9, T10, R3-6): conformance cases including revolve (39 on 2026-11-15). Linux only so far; needs `OCCT_ROOT` | `crates/collet-kernel-occt`, [building.md](building.md) |
| `collet-kernel-solidcore` | solidcore adapter (T10b): 28 of 32 cases, history derived, behind the `solidcore` feature | `crates/collet-kernel-solidcore`, [research/solidcore-adapter.md](research/solidcore-adapter.md) |
| `collet-naming` | Name tables from kernel history, five resolution outcomes, query evaluation (T11, T12); N1, N2, N3 property-tested on synthetic bodies and the mock. Not yet run on OCCT histories | `crates/collet-naming` |
| `collet-sketch` | Entities, constraints and dimensions with their JSON forms; closed regions; the constraint solver with diagnosis (T15, T16). No dragging yet | `crates/collet-sketch` |
| `collet-rebuild`, `collet-features` | Engine with cache, statuses, `ModelingApi`; built-in sketch (solved, T17), extrude (T13), fillet and chamfer (T14). Scenario 1 passes on both real kernels | `crates/collet-rebuild`, `crates/collet-features` |
| `collet-doc` | Model, file format, migrations and schemas done (T3); `Selection`, queries and geometry names as data (T3c) | `crates/collet-doc`, `schemas/` |
| Git remote | `origin` = github.com/omerk83/Collet (private), branch `main`. Push after every commit. | - |

Round 3 (2026-11-15) added: `collet-app-core::lock` (one writer per project) and the live
endpoint `collet-agent::live` (socket or named pipe) through which `collet-mcp` drives an open
window (`collet-ui/src/serve.rs`, [mcp.md](mcp.md)); the File menu (`collet-ui/src/files.rs`);
Smart Dimension, relations, dragging and construction geometry in the sketch editor
(commands `sketch.move`, `sketch.set_construction`); `builtin/revolve`. Notes and open
questions: decision-log.md.

Round 8 wave 1 (2026-11-16, plan/round-8.md) added: the system clipboard
(`eframe` feature `clipboard`); `Part.datums` and `Part.sketches` (what is shown in the view,
commands `plane.set_hidden` and `sketch.set_hidden`, ADR-0023 and ADR-0024; the origin is
shown unless hidden, a plane is hidden unless shown, as in SolidWorks); a `body` tag on a
picked name (ADR-0022); the Collinear constraint; Measure in the status bar
(`collet-app-core::measure`); the problem dialog (`collet-ui/src/copy.rs`); Send to slicer
writes STEP by default (ADR-0012 amended). the owner's two failing parts are kept as project
folders under `crates/collet-app-core/tests/data/`.

Round 7 wave 1 (2026-11-16, plan/round-7.md) added the crates
`collet-script` (a `Script` is a `FeatureKind` of type `script/<package>/<id>@<version>`;
fresh QuickJS runtime per evaluation on its own thread, host calls as messages; not wired
into the app's feature set until R7-2) and `collet-plugin-host` (JSON-RPC over stdio,
`plugins/README.md`; proposals run in the window as one undo step by actor `plugin`), the
Ollama provider (`collet-agent/src/ollama.rs`, [local-models.md](local-models.md)) and the
agent benchmark (`bench/agent/`, `collet-cli bench`; `cargo xtask ratchets` refuses a lower
stored score).

Round 7 wave 2 and R8-11, R8-12 (2026-12-10) added: scripts in a project's `scripts/` are
feature types (`collet-app-core/src/scripts.rs`, `SharedKinds`; the window polls the folder),
the agent tool `script_feature_write`, the tool-writing guide (`docs/writing-tools.md`,
`cargo xtask guide`), sketch reference entities and Convert Entities
(`collet-features/src/reference.rs`, `ModelingApi::shape_of`, ADR-0025), and named
dimensions with equations (`collet-doc::equations`, ADR-0026). Since 2026-12-10 build work
is issued to Grok and Antigravity as GitHub issues; Claude reviews and merges.

The spikes are Python scripts against `cadquery-ocp 8.0.1.1.0` (OCCT 8.0.1 bindings) and are
evidence, not product code. Do not grow them; port their logic into Rust tests.

## 2. Architecture in brief

A Rust workspace, one desktop process, egui + wgpu UI, OCCT behind a C++ shim.

```
UI / CLI / agent / MCP / plugins
        │  commands (JSON, schema-typed)
        ▼
collet-commands  ── transactions, undo, journal
        ▼
collet-doc       ── immutable document: parts, features, parameters, selections (names/queries)
        ▼ (read by)
collet-rebuild   ── evaluates features in order through ModelingApi
   ├─ collet-features (built-ins)   ├─ collet-script (TypeScript features)   ├─ collet-sketch (solver)
   ├─ collet-naming (names from kernel history, resolution of selections)
   ▼
collet-kernel-api (KernelAdapter trait, capabilities, conformance) ── collet-kernel-occt
```

Six ideas carry the design:

1. **The document is data; commands are the only way to change it** (ADR-0004, ADR-0005;
   architecture §3, §4). The UI, agent, scripts, plugins, CLI and MCP share one registry.
2. **Geometry is a cache.** Features store intent. B-rep and meshes live in `.collet/cache/`.
3. **References are names or queries** derived from kernel history (ADR-0007; architecture §5).
4. **Seams are traits with tests**: `KernelAdapter`, `ModelingApi`, `ScriptEngine`,
   `VersionStore`, `SlicerAdapter`, `ModelProvider`, plugin protocol.
5. **One agent turn is one transaction**, previewed, then accepted or rejected (architecture §11).
6. **A project is a folder that is a git repository**, one JSON file per feature (ADR-0008).

Crate list with responsibilities and "must not" rules: architecture §2. Threads: architecture §12.

## 3. Critical decisions, why, and the invariants

### Persistent naming (the most fragile part)

- A face is named by *why it exists*: `(creating feature id, role, sources)`, for example
  "side face of extrude `f_p03hz1vd` from sketch line `e_a1`". Edges are named by the faces they
  separate, vertices by the faces that meet. Names come from the history each kernel operation
  reports (OCCT: `Generated`, `Modified`, `IsDeleted`).
- Why: it is the only scheme that survived both of our tests and both real implementations we
  examined (FreeCAD 1.x, SolidCraft). Index references failed the spike immediately.
- The subtle rule: **there is no nearest-geometry fallback.** SolidCraft has one and its own
  contributors document it silently moving a fillet to another body. A reference that cannot be
  resolved is `Lost` and visible.
- The second subtle rule: **nothing may depend on kernel enumeration order**, because OCCT's
  order changes with unrelated edits and differs between kernels.
- Sketch entity ids anchor everything. A sketch tool that deletes and recreates an entity where
  it could have modified it breaks downstream references.

- **A pick belongs to one body** (ADR-0022, round 8). When a cut splits a body both pieces
  keep the same face names, so a picked name carries the body it was picked on and resolves
  there only. The piece that keeps the body key is chosen from geometry (volume, then
  centroid), never from kernel order; volume is compared in steps of 1e-4 of the largest
  piece so rounding noise between mirror halves does not decide. Files from before the tag
  still resolve on every body that has the name.

Invariants (full text in architecture §5): **N1** names derive only from ids, roles, other
names and feature-defined ordinals; **N2** resolution never returns a non-descendant; **N3**
rebuild of an unchanged document gives identical name tables; **N4** dimension-only edits keep
every reference `Exact`; **N5** name text round-trips; **N6** counts of unverified names and
`Lost` outcomes in the corpus only go down. Guards: the naming corpus (`corpus/`, T17d), a renumbered-kernel
run of the corpus (N1), property tests (N2, N5), `corpus/ratchet.json` (N6).

### Command and undo model

- Handlers are pure functions from a document snapshot and parameters to a new snapshot. Undo
  restores the previous snapshot. There are no inverse operations.
- Why: undo cannot be wrong, an agent turn of fifty commands is as safe as one, and preview is
  just "render the working copy".
- Subtle: handlers must never read UI state. The caller passes the selection explicitly.
  Otherwise the agent, CLI and MCP paths diverge from the UI path.
- Invariants: **U1** apply then undo is byte-identical under canonical serialisation; **U2**
  journal replay reproduces the document. Guards: property tests over every registered mutation
  command; a test that fails if a new command lacks a schema.
- Folding (R5-9): `Bus::fold(count, label)` merges the last `count` undo steps into one step
  (snapshot before the first, snapshot after the last); the document is untouched and the redo
  stack is emptied. The journal records it as a `fold` entry, which replay repeats. Exiting a
  sketch folds its drawing steps into "Sketch1" (or "Edit Sketch1").
- Auto-save (ADR-0042): an unsaved session keeps a copy of the document in `.collet/recovery/`;
  only Save writes the project's files.

### File format

- One JSON file per feature, random ids, canonical writer.
- Invariants: load then save is byte-identical; unknown feature types are preserved; every file
  has `format` and a migration test from every older format; no kernel index or bare coordinate
  is ever stored as a selection. Guards: golden-file round trips, schema validation in tests.
- A part is one `.colletprt` (ADR-0017): a deterministic stored zip of that same folder tree.
  A session works on an unpacked copy in the user cache (`COLLET_CACHE`) and packs on Save;
  the lock is on the copy. Folders still open and save (Save As Folder). `Session::path()` is
  the user's file, `folder()` the working copy.
- Optional keys added without a format bump (2026-12-10): sketch `entities[].reference` and
  `constraints[].on_edge` (ADR-0025), dimension `name` (ADR-0026, written on the first
  command edit of a sketch). Project `scripts/*.ts` are files beside the document, not in it.

### Script sandbox and determinism

- TypeScript, type-stripped, on QuickJS with exactly one host module (`collet`).
- Why not Python: it cannot be sandboxed in-process, and the brief requires that shared scripts
  cannot reach files or network.
- Subtle: determinism needs more than removing `Date` and `Math.random`. Transcendental math is
  routed to `libm` so results do not vary by platform C library; limits are step counts, not
  wall time; each evaluation gets a fresh context.
- Invariants: a script can reach nothing but `ModelingApi`; running a script twice on the same
  inputs gives identical results; built-in features use the same `ModelingApi` and cannot reach
  the adapter directly (crate visibility). Guards: hostile-script suite, run-twice tests, the
  layer check.

- Built (R7-1, `collet-script`): memory 64 MB, stack 256 KB, a step limit and a cap on host
  calls; no `Date`, `Math.random`, `eval` or `Function`; `Math.*` goes to libm (the `**`
  operator still uses the C library); built-ins are frozen, so `obj.toString = f` throws.
  Promise jobs are never run after `build` returns and an `async build` is refused.
- Plugins are trusted per id, manifest **and program** (path and bytes): a project that
  carries a copy of a trusted plugin's manifest asks again (round 7 review).

### Versioning

- Git underneath, never visible. Commits for agent turns, named versions and batches of manual
  edits; named versions are annotated tags; restore is a new commit, never a rewrite.
- Subtle: merge is done on the parsed model by id, then **rebuilt**; a clean data merge can
  still be a semantic conflict (a lost reference), and that must be reported.
- Granularity: every committed manual edit (one undo step) is a commit; an agent turn is one
  commit. Commits are written in the background; the UI never waits for git.
- Invariants: history is never rewritten; the journal and auto-save never create commits; agent
  commits always carry the `Actor` trailer; `.collet/` is never committed.

### Kernel boundary

- Operation-level adapter, opaque handles, neutral history. Handles never reach the document.
- Invariant: an adapter passes the conformance suite for every capability it claims; claiming
  less is fine. Kernel switches are explicit migration rebuilds.
- A blend (fillet, chamfer) never returns a body that is not valid: the shim checks the result
  with `BRepCheck_Analyzer` and fails the feature with a reason. It does not repair:
  `ShapeFix_Shape` changed the *input* body in the round 8 review (an untouched half grew by
  3 mm³). Booleans are not checked yet (the check costs about 13 % of a blend).

### Secrets and licences

- API keys only in the OS keychain. Never in project files, logs, transcripts or commit bodies.
- OCCT is always dynamically linked. No OrcaSlicer code or binaries in the repository or the
  installer. No GPL/AGPL code linked into the app if the licence is Apache-2.0.

## 4. Next steps

Finished tasks M1 to M7 and the pivot checkpoint are in archive/handoff-tasks.md
(not read by default; their "Not done" notes are carried by PROGRESS.md and the
round plans). The round in progress is the round plan in [plan/](plan/); the next milestones are below.
Sizes and milestone numbers refer to [roadmap.md](roadmap.md). A task is not done without its tests.

### M8 to M13 (one to three sessions each; split when you reach them)

**T26. STL (binary, ASCII) and 3MF writers; watertightness check.** Files: `crates/collet-io`.
Acceptance: scenario 7 mesh checks pass. Tests: closed, consistently wound, volume within
tolerance of the B-rep.

**T27. Slicer adapter and OrcaSlicer.** Files: `crates/collet-slicer`. Follow
[research/orcaslicer.md](research/orcaslicer.md) including its "verify on Windows" list.
Acceptance: scenario 6, with the manual reload step. Tests: 3MF body order and names stable
across re-sends; detection logic with fake install trees.

**T28. `collet-vcs`: repository, history entries, named versions, restore, branches.**
Tests: temporary repositories; trailers; restore creates a new commit.

**T29. Structured diff, compare overlay, three-way model merge (data level), history panel.**
Acceptance: scenario 5. Tests: merge cases, clean and conflicting; rebuild-detected conflicts.

**T30. `collet-script`: engine, sandbox, `defineFeature`, binding of `ModelingApi`.**
Tests: hostile-script suite; run-twice determinism; limits.

**T31. Scripted features in the registry: generated panel, ribbon entry, agent tool; in-app
editor; hex nut pocket example.** Acceptance: scenario 4 by hand.

(Round 2 pulls the tool layer of T32 and the MCP server of T34 forward as R2-5; what is left
here is the provider, the loop and the sidebar's contents.)

**T32. `collet-agent`: provider trait, Anthropic provider, mock provider, tool layer.**
Read the current Claude API documentation before writing the provider; the constraints listed
in architecture §11 were correct on 2026-11-13. Tests: recorded-response replay.

**T33. Agent loop and sidebar: plan, tool log, preview with Accept/Reject, Stop, turn as one
undo step and one history entry.** Acceptance: scenarios 2 and 3.

**T34. OpenAI-compatible provider; keychain settings UI; `collet-mcp`.**

**T35. Plugin host and the mass-properties sample plugin.**

**T36. End-to-end scenario scripts, Windows installer, README and contributor docs, release 0.1.**

## 5. Pitfalls, traps and dead ends

Found while building the spikes. All apply to the Rust shim as much as to the Python bindings.

**OCCT**

- `BRepBuilderAPI_MakeWire::Add` **copies** the edges it is given. Asking a prism
  `Generated(original_edge)` then returns nothing. Track the edge the wire actually holds
  (`MakeWire::Edge()` after each `Add`), or build the profile-to-face map from the wire's edges.
- In a boolean, faces of the tool that are neither modified nor deleted simply **are** in the
  result. `Modified()` and `Generated()` are both empty for them. Treat "not deleted and no
  history" as "kept as itself", otherwise untouched tool faces lose their names.
- A local prism (move face) leaves coplanar side faces **split** (12 faces where 7 are right).
  Run `ShapeUpgrade_UnifySameDomain` afterwards and compose both histories; the unifier has its
  own history object.
- A full cylinder is one face with a seam edge. Other kernels give two half faces. Do not write
  tests that assume face counts are kernel-independent.
- The STEP writer prints to stdout. Never parse a tool's stdout in tests; write results to files.
- OCCT 8 moved collection typedefs. In the Python bindings `TColgp_*` and `TopTools_*` became
  `OCP.collections.*`; in C++ check the 8.0 porting notes before copying older examples.
- OCCT's face enumeration order is not stable under unrelated edits. This is why N1 exists.
- Do not use the `opencascade` crate (0.3.0): old bundled OCCT, no history.
- OCCT 8 C++ has no `TopTools_ListOfShape.hxx` and the like any more: use
  `NCollection_List<TopoDS_Shape>`, `NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>`
  and `occ::handle<>`.
- OCCT is not safe to call from two threads, even on separate shapes in separate kernels.
  The shim's mutex is the fix; do not remove it to make tests faster.
- A point taken from OCCT's mesh is not the same point after a motion or a save and load.
  Anything that must survive those comes from the surface parametrisation.
- OCCT's native writer changes the last digit of some numbers on a second save. Compare
  bodies, not bytes.

**SolidCraft and solidcore**

- Build of `solidcraft-cli` takes 22 minutes on 4 cores and produces an 840 MB binary.
- Its 3D spline sketch needs `sketch.options sketch_3d:true` first.
- Its project rules forbid contributors from even reading LGPL code. Do not offer OCCT-derived
  patches upstream; report defects with minimal cases only.
- solidcore's crates are not on crates.io. A dependency must be a pinned git revision.
- `solidcore-ops` does not report history: its provenance hook is crate-private. "Exact
  history as data" in the Part A notes was true of SolidCraft, not of the library.
- `solidcore_ops::blend` takes edge indices in the kernel's own order; `blend_ordered` takes
  record indices. The wrong one rounds other edges and reports success.
- solidcore took 73 seconds to refuse a bow-tie polygon. Check profiles before the kernel.
- solidcore unoptimised is about ten times slower again; the workspace sets `opt-level = 2`
  for its crates in debug builds, which is why the first build takes six minutes.
- Do not copy code from `crates/ui-kit`, `crates/look` or `crates/theme`: separate, restrictive
  licence.

**SMLib C++**

- No STEP, no direct edits, no history out of `SM_API`, VS 2019 pinned. Dead end; do not revisit
  without new facts.

**Design traps**

- "Just fall back to the nearest edge for now" is the single most damaging shortcut available.
  It makes demos pass and corrupts models silently.
- Sequential ids or anything that compares ids for order.
- A command handler reading selection or camera state from the UI.
- A convenience path that changes the document without a command ("it's only a rename").
- Storing a tessellation-derived value (a mesh vertex, a mesh normal) in a feature definition.
- Growing a file past about 1500 lines. Successor models lose the thread; split by concept.
- Testing that an operation "did not fail". Always assert volume, face classes and validity.

**Agent in the window (R5-8)**

- One request is one open transaction: tool calls run inside it (`ToolLayer::call_open`), so
  the view shows the proposal while the committed document is untouched. Accept commits one
  undo step; Reject and Stop drop it. While a proposal is open, the person's own edits and
  external MCP chat calls are refused.
- The API key is read only by a window with a settings file (a real run); tests and the
  pilot's own window never touch the keychain. `ApiKey` hides itself in `Debug`/`Display`
  and errors are redacted; keep it that way.
- Chat history between requests keeps only the words and the outcome, never tool calls, so
  ids from a rejected proposal cannot mislead the model.

**Tests**

- Every test needs its own temporary folder name. Two tests sharing one raced and failed only
  on Windows (2026-11-15).
- Window tests skip silently without `VK_ICD_FILENAMES` (SwiftShader) and
  `COLLET_REQUIRE_GPU=1`. In the cloud sandbox use Chromium's SwiftShader
  (`/opt/pw-browsers/chromium-*/real/chrome-linux64/vk_swiftshader_icd.json`); the one in
  `/opt/swiftshader-llvm-fast` fails every view test with "Buffer with 'collet faces' label
  is invalid" (2026-12-10), on main too.
- A full check with OpenCASCADE fills the sandbox disk (48 GB target). Build with
  `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`.
- `cargo test` stops at the first failing test binary; after a failure use
  `--no-fail-fast` before concluding the rest passed.

**Drawing window, known limits (20-3, PR 534)**

- A change to a view's direction or model projects every view of the sheet again; moving,
  scaling and line options do not. The projection cannot be stopped once it is in the kernel.
- Each read of the title blocks opens the model file once per sheet on the window's thread.
- There is no "align to view" for named views; only projected views follow their parent in one
  direction, and auxiliary views go along with it.
- "Model…" on a file with several parts asks for the document; there is no picker.
- Undo past Save As restores the old relative links (ADR-0061).
- A balloon is dragged by its circle only: its leader cannot be moved to another component
  (delete it and place a new one). A hole table's origin cannot be chosen by mouse.
- An exploded view is a tick on a named view of an assembly; there are no explode lines.
- A note's or symbol's leader is chosen when it is placed and cannot be moved to something
  else by mouse. A single-line property box is taken on Enter or Tab, not on a click on the sheet.

**Environment traps seen in this session**

- GitHub web pages and the GitHub API were blocked or rate-limited from the research sandbox;
  cloning repositories worked. OrcaSlicer's latest stable version and the state of its
  auto-reload pull requests (#15777, #16041) are therefore unverified.

## 6. Open questions for the owner

Decided on 2026-11-13: licence, direction, sketch solver, history granularity, private
repository (see section 1).

Open:

1. **GitHub access**: the repository github.com/omerk83/Collet exists (private). Pushing needs
   the owner's GitHub account linked to Claude; until then work is local plus a bundle in the project
   files.
6. **Default agent mode**: "ask before applying" recommended as the default.
7. **Sketch solver**: own solver (recommended) or bind PlaneGCS to save time at the cost of a
   second C++ dependency.
8. **Windows packaging**: MSI or MSIX, and whether code signing is wanted for 0.1.
9. **Telemetry**: none is planned. Confirm.

## 7. Build, run, test, debug

**The spikes** (Part A evidence), on Linux or Windows with Python 3.11+:

```
python -m venv .venv
.venv/Scripts/activate            # Windows;  source .venv/bin/activate elsewhere
pip install cadquery-ocp==8.0.1.1.0 numpy trimesh
python spikes/naming-spike/naming_spike.py          # ends with RESULT: PASS or FAIL
python spikes/kernel-bench/occt_bench.py            # writes spikes/kernel-bench/out-occt/results.json
python spikes/kernel-bench/table.py                 # regenerates table.md from the result files
```

`smlib_bench.py` needs Python 3.12 and `pip install usd-brep==1.0.1`. The SolidCraft cases need
`solidcraft-cli` built from source (`cargo build --release -p solidcraft-cli` in a clone of
tangency-labs/solidcraft at `a4816f1`); the case files are JSON command lists for that CLI, and
`spikes/kernel-bench/solidcraft/collect.py` gathers the outputs (its docstring has the usage).

**The workspace**: see [building.md](building.md). In short:

    cargo test --workspace                                    # no kernel: mock only, what CI runs
    export OCCT_ROOT=/path/to/occt/install LD_LIBRARY_PATH=$OCCT_ROOT/lib
    cargo test --workspace                                    # with OpenCASCADE
    cargo test --workspace --features collet-app-core/solidcore   # and solidcore
    cargo run -p collet-cli --features solidcore -- rebuild --project <dir> --kernel solidcore

In the cloud sandbox OCCT is at `/home/user/occt/install` (not in the repository; rebuild it
with the command in building.md if the machine is new, with the owner's approval for the build).
Windows: not tried yet. It needs Visual Studio 2022 Build Tools, CMake and Ninja for OCCT;
the OCCT DLLs must be on `PATH` at run time.

## 8. Kickoff prompt for the next session

```
You are continuing an open-source parametric CAD project. Part A (research and architecture)
is approved; Part B is past the pivot checkpoint: the owner decided to continue on OpenCASCADE
(docs/checkpoint.md). The work is planned in rounds (docs/PLANNER.md).

1. Read CLAUDE.md, docs/PLANNER.md and the headings of docs/HANDOFF.md (grep -n '^#'). Then
   read the context pack in your task brief and only the sections it names.
2. Check docs/PROGRESS.md and HANDOFF section 6. Resolve anything listed there as blocking first.
3. Do exactly the task in your brief, with the acceptance criteria listed there. Read the ADR
   for the area first.
4. Rules that are never traded for progress: the invariants in HANDOFF section 3 (N1–N6, U1,
   U2, file-format round trip, sandbox). If a task seems to need breaking one, stop and write
   down why in your pull request and ask the owner.
5. Geometry tests assert volume, face classes and validity against closed-form values.
6. Commit in small working steps. Run `cargo xtask check` before you open the pull request.
7. Push to origin (github.com/omerk83/Collet, private). Do not change its visibility.
```
