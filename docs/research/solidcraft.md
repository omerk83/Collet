# SolidCraft and solidcore: fork, reuse, or start fresh?

Status: research for Part A. Evaluated 2026-11-13 at SolidCraft `a4816f1` (v0.41.0) and the
vendored solidcore at the same commit. Everything below marked "ran" was built and run in this
session; everything marked "read" comes from the source or docs at that commit.

## Recommendation

**Option (c), build our own application, with a narrow form of (b): treat solidcore as a second,
experimental kernel adapter behind our kernel interface, and contribute fixes upstream when we
find them.** Do not fork SolidCraft, and do not depend on SolidCraft's application crates.

SolidCraft is much better than its age suggests, and this recommendation is not a judgment on its
quality. It is a judgment on fit: the four things this project is about (a SolidWorks-style UI, a
FeatureScript-style scripting layer in the feature graph, git-based versioning with a diffable
file format, and pluggable kernels) all sit in SolidCraft's foundations, where a fork would
conflict with upstream on every merge, and the one layer we would most like to reuse as-is, its
UI, is the one layer its licence does not let a fork ship.

## What SolidCraft is today (measured)

| Fact | Value | How checked |
|---|---|---|
| Version, date | 0.41.0, head commit 2026-11-13 09:17 UTC | `git log` |
| Activity | 130 commits on 2026-11-12, PR numbers near 15,900, daily releases | `git log`, ROADMAP.md |
| Size | about 1.1 M lines of Rust in `crates/` and `apps/`, plus about 1.5 M in vendored solidcore (1.0 M kernel, 0.4 M goldens) | `wc -l` |
| Tests | about 15,500 `#[test]` functions in the app workspace | `grep -c` |
| Commands | 642 registered commands (131 sketch, 36 solid, 22 timeline, 65 render, ...) | ran `solidcraft-cli commands` |
| Build | `cargo build --release -p solidcraft-cli`: 22 min wall on 4 cores, 840 MB binary | ran |
| Licence | MIT OR Apache-2.0 for code, **except** `crates/ui-kit`, `crates/look`, `crates/theme`, name and icons, which are under a separate "Brand and Interface Licence" | read `LICENSE-BRAND`, `NOTICE` |
| Kernel | solidcore only (truck was removed). solidcore is a Rust port of NVIDIA SMLib, Apache-2.0, API 0.0.x "experimental", developed inside the SolidCraft repo | read |
| UI | egui + wgpu, Fusion-360-style (timeline bar at the bottom, browser tree), desktop and wasm | read |
| Agent | MCP server (`solidcraft-cli mcp`, headless or bridged to the running app), and an in-app chat panel that connects to external coding agents or an OpenAI/Anthropic-compatible endpoint | read `docs/mcp.md`, `docs/agent-chat.md` |
| Development model | AI agents are first-class contributors (`AGENTS.md`, 19 skills, draft-PR claims), guarded by many `cargo xtask` ratchets | read |

### It passes our hardest acceptance scenario

I ran definition-of-done scenario 1 through `solidcraft-cli`
(`spikes/naming-spike/solidcraft/`): a 40×20 rectangle driven by a parameter `W`, extruded 10, a
circle sketched on the top face and cut through, the four vertical edges filleted at 2 mm. Then
`W` → 60, and then a pocket feature inserted *before* the hole and the fillet.

| Step | Volume (mm³) | Expected | Faces | Feature errors or warnings |
|---|---|---|---|---|
| base, W = 40 | 7180.2655 | 7180.2655 | 11 | none |
| W = 60 | 11180.2655 | 11180.2655 | 11 | none |
| W = 60 + inserted pocket | 11116.2655 | 11116.2655 | 16 | none |

The saved fillet stores `"edge_names": ["F2:side:l1|F2:side:l4", ...]` beside the picked points:
faces named by feature and sketch curve, edges by the pair of faces they separate. This is the same
scheme our own spike arrived at independently on OCCT (`spikes/naming-spike/naming_spike.py`),
which is good evidence the scheme is right.

It also passed all eight cases of our kernel benchmark, including move-face, which SMLib's own C++
API does not offer. See [kernels.md](kernels.md).

## How it handles persistent naming (read, and confirmed by the run above)

- The kernel reports, per operation, where each result face and edge came from
  (`solidcore-record/src/brep/history.rs`: `FaceOrigin::{Face, Profile, Cap, Edge, Offset}` and
  `Change::{Kept, Modified, Split, Merged, Generated}`).
- `crates/doc/src/lineage.rs` and `history_names.rs` compose that history into names:
  `F<feature>:side:<sketch curve>`, caps by role, blend faces as `F<n>:blend(<edge>)`, pieces of a
  split face qualified by their neighbours, edges as `<face A>|<face B>`.
- `name_lookup.rs` resolves a stored name in four steps: exact, merged/qualified piece, nearest
  piece of a split face, and finally a fall back to recorded geometry with a warning.
- A corpus test rebuilds 154 designs and checks every name (`naming_corpus.rs`).

Its own contributors document the remaining weaknesses in
`docs/design/persistent-naming-proposal.md`, and they are worth taking as lessons:

