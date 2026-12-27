# Architecture

Status: proposed in Part A, 2026-11-13, awaiting the owner's approval. No application code exists yet.
Each major decision has an ADR in [decisions/](decisions/); this document explains how the
pieces fit. The project is called Collet (crate prefix `collet-`); "the app" below means Collet.

Contents: 1 Stack · 2 Components · 3 Document model and file format · 4 Command bus and undo ·
5 Persistent naming · 6 Sketch solver · 7 Kernel adapter · 8 Scripting · 9 Versioning and storage ·
10 Slicer adapter · 11 Agent · 12 Threads and processes · 13 Plugins · 14 Testing

## Principles

1. **One source of truth, one way to change it.** The document is data. Every change is a
   command. The UI, the agent, scripts, plugins, the CLI and MCP clients all go through the same
   command bus. There is no second path.
2. **Geometry is derived.** The saved model is intent (features, parameters, references).
   B-rep and meshes are a cache that can always be regenerated.
3. **References are names or queries, never indices or positions.**
4. **Seams are interfaces with tests.** Kernel, script engine, version store, slicer, model
   provider and plugin transport each sit behind a trait and have a conformance or contract test.
5. **Failures are visible.** An operation that cannot do the right thing reports an error on the
   feature. It never substitutes a nearby answer silently.
6. **Simple inside the seams.** No speculative generality within a component.

## 1. Stack

| Layer | Choice | Version checked 2026-11-13 |
|---|---|---|
| Language (everything except the kernel shim) | Rust, stable toolchain | rustc 1.97 |
| UI | egui + eframe, docking with egui_tiles | egui 0.37.0, egui_tiles 0.18.0 |
| Rendering | wgpu (Direct3D 12 on Windows, Metal, Vulkan) | wgpu 30.0.2 |
| UI tests | egui_kittest (headless, AccessKit queries, image snapshots) | 0.37.0 |
| Kernel | OCCT 8.0.1 through our own C++ shim with a plain C entry point (as built; `cxx` was planned) | cc 1.11.2 |
| Scripting | TypeScript, type-stripped with `oxc`, run on QuickJS-ng compiled to WebAssembly, under `wasmtime` ([ADR-0065](decisions/0065-scripts-in-webassembly.md)) | rquickjs 0.14.0, wasmtime 48.0, oxc 0.158.0 |
| Versioning | libgit2 through `git2` | git2 0.21.0 |
| Agent HTTP and async | tokio + reqwest; raw HTTP to the Claude Messages API (no official Rust SDK exists) | tokio 1.54, reqwest 0.13 |
| MCP server | `rmcp`, the official Rust SDK | rmcp 3.10.0 |
| Secrets | OS keychain through `keyring` | keyring 4.2.0 |
| Schemas | serde + schemars (JSON Schema for commands, features, tools) | schemars 1.2.3 |
| Linear algebra | nalgebra for the solver, glam for rendering | nalgebra 0.35, glam 0.34 |

### Why Rust for the core

- The project will be continued by AI models. The compiler is the cheapest reviewer available:
  ownership and exhaustive matching catch whole classes of mistakes that a model working with
  partial context makes in C++ or TypeScript. Invariants can be encoded in types (a
  `ResolvedRef` cannot be constructed without going through the resolver).
- The libraries we need are first class in Rust: wgpu, git2, wasm and JS engines, the MCP SDK,
  serde/schemars for one-definition-many-schemas.
- One language from document model to UI means the command registry, feature schemas and agent
  tool schemas are generated from the same Rust types.

### Why egui + wgpu for the UI

The brief says desktop only and native performance. The candidates:

| Option | For | Against |
|---|---|---|
| **Rust + egui + wgpu** (chosen) | One process, one language; the viewport is a wgpu pass inside the same frame, no IPC for meshes; SolidCraft proves a complete CAD UI at scale on exactly this stack on Windows, macOS and Linux; headless UI tests and snapshots (egui_kittest) let an AI model verify UI work without a human; MIT/Apache | Immediate mode needs discipline for large UIs; text editing and rich text are plainer than a browser's; accessibility is partial |
| Tauri or Electron + React, Rust core | Richest widgets, best editor components (Monaco), models write React very well, Playwright testing | The viewport either runs in the webview (mesh transfer over IPC, WebKitGTK on Linux is weak) or is a native surface composited under a webview (fragile on Windows). Two languages, two schema systems. It is a browser stack, which the brief steers away from |
| C++ + Qt | The classic CAD stack, OCCT native, best docking and widgets | C++ everywhere, which is the wrong trade for an AI-maintained code base; LGPL obligations for Qt; slow builds; no schema sharing |
| Rust core + Qt (cxx-qt) or Slint | Native widgets | Two UI paradigms bridged; Slint's licence terms complicate an Apache project |

The risk in egui is the chat panel and the script editor, which are text-heavy. Mitigation: the
UI is a thin layer over `collet-app-core` view-models (section 2), so a panel can be re-implemented,
or the whole shell replaced, without touching the model, the commands or the agent. The script
editor uses egui's text editor with syntax highlighting and our own diagnostics; power users can
edit scripts in VS Code with the shipped type definitions, and the app reloads on change.

### Why not Rust for the kernel shim

OCCT is C++. We write a small C++ shim (`collet-kernel-occt/shim/`) that exposes exactly the
operations the adapter needs as plain functions over opaque handles, catches every C++ exception
at the boundary, and returns history as plain arrays. We do not use the `opencascade` crate
(0.3.0): it bundles an older OCCT and does not expose operation history, which naming needs.

## 2. Components

```mermaid
flowchart TB
  subgraph Front ends
    UI[collet-ui: egui shell, panels]
    VP[collet-viewport: wgpu renderer, picking]
    CLI[collet-cli: headless runner, MCP server]
  end
  UI --> APP
  VP --> APP
  CLI --> APP
  APP[collet-app-core: Session, view-models, selection, jobs]
  APP --> CMD[collet-commands: registry, bus, transactions, undo, journal]
  AGENT[collet-agent: providers, loop, tool layer] --> CMD
  MCP[collet-mcp: MCP server over the tool layer] --> AGENT
  PLUG[collet-plugin-host: out-of-process plugins] --> CMD
  CMD --> DOC[collet-doc: project, parts, features, params, refs, file format]
  CMD --> VCS[collet-vcs: versions, branches, merge, compare]
  APP --> REB[collet-rebuild: evaluation, cache, ModelingApi]
  REB --> DOC
  REB --> NAME[collet-naming: names, queries, resolution]
  REB --> FEAT[collet-features: built-in features]
  REB --> SCR[collet-script: TypeScript features, sandbox]
  REB --> SK[collet-sketch: entities, constraints, solver]
  FEAT --> KAPI
  SCR --> KAPI
  REB --> KAPI[collet-kernel-api: KernelAdapter trait, capabilities, history]
  KAPI --> OCCT[collet-kernel-occt]
  KAPI --> SC[collet-kernel-solidcore, experimental]
  APP --> IO[collet-io: STEP, STL, 3MF, OBJ]
  APP --> SL[collet-slicer: slicer adapters]
  VCS --> DOC
  CORE[collet-core: ids, units, expressions, errors] --- DOC
```

Dependency rule: arrows point down only. `collet-doc`, `collet-naming`, `collet-sketch` and
`collet-kernel-api` know nothing about UI, async, git or any concrete kernel. A CI check
(`cargo xtask layers`) fails the build on a forbidden edge.

