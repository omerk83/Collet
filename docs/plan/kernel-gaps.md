# Kernel gaps and fix plan (OpenCASCADE 8.0.1, with solidcore as the second kernel)

Status: plan only, 2026-12-13. Nothing here is approved for build work. Sources: block-4-check.md
(PR 135), round-8.md, release-notes-0.1.md, `docs/research/kernels.md`, `docs/research/solidcore-adapter.md`,
the adapter capability lists in `crates/collet-kernel-occt/src/adapter.rs` and the solidcore adapter.

## TL;DR

- **Key point: the dangerous gaps are the silent wrong answers, not the missing features.** The
  kernel check found one (`BRepFeat_MakePrism`, valid body, wrong volume). It is already avoided
  (prism plus boolean). Everything else fails loudly.
- OCCT is solid for what block 4 needs. **Real gaps: full round, face fillet, vertex chamfer,
  fillet that runs off a face, variable radius where blends overlap, up-to-next on slanted or curved
  targets.**
- **The bigger gap is wiring:** our OCCT adapter claims 13 of 20 operations. Sweep, loft, split,
  thicken, move face and delete face exist in the trait but not in the adapter. Blocks 5 to 11
  (sweep, loft, surfacing, sheet metal) need them.
- solidcore is **not** the fix for OCCT's gaps. It is slower (4 to 26 times), refuses concave
  blends on revolved faces, has no revolve or shell in our adapter, and no STEP.
- **Recommendation: fix in our adapter and shim first (cheap, no patching), keep a small
  OCCT-patch option for fillets only if the adapter workarounds fail, and treat solidcore as a
  cross-check kernel only.**

## 1. What the kernel cannot do or does wrong

Legend: **Silent** = valid-looking wrong answer. **Loud** = clear failure. **Missing** = not wired.

### A. Blends (fillet, chamfer)