1. Lost names fall back to "the nearest edge now", which can silently move a fillet to another
   body (their issue #4341).
2. Names are saved as text with ad hoc suffixes. Parsing compares feature numbers, and feature
   numbers follow creation order, so a reorder can change how a name is read.
3. Tie-break ordinals (`#1`, `#2`) can come from the kernel's face order, so two kernels name the
   same face differently (their issue #5198).
4. A split reference resolves to the nearest piece, not to all pieces.
5. Body identity is the display name.
6. Feature ids are a sequential counter (`next_id`), which two branches would both advance.

Our design ([architecture.md §5](../architecture.md#5-persistent-naming)) adopts the history-based
approach and fixes each of these from the start.

## Fit against the requirements

| Requirement | SolidCraft today | Gap for us |
|---|---|---|
| SolidWorks/Onshape-style UI (feature tree left, CommandManager ribbon, PropertyManager) | Fusion-style: timeline bar, browser, dialogs | The UI must be redone, and see licence below |
| Agent sidebar with plan, tool log, preview with Accept/Reject, one undo group per turn | Chat panel that drives the app through MCP; batches are all-or-nothing; no staged preview of a proposed change | Preview/accept/reject and turn-level undo are not there |
| Same command API for UI, agent and scripts | Yes: "everything is a command", 642 commands with schemas being added | Good match. Copy this |
| Scripted features like FeatureScript | "Scripts" are JSON command lists. Plugins are WASM components that run commands; "plugin-defined parametric feature types are future work" (README). The feature set is a closed Rust enum (`FeatureKind` in `crates/doc/src/document.rs`) | Core gap. An open feature registry is a different document model |
| Persistent naming | History-based, works in our test | Good. Known weaknesses listed above |
| Native format: text, diffable, cached geometry separate | `.sc` is a ZIP with one `document.json` plus a geometry cache and blobs. Plain JSON is supported too. One file per design | One large JSON per design merges badly in git; ids are sequential |
| Versions, branches, merge, visual compare | None. No version, branch or history commands exist in the registry | Core gap |
| Auto-save and crash recovery | Yes | - |
| STEP, STL, 3MF, OBJ, IGES | Yes, own Rust STEP reader/writer | Works in our test. See kernels.md for a cross-kernel precision note |
| Send to slicer | `file.send_to_slicer`, `file.slicers` exist | Could learn from it |
| Pluggable kernels with capability flags and a conformance suite | No kernel trait. `crates/doc` calls `solidcore-ops` directly. Project rule: "No GPL/LGPL/AGPL code, not even reading it (OpenCASCADE, ...)" | Core gap, and an OCCT adapter could never go upstream |
| Plugins: commands, panels, overlays, out-of-process solver jobs | WASM component plugins, `commands@0.1` only, experimental; panels are an RFC | Different direction from our out-of-process engineering plugins |
| Assemblies, sheet metal, rendering, drawings | Assemblies and sheet metal exist, drawings in progress | Far ahead of where we will be for a long time |

## Why not fork (option a)

1. **The licence does not let a fork ship the UI.** `LICENSE-BRAND` covers `crates/ui-kit`
   (53 k lines: controls, ribbon, panels, preferences, window chrome), `crates/look` and
   `crates/theme`. Section 3 requires written permission to use them "in another program",
   to distribute them "other than as part of SolidCraft", or to distribute a fork "with a look
   that could be taken for SolidCraft's". The 375 k-line `ui-egui` crate is MIT/Apache but is
   built on those crates. A fork therefore has to replace the UI kit and re-skin everything
   before its first release. Since we want a different UI anyway, the UI brings little.
2. **Upstream moves about 130 commits a day in the same files we would have to change.** The
   document model, the feature enum, the file format and the reference storage are exactly what
   we need to restructure. A fork would be a hard fork from day one: we would own roughly 1.5 M
   lines of code we did not write, with one human and rationed AI time. The largest source files
   are 11–16 k lines each (`crates/doc/src/eval.rs` is 11.7 k), which is hard for a successor
   model to hold.
3. **Its foundations are decided differently, on purpose.** Single kernel, closed feature enum,
   wasm/browser build as a hard requirement, no copyleft dependencies ever. These are coherent
   choices for SolidCraft and wrong for this brief (pluggable kernels, OCCT as an option,
   desktop only, scripts as features).

## Why not depend on its application crates (broad option b)

The crates are not published on crates.io; they are path dependencies inside a monorepo with no
API stability promise and daily releases. `solidcraft-doc` and `solidcraft-engine` together are
about 400 k lines and embody the single-kernel, closed-feature design. The one crate that looked
separable, `solidcraft-sketch` (35 k lines, the constraint solver), still pulls `geom` and
`profile` and tracks the monorepo. A git dependency on a tree that changes this fast, for a
component as central as the sketch solver, would put our stability in someone else's hands.

## What we do reuse (narrow option b)

- **solidcore as a kernel adapter.** It is Apache-2.0, pure Rust, reports history natively, and
  passed our benchmark. Its public seam is three crates (`solidcore-ops`, `solidcore-tess`,
  `solidcore-record`). We pin a commit and wrap it behind `KernelAdapter`. It is the best
  available test that our kernel interface is truly kernel-neutral, and it gives us a no-C++
  build path. It is not the primary kernel yet; see [kernels.md](kernels.md).
- **Ideas, credited in [prior-art.md](prior-art.md):** history-based naming, "everything is a
  command" with typed contracts, ratchet files that only shrink, measure-to-verify agent skills,
  a naming corpus as a regression gate, a kernel case ladder.
- **Upstream contributions.** When our conformance suite finds a solidcore defect, we report it
  with a minimal case. Their process expects a draft PR per claim and CI as the gate.

## Risks of this recommendation, stated plainly

- SolidCraft may add versioning, scripted features and a better agent flow within months at its
  pace. If it does, the honest move is to re-evaluate, and the handoff lists this as a standing
  question. Our differentiators would then be the UI model, kernel choice and the engineering
  plugin layer.
- We will be far behind on feature breadth for a long time. The brief accepts that ("a few
  robust features beat many flaky ones"), but it should be a conscious choice.
- If you would rather have the features now and can live with a Fusion-style UI and one kernel,
  the alternative is to use SolidCraft and contribute a "classic CAD" workspace and versioning
  there. I do not recommend it for this brief, but it is the cheapest path to a working tool.
