# Prior art: what to copy and what to avoid

Status: research for Part A, 2026-11-13. SolidCraft and OrcaSlicer findings come from reading and
running their code in this session. The Zoo, Onshape, FreeCAD, vcad and CadQuery/build123d
sections are from their public documentation and my prior knowledge of the projects; the points
I did not re-verify in this session are marked "(not re-verified)".

## SolidCraft (tangency-labs/solidcraft)

Full evaluation: [solidcraft.md](solidcraft.md).

Copy:

- **Everything is a command**, with a typed contract (parameter and result schemas) per command,
  and the UI, CLI scripts, control channel and MCP all calling the same registry. Programmatic
  calls never open a dialog.
- **Names follow kernel-reported history**, never sampled geometry, and a feature says so when a
  reference could only be found by geometry.
- **A naming corpus as a regression gate**: rebuild a set of designs and compare every name and
  every stored reference with recorded values.
- **A kernel case ladder** ordered by complexity, each case with its own right answer, so the
  first failing tier shows where the kernel's frontier is.
- **Ratchet files that only shrink** (lists of known violations checked in CI). They let a rule
  be adopted before the code base fully meets it.
- **Agent ergonomics learned the hard way** (`skills/solidcraft-modeling`): work the part out as
  numbers first, build in a few large batches, verify each stage by `measure` against values the
  agent computed itself, "it reported ok" is not verification, and keep tool replies small
  (a full topology dump costs 25–45 KB).
- **A headless CLI** that runs the same engine, used by tests, benchmarks and agents.

Avoid:

- A closed feature enum in the document crate. Custom features then need a second mechanism.
- Selections as world-space pick points that snap to the nearest edge. Convenient for an agent,
  but the pick is ambiguous at creation time and the fallback after a lost name is "nearest
  now". We take typed references and queries instead, and resolve picks to names immediately.
- Names saved as text with ad hoc suffixes, and sequential feature numbers that carry meaning.
- One JSON document per design (poor for git merges).
- Multi-thousand-line source files. They work for a swarm with CI ratchets; they are hard on a
  single successor model with a limited context budget.

## Zoo Design Studio and Zookeeper

What it is (not re-verified): a CAD application whose source of truth is a program in KCL, Zoo's
own language. Every point-and-click action edits the KCL text; the feature tree is a view of the
program. Zookeeper is the agent, which reads and writes the same KCL. The client is open source
(MIT); geometry runs on Zoo's hosted engine. Their sketch constraint solver, `ezpz`, is a
published Rust crate (0.2.29 on crates.io at this date).

Copy:

- **One representation for hand edits and agent edits.** The agent does not get a privileged
  side channel, and everything it does is visible, diffable and reviewable in the same form the
  user works in.
- **Text as the saved form**, which makes git diff, review and merge natural.
- **The agent proposes a diff.** Reviewing a change as a diff of the model's definition, plus a
  geometric preview, is the right review experience.

Avoid:

- **Making a new programming language the source of truth.** Three costs: language models do not
  know it and write it worse than a mainstream language; every GUI edit must be expressed as a
  safe rewrite of arbitrary user code, including code with loops and functions, which is where
  code-CAD GUIs become fragile; and references to faces and edges become variables or tags that
  users must manage by hand.
- **A cloud engine dependency** for a desktop tool.

Our position: the source of truth is *data* (a feature graph in JSON files, one file per
feature), the mutation language is *commands* (JSON), and *code* appears only where code is the
right tool: inside a scripted feature's definition. The user and the agent still share one
representation and the agent still proposes diffs, but GUI edits are trivial data edits, never
code rewrites.

## Onshape

FeatureScript (public documentation):

- A feature is a function with a **precondition** that declares its parameters: types, units,
  bounds and defaults (`isLength(definition.depth, LENGTH_BOUNDS)`), enums, booleans, and
  **query parameters** with filters (`EntityType.FACE`, `GeometryType.PLANE`). The feature dialog
  is generated from that declaration. Copy this exactly: one declaration drives the property
  panel, validation, the file format and the agent's tool schema.
- **Queries** are the heart of it. A feature does not hold "edge 17"; it holds a query such as
  "edges created by this operation", "edges adjacent to this face", "the cap face at the end of
  this extrude", combined with filters and set operations, evaluated at regeneration. Queries
  capture design intent and are far more robust than explicit entity lists. Copy: references in
  our model are either a persistent name or a query over names, and scripts and the agent are
  encouraged to use queries.
- The built-in features are written in FeatureScript and published (the standard library), so
  the API is provably complete. Copy the principle: built-ins use the same modelling API.
- Units are part of values (`10 * millimeter`). Copy: quantities with dimensions everywhere.
- Avoid: a bespoke language (same argument as KCL), and an editor that only exists in the
  product. We use TypeScript and ship type definitions so any editor works.

Versions and branches (public documentation):

- Every edit is recorded as a microversion in a workspace; **versions** are named, immutable
  snapshots; **branches** are workspaces created from a version; **merge** brings one workspace
  into another; **compare** shows changed features and a geometric difference; **restore**
  returns a workspace to any earlier point.
