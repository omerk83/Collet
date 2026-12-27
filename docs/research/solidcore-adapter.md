# solidcore as a second kernel: adapter report

2026-11-13. Input 2 for the pivot checkpoint (ADR-0001, ADR-0002). Everything here was run in
this repository; the commands are at the end.

## Result in one paragraph

Collet builds and runs on solidcore. The adapter (`crates/collet-kernel-solidcore`, about
1750 lines, no `unsafe`, no C++) passes every conformance case it claims, 28 of 32, and
definition-of-done scenario 1 passes on it through commands with the same volumes, the same
16 face, 38 edge and 24 vertex names and the same exact reference resolution as on
OpenCASCADE, including the inserted pocket, suppress, reorder, delete, undo and five kernels
that renumber their faces. Nothing above `collet-kernel-api` changed to make that happen,
apart from offering the choice. Two
things stand against making it the default today: it is 4 to 26 times slower per operation
(scenario 1 takes 7.0 s against 0.35 s), and the layer solidcore offers applications does not
report where faces come from, so the adapter has to work that out from geometry and every name
on solidcore is marked unverified.

## What was built

| Item | State |
|---|---|
| Dependency | Git, pinned to commit `510e41d` of github.com/bherbruck/solidcore (crates `solidcore-ops`, `solidcore-record`, `solidcore-tess`). Apache-2.0. Not on crates.io |
| Build | Behind the cargo feature `solidcore`, off by default. A first build takes about 6 minutes on 4 cores (solidcore is about 870 000 lines of Rust); CI does not build it |
| Selection | `KernelChoice::Solidcore` in `collet-app-core`; `collet-cli rebuild --kernel solidcore`. A build without the feature answers "this build does not include the `solidcore` kernel" |
| Claimed | Extrude (lines, arcs, circles, holes), boolean, fillet, chamfer, rigid motion, mesh, mass properties, validity check, native save and load |
| Not claimed | Revolve, shell (solidcore has both; not wired), STEP import and export (solidcore has a STEP crate; not wired; Part A found its export loses analytic surfaces on some parts) |

## Conformance

`cargo test -p collet-kernel-solidcore --features solidcore`. Times are for one run on the
4-core cloud machine and include the adapter's own work. OCCT is a release build; solidcore is
compiled at `opt-level = 2` inside a debug build, so read the ratios as rough.

| Tier | Cases | OpenCASCADE 8.0.1 | solidcore `510e41d` |
|---|---|---|---|
| 1 sweeps | 7 | 5 pass, 2 not claimed (revolve) | 5 pass, 2 not claimed (revolve) |
| 2 booleans | 7 | 7 pass | 7 pass |
| 3 blends | 2 | 2 pass | 2 pass |
| 4 history | 5 | 5 pass, exact | 5 pass: 1 exact (motion), 4 derived |
| 5 exchange | 2 | 2 pass | not claimed |
| 6 mesh | 3 | 3 pass | 3 pass |
| 7, 8 robustness, determinism | 6 | 6 pass | 6 pass |
| Total | 32 | 30 pass, 2 not claimed | 28 pass, 4 not claimed |

| Case | OCCT ms | solidcore ms | Ratio |
|---|---|---|---|
| box | 6.2 | 29.4 | 5× |
| l-prism | 7.0 | 26.3 | 4× |
| tilted-box | 3.9 | 49.0 | 13× |
| two-areas | 4.0 | 26.6 | 7× |
| plate-with-hole | 4.7 | 122.2 | 26× |
| subtract-through | 14.3 | 71.2 | 5× |
| inclusion-exclusion | 27.3 | 107.2 | 4× |
| union-coincident-face | 14.0 | 56.4 | 4× |
| subtract-everything | 10.1 | 35.8 | 4× |
| subtract-disjoint | 8.9 | 47.1 | 5× |
| subtract-splits-body | 17.9 | 66.8 | 4× |
| cylinder-hole | 13.4 | 290.8 | 22× |
| fillet-upright-edges | 24.1 | 154.6 | 6× |
| chamfer-upright-edges | 20.2 | 76.4 | 4× |
| history-extrude | 2.3 | 16.0 | 7× |
| history-extrude-clockwise | 2.3 | 21.1 | 9× |
| history-transform | 2.9 | 15.2 | 5× |
| history-boolean-subtract | 10.7 | 54.6 | 5× |
| history-fillet | 25.2 | 118.5 | 5× |
| mesh-box | 5.0 | 12.7 | 3× |
| mesh-l-prism | 5.9 | 35.0 | 6× |
| mesh-curved | 15.7 | 136.1 | 9× |
| bad-profiles | 3.1 | 10.7 | 3× |
| stale-handles | 2.4 | 10.2 | 4× |
| inputs-are-not-consumed | 4.4 | 13.3 | 3× |
| fillet-too-large | 45.4 | 33.1 | 0.7× |
| same-call-same-topology | 4.5 | 50.9 | 11× |
| native-round-trip | 7.5 | 89.4 | 12× |
| All 28 | 339 | 1777 | 5× |

Anything with a cylinder is where solidcore is slowest (it holds every analytic surface as a
NURBS surface underneath).

Accuracy is not the issue. Volumes agree with the closed forms to the same tolerances as
OCCT's (1e-9 relative in the suite; scenario 1 to 1e-6 mm³ absolute). solidcore's volume is
integrated to a requested accuracy and comes with a statement that it is an estimate, so the
adapter does not claim exact mass properties.

## Scenario 1

`crates/collet-app-core/tests/scenario1.rs` runs the same test on both kernels: plate
40 × 20 × 10 with an r5 through hole and four r2 fillets (7180.2655 mm³), width to 60
(11180.2655), a pocket inserted before the hole and the fillet (11116.2655), then N1 with five
kernels that renumber faces, edges and vertices, N3 (build twice), suppress, reorder, delete,
and eight undos back to the start.