| Crate | Responsibility | Must not |
|---|---|---|
| `collet-core` | Stable ids, units and quantities, expression parser and evaluator, error types | depend on anything in the workspace |
| `collet-doc` | The document model and its (de)serialisation to the native format | touch geometry or the kernel |
| `collet-naming` | Name types, grammar, name tables, queries, reference resolution | call a kernel directly (works on the neutral topology + history types) |
| `collet-sketch` | 2D entities, constraints, solver, profile extraction | know about 3D |
| `collet-drawing` | Drawing anchors: finding them in a projected view and reading dimensions (ADR-0058) | call a kernel directly |
| `collet-kernel-api` | `KernelAdapter`, capability flags, neutral history, mesh and topology types, conformance suite | contain kernel code |
| `collet-kernel-occt` | OCCT adapter + C++ shim | leak OCCT types |
| `collet-rebuild` | Evaluates the feature list into bodies with names; caches; exposes `ModelingApi` | mutate the document |
| `collet-features` | Built-in features written against `ModelingApi` | bypass `ModelingApi` |
| `collet-script` | Compiles and runs scripted features in the sandbox; binds `ModelingApi` | give scripts any other host access |
| `collet-commands` | Command registry, transactions, undo/redo, journal | hold UI state |
| `collet-vcs` | Versions, branches, restore, merge, compare; blob store | be visible to the UI as "git" |
| `collet-io`, `collet-slicer` | Exchange formats; slicer adapters | - |
| `collet-agent`, `collet-mcp` | Model providers, agent loop, tool layer, MCP exposure | change the document except through commands |
| `collet-plugin-host` | Plugin protocol, process supervision, job runner | - |
| `collet-app-core` | `Session`: owns document, rebuild state, selection, undo, jobs; view-models for panels | depend on egui or wgpu |
| `collet-ui`, `collet-viewport` | Rendering and input only | contain model logic |

## 3. Document model and native file format

### Model

```
Project
├─ manifest            name, format version, units, settings
├─ documents[]
│   ├─ Part            parameters, features (ordered), bodies metadata, materials
│   ├─ Assembly        (later) instances of documents + mates; references use the same Ref type
│   └─ Drawing         (later) views of documents + annotations attached by Ref
├─ scripts[]           TypeScript feature/tool packages, local or vendored
├─ imports[]           STEP, meshes, images: pointer files to the blob store
└─ studies[]           (later) materials, loads, boundary conditions, results by Ref
```

A **Part** is:

- `parameters`: an ordered table of named expressions with units (`width = 40 mm`,
  `pcd = flange_d - 15 mm`). Global parameters live in the project manifest and are visible to
  all parts.
- `features`: an ordered list. Each feature has a stable `FeatureId`, a `type`
  (`builtin/extrude` or `script/<package>/<name>@<version>`), a user name, a `suppressed` flag,
  a `definition` (a JSON object validated by the type's schema, whose values are literals,
  expressions or references) and nothing else. Sketches are features whose definition holds
  entities, constraints and dimensions.
- A rollback position (part of the working state, not of the saved definition).

**Ids.** `FeatureId`, sketch entity ids, parameter ids and body ids are short random strings
minted once (`f_7kq2m9xa`), never reused and never ordered. Two branches can add features
independently without colliding, and no code may compare ids to learn creation order.
User-visible names (`Extrude1`) are labels and can change freely.

