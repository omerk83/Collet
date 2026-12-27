# Block 3 library checks (R6-0)

Checked 2026-11-15 on Linux, Rust 1.97.0, OpenCASCADE 8.0.1, from crates.io and the crate
sources. Throwaway probes lived in a scratch folder outside the repository. Nothing was
added to the workspace. The Windows build of the C library could not be run from the sandbox
(see "Not verified").

## TL;DR

| Item | Verdict | One line |
|---|---|---|
| STEP on OpenCASCADE | **go with changes** | Round trip is exact. Imported faces carry **no names**, so R6-2 needs a geometric naming rule (below). |
| Versions: git2 or gix | **go: `git2` 0.21** | Both work for a repository inside the package. git2 is the smaller, proven path; gix is fine later. |
| Script engine | **go with changes** | `rquickjs` 0.14 does everything asked. TypeScript stripping by `oxc` works, but oxc is 0.x and moves monthly: pin exact versions, and keep line numbers with a source map. |
| 3MF | **go: hand-written** | 80 lines of zip plus XML with the `zip` crate we already have. Both 3MF crates are worse for us. |

## 1. STEP on OpenCASCADE

Probe: a 40x20x10 block, one 40 mm edge filleted at r=2, exported through the existing
adapter (`export`), imported back (`import`).

- Volume: 7965.66370614359 before, 7965.663706143603 after (agrees to 1e-14 relative).
- Faces: 7 before and after, classes {Plane 6, Cylinder 1} both times. `check` says valid and closed.
- A second export and import gives the same faces in the same order, and the same order as the original.
- A fillet on an edge of the imported body works.
- The STEP file is AP214 (`AUTOMOTIVE_DESIGN`), unit mm. Faces are written as `ADVANCED_FACE('', ...)`:
  **no face names, no colours**, and one anonymous `PRODUCT` per file. So imported faces can
  get a name only from us.

**What names can imported faces get (the rule R6-2 needs).** Face order is stable here, but
it is kernel enumeration order, which CLAUDE.md forbids as a reference. Recommendation:

- Name each imported face from its geometry in the part frame: surface class, then the
  quantised surface parameters (plane: normal and offset; cylinder: axis, radius and axis
  position; and so on), quantised to 1e-6 of the part's size.
- Faces that tie (two parallel planes of the same normal and offset cannot exist; two
  identical cylinder halves can) are split by a second key that is also geometric (the face
  point, quantised). A tie that survives both keys is an import warning, not a guess.
- The feature stores nothing about indices. Re-importing the same file gives the same names;
  re-importing an edited file keeps the names of unchanged faces. That is the corpus case
  `corpus/step-import` should record.

**Change to R6-2:** the "stable rule the R6-0 note settles" is the one above. Add the tie
warning to the accept list. Multi-body files return several bodies; the adapter already
returns a `Vec`, and the feature should make one body per entry, in file order recorded once
in the stored definition.

## 2. Versions: git2 or gix

Probe (both, same script): `init` inside a folder standing in for the unpacked `history/`;
write a file; commit with a message trailer (`Actor: user`); annotated tag; branch; second
commit; read the file back from the tag's tree; reopen the repository. Also `merge_trees`
(git2).

| | `git2` 0.21.0 | `gix` 0.90.0 |
|---|---|---|
| Commit, annotated tag, branch, tree read, reopen | all worked | all worked (needed a config for the author, and building trees by hand through `tree().edit()`) |
| Licence | crate MIT OR Apache-2.0; libgit2 1.9.7 is GPL-2.0 **with a linking exception** (checked in `libgit2/COPYING`) | MIT OR Apache-2.0 |
| Native build | `libgit2-sys` compiles the vendored C source with `cc` (no system libgit2). With default features (none) there is no OpenSSL and no libssh2; enable them only for remotes. Clean build: about 45 s together with gix. Probe binary 1.7 MB | pure Rust, about 160 crates, probe binary 4.5 MB |
| Windows | needs a C compiler, which the MSVC Build Tools already installed for OCCT provide; no extra install. **Not run from here** | no C compiler needed. Not run either |
| Gaps | complete, including fetch and push | write side works for what we need; the plan's later sync would meet network gaps |

**Recommendation: `git2`.** It matches ADR-0008, it has `merge_trees` and the sync features
for later, and its bindings are by far the most used (127 million downloads against 57
million for gix). The risk is the C build on Windows; the first R6-4 build must run the
Windows build script before anything else. Keep the `VersionStore` trait so `gix` stays a
swap. Keep the repository path inside the working copy's `history/`: both libraries took a
plain folder.