| # | Gap | Kind | Evidence | Today |
|---|---|---|---|---|
| A1 | Full round fillet (one fillet across a thin face, r = half thickness) | Loud, 4 of 10 | block-4-check | Listed limit |
| A2 | Face fillet (between two face sets, rolling ball) | Missing in OCCT's API | block-4-check | Listed limit |
| A3 | Vertex chamfer (corner cut) | Missing in OCCT | block-4-check | Listed limit |
| A4 | Variable radius where two blends overlap on a thin wall | Loud, 7 of 10 | block-4-check | R9-11 builds it with a clear message |
| A5 | Fillet that runs off a face (edge of two cylinders ending on a flat face; the owner's round 6 note 7) | Loud | round-8 R8-2 | Message "OpenCASCADE cannot build that yet" |
| A6 | Older bug class: blend returned an invalid body | Was silent, fixed in R8-2 (check, one `ShapeFix`, then fail) | PR 83ef5bd | Fixed for blends only |
| A7 | Chamfer failures give a generic reason | Loud, poor message | release notes | Open |
| A8 | Setback and conic (Rho) fillet, curvature-continuous blends | Missing | not tried | SolidWorks has them; not yet asked for |

### B. Extrude end conditions and local operations

| # | Gap | Kind | Evidence | Today |
|---|---|---|---|---|
| B1 | `BRepFeat_MakePrism` up to face: valid body, wrong volume when the profile overhangs the start face (7500 instead of 360 mm³) | **Silent** | block-4-check | Never used |
| B2 | Up to surface, parallel planes only | Limit | PR 135 | Done for parallel planes |
| B3 | **Up to next** | Missing | block-4 memory (R9-9 part 2) | Open |
| B4 | Up to slanted or curved target faces (prism past it, then cut by the target's half-space) | Untested | block-4-check says planar only | Open |
| B5 | Up to a vertex, up to body | Missing | not planned | Open |
| B6 | Revolve end conditions ("up to") | Missing | release notes | Open |
| B7 | Draft fails on bodies with split coplanar faces (STEP imports) | Loud | block-4-check | Message only |
| B8 | Shell fails on split coplanar faces | Loud | block-4-check | Message only |
| B9 | Local prism leaves side faces split (12 faces instead of 7) | Cosmetic, affects naming | kernels.md | `SimplifyResult()` after booleans |

### C. Validation and robustness

| # | Gap | Kind | Evidence |
|---|---|---|---|
| C1 | Booleans are not checked with `BRepCheck_Analyzer` (check costs about 13% of a blend) | **Silent risk** | HANDOFF, release notes |
| C2 | STEP import: faces have no history, so names on imported bodies cannot survive edits | Limit | adapter caps |
| C3 | OCCT is not thread safe, even on separate shapes | Constraint | HANDOFF pitfalls |
| C4 | No timeout or cancel on a long kernel call | Constraint | not found in code, to confirm |
| C5 | Native save changes the last digit on a second save | Constraint, handled by tolerance | HANDOFF |

### D. Operations missing from our OCCT adapter (the trait has them)

| # | Operation | Needed by | OCCT has it? |
|---|---|---|---|
| D1 | Sweep | Sweep feature, pipe, thread, block 5 | Yes (`BRepOffsetAPI_MakePipeShell`) |
| D2 | Loft | Loft feature, block 5 | Yes (`BRepOffsetAPI_ThruSections`) |
| D3 | Split (body by plane or surface) | Split, multi-body, block 5 | Yes (`BRepAlgoAPI_Splitter`) |
| D4 | Thicken (surface to solid) | Surfacing, block 10 | Yes (`BRepOffsetAPI_MakeOffsetShape`), fragile |
| D5 | Move face, delete face (direct edit) | Move/Delete Face, heal after delete | Partly: `BRepAlgoAPI` plus `ShapeUpgrade`; no single call |
| D6 | Surface features (trim, knit, extend, offset surface) | Block 10 | Mostly yes, fragile on large models |
| D7 | Sheet metal (bends, unfold) | Block 11 | **No.** OCCT has no sheet-metal module; geometry would be our own code on top |
| D8 | Weldments (trim to member) | Block 11 | Boolean based, reachable |
| D9 | Exact mass properties for assemblies, interference, clearance | Block 7 | Yes (`BRepExtrema`, boolean common), not wired |
| D10 | Section curves, silhouettes, hidden line removal | Drawings, block 8 | Yes (`HLRBRep`, `BRepAlgoAPI_Section`) |

### E. solidcore as second kernel

| # | Gap | Evidence |
|---|---|---|
| E1 | 4 to 26 times slower per operation; slowest on cylinders | solidcore-adapter.md |
| E2 | History derived from geometry, not reported, so every name is "unverified" | solidcore-adapter.md |
| E3 | Concave blends on revolved faces refused; blend failures silent no-op on some shapes (fillet silently did nothing before PR 117) | decision log, PR 109 review |
| E4 | No distance-angle chamfer, one pair of distances per call | adapter code |
| E5 | No STEP import/export; export loses analytic surfaces | adapter, kernels.md |
| E6 | Revolve was added late (#101); shell not claimed | adapter notes |

## 2. Fix options, by cost

| Option | What | Good for | Cost | Risk |
|---|---|---|---|---|
| **1. Adapter workarounds** (our shim, our rules) | Compose operations from reliable OCCT pieces: prism plus boolean for up-to conditions, tetrahedron boolean for vertex chamfer, offset-and-extend for fillets that run off a face, retry with relaxed settings before failing | A3, A5, A7, B3 to B6, C1 | Days each, tests against closed forms | Low. Stays inside our layers |
| **2. Wire the missing OCCT operations** | Add sweep, loft, split, thicken, move/delete face to the shim and adapter, each with conformance cases and a corpus case | D1 to D5, D9, D10 | One kernel task per operation, about the size of the shell task | Low to medium. Naming from history needs care (each op's `Generated`/`Modified`) |
| **3. Better face/fillet algorithms of our own** | Full round and face fillet as rolling-ball construction: build the blend surface ourselves, trim and sew with OCCT booleans | A1, A2 | Weeks. Research quality | High. Own code in a robustness-critical area; only do it for the first narrow case (full round on parallel planar walls: it is a half-cylinder plus boolean, almost trivial) |
| **4. OCCT patch or upstream** | Fix `BRepFilletAPI` for edges ending on non-matching faces; fix `BRepFeat` volume bug | A5, B1 | Large, C++ inside OCCT, we would carry a fork or wait for upstream | High. LGPL fork maintenance; Windows build chain. Report B1 upstream either way (cheap, builds goodwill) |
| **5. solidcore as the fix** | Use its blend and sweep kernels where OCCT fails | A5? (unknown) | Adapter work plus a second kernel in one document | High. Mixed kernels in one part break naming (N1 to N6) and file identity. Not recommended; use it as a cross-check only |
| **6. Alternative sources** | Evaluate a newer OCCT release, or a patch set in the community fork | Any | Hours to check | Low |

**Rules that stay:** no silent wrong answers (check results, fail with the real reason), no kernel
type outside `collet-kernel-occt`, no mixed kernels inside one document.

## 3. Proposed order (needs the owner's approval before any build)

1. **Safety net first (Claude, small):** validity check after booleans, measured; one conformance
   case per known silent failure (B1 as a regression test that proves we never use BRepFeat).
2. **Finish block 4 end conditions (Claude, R9-9 part 2):** up to next, slanted and curved targets,
   by prism plus half-space cut, tested against closed forms.
3. **Full round and face fillet (the owner: important), vertex chamfer dropped for now.** Full round
   first on two parallel planar faces (half-cylinder plus boolean), then general; face fillet
   (face set to face set) by a Python prototype, then the adapter. Time-boxed, with the
   fallback of an honest listed limit.
3b. **Kernel-limit reporting (section 6)**, detection first.
4. **Wire sweep, loft, split (Grok or Antigravity, one op per issue)** before block 5 starts. Thicken
   and move/delete face with block 10 and the direct-edit round.
5. **Fillet that runs off a face (A5):** spend a bounded two hours (as R8-2 already did) on trying
   the extension approach in Python first; only then decide on an OCCT patch.
6. **solidcore:** keep as is (cross-check); do not spend on its gaps unless the owner wants it to become
   the default one day.

## 0. Build state (2026-12-13, after the owner approved the plan; Claude builds all of it)

All of it passes `cargo xtask check` (8 of 8) on OpenCASCADE 8.0.1.

| Gap | State | Test |
|---|---|---|
| C1 boolean validity | **Done** (`boolean_checked`) | Existing suites only; no input that breaks a boolean on purpose yet |
| B7/B8 split faces on STEP import | **Done** (`UnifySameDomain` on import) | Regression only (round trip keeps 6 faces); a STEP with split faces is still to be made |
| A1 full round | **Kernel op + `ModelingApi::full_round` done**; no feature or panel yet | 40 x 10 x 20 block, volume 8000 less two corner pieces, one cylinder face, history from the centre face; mutation-checked |
| B3/B4 up to next | **Done for flat and slanted faces** (`end: up_to_next`, new/join); curved faces too (rounded edge: volume 37000 + 250 pi, exact) | Closed forms (flat 2000 mm3, slanted 3000 mm3 boss), corpus `extrude-up-to-next` recorded on OpenCASCADE |
| D3 split | **Kernel op done**; no `ModelingApi::split` yet (needs a name table for the plane) | Block split at x = 15: 3000 and 5000 mm3, 200 mm2 new face on each |
| D1 sweep | **Kernel op done**; no `ModelingApi` or feature yet | Quarter torus pi^2 r^2 R / 2; square along line, arc, line: 100 (40 + 15 pi / 2), 2 cylinders; a profile wider than the bend fails |
| D2 loft | **Kernel op done**; no `ModelingApi` or feature yet | Frustum and prismoid closed forms; sections in one plane fail |
| A7 chamfer reasons, A6 blend validity, hollow shell message | Already in main | |

Not done: face fillet (A2), fillet that runs off a face (A5), cancel (#148, Grok), vertex chamfer
(dropped by the owner), feature layers for sweep, loft, split and full round
(a feature type needs its own corpus case, per CLAUDE.md), the kernel-limit report dialog.
Antigravity's sweep expectation of 10 planes was wrong: the flat rings of the arc are planes too (12).

## 4. the owner's answers (2026-12-13)

- **Full round and face fillet are important** (build them). **Vertex chamfer is not needed now.**
- **Report the `BRepFeat_MakePrism` wrong volume upstream: yes** (minimal public example, nothing
  from his files).
- **Sheet metal: later**, but plan it as our own code on OCCT.
- **The kernel must not be the limitation.** Improving it is a standing goal, not a one-off.
- **New roadmap item: kernel-limit reporting** (section 6).

## 6. Kernel-limit reporting (proposed roadmap item, needs the owner's approval of its plan)

**Goal.** When a modelling operation hits a kernel limit, Collet tells the user plainly and,
with their consent, sends us a report we can reproduce, so every limit becomes a fix.

- **Detect:** the adapter classes every refusal as *limit* (known gap, section 1), *failure on
  this input* (kernel gave up), or *invalid result* (caught by the validity check). Only the first
  two are prompts. Silent wrong answers are the reason the validity check after every operation
  (booleans too) comes first.
- **Prompt:** an inline message on the failed feature: what failed, the real reason, what to try
  (another radius, split the fillet, other order), and a button "Report this kernel limit".
- **Report:** a bundle the user can read before sending: operation, kernel and version, parameters,
  the failing feature plus the minimal inputs it needs (trimmed body as STEP, edges as names), the
  builder's status code. Saved as a file; sending is opt-in (a GitHub issue labelled
  `kernel-limit`, or a file to attach). No sending without the user's click; no API keys or
  project names beyond what they approve.
- **Agent:** when the agent hits a limit it reports the same way, and tries the documented
  workaround before giving up.
- **Closing the loop:** a CLI `collet-cli kernel-report replay <file>` reproduces it headless;
  every fixed report becomes a conformance or corpus case, so it can never regress.
- **Ties in:** R8-2 (blends tell the truth), the listed-limits page in the user guide.
- **Where in the roadmap:** the detection and validity check go into block 4 (small); the report
  dialog and replay tool go with block 5, before sweeps and lofts multiply the failure modes.

## 7. Standing kernel work (so it is never the limit)

- Kernel health table in `docs/`: each operation with pass count on a fixed shape set, rerun per
  OCCT version and before every block (the block-4 check script is the seed).
- Every kernel-limit report and every limit hit in the owner's own parts becomes a case.
- Time-boxed attempts at each gap in order of what the owner hits: full round and face fillet first.
- Upstream: minimal repros to OCCT for B1 and A5; watch OCCT releases for fixes.

## 5. Agent brainstorm

Issues opened for Grok and Antigravity (labels `agent:grok`, `agent:antigravity`); their answers
are added below by the reviewer.

### Antigravity (#143, 2026-12-13) - reviewed by Claude, not yet verified in code

Agrees with the order: shim and adapter first, solidcore cross-check only. **Additions worth taking:**

- **A7 chamfer message:** `BRepFilletAPI_MakeChamfer` has `NbFaultyContours`, `FaultyContour(i)`,
  `StripeStatus(ic)` (`ChFiDS_ErrorStatus`). Map them in `shim.cpp`: concrete reasons, about 20 lines.
- **B7/B8 split faces:** run `ShapeUpgrade_UnifySameDomain` as a post-pass on STEP imports before
  draft and shell (removes the failure class).
- **C4 cancel:** OCCT 8 `Message_ProgressIndicator` (`UserBreak`) works in booleans, fillets, offset
  and meshing: an atomic cancel flag gives real mid-operation cancel without patching OCCT.
- **New gap, closed hollow shell** (shell with no open face, from #133): `MakeThickSolidByJoin`
  drops the outer shell when `open` is empty (`shim.cpp:630-643`). Fix: inward offset solid and a
  boolean cut, or a two-shell solid with the inner reversed. **Check this one first; it is a
  reachable user case.**
- **A5 fillet off a face:** before the extension approach, try `SetFilletShape(ChFi3d_Polynomial)`
  and `ChFi3d_QuasiAngular` (zero cost). Expected failure modes: non-planar stopping face, a
  half-space cut clipping nearby geometry, history remapping through the extra cut.
- **A1 full round:** OCCT fails at r = t/2 because the centre face goes to zero width. Compose
  instead: tangent half-cylinder plus boolean. Works for parallel planar sides; fails for curved or
  non-parallel sides, or a centre face shorter than t/2.
- **A2 face fillet:** OCCT does not expose it in `BRepFilletAPI_MakeFillet`. Cheapest: analytic pairs
  only (plane-plane, plane-cylinder): offset both faces by r, intersect (`GeomAPI_IntSS`), sweep a
  pipe along the spine, trim by boolean. Risks: multi-branch intersections, self-intersecting spine,
  name disturbance. **No general rolling-ball solver.**
- **Frequency ranking (his view):** up to next and slanted/curved targets; sweep and loft; full
  round and run-off fillet; draft/shell on split faces and hollow enclosures; split and thicken;
  boolean validity and cancel.
- **Proposed task:** wire `Op::Sweep` (`BRepOffsetAPI_MakePipeShell`), history from
  `FirstShape/LastShape/Generated`. Tests: 90 degree elbow r5 on R30, volume pi^2 r^2 R/2 to 1e-4,
  faces {plane 2, torus 1}; 10x10 square along an L path, volume 100(40 + 15 pi/2), faces
  {plane 10, cylinder 2}; a self-intersecting bend must fail cleanly with no body kept.

Claude's note: **the owner ranked face fillet important, so the analytic-pairs-only limit must be
stated to him** (plane-plane and plane-cylinder cover most real cases; general face sets stay a limit).

### Grok (#142)

No answer yet (2026-12-13 05:16 UTC); the owner is checking whether it was started.