- Copy the user model exactly: versions, branches, compare, restore, with no VCS vocabulary in
  the UI. Copy the idea that agent or collaborator changes are attributed in the history.
- Avoid: Onshape's merge is coarse at the tab level for many cases. We can do better because we
  own the file format: merge at feature level, with the rebuild as the final check.

## FreeCAD 1.x

Topological naming (FreeCAD 1.0, November 2024; 1.1 in March 2026, 1.1.1 in April 2026):

- The fix came from one developer's long-running fork: every shape carries an **element map**
  from generated names to indices; each operation extends names with history markers taken from
  OCCT's `Modified`/`Generated`; references store the mapped name plus the old index as a
  fallback, and a missing name is flagged on the feature.
- Lessons: it works, on the kernel we recommend, which is direct evidence that OCCT's history is
  sufficient. It was retrofitted into a system whose references were indices (`Face6`), which
  made it a multi-year effort and left names as long encoded strings that are hard to read or
  debug. Design names in from day one, keep them structured and readable, and treat every
  operation without history as a tracked defect rather than a silent fallback.
- Avoid: index-based references anywhere, even as a temporary shortcut. Avoid names whose
  encoding leaks hashes and string-table indices into the file.

PlaneGCS (the Sketcher solver, LGPL):

- Numerical solver over a constraint system: DogLeg by default with Levenberg–Marquardt and BFGS
  as fallbacks; a **diagnosis** step using a QR decomposition of the Jacobian to find the degrees
  of freedom and to separate conflicting from redundant constraints; partitioning into
  independent subsystems; a temporary "drag" constraint set for interactive dragging.
- Copy the architecture: residual functions with analytic derivatives, rank-revealing QR for
  diagnosis, decomposition, drag constraints, and reporting *which* constraints conflict.
- Avoid: solving from the current positions with no notion of "the solution the user had".
  Sketches that flip to another valid solution after a dimension edit are a well-known
  annoyance. SolidCraft adds a constructive step for this; we keep the previous solution as the
  starting point, step large dimension changes, and reject solutions that flip orientation.

Also avoid FreeCAD's workbench split, where the same model is edited through tools that do not
share one command and undo model.

## vcad

A Rust code-CAD project with its own kernel and an app (not re-verified beyond the benchmark
data). brep-bench has it at 44 passes of 98 with 22 wrong answers, measured on meshes. Lesson:
writing a B-rep kernel is a multi-year effort even with AI assistance, and "wrong but reported
ok" is the failure mode that matters. We do not write a kernel, and our tests check volume, face
counts and validity against closed forms.

## CadQuery and build123d

Python code-CAD on OCCT.

Copy:

- **Selectors as intent**: `faces(">Z")`, `edges("|Z")`, filter-and-sort chains in build123d.
  They are the scripting-side equivalent of Onshape queries and read well in code written by a
  model. Our script API offers the same kind of filters (by direction, type, position,
  adjacency) as query builders.
- **Proof that OCCT's API can be wrapped into something pleasant**, and a large body of examples
  for how to drive OCCT operations and where they fail.
- build123d's explicit, typed objects and its separation of sketch (2D) and part (3D) contexts.

Avoid:

- **No persistent identity.** Selectors are re-evaluated geometrically on every run, so a
  selector such as "the highest face" silently changes meaning when the model changes. In a pure
  script that is the author's problem; in an interactive parametric tool it is the topological
  naming problem again. Our queries are evaluated over *named* topology, so "edges of the face
  named E1/cap/end" is stable, and purely geometric filters are available but flagged as such.
- Python as the embedded language for untrusted, shared scripts: it cannot be sandboxed
  in-process. See architecture.md §8.

## OrcaSlicer

See [orcaslicer.md](orcaslicer.md). The lesson that generalises: "reload from disk" keeps the
user's settings because it matches reloaded objects by source file, index and name. Stable
identity across exports is what makes round trips between tools pleasant, the same principle as
persistent naming.

## Summary table

| Topic | Take from | Decision |
|---|---|---|
| Command model | SolidCraft | One registry, typed contracts, same path for UI, agent, scripts, MCP |
| Naming | SolidCraft, FreeCAD 1.x, Onshape | History-based structured names + queries, no geometric fallback across features |
| Shared source of truth | Zoo | Yes, but as data and commands, not a new language |
| Scripted features | Onshape FeatureScript | Declared parameters drive panel, validation and agent tool; TypeScript instead of a DSL |
| Selectors in scripts | CadQuery/build123d, Onshape | Query builders over named topology |
| Sketch solver | PlaneGCS, SolidCraft, ezpz | Own Rust solver, PlaneGCS-style diagnosis, previous-solution bias |
| Versions | Onshape | Same user model, git underneath, feature-level merge |
| Kernel | FreeCAD, CadQuery | OCCT first; adapters for others |
| Slicer hand-off | OrcaSlicer | Stable file path, stable body order and names |
