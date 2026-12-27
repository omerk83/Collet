# Geometry kernels: comparison, benchmark and recommendation

Status: research for Part A, 2026-11-13. Versions and licences were checked against the
repositories and package indexes on that date, not from memory.

## Recommendation

1. **Primary kernel: Open CASCADE (OCCT) 8.0.1**, linked dynamically behind our own thin C++ shim.
2. **Second adapter: solidcore** (pinned commit), marked experimental. It keeps the adapter
   interface honest and is the likely long-term pure-Rust path.
3. **Manifold** as a mesh helper only (mesh booleans for imported meshes, STL repair), added when
   a feature needs it. Not in the MVP.
4. Do not call SMLib's C++ through FFI. It offers nothing over the first two for us.

## Candidates

| Kernel | Version checked | Licence | Language | What it is | Verdict |
|---|---|---|---|---|---|
| Open CASCADE | 8.0.1 (30 Jul 2026); 8.0.0 on 7 May 2026 | LGPL-2.1 with the OCCT exception | C++17 | Industrial B-rep kernel: booleans, fillets, offsets, sweeps, lofts, local operations, healing, native STEP AP203/214/242 and IGES, XDE for colours and assemblies | **Primary** |
| solidcore | 0.0.x at `a4816f1` | Apache-2.0 | safe Rust | Port of SMLib's kernel and SM_API layer, with new constructions of its own (procedural sweep, generic blend), its own STEP reader/writer, history reported per operation | **Second adapter, experimental** |
| SMLib (NVIDIA USD BRep) | 1.0.1 (pip `usd-brep==1.0.1`) | Apache-2.0 | C++, Python | NURBS B-rep kernel, about 1.0 M lines in `SMLib` + `SM_API`, 185 `SmApi*` entry points | Not used directly |
| truck | truck-modeling 0.6.0 | Apache-2.0 | Rust | Small B-rep kernel; SolidCraft used it and removed it in favour of solidcore | No |
| monstertruck | 0.4.1 | Apache-2.0 | Rust | truck fork; no brep-bench runner yet | No |
| vcad kernel | 0.10.0 | MIT (not re-verified) | Rust | brep-bench: 44 pass of 98, 22 wrong, measured on meshes | No |
| popkern | head `5a3e11b` | AGPL-3.0-only (+ script exception) | Rust | Self-described "experimental software"; AGPL is incompatible with the Apache-2.0 project licence we recommend | Excluded by licence |
| Manifold | manifold3d 0.4.1 (Rust bindings) | Apache-2.0 | C++ | Guaranteed-manifold mesh booleans | Helper only |
| Fornjot | - | - | - | Archived June 2026 | Skipped as instructed |