**Bodies.** A body's identity is `(creating feature, lineage slot)`, not its display name. When
a feature splits a body, slots are assigned by face-name lineage (the piece that keeps most of
the original's names keeps the slot). Materials, colours and later loads attach to that identity.

**Values.** Every dimension-like field is an expression string evaluated by `collet-core`:
`"10 mm"`, `"width / 2"`, `"30 deg"`, `"n_holes"`. Quantities carry dimensions (length, angle,
unitless, and later mass, force, pressure, temperature). Adding a length to an angle is an
evaluation error shown on the feature. Internal storage is millimetres and radians in `f64`.
Tolerances are explicit: a document `linear_tolerance` (default 1e-6 mm for comparisons in our
code), the kernel's own modelling tolerance reported by the adapter, and a per-export
tessellation tolerance.

**References.** See section 5. A feature definition never contains kernel indices or raw
coordinates as a selection.

### Files

A project is a folder, and that folder is a git repository (section 9).

```
my-project/
├─ project.json                    manifest: format, units, global parameters, document list
├─ parts/
│   └─ bracket/
│       ├─ part.json               parameters, feature order (list of ids), body metadata
│       └─ features/
│           ├─ f_7kq2m9xa.sketch.json
│           ├─ f_p03hz1vd.extrude.json
│           └─ f_m4c8y2ne.fillet.json
├─ scripts/
│   └─ hex-nut-pocket/
│       ├─ package.json            name, version, entry points, declared capabilities
│       └─ feature.ts
├─ imports/
│   └─ motor.step.ref              pointer: sha256, size, original name (Git LFS pointer format)
├─ .collet-meta/
│   └─ thumbnail.png               committed with each version
└─ .collet/                           git-ignored working data
    ├─ cache/                      B-rep and mesh cache, keyed by content hash
    ├─ blobs/                      content-addressed store for imports
    ├─ journal/                    command journal for crash recovery
    └─ slicer/                     files sent to the slicer
```

Why one file per feature: git's own line-based merge then works at feature granularity. Two
branches that edit different features merge cleanly even with plain `git merge`; only the feature
order list in `part.json` can conflict, and it is one id per line. Our own merge (section 9) works
on the parsed model and does better, but power users with plain git still get sensible results.

Format rules, enforced by the writer and tested by round-trip property tests:

- JSON, UTF-8, LF line endings, two-space indent, keys in a fixed schema order, one array element
  per line for entity lists, numbers written with the shortest round-trip representation.
- Writing a loaded project without changes produces byte-identical files.
- Every file carries `"format": <integer>`; the reader migrates older formats forward through a
  chain of single-step migrations and refuses newer ones with a clear message.
- Unknown feature types (a script that is not installed, a plugin feature) are preserved
  verbatim and shown as unresolved features; they are never dropped on save.
- Each JSON file has a published JSON Schema (generated by schemars), so external tools and
  agents can validate what they write.

Example, `f_m4c8y2ne.fillet.json`:

```json
{
  "format": 1,
  "id": "f_m4c8y2ne",
  "type": "builtin/fillet",
  "name": "Corner fillets",
  "definition": {
    "radius": "corner_r",
    "edges": [
      {"edge": {"between": ["f_p03hz1vd/side/e_a1", "f_p03hz1vd/side/e_a2"]}, "hint": [40, 0, 5]},
      {"query": {"filter": {"input": {"edges_between": [{"query": {"created_by": {"feature": "f_p03hz1vd", "kind": "face", "role": "side"}}}, {"query": {"created_by": {"feature": "f_p03hz1vd", "kind": "face", "role": "side"}}}]}, "where": {"parallel_to": "Z"}}}}
    ]
  }
}
```

JSON over TOML or a custom text format: the same JSON is the command parameter, the agent tool
input and the schema-validated file, so there is exactly one representation to learn, validate
and migrate; every language and every model reads and writes it reliably. The cost is no
comments; features have a `note` field instead.

**Cache.** `.collet/cache/` stores, per evaluated feature, the kernel's native serialisation of the
resulting bodies, the name tables and display meshes, keyed by a hash of (feature definition,
resolved inputs, upstream keys, kernel id and version, format version). It is never committed and
deleting it only costs a rebuild.

## 4. Command bus and undo

### Commands

A command is a named, schema-typed request: `{"command": "feature.create", "params": {...}}`.
The registry holds, per command: id, parameter schema, result schema, a description written for
both humans and models, the handler, and UI metadata (ribbon tab, icon, shortcut). The ribbon,
the command palette, shortcuts, the agent tool list, the MCP tool list, the CLI and the plugin
API are all generated from the registry.

Kinds of command:

- **Mutations** change the document (`feature.create`, `feature.edit`, `feature.delete`,
  `feature.reorder`, `feature.suppress`, `sketch.*`, `parameter.set`, `rollback.set`).
- **Queries** read state (`model.tree`, `model.topology`, `measure.*`, `view.snapshot`). They
  never change the document and are not recorded for undo.
- **Effects** act outside the document (`file.export`, `print.send_to_slicer`,
  `version.create`). They are recorded in the journal but are not undoable; the UI says so.

Rules:

- A handler receives the current document snapshot and returns a new snapshot plus a result, or
  an error. It has no other way to change state. Handlers never open dialogs and never read UI
  state; whatever the UI knows (the current selection, the active sketch) is passed as explicit
  parameters by the caller.
- Interactive tools (dragging a sketch point, a live-preview extrude) run against a *preview
  transaction* and emit one command when the user confirms. A drag is one undo step.

### State, transactions and undo

The document is an immutable value with structural sharing (`Arc` at the part and feature level).
A mutation produces a new root; unchanged features are shared.

```
Session
├─ committed: Arc<Document>          what is on screen and saved
├─ undo: Vec<UndoEntry>              { label, actor, before: Arc<Document>, after, commands[] }
├─ redo: Vec<UndoEntry>
└─ open transaction (optional)       { base, working: Arc<Document>, commands[], actor, label }
```

- **Transaction** = a group of commands applied to a working copy. `commit` pushes one
  `UndoEntry` and makes `working` the committed document; `abort` drops it. Nothing else can
  observe the working copy except the preview renderer.
- **Undo** swaps `committed` back to `before`. There are no inverse operations to get wrong: undo
  is exact by construction, and the test is a hash comparison of the document.
- **One agent turn = one transaction.** In "ask before applying" mode the transaction stays open
  while the agent works; the viewport shows the working copy's geometry as a preview with a diff
  against `committed`; Accept commits, Reject aborts. In auto-apply mode the transaction commits
  when the turn ends. Either way the turn is one undo step, labelled with the agent's summary.
- Only one transaction is open at a time. If the user edits by hand while an agent preview is
  pending, the app asks to accept or reject first (taking over mid-turn means Stop, then Accept
  what exists so far or Reject).
- Rebuild results are cached by content hash (section 3), so undo, redo, preview and switching
  branches reuse geometry instead of recomputing.

**Invariant U1:** for every mutation command and every document, `apply` then `undo` gives a
document whose canonical serialisation is byte-identical to the original. Property-tested.

**Invariant U2:** replaying a journal of commands on the same starting document gives the same
document. This is what makes crash recovery, tests and agent transcripts reproducible.

### Journal and crash recovery

Every committed transaction is appended to `.collet/journal/<session>.jsonl` (commands, actor,
label, document hash before and after) and fsynced. Auto-save writes a copy of the document to
`.collet/recovery/` after every change, never the project's files. After a crash, opening the
project offers that copy (ADR-0042). This is separate from versions (section 9): journal and
copy are local, short-lived and never committed.

## 5. Persistent naming

This is the part of the system most likely to be broken by a well-meaning change. Read the
invariants at the end before touching it. Evidence that the approach works on the chosen kernel:
`spikes/naming-spike/naming_spike.py` (passes; index-based references fail the same test), and
SolidCraft's implementation of the same idea passing the same scenario.

### The idea

A face is identified by **why it exists**, expressed in terms the user's model already has:
which feature made it, in what role, from which sketch entity or which earlier face. The kernel
tells us, for every operation, where each result face came from (its *history*). We never ask
"which face is near this point" to decide identity.

### Names

```rust
pub struct TopoName {            // identity of a face
    pub feature: FeatureId,      // the feature that created it
    pub role: Role,              // why it exists
    pub sources: Vec<Source>,    // what it was made from
    pub piece: Option<Piece>,    // only when a face was split into several
}
pub enum Role { Side, CapStart, CapEnd, Blend, Offset, Instance, Imported, Script(String) }
pub enum Source {
    SketchEntity(EntityId),      // an extrude side from sketch line e_a1
    Face(Box<TopoName>),         // an offset of a face, a pattern instance of a face
    Edge(Box<EdgeName>),         // a fillet face replaces an edge
    Index(u32),                  // imported geometry: position in the import, see below
}
pub struct EdgeName { pub faces: Vec<TopoName>, pub ordinal: Option<Ordinal> }   // the faces it separates
pub struct VertexName { pub faces: Vec<TopoName>, pub ordinal: Option<Ordinal> } // the faces that meet there
```

- **Faces** get role names. An extrude: one `Side` per profile sketch entity, `CapStart`,
  `CapEnd`. A revolve: one `Side` per entity, caps for partial revolves. A fillet: one `Blend`
  per filleted edge, named after that edge. A shell: `Offset` of each kept face. Scripted
  features declare roles through the API (`Script("pocket-floor")`).
- **Edges** are named by the set of faces they separate, **vertices** by the faces that meet.
  This needs no extra history from the kernel and survives anything that keeps the faces.
- **Text form.** Names have one canonical text form used in files, messages and the agent's
  view (`f_p03hz1vd/side/e_a1`, `f_m4c8y2ne/blend/(f_p03hz1vd/side/e_a1|f_p03hz1vd/side/e_a2)`).
  The grammar is in `collet-doc/src/names.rs`. Every token comes from a small alphabet (ids,
  fixed role words, script role names limited to `a-z0-9-`), so no escaping is needed. In memory
  a name is always the structured value. `parse(print(n)) == n` is property-tested, and no code
  outside that module inspects name text with string operations.

### Where names come from

Every kernel operation returns its result together with a kernel-neutral history
(section 7): for each result face, its origins among the operands and how it changed (kept,
modified, split, merged, generated). `collet-naming` turns that into a **name table** for each body
after each feature:

| History says | Name |
|---|---|
| generated from profile edge *e* by a sweep | `(feature, Side, [SketchEntity(e)])` |
| start or end cap | `(feature, CapStart/CapEnd, [])` |
| kept or modified face of an input body | the name it had |
| generated from input edge *E* (fillet, chamfer) | `(feature, Blend, [Edge(name of E)])` |
| offset of input face *F* | `(feature, Offset, [Face(name of F)])` |
| face of a tool body that survives a boolean | the name the tool's own feature gave it |
| copy *k* of a face by a pattern or mirror | `(feature, Instance, [Face(name), Index(k)])` |
| replaces input vertex *V* (corner patch of a blend) | `(feature, Blend, [Face(F1), Face(F2), ...])`, the faces that met at *V* |
| merged from several faces | keeps the name given by the earliest feature in the part's order (ties: the smaller name); the others become former names that still find the face |
| one face split into several | all keep the base name; each gets a `piece` qualifier |

**Split pieces** are told apart by the names of neighbouring faces that the other pieces lack
(the piece of the top face bounded by the slot's left wall), which survives the splitting feature
moving or resizing. If neighbours cannot tell pieces apart, the ordinal comes from the feature's
own definition (order along the sweep direction, order of the generating entity's parameter;
not implemented yet). **The kernel's enumeration order is never used for identity.** If no
feature-defined order exists, the pieces share the name and a reference to it resolves as a
set. Qualifying is all or nothing within one face: if one piece has no neighbour of its own,
none is qualified, so the plain name never quietly means "the piece that was left over".

A merged face keeps the oldest name rather than "the name of the face it mostly continues":
the larger face can change with a dimension, and a name must not depend on sizes (N1). The
choice uses only the part's feature order and the names themselves.

Each name table also remembers **former names**: for a face that was merged away or split, the
faces that continue it now. Former names are carried through later operations, so a reference
stored before a merge still finds the merged face ten features later.

**Imported bodies** have no history. Faces are named by position in the import
(`(feature, Imported, [Index(k)])`) and marked unverified; re-importing a changed file re-matches
by geometry once, explicitly, and reports what it could not match.

**Operations without history.** An adapter declares, per operation, whether it reports exact
history. If it does not, the rebuild engine derives a history by exact geometric coincidence
(same underlying surface and overlapping region), marks the resulting names unverified, and the
feature shows a notice. Unverified names are counted in tests, and the count for the default
kernel only goes down.

### References and queries

A feature definition refers to geometry in one of two ways:

```rust
pub enum Selection {
    Ref { name: AnyName, hint: Option<Hint> },   // one specific face, edge or vertex
    Query(Query),                                // a rule that yields a set
}
pub enum Query {
    CreatedBy { feature: FeatureId, kind: EntityKind, role: Option<Role> },
    EdgesOf(Box<Selection>), FacesAdjacentTo(Box<Selection>), EdgesBetween(Box<Selection>, Box<Selection>),
    TangentChain(Box<Selection>), LoopOf(Box<Selection>),
    Filter { input: Box<Query>, filter: GeomFilter },   // plane/cylinder, parallel to, radius ==, convex/concave
    Union(Vec<Query>), Intersect(Vec<Query>), Subtract(Box<Query>, Box<Query>),
}
```

The types and their JSON form (`{"face": "..."}`, `{"edge": {"between": [...]}}`,
`{"query": {...}}`) are in `collet-doc/src/selection.rs`; reading is strict, so a definition
cannot smuggle in an index or a "nearest" rule.

- A click in the viewport becomes a `Ref`: the picked kernel face is looked up in the name table
  at once and the name is stored. `hint` (a point, and the surface type) is kept only to explain
  a lost reference to the user and to break ties between split pieces. It never selects a body or
  a face on its own.
- A **query** stores intent. "Add a 1 mm chamfer to the edges of this face" is stored as
  `EdgesOf(Ref(face))`, so when an upstream edit gives that face a fifth edge, the chamfer
  follows. The agent and scripts are steered toward queries; the property panel shows a query as
  a readable rule with its current matches highlighted.
- `GeomFilter` is evaluated on exact kernel geometry, never on meshes.

### Resolution

At rebuild, each selection is resolved against the name table of the body state just before the
feature. The outcome is one of:

| Outcome | Meaning | Result |
|---|---|---|
| `Exact` | the name exists | that entity |
| `Alias` | the face was merged into another | the merged face, with a note |
| `Split` | the name now stands for several entities (pieces of a split face, or entities nothing in the model tells apart) | consumers that take sets (fillet, chamfer, shell) get all of them; consumers that need one (sketch plane, axis) take the piece containing the hint, with a warning |
| `Suspended` | the creating feature is suppressed or after the rollback bar | the reference waits; the dependent feature is suspended, not in error |
| `Lost` | nothing in the body descends from that name | the selection contributes nothing, the feature reports which reference was lost; a feature with nothing left is in error and passes its input through unchanged |

A name stands for every face that has it and every face that continues one that had it, so a
reference never narrows quietly when one of two like-named faces is merged away. An edge or
vertex name that no longer exists exactly resolves to the edges (vertices) that lie on what
continues each of its faces and on nothing else; an edge that a fillet replaced is `Lost`.

A reference to a **piece** (`f_a/cap-end~[f_b/side/e_1]`) means "the piece of that face which
touches these neighbours". If the exact qualifier is gone (the neighbours changed upstream),
the pieces of the same face that still touch at least one stored neighbour continue it
(`Alias` for one, `Split` for several). If none does, the reference is `Lost`. The unsplit face
is never returned for a piece: it is what the piece came from, not what continues it.

There is no "nearest entity" outcome. A lost reference is repaired by the user or the agent
through an explicit re-pick, which is a normal command. Repair UI: the tree badge opens the
feature with the lost reference highlighted at its last known location (from the hint).

### Limits, stated honestly

- Names are only as good as the history the kernel reports. OCCT is good here; local operations
  followed by face unification need care (the adapter composes both histories).
- Two kernels produce different topology for the same model (section 7), so piece qualifiers and
  some generated faces can differ between kernels. Role names do not.
- Edits that change what a feature *is* (deleting the sketch line an extrude side came from and
  drawing a new one) create a new entity id and therefore a lost reference. That is correct: the
  user removed the thing. Sketch editing tools preserve entity ids whenever an entity is modified
  rather than replaced (trim keeps the id of the larger remaining piece, and so on).
- Sketch entity ids are the anchor of the whole scheme. Anything that renumbers them breaks
  every downstream reference.

### Invariants (guarded by tests)

- **N1** Names are derived only from feature ids, roles, sketch entity ids, other names and
  feature-defined ordinals. Never from kernel indices, enumeration order, coordinates or hashes
  of geometry. *Test: the naming corpus is rebuilt with the adapter's face order shuffled and all
  names must be unchanged.*
- **N2** Resolution never returns an entity that does not descend from the stored name. For a
  piece name this is about the face the piece belongs to; the qualifier chooses among that
  face's pieces. *Test: property test over random sequences of keep, drop, split, merge and
  new faces (`collet-naming/tests/resolve.rs`); every non-`Lost` result is checked against
  recorded lineage.*
- **N3** Rebuilding an unchanged document gives identical name tables. *Test: corpus.*
- **N4** A dimension-only edit (no topology change) leaves every reference `Exact`. *Test:
  corpus under parameter sweeps.*
- **N5** Name text round-trips, and files store names only in canonical text. *Property test.*
- **N6** The count of unverified names and of `Lost` outcomes in the corpus is recorded and may
  only go down. *Ratchet file.*

## 6. Sketch constraint solver

A sketch is a set of entities (points, lines, arcs, circles, ellipses and splines later), each
with a stable id and a construction flag; constraints between them; and driving dimensions whose
values are expressions. References to model geometry (a projected edge, the sketch plane) are
`Selection`s like anywhere else.

Solver design (own crate, `collet-sketch`; see ADR-0006 for why we do not embed PlaneGCS,
SolveSpace or another project's solver):

- **Unknowns**: point coordinates and circle radii. **Equations**: one or more residuals per
  constraint, with exact partial derivatives from forward-mode automatic differentiation
  (as built; checked against finite differences).
- **Solve**: Levenberg–Marquardt, starting from the current positions. (As built: dense
  matrices and no dogleg fallback; neither has been needed yet.) Large dimension changes are applied in steps so the sketch follows
  continuously instead of jumping to a different valid configuration, and a solution that flips
  the orientation of any constrained triple of points relative to the previous solution is
  rejected and retried with smaller steps. (As built: equations with two sides keep the side
  the sketch starts on, and a solution that reverses a line is retried in steps; the general
  triple test is not built.)
- **Decomposition**: the constraint graph is split into connected components solved separately,
  so a large sketch stays fast and a failure is local.
- **Diagnosis** (the SolidWorks-style status): rank-revealing QR of the Jacobian gives the
  degrees of freedom. Each entity is classified by projecting the null space onto its unknowns:
  fully defined (black), under-defined (blue) with its free directions available for dragging,
  over-defined (red) and conflicting (yellow). Redundant and conflicting constraints are
  identified by adding constraints one at a time to the rank computation and reported by id, so
  the UI can say *which* dimension to remove.
- **Dragging**: a temporary soft constraint pulls the dragged point toward the cursor while all
  real constraints stay hard; only the affected component is re-solved per frame.
- **Determinism**: fixed iteration order, no parallel reductions, tolerances explicit. The same
  sketch solves to the same numbers on every run on a platform.
- **Profiles**: closed regions are extracted with exact arithmetic on the solved curves; a
  profile is identified by the set of entity ids on its outer loop, so a feature's profile
  selection follows dimension edits.

MVP constraint set: coincident, horizontal, vertical, parallel, perpendicular, collinear, tangent, equal,
concentric, midpoint, symmetric, fix, point-on-curve; dimensions: linear (aligned, horizontal,
vertical), angular, radius, diameter. Editing tools (trim, extend, offset, mirror, fillet,
chamfer) are commands that rewrite entities and constraints, and they preserve entity ids where
an entity survives.

## 7. Kernel adapter interface

The adapter is the only code that sees a concrete kernel. Everything above it works with opaque
handles, neutral topology descriptions and neutral history.

```rust
pub trait KernelAdapter: Send {
    fn info(&self) -> KernelInfo;                       // id, version, modelling tolerance
    fn capabilities(&self) -> &Capabilities;

    // construction (profiles are neutral: loops of line/arc/circle/spline segments with entity tags)
    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent, draft: Option<Angle>) -> KResult<OpOutput>;
    fn revolve(&mut self, profile: &Profile, plane: &Plane, axis: &Axis, angle: Angle) -> KResult<OpOutput>;
    fn sweep(&mut self, profile: &Profile, plane: &Plane, path: &Path3, opts: &SweepOpts) -> KResult<OpOutput>;
    fn loft(&mut self, sections: &[Section], opts: &LoftOpts) -> KResult<OpOutput>;
    // combination and modification (bodies and entities are handles valid for this adapter)
    fn boolean(&mut self, op: BoolOp, target: BodyId, tools: &[BodyId]) -> KResult<OpOutput>;
    fn fillet(&mut self, body: BodyId, edges: &[(EdgeId, Length)]) -> KResult<OpOutput>;
    fn chamfer(&mut self, body: BodyId, edges: &[(EdgeId, ChamferSpec)]) -> KResult<OpOutput>;
    fn shell(&mut self, body: BodyId, open: &[FaceId], thickness: Length) -> KResult<OpOutput>;
    fn draft(&mut self, body: BodyId, faces: &[FaceId], neutral: &Plane, angle: Angle) -> KResult<OpOutput>;
    fn move_faces(&mut self, body: BodyId, faces: &[FaceId], motion: &FaceMotion) -> KResult<OpOutput>;
    fn delete_faces(&mut self, body: BodyId, faces: &[FaceId], heal: bool) -> KResult<OpOutput>;
    fn transform(&mut self, body: BodyId, t: &Transform, copy: bool) -> KResult<OpOutput>;
    fn split(&mut self, body: BodyId, tool: &SplitTool) -> KResult<OpOutput>;
    fn thicken(&mut self, sheet: BodyId, thickness: Length) -> KResult<OpOutput>;

    // interrogation
    fn topology(&self, body: BodyId) -> KResult<Topology>;         // faces, edges, vertices, adjacency, surface and curve classes with parameters
    fn tessellate(&self, body: BodyId, tol: &TessTol) -> KResult<Mesh>;   // triangles tagged with FaceId, edge polylines tagged with EdgeId
    fn mass_properties(&self, body: BodyId) -> KResult<MassProps>;
    fn check(&self, body: BodyId) -> KResult<Validity>;
    fn distance(&self, a: EntityRef, b: EntityRef) -> KResult<Distance>;
    fn interference(&self, a: BodyId, b: BodyId) -> KResult<Interference>;
    fn section(&self, body: BodyId, plane: &Plane) -> KResult<Vec<Curve3>>;

    // exchange and persistence
    fn import(&mut self, format: ExchangeFormat, bytes: &[u8]) -> KResult<Vec<OpOutput>>;
    fn export(&self, format: ExchangeFormat, bodies: &[BodyId], opts: &ExportOpts) -> KResult<Vec<u8>>;
    fn save_native(&self, body: BodyId) -> KResult<Vec<u8>>;        // for the cache only
    fn load_native(&mut self, bytes: &[u8]) -> KResult<BodyId>;
    fn release(&mut self, body: BodyId);
}

pub struct OpOutput { pub bodies: Vec<BodyId>, pub history: History, pub warnings: Vec<KWarning> }

pub struct History {                                   // kernel-neutral, per result body
    pub faces: Vec<FaceHistory>,                       // one per result face, indexed by FaceId
    pub level: HistoryLevel,                           // Exact | Derived | None
}
pub struct FaceHistory { pub origins: Vec<Origin>, pub change: Change }
pub enum Origin {
    InputFace { operand: u32, face: FaceId },
    ProfileSegment { tag: EntityTag },                 // the sketch entity a swept face came from
    Cap { end: CapEnd },
    InputEdge { operand: u32, edge: EdgeId },          // blend faces
    InputVertex { operand: u32, vertex: VertexId },    // corner patches
    OffsetOf { operand: u32, face: FaceId },
}
pub enum Change { Kept, Modified, Split, Merged, Generated }
```

`BodyId`, `FaceId`, `EdgeId` and `VertexId` are valid only for one body state inside one adapter
instance. They never reach the document or the file format; `collet-naming` converts between them
and names.

### Capability flags

```rust
pub struct Capabilities {
    pub ops: BTreeMap<Op, OpSupport>,       // Op::Sweep => { supported, history: Exact, limits: "path must be G1" }
    pub exchange: BTreeMap<ExchangeFormat, Direction>,   // STEP AP242: import+export, IGES: ...
    pub analytic_surfaces: bool,            // keeps planes, cylinders, cones, spheres, tori as such
    pub exact_mass_properties: bool,
    pub cancellable: bool,
    pub threading: Threading,               // SingleThread | PerBody | Reentrant
}
```

The feature registry declares which ops each feature needs. From the two tables the app derives,
without trying anything: which ribbon buttons are enabled, which agent tools are offered (the
tool list sent to the model is filtered by capability, and `model.capabilities` is a query the
agent can call), and which script API calls throw `Unsupported`. A feature already in the tree
whose op the active kernel lacks is shown as unsupported and passes its input through.

### Conformance suite

`collet-kernel-api::conformance` is a library of tests generic over `KernelAdapter`. An adapter
crate instantiates it in one line. Tiers, each case with a closed-form or invariant answer:

1. primitives and sweeps (volume, area, face classes, validity)
2. booleans, including coincident faces, tangencies and through-all cases
3. blends, shell, draft, direct edits
4. **history**: for each op the adapter claims `Exact` history for, the reported origins are
   checked against the construction (every side face names its profile segment, every blend its
   edge, every kept face its input)
5. exchange: STEP out and in again within tolerance, and against stored reference files
6. tessellation: watertight, oriented, within tolerance, triangles tagged
7. robustness: invalid input returns an error, never a crash; cancellation works if claimed
8. determinism: the same operation twice gives the same topology description

An adapter passes when every case for every capability it claims passes. Claiming less is
allowed; claiming and failing is not. The benchmark spike cases are the seed of tiers 1–3.

### Limits of kernel-neutral storage

Stated in full in [research/kernels.md](research/kernels.md): same model, different topology;
role names portable, piece qualifiers not; capabilities differ. Consequences in the design:

- The part records `{kernel, version}` of its last successful rebuild.
- Opening a part with a different kernel runs a **migration rebuild**: every reference is
  resolved, outcomes are compared with the stored ones, and a report lists references that
  changed class. Nothing is saved until the user accepts.
- The cache key includes the kernel id and version, so caches never mix.
- Tests run the naming corpus on every adapter and report, per adapter, how many references are
  exact. Differences between adapters are data, not failures.

## 8. Scripting: custom features and tools

### Language: TypeScript

| Criterion | TypeScript on QuickJS | Python | Lua / Luau | Rhai | Custom DSL | WASM component |
|---|---|---|---|---|---|---|
| How well models write it | Excellent | Excellent | Good | Weak | None without training | Depends on source language |
| Typed parameter declarations | Types and literal objects, native | Decorators, weaker | Luau types | No | By design | Via WIT |
| Sandboxing | Engine has no I/O unless we add it; memory and step limits | Not possible in-process for CPython; a WASM CPython is heavy | Good | Good | Good | Excellent |
| Determinism | Good once time, randomness and locale are removed and math is routed to a fixed library | Hard (hash seeds, C extensions) | Good | Good | Good | Excellent |
| Speed for orchestration | Ample | Ample | Ample | Slow | - | Ample |
| Debugging | Source maps, stack traces, familiar tools | Good | Fair | Fair | Must be built | Poor for edit-and-run |
| Edit and re-run instantly in the app | Yes | Yes | Yes | Yes | Yes | No, needs a compile toolchain |

TypeScript wins on the two criteria that matter most here: models write it fluently, with type
definitions to steer them, and an embedded JS engine is a sandbox by construction. Python is
what CadQuery users expect, and is the right language for *plugins* (section 13), but it cannot
be made safe for scripts shared by strangers. A DSL would repeat FeatureScript's and KCL's cost.

### A scripted feature

```ts
import { defineFeature, length, select, enumOf, q } from "collet";

export default defineFeature({
  id: "hex-nut-pocket",
  name: "Hex nut pocket",
  group: "Fasteners",
  params: {
    face:   select.face({ label: "Face", filter: "planar" }),
    at:     select.point({ label: "Position", on: "face" }),
    thread: enumOf(["M3", "M4", "M5", "M6"], { default: "M4", label: "Thread" }),
    depth:  length({ default: "3.2 mm", min: "0.5 mm", label: "Depth" }),
    clearance: length({ default: "0.15 mm", min: "0 mm", max: "1 mm" }),
  },
  build(ctx, p) {
    const acrossFlats = NUT_AF[p.thread] + 2 * p.clearance.mm;
    const sk = ctx.sketch(p.face, { origin: p.at });
    const hex = sk.polygon({ sides: 6, acrossFlats, id: "hex" });
    const pocket = ctx.extrude(sk.profile(hex), { depth: p.depth, direction: "into", op: "cut" });
    pocket.nameFaces({ cap: "floor", side: (seg) => `wall-${seg.index}` });   // roles for downstream references
    return pocket;
  },
});
```

- `params` is the single declaration. From it the host derives the JSON Schema of the feature's
  `definition`, the property panel (labels, units, limits, selection boxes with filters, live
  preview), validation, and the agent tool `feature_hex_nut_pocket` with the same schema and the
  description from the script. Nothing is declared twice.
- `build` runs inside the rebuild, receives resolved parameters (quantities with units,
  selections already resolved to handles) and calls the modelling API. It cannot read or write
  anything else.
- A script may also export **tools**: functions with declared inputs that run as a command
  outside the rebuild (a measuring tool, a generator that inserts several features). Tools are
  commands too and can only act through the command bus.

### The modelling API is the same one the built-ins use

`ModelingApi` (Rust trait in `collet-rebuild`) is what a feature's `build` sees: sketch
construction, the kernel operations of section 7 with naming handled for it, queries over named
topology, measurement, and declaring result names. Built-in features in `collet-features` are Rust
implementations against this trait; the script host binds the same trait to JavaScript. A
built-in cannot reach the kernel adapter directly (enforced by crate visibility), so anything a
built-in needs is automatically available to scripts. Selected built-ins (hole wizard, patterns)
are shipped as TypeScript in a standard library to prove the API on real features.

`ModelingApi` is also the only way a feature reads anything from outside its own definition:
expression values, other features' sketches, whether a referenced feature is present. The
rebuild cache records every such read with its answer and reuses a feature's result only while
all the answers are unchanged. A feature therefore rebuilds when a parameter it uses changes,
and not when an unrelated one does.

Each feature ends in one of six states: built; error (the bodies pass through unchanged and
later features still build); waiting (something it needs is suppressed, failed, later in the
order or behind the rollback bar); suppressed; rolled back; unknown type (a script that is not
installed: kept and skipped).

### Runtime and sandbox

- **Compile**: TypeScript is type-stripped to JavaScript in-process (`oxc`), with source maps.
  No type checking at run time; the editor shows syntax errors from the parser and run-time
  errors mapped back to source lines. Full type checking is available to users through any
  editor with the shipped `collet.d.ts`.
- **Engine**: QuickJS-ng via `rquickjs`, one fresh instance per feature evaluation. Chosen for
  size, start-up time and embeddability. The engine sits behind a `ScriptEngine` trait.
- **Host surface**: the script sees exactly one module, `collet`. There is no `fetch`, file
  system, process, timers, `eval` of host code, dynamic import from outside the package, or
  shared global state between evaluations.
- **Determinism**: `Date`, `Math.random`, `Intl` and locale-dependent methods are removed or
  replaced (a seeded generator is available as `ctx.random(seed)`). `Math.sin` and the other
  transcendental functions are bound to a pure-Rust implementation (`libm`) so results do not
  depend on the platform's C library. Object iteration order is already defined by the language.
- **Limits**: a memory cap and a step budget counted by the engine's interrupt hook (a count,
  not wall-clock time, so the limit itself is deterministic), plus a cap on kernel calls and on
  recursion depth. Exceeding a limit is a feature error.
- **Values across the boundary** are handles and plain data. Scripts never hold kernel pointers.
  This makes the API a narrow, serialisable set of host calls, which is what allows the
  hardening step below without changing any script.
- **Trust levels**: scripts in the project are *local*. Scripts installed from a registry are
  *third-party* and are shown with their declared capabilities before first use. All of them
  run the same way: QuickJS is a C engine and has had memory-safety bugs, so it is compiled to
  WebAssembly and run inside wasmtime, where a bug cannot reach the process
  ([ADR-0065](decisions/0065-scripts-in-webassembly.md)). The host-call design above is what
  made that a transport change.

### Editor, errors, packaging

- In-app editor: file list, syntax highlighting, diagnostics panel with file/line/column, "Run on
  test inputs", and the generated property panel beside the code. Saving re-registers the feature
  and rebuilds its instances.
- Errors raised in `build` become feature errors with the script stack mapped to source. The
  agent sees the same error text and locations through `script_run`.
- A package is a folder: `package.json` (`name`, `version`, `kind`, licence, `features`)
  plus sources. Projects vendor the packages they use under `scripts/` so a project is
  self-contained and reproducible; a feature records `script/<package>/<id>@<version>`.
- Sharing: a registry is static files with hashes, read from a folder (such as a git checkout)
  or over HTTPS. Install copies a package into the project and records its hash; it runs once
  the person allows it on their computer
  ([ADR-0066](decisions/0066-packages-from-a-registry.md)). No central service is required.

## 9. Versioning and storage

### Git underneath, through libgit2

A project folder is a git repository created and driven by the app. Users never see git terms;
power users can use plain git on the same folder, and push to GitHub or GitLab works.

Why git: a mature content-addressed store with history, branches and merges, universal hosting
and tooling, and our file format is text designed for it. Alternatives considered (ADR-0008): a
custom content-addressed store (reinvents git, loses hosting and tools), Jujutsu's `jj-lib`
(0.47; attractive operation log and first-class conflicts, but an explicitly experimental API),
Pijul and Fossil (no ecosystem). Why libgit2 and not gitoxide: `gix` (0.90) still documents gaps
on the write and network side (push in particular), while libgit2 has complete commit, branch,
merge, fetch and push with credential callbacks today. `collet-vcs` hides the choice behind a
`VersionStore` trait so `gix` can replace it later.

### User model, mapped to git

| In the app | Underneath |
|---|---|
| Project | Repository |
| Working state (auto-saved) | Working tree. Not a commit |
| History entry | A commit on the current branch. Created for **every committed manual edit** (one per undo step, as in Onshape's microversions), for each agent turn as a whole (author: the agent, committer: the user), and for each named version |
| Named version (`v1`) with message, author and thumbnail | An annotated tag on a commit; the thumbnail is `.collet-meta/thumbnail.png` in that commit |
| Branch ("Variant: lighter flange") | A git branch |
| Restore a version | A new commit whose tree equals the old one. History is never rewritten |
| Compare | Two trees loaded as two documents |
| Sync | fetch and push to a remote |

Attribution: commits carry an `Actor` trailer (`user`, `agent:<provider>/<model>`,
`plugin:<id>`) and, for agent turns, the turn summary as the subject line ("agent: add 4× M5
clearance holes on 45 mm PCD") and the prompt and tool-call digest in the body. The history
panel reads these; rolling back an agent change is restore-to-before or a revert of that commit.

Granularity (the owner's decision, 2026-11-13): manual work is recorded Onshape-style, one history
entry per committed edit, where "edit" is one undo step (a confirmed feature dialog, a finished
drag, a parameter change), never an intermediate preview state. An agent turn is one entry
however many commands it ran. Commits are written by a background task after the transaction
commits, so the UI never waits for git; the history panel groups consecutive manual entries by
default and expands them on request. Auto-save and the journal stay separate and never commit.

### Feature-level merge

Merging a branch does not rely on git's text merge. `collet-vcs` loads three documents (base, ours,
theirs) and merges the model:

- Features are matched by id. Added on one side: taken. Deleted on one side and unchanged on the
  other: deleted. Changed on one side only: taken. Changed on both: merged field by field in the
  definition; the same field changed to different values is a **conflict**.
- Feature order: a three-way merge of the id sequence; incompatible moves are a conflict.
- Parameters: by id, same rules.
- Sketches: entities, constraints and dimensions by id, same rules.
- Then the merged document is **rebuilt**. References that become `Lost`, features that fail and
  sketches that become over-defined are reported as semantic conflicts even when the data merge
  was clean.

Conflicts are presented per feature: "Fillet1 radius: 2 mm (this branch) or 3 mm (other)", with a
preview of each choice. The result is committed as a merge commit only when the user accepts.

### Compare

`version.compare(a, b)` returns a structured diff (features added, removed, changed with
field-level before/after, parameter changes, reorderings) and builds both versions through the
cache. The viewport shows an overlay: unchanged in grey, removed material in red, added in green,
computed as boolean differences of matching bodies by body identity. The same diff object is what
the agent receives from the `version_compare` tool and what the Accept/Reject preview of an agent
turn uses, so there is one diff implementation.

### Large binaries

Imported STEP files, meshes and later analysis results are stored as content-addressed blobs in
`.collet/blobs/<sha256>` and referenced by small pointer files in the tree, written in the Git LFS
pointer format. Locally nothing else is needed. For sync, a project with blobs uses Git LFS on
the remote; the MVP shells out to an installed `git-lfs` for transfer and says so if it is
missing, and a built-in LFS client is a later item. Derived data (caches, solver results that can
be regenerated) is never versioned; results the user wants to keep are attached to a version as
blobs.

### Auto-save and recovery

Covered in section 4: working-tree auto-save plus a command journal, both outside history.

## 10. Slicer adapter

Design and flow are in [research/orcaslicer.md](research/orcaslicer.md). In the architecture it
is three small pieces: the 3MF writer in `collet-io` (model 3MF, stable body order and names keyed
by body identity), the `SlicerAdapter` trait with an OrcaSlicer implementation in `collet-slicer`,
and three commands (`print.send_to_slicer`, `print.update_slicer_file`, `print.slicers`) that the
ribbon and the agent share. Integration is process and file level only.

## 11. Agent

### Shape

```
chat panel ── AgentSession ── ModelProvider (Anthropic | OpenAI-compatible | Ollama)
                  │
                  ├─ ToolLayer ── command bus (transaction of this turn)
                  │            └─ queries, snapshots, script runner
                  └─ transcript store (.collet/agent/, local)
collet-mcp: the same ToolLayer served over MCP (stdio), for external agents such as Claude Code
```

- `ModelProvider` is a trait: `stream(request) -> events` with messages, tool definitions and
  tool results in a provider-neutral form. The Anthropic provider speaks the Messages API over
  raw HTTP with streaming (there is no official Rust SDK). The OpenAI-compatible provider covers
  OpenAI and local servers (Ollama, LM Studio). API keys are stored in the OS keychain, entered
  in settings, and never written to project files, logs or transcripts.
- Default model: `claude-opus-5-5`, with adaptive thinking and effort set explicitly. Provider
  details that the implementation must respect (from the current API documentation): thinking
  cannot be disabled on this model; forced tool choice is not available, so tools use
  `strict: true` and the prompt steers; several tool calls can arrive in one assistant message
  and all their results go back in one user message; thinking blocks must be passed back
  unchanged and history must be append-only; a `refusal` stop reason must be handled; and prompt
  caching depends on a stable prefix, so the tool list and system prompt are byte-stable within a
  session and volatile context (selection, tree state) is sent in the latest message only.
- The **ToolLayer** is a thin, generated layer over the command registry: each tool is a command
  or a query with its JSON Schema. Tool results are compact, structured JSON designed for a
  model to read (ids, names, numbers, short messages), never raw dumps.

### Loop

Plan → act → verify → report, with the plan visible in the panel:

1. **Context**: the system prompt (role, modelling rules, units, the verify discipline) and a
   state digest: feature tree summary, parameters, rebuild errors, current selection as names.
2. **Plan**: the model states its plan (shown as a checklist; updated through `plan_update`).
3. **Act**: tool calls run inside this turn's transaction. Each call and result is shown in the
   tool log. Mutations rebuild; errors come back as tool errors with the feature and reason.
4. **Verify**: the system prompt requires, before reporting, a clean rebuild, a numeric check
   (`measure`, `mass_properties` against values the model computed from the request) and, for
   shape questions numbers cannot answer, a `view_snapshot`. The loop adds a reminder if the model
   tries to finish with rebuild errors outstanding.
5. **Report**: a short summary, which becomes the undo label and the history entry.

Design-intent rules in the system prompt: create named parameters for every dimension the user
gave, reference them in features, constrain sketches fully, prefer queries to explicit picks,
never hard-code a number that another number determines.

Modes: **ask before applying** (transaction stays open; preview + diff; Accept or Reject) and
**auto-apply** (commit at end of turn). **Stop** cancels the model stream and any running
rebuild, then offers to keep or discard what was done so far. Effects (export, send to slicer,
create version, installing a script) always ask in "ask" mode and are listed as such.

Long sessions: server-side compaction where the provider supports it; otherwise the session
summarises earlier turns into the state digest. The document itself is always re-read through
tools, so the agent never depends on stale memory of the model.

### Tool set (MVP)

All inputs and outputs are JSON; lengths accept expressions with units. `sel` means a
`Selection` (name or query) as in section 5.

| Tool | Input (main fields) | Returns |
|---|---|---|
| `model_tree` | `part?`, `detail: summary\|full` | features in order: id, type, name, status, error; rollback position |
| `feature_get` | `id` | the feature's definition and resolved references with outcomes |
| `parameters_get` / `parameters_set` | - / `{name: expression}` map, `create?` | table with values and units / changed, features rebuilt, errors |
| `selection_get` | - | what the user has selected, as names with type and key geometry |
| `topology_query` | `sel` or `body`, `fields` | matching entities: name, type, surface class and parameters, a point, adjacency on request |
| `feature_create` | `type`, `definition`, `name?`, `after?` | id, rebuild status, new face-name summary |
| `feature_edit` / `feature_delete` / `feature_reorder` / `feature_suppress` | `id`, ... | rebuild status, affected dependents |
| `sketch_create` | `plane: sel \| "XY"...`, `name?` | sketch id |
| `sketch_edit` | `sketch`, `ops: [add entity \| constrain \| dimension \| delete \| modify]` | created ids, degrees of freedom, per-entity status, conflicts |
| `sketch_get` | `sketch` | entities, constraints, dimensions, status |
| `rebuild` | `from?` | per-feature status and timing, errors |
| `measure` | `kind: distance\|angle\|length\|area\|bbox`, `a`, `b?` | values with units |
| `mass_properties` | `bodies?`, `density?` | volume, area, mass, centre of mass, inertia, bounding box |
| `check` | `kind: validity\|interference\|capabilities`, `bodies?` | issues or overlaps with volumes |
| `view_snapshot` | `view: iso\|front\|...\|camera`, `size`, `highlight?: sel`, `section?` | PNG image |
| `export` | `format`, `bodies?`, `path`, `tolerance?` | path, size, watertightness for meshes |
| `print_send_to_slicer` | `bodies?`, `mode` | file path, slicer state, reload hint |
| `version_create` / `version_list` / `version_restore` / `branch_create` / `version_compare` | name, message / - / ref / name, from / a, b | history entries or structured diff |
| `script_write` | `package`, `path`, `source` | compile diagnostics |
| `script_run` | `package`, `feature`, `test_inputs` | result summary or error with source location |
| `plan_update` | `steps[]` with status | - |
| `feature_<script id>` | generated per scripted feature from its `params` | same as `feature_create` |

`feature_create` takes `type` + `definition` rather than one tool per built-in so the tool list
stays small and cache-stable; each feature type's schema is retrievable with
`feature_schema {type}` and the common ones are summarised in the system prompt. Scripted
features get their own tools because they are few and their descriptions matter.

The MCP server exposes the same tools. Bridged to a running app, an MCP session is an agent
actor like the built-in one: same transaction, preview and attribution rules
(`agent:mcp/<client name>`).

## 12. Threads and processes

| Where | What runs there |
|---|---|
| UI thread | egui frame, input, drawing. Never blocks on model work; reads immutable snapshots |
| Session thread | Owns `Session`. Executes commands one at a time from a queue. Publishes new snapshots |
| Rebuild worker | Evaluates features in order with cancellation checks between kernel calls. A new edit cancels the running rebuild and restarts from the first changed feature |
| Kernel thread(s) | The adapter lives on its own thread (OCCT is driven from one thread per adapter instance); tessellation of finished bodies runs on a small pool when the adapter's `threading` allows |
| Tokio runtime | Agent HTTP streams, MCP server, plugin IPC, file watching |
| Script engine | Runs on the rebuild worker, one context per evaluation |
| Child processes | Plugins, solver jobs, slicers |

- Data crossing threads is immutable snapshots (`Arc<Document>`, `Arc<RebuildState>`) and
  messages. There is no shared mutable document.
- The viewport renders the last complete `RebuildState`; while a rebuild runs, features past the
  first changed one are drawn dimmed.
- **Kernel isolation.** The adapter trait is handle-based and every argument and result is plain
  data, so an adapter can be hosted in a child process without changing callers. The MVP runs
  OCCT in-process with exceptions caught in the shim. If native crashes turn out to matter, the
  out-of-process host is an adapter wrapper, not a redesign (roadmap, phase 3).

## 13. Plugins

### Scripts versus plugins

| | Script | Plugin |
|---|---|---|
| Purpose | A new feature type or small tool | A new capability: solver, analysis, importer, panel, overlay |
| Runs | In-process, in the sandbox, during rebuild | In its own process, started by the app |
| Language | TypeScript | Anything (Rust, Python, C++), speaks the plugin protocol |
| Access | The modelling API only | Files, network, external solvers, GPUs, whatever the user's account can do |
| Trust | Sandboxed; safe to run from strangers | Trusted like any installed program; the app asks before first run |
| Determinism | Required (part of the model) | Not required; results are cached artefacts |
| In the feature tree | Yes | Only through feature types it registers that produce imported or reference geometry |

Rule of thumb: if it defines geometry from parameters, it is a script. If it computes about
geometry, talks to another program or takes more than a second, it is a plugin.

### Why out of process

- The engineering tools worth wrapping (Gmsh, CalculiX, OpenFOAM, SU2) are GPL or have their own
  runtimes. A process boundary keeps licences separate and lets them be wrapped at all.
- A crash, hang or memory blow-up in a solver cannot take the app or the document down.
- Plugins can be written in Python with the scientific stack, which is what analysis code wants.
- Rust has no stable ABI; in-process native plugins would tie every plugin to our compiler
  version.

### Protocol

JSON-RPC 2.0 over stdio, in the style of LSP and MCP, with a manifest (`plugin.json`: id,
version, executable, declared contributions and permissions).

A plugin can register:

- **Commands and agent tools**: name, schema, description. A plugin command is a normal command;
  therefore it is on the ribbon, in the palette, and an agent tool, automatically.
- **Panels**: a declarative UI description (forms, tables, plots, text, buttons bound to plugin
  commands) rendered by the host. Plugins do not draw pixels, so they cannot break the UI and
  panels stay testable.
- **Viewport overlays**: data, not drawing code: a mesh or a reference to a body tessellation
  plus per-node or per-element scalar or vector fields, with colour map, range, contour bands,
  glyph or streamline options. The renderer in `collet-viewport` draws them.
- **Feature types** whose build is delegated to the plugin and whose result enters the model as
  an imported body or mesh with a recorded content hash (how a topology-optimisation result
  becomes a reference body to model over).
- **Jobs**: long-running work with progress, cancel and a result. The host's job runner starts
  them, shows them in a jobs panel, and caches results by input hash under `.collet/cache/jobs/`.

A plugin can ask the host for: the document (read-only JSON), exact geometry of bodies as STEP or
the kernel's native format, tessellations with face tags, volume meshes when a mesher plugin
provided them, the current selection as names, and to run commands (which go through the bus
with actor `plugin:<id>`). Large payloads are passed as files or shared memory, not inline.

### Engineering data (designed now, built later)

- **Materials** are project data: named records with full property sets (density, elastic
  constants, yield and ultimate strengths, thermal properties, temperature tables, source and
  revision), assigned to bodies by body identity.
- **Loads, boundary conditions, mesh controls and results probes** live in a study document and
  attach to geometry with the same `Selection` type features use. A load on "the faces named …"
  survives a design change, and a load whose reference is lost is flagged like a feature.
- **Results** are blobs attached to the study and to the version of the model they were computed
  on (content hash of the inputs). Stale results are shown as stale.
- **Validation**: each solver plugin ships benchmark cases with reference solutions (for FEA,
  the NAFEMS-style standards), run in its own CI.

### Sample plugin in the MVP

`plugins/mass-properties/`: a tiny Rust executable. It registers a panel (a table of volume,
mass, centre of mass and inertia for the selection, with a density field) and one command,
`massprops.report`, which is therefore also an agent tool. It exercises manifest loading, process
start, the protocol, a panel, selection access and tool registration.

## 14. Testing strategy

| Level | What | How |
|---|---|---|
| Unit | Expressions and units, name grammar, solver residuals and derivatives (checked against finite differences), merge rules, file writer | `cargo test`, property tests with `proptest` |
| Geometry | Every built-in feature on the default kernel | Volume, area, face counts by class, validity and bounding box against closed forms. "It did not throw" is not a test |
| Kernel conformance | Section 7 | Generic suite, instantiated per adapter |
| Naming corpus | A growing set of projects with edit scripts (dimension sweeps, inserts, reorders, suppressions, deletions) | Rebuild after each edit; every reference outcome and every name is compared with recorded values; invariants N1–N6 |
| Commands | Every command | Schema round trip; apply-then-undo document hash equality (U1); journal replay equality (U2); no handler touches UI |
| File format | Round trip byte identity; migrations from every older format with stored samples; unknown feature preservation | Golden files |
| Scripts | Sandbox escape attempts (no I/O, no time, no randomness), limits, determinism (run twice, compare), error mapping | A hostile-script suite |
| Versioning | Branch, merge with clean and conflicting cases, restore, compare | Temporary repositories |
| UI | Panels and flows | egui_kittest: query by accessibility label, simulate input, image snapshots. Runs headless in CI |
| Agent | Tool layer contracts; loop behaviour | Recorded model responses replayed by a mock provider (deterministic, free); a small live suite run on demand and before releases |
| End to end | The eight definition-of-done scenarios | Scripted through `collet-cli` and the tool layer; scenario 6 has a manual step |
| Platforms | Windows first, then Linux and macOS | CI matrix; OCCT build cached |

Ratchets (files that may only shrink, checked by `cargo xtask`): unverified names in the corpus
(`corpus/ratchet.json`), commands
without schemas, features without geometry tests, source files over 1500 lines.