| | OpenCASCADE | solidcore |
|---|---|---|
| Passes | yes | yes |
| Volumes within 1e-6 mm³ | yes | yes |
| All references `exact`, no warnings | yes | yes |
| Surface classes of the final body | 5 cylinders, 11 planes | 5 cylinders, 11 planes |
| Names (16 faces, 38 edges, 24 vertices) identical under renumbering | yes | yes |
| Names marked unverified | 0 | all 16 |
| Time for the whole test | 0.35 s | 7.0 s (20×) |

Of solidcore's 7.0 s, about 1.0 s is the adapter describing bodies (mesh for face points,
areas, lengths, convexity) and the rest is solidcore's operations and the distance queries
the history derivation asks of it: booleans 2.2 s over 18 calls, fillets 2.8 s over 12.

The naming corpus the roadmap planned (project folders with edit scripts) does not exist yet;
scenario 1 with its edits is the corpus so far, for both kernels.

## The history problem

This is the finding that matters most for the checkpoint.

Part A recorded solidcore as having "exact history as data". That is true of SolidCraft, not
of solidcore as a library. solidcore's kernel carries application data on faces and edges
through every split, merge and copy, and `solidcore-ops` has the hook for it
(`provenance.rs`), but the two functions that attach and read that data are private to the
crate (`pub(crate)`, with a comment that the application's handle is still to come).
SolidCraft gets its exact history by going underneath `solidcore-ops` with a crate of its own
and, where even that is missing, by tracing geometry. The 43 commits upstream since our pin
do not change this.

What the adapter does instead (`derive.rs`), all of it by exact coincidence, never by "nearest":

- **Boolean and the faces a blend keeps**: a result face comes from an input face if it has
  the same surface and one of up to six points inside it lies on that input face (solidcore's
  own point-to-face distance, within 1e-6 mm).
- **Extrude**: a side face comes from the profile segment whose midpoint, at half height,
  lies on it; a flat face square to the sweep at one of its ends is that cap.
- **Fillet**: a new face is the round of the picked edge to both of whose faces it is
  tangent. **Chamfer**: of the picked edge from which its two long borders are exactly the
  chamfer distances away. A new face between rounds is the corner patch of the one vertex
  those rounds' edges share.
- **Rigid motion**: exact. The kernel's own face identities survive a motion and the adapter
  reads them.
- If the geometry gives no answer or two, the adapter reports no history, and the feature
  fails with a message. It never picks one.

The conformance history cases now run for derived history too and hold it to the same
answers as exact history; solidcore passes all of them, plus three cases of its own where
blends meet (all 12 edges of a block, two rounds sharing a face, a two-distance chamfer).

What this costs:

- Every name on solidcore is `unverified`. Nothing treats unverified names differently yet;
  the flag exists so that the UI can say so.
- Derivation can be fooled where exact history cannot: two input faces on the same surface
  that overlap (a tool face lying exactly in a target face) both become origins of the result
  face. The name is still deterministic (the oldest feature wins), but it is a place where
  OCCT and solidcore could disagree. It has not happened in any test.
- Blends on curved edges between curved faces have not been tried.

How it could become exact: either upstream makes the provenance hook public (it is written;
it needs two functions exported, which is a request we can make with a small case), or this
adapter goes underneath `solidcore-ops` as SolidCraft does. The second is feasible for
extrude and boolean (a few kernel calls each) and expensive for blends (`solidcore-ops`
drives the fillet session in about 2000 lines).

## Other things learned

- A polygon that crosses itself made solidcore work for 73 seconds before refusing it. The
  adapter now refuses self-crossing and zero-area polygons itself. Profiles with arcs that
  cross are still left to solidcore; a sketch-level check should catch them first.
- `blend` takes edge indices in the kernel's internal order, `blend_ordered` in the record's.
  Using the first by mistake rounds other edges without an error.
- solidcore writes the round of a straight edge as a cone with a half angle of zero; the
  adapter reports it as the cylinder it is.
- A boolean that leaves two solids returns them as one body. The adapter separates them by
  rewriting the record per solid.
- solidcore's operations change their operands; the adapter copies first, so inputs are
  never touched (the conformance suite checks this).
- Unoptimised, solidcore is about ten times slower again. The workspace compiles it at
  `opt-level = 2` in debug builds.
- The pinned commit moved from `a4816f1` (ADR-0002) to `510e41d`, the commit that was read
  and tested. Its manifests name github.com/tangency-labs/solidcore as the repository.

## What this means for the choice

- Switching kernels works, at run time, with one flag. The condition of ADR-0002 is met.
- solidcore is good enough to keep as the experimental second kernel: correct on everything
  tried, pure Rust (no C++ tool chain, no LGPL), and the build is one `cargo` feature.
- It is not ready to be the default: speed (20 times slower on scenario 1), unverified
  names, no revolve or STEP in the adapter, and an upstream that changes by dozens of commits
  a week.
- The cheapest improvement is upstream: ask for the provenance hook to be public.

## Reproduce

    cargo test -p collet-kernel-solidcore --features solidcore -- --nocapture
    OCCT_ROOT=... LD_LIBRARY_PATH=... cargo test -p collet-kernel-occt --test conformance -- --nocapture
    OCCT_ROOT=... LD_LIBRARY_PATH=... cargo test -p collet-app-core --features solidcore \
        --test scenario1 -- --nocapture --test-threads=1
    cargo run -p collet-cli --features solidcore -- rebuild --project <dir> --kernel solidcore