A note on the landscape: [brep-bench](https://github.com/bmander/brep-bench) lists fourteen
kernels, many of them new and largely AI-written Rust kernels (arris, kentron, brepkit,
cad-kernel, next.BREP). None has a track record yet. The adapter interface is what lets us
benefit if one of them matures.

## Benchmark spike

Code: `spikes/kernel-bench/` (`occt_bench.py`, `smlib_bench.py`, `solidcraft/*.json` +
`collect.py`, `cross_step.py`, `table.py`). OCCT ran through `cadquery-ocp 8.0.1.1.0`, SMLib
through `usd-brep 1.0.1` (the C++ kernel), solidcore through `solidcraft-cli` built from source,
which is its only real consumer. Machine: 4-core Xeon, Linux. Meshes at 0.01 mm chord, checked
with trimesh for closed, consistently wound surfaces.

Cases:

- **extrude**: 40×20 rectangle with an r5 hole, extruded 10.
- **revolve**: the flanged-bushing profile from scenario 2 (bore 16, body 30×50, flange 60×6).
- **sweep3d**: r3 circle along a non-planar spline through six points.
- **loft-frustum**: ruled loft r20 → r10 over 30 (a cone frustum, closed form).
- **loft-sq-circle-sq**: smooth loft, 40 square → r10 circle → 30 square.
- **fillet-on-boolean**: box minus a through hole, then r2 on the four vertical edges and r1 on
  the hole's top rim.
- **shell**: box with r2 vertical fillets, top face removed, 1.5 mm wall.
- **move-face**: the plate's top face moved +3 along its normal.

| Case | Kernel | Volume mm³ | Rel. error vs closed form | Faces | Valid solid | STEP round trip (vol. rel. / faces) | Mesh watertight | Build ms |
|---|---|---|---|---|---|---|---|---|
| extrude | OCCT 8.0.1 | 7214.602 | 1e-16 | 7 | yes | 4e-15/7f | yes | 1.2 |
| extrude | SMLib C++ 1.0.1 | 7214.602 | 4e-12 | 7 | yes | none | yes | 3.6 |
| extrude | solidcore (SolidCraft 0.41) | 7214.602 | 9e-13 | 7 | yes | 0e+00/7f | yes | 28.7 |
| revolve | OCCT 8.0.1 | 38013.271 | 0e+00 | 6 | yes | 1e-14/6f | yes | 1.1 |
| revolve | SMLib C++ 1.0.1 | 38013.271 | 5e-12 | 6 | yes | none | yes | 4.8 |
| revolve | solidcore (SolidCraft 0.41) | 38013.271 | 8e-12 | 6 | yes | 6e-16/6f | yes | 55.1 |
| sweep3d | OCCT 8.0.1 | 3926.082 | n/a | 3 | yes | 4e-13/3f | yes | 10.2 |
| sweep3d | SMLib C++ 1.0.1 | 3881.504 | n/a | 3 | yes | none | yes | 25.9 |
| sweep3d | solidcore (SolidCraft 0.41) | 3796.377 | n/a | 3 | yes | 1e-11/3f | yes | 748.0 |
| loft-frustum | OCCT 8.0.1 | 21991.149 | 0e+00 | 3 | yes | 5e-13/3f | yes | 1.6 |
| loft-frustum | SMLib C++ 1.0.1 | 21991.149 | 1e-10 | 3 | yes | none | yes | 3.8 |
| loft-frustum | solidcore (SolidCraft 0.41) | 21991.149 | 8e-12 | 3 | yes | 6e-14/3f | yes | 37.6 |
| loft-sq-circle-sq | OCCT 8.0.1 | 35230.489 | n/a | 7 | yes | 8e-16/7f | yes | 5.9 |
| loft-sq-circle-sq | SMLib C++ 1.0.1 | 17862.416 | n/a | 6 | yes | none | yes | 8.6 |
| loft-sq-circle-sq | solidcore (SolidCraft 0.41) | 34599.443 | n/a | 6 | yes | 0e+00/6f | yes | 32.9 |
| fillet-on-boolean | OCCT 8.0.1 | 7173.222 | 3e-16 | 12 | yes | 9e-15/12f | yes | 7.6 |
| fillet-on-boolean | SMLib C++ 1.0.1 | 7173.222 | 1e-11 | 12 | yes | none | yes | 16.2 |
| fillet-on-boolean | solidcore (SolidCraft 0.41) | 7173.222 | 1e-11 | 12 | yes | 6e-16/12f | yes | 270.4 |
| shell | OCCT 8.0.1 | 2620.988 | 3e-16 | 19 | yes | 8e-15/19f | yes | 14.3 |
| shell | SMLib C++ 1.0.1 | 2620.988 | 1e-08 | 19 | yes | none | yes | 63.8 |
| shell | solidcore (SolidCraft 0.41) | 2620.988 | 1e-12 | 19 | yes | 3e-13/19f | yes | 226.6 |
| move-face | OCCT 8.0.1 | 9378.982 | 0e+00 | 12 | yes | 4e-15/12f | yes | 4.6 |
| move-face | SMLib C++ 1.0.1 | unsupported | | | | | | |
| move-face | solidcore (SolidCraft 0.41) | 9378.982 | 9e-13 | 7 | yes | 4e-16/7f | yes | 313.4 |

How to read it:

- **All three kernels produced valid, watertight solids for every case they support**, and every
  case with a closed form matches it. OCCT is exact to machine precision on analytic cases; the
  SMLib family is NURBS-based and lands at 1e-8 to 1e-12, which is well inside any modelling
  tolerance.
- The three volumes for `sweep3d` and `loft-sq-circle-sq` differ because each front end fits its
  own spline through the points and each loft uses its own interpolation (SMLib's skin was run at
  degree 2). They are not errors and are not comparable across kernels. Within a kernel they are
  stable.
- **Timing**: OCCT is 3–4 times faster than SMLib C++, and 20–70 times faster than solidcore as
  reached through SolidCraft's document layer (which adds validation after each feature). All are
  interactive at this model size. It will matter for long feature trees.
- **Move-face**: SMLib's public API has no direct-edit operations (no move/offset face, delete
  face or face draft; its 185 entry points cover construction, booleans, fillets, offset/shell,
  sweeps, skins, healing and queries). solidcore built its own. OCCT's local prism leaves the side
  faces split (12 faces where 7 would do), so our adapter must run `ShapeUpgrade_UnifySameDomain`
  after local operations and carry names across that step.
- **STEP**: the round-trip column is each kernel reading its own file. The cross-kernel check
  (`cross_step.py`) is more telling. OCCT read all eight solidcore STEP files as valid solids with
  matching face counts, but the volume differed by 7e-4 on the cone loft, 1.6e-3 on the sweep and
  2e-5 on the filleted part, because solidcore writes some surfaces as fitted B-splines where an
  analytic surface exists. solidcore read OCCT's files closed and within about 1e-10. SMLib itself
  has no STEP translator; USD BRep does STEP through bundled OCCT translators
  (`OCCT_BREP_IMPORT`/`EXPORT`), which is itself a data point.