**Change to R6-4:** none to the scope. Add: libgit2 is built with `default-features = false`
(no https, no ssh) until sync exists; `THIRD_PARTY_LICENSES.md` row for libgit2 changes from
"not re-verified" to the 1.9.7 text above (R6-4 does that edit). The current ADR text says
`gix` 0.90: still correct.

## 3. Script engine

Probe: `rquickjs` 0.14.0 (MIT, wraps QuickJS-ng, whose licence file is MIT) with `oxc` 0.158.0
(MIT) for TypeScript.

- **Memory limit:** `Runtime::set_memory_limit` stops an allocation loop with an exception.
- **Step limit:** `set_interrupt_handler`, a counter returning true after N calls, stops
  `while(true){}`. The handler is called often enough that a step budget works; it is not a
  precise instruction count.
- **Stack limit:** `set_max_stack_size`; runaway recursion raises an exception, not a crash.
- **No `Date`, no `Math.random`:** `Date` and `Performance` are opt-in intrinsics. Building the
  context with `Context::custom` and only Eval, Json, RegExp, MapSet, Proxy, Promise and
  TypedArrays leaves `typeof Date` as `"undefined"` (`Date.now()` throws a ReferenceError).
  `Math.random` is always present; `delete Math.random` before user code runs removes it
  (calling it then throws). There is no `require`, `process`, `fetch`, `setTimeout` or
  `console`: only what the host registers. The host function I registered worked.
- **TypeScript:** `oxc_parser`, `oxc_semantic`, `oxc_transformer`, `oxc_codegen` (all MIT)
  turned an interface, an enum, type annotations and `as` into plain JavaScript in one call.
  Cost: 45 s clean compile for the probe. Two cautions: oxc is version 0.x and its API has
  changed between releases (take the transformer example as the guide, pin **exact** versions
  with `=`), and the output is reformatted, so line numbers move. Error messages for
  the owner's scripts need the source map (`oxc_sourcemap`, in the same dependency tree) or
  they point at the wrong line.
- Alternative if oxc becomes a burden: `swc_core` 84 (Apache-2.0, much heavier), or accept
  plain JavaScript with a `.d.ts` file for editor help. Not needed today.

**Changes to round 7 briefs:** the script-engine task adds: exact version pins, a source map
for error positions, the context recipe above (no Date/Performance, delete `Math.random`),
and a test for each of the five limits. Memory default suggestion: 64 MB, 256 KB stack, a
step budget measured in interrupt-handler calls. Add `THIRD_PARTY_LICENSES.md` rows for oxc
(MIT) and update rquickjs to the checked line.

## 4. 3MF

Probe: a hand-written 3MF with two cubes named `Base & plate` and `Boss <2>` (escaping on
purpose), stored entries, `[Content_Types].xml`, `_rels/.rels`, `3D/3dmodel.model`, two
`<item>` elements in the build in body order. Written with `zip` 9.6.0 and read back with
the two crates.

- `threemf` 0.8.1 (licence **0BSD**): reads it correctly, names intact, build order kept. But
  it depends on `zip` 9.0 with the `deflate` feature, which adds compression libraries our
  `zip` (stored only) deliberately avoids, and it brings `serde` and `quick-xml`.
- `lib3mf` 0.1.7 (MIT, 3,377 downloads): reads the file but returns names **still escaped**
  (`Base &amp; plate`). A bug that would matter for body names.
- Hand-written is about 80 lines, uses the `zip` already in the tree, and has no extra
  dependency. The XML escape is five replacements.

**Recommendation: hand-write 3MF in `collet-io`.** Use the `threemf` crate (dev-dependency
only, 0BSD) in the test that parses the file back, so the format is checked against an
independent reader.

**Change to R6-1:** none to the scope; say "no 3MF dependency" and add a name-escaping case
(`&`, `<`, `>`, quotes) to the accept list. Never write a name to XML unescaped.
`zip` has moved to 9.6.0 today (2026-11-15); the tree uses 9.5.1; fine, update at any time.

## Not verified

- **Windows.** No Windows machine from the sandbox: libgit2's C build under MSVC, oxc, and
  `rquickjs` (QuickJS also needs a C compiler) are untested there. The first build task of
  each (R6-4, round 7 script engine) starts with a compile on the owner's PC.
- OrcaSlicer reading the 3MF. The structure is the one the 3MF spec requires, with names in
  the standard `name` attribute; the owner checks it in R6-3.
- Real-world STEP files from other CAD systems (assemblies, colours, units other than mm).
  R6-2 should include one such file in its tests.

## Notes for the docs (the owner's choice)

None needed. Small decisions made here, for the decision log: `git2` over `gix`; hand-written 3MF; oxc kept for TypeScript with exact pins; imported faces are named from geometry.