### Independent evidence: brep-bench

Results committed in the brep-bench repository (cases graded pass / built / wrong / refused):

| Kernel | Run | Pass | Wrong | Refused | Other | Cases |
|---|---|---|---|---|---|---|
| OCCT 8.0.1 (reference) | 2026-11-03 | 90 | 5 | 12 | 1 built | 108 |
| SolidCraft kernel 0.28 | 2026-10-31 | 77 | 10 | 28 | 3 timeout | 118 |
| vcad 0.10.0 | 2026-10-30 | 44 | 22 | 29 | 3 timeout | 98 |

The SolidCraft run predates most of the solidcore migration, so it understates today's state, but
it shows the shape of the risk: more wrong answers and refusals in the long tail. OCCT is not
perfect either (5 wrong).

## Why OCCT first

- **Track record on real parts.** FreeCAD, CadQuery, build123d and KiCad's exporters all sit on
  it. Its failure modes are known and documented, with known workarounds. When solidcore returns
  wrong geometry on a hard fillet, we have no one to ask and a million lines we did not write.
- **STEP is a must-have and OCCT's is the reference implementation in open source**: AP214 and
  AP242, colours, names, assemblies through XDE. You import vendor STEP files daily; this is the
  path least likely to disappoint.
- **History for naming is built in.** Every builder exposes `Generated`, `Modified` and
  `IsDeleted`. The naming spike uses exactly these and passes
  (`spikes/naming-spike/naming_spike.py`).
- **Breadth.** Draft, variable fillets, thick solids, pipe shells with guides, defeaturing,
  healing: all present. Most of the SolidWorks feature list maps to an existing OCCT algorithm.
- **Speed**, as measured.

What it costs:

- **A C++ dependency** on a Rust project: a CMake build of OCCT (30–60 min cold), a shim to
  maintain, and Windows packaging of DLLs. We contain it in one crate and cache the build in CI.
- **LGPL-2.1.** Dynamic linking keeps the application under its own licence; we must ship the
  licence text and let users replace the OCCT DLLs. That is easy for a desktop app and we should
  keep it dynamic on every platform.
- **Robustness is not memory safety.** OCCT can throw, hang or crash. The shim catches every
  exception, and the adapter interface is handle-based so that the kernel can later run in a
  separate process if crashes become a problem (architecture.md §12).
- **Not deterministic across platforms to the last bit.** Naming never depends on float noise or
  on OCCT's enumeration order for that reason.

## Why solidcore second, and not first

For: Apache-2.0, safe Rust, no C++ toolchain, reports exact history as data, deterministic by
design, already has the direct-edit operations SMLib lacks, and it passed everything we threw at
it. Development speed is extraordinary.

Against, today: the port is about four weeks old (SMLib was opened in October 2026), the API is
0.0.x and explicitly experimental, the crates are not on crates.io and live inside the SolidCraft
monorepo, it is 20–70 times slower through the only path we could measure, and its STEP export
loses analytic surfaces on some cases. Its robustness tail is unknown and we cannot fix it
ourselves.

Starting on OCCT and keeping solidcore behind the same interface means the decision can be
revisited with data: the conformance suite and the naming corpus run on both, and switching the
default becomes a configuration change plus a migration rebuild.

## Is SMLib through FFI a better bridge? No.

- No STEP (it uses OCCT for that), no direct editing, no draft.
- The repository is "currently not accepting contributions"; fixes would stay in our fork.
- The build uses NVIDIA's packman/premake tooling and pins the Windows toolset to VS 2019.
- It needs the same C++ shim work as OCCT, for a kernel with a smaller feature surface.
- No operation history comes out of `SM_API`; we would have to build naming on its attribute
  system ourselves, which is exactly the work solidcore has already done in Rust.

## What kernel-neutral storage can and cannot promise

Features are stored as intent: sketch entities, parameters and persistent references, never
kernel shapes. Honest limits, repeated in architecture.md §7:

- Two kernels give the same *model* but not the same *topology*. Examples we saw: OCCT keeps a
  full cylinder as one face with a seam edge, where other kernels split it into two halves; the
  square-to-circle loft is 7 faces in OCCT and 6 in SMLib and solidcore; OCCT's move-face leaves
  split side faces.
- Names built from feature roles and sketch entities (`E1/side/S1.l2`) are identical across
  kernels. Names that need a tie-break between pieces of one face are not guaranteed to be.
- So a design rebuilt under another kernel can have references that resolve as "split" or "lost"
  and need the user's confirmation. The document records which kernel and version last rebuilt
  it, and a kernel switch runs as an explicit migration with a report, never silently.
- Capabilities differ. A feature whose operation the active kernel lacks shows as unsupported in
  the tree, and the UI, agent and scripts can see that from the capability flags before trying.
