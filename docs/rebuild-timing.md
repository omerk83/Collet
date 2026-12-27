# Rebuild time on a long tree

Baseline for task 14-4 (an edit under 2 s on 300 features). Measured 2026-12-23 in the cloud
sandbox (4 cores), release build, OpenCASCADE 8.0.1, three runs of
`crates/collet-app-core/tests/long_tree.rs`. The part is a plate with 149 through holes, each
its own sketch and cut: 300 features. It is one shape of part, not all of them.

    cargo test --release -p collet-app-core --test long_tree -- --ignored --nocapture

| Rebuild | Features reused | Time |
|---|---|---|
| Full | 0 | 36 to 46 s |
| No change | 300 | under 0.01 s |
| Last hole edited | 298 | 0.7 s |
| Middle hole edited | 150 | 49 to 51 s |
| Plate depth edited | 1 | 46 to 66 s |

Meshing the finished body adds about 0.6 s.

## Where the time goes

- **Through all** measures the body by meshing all of it (`part_bounds` in
  `collet-rebuild/src/builder.rs`): 16 s of the full rebuild, 22 s of a middle edit. A bounding
  box from the kernel, or one kept with the body, should remove most of this.
- **The booleans**: 24 to 28 s. Naming (`compose`) is about 0.05 s.
- One cut on the finished plate costs about 0.7 s, half boolean and half bounds.

## After the bounds change (2026-12-23)

"Through all" now takes the kernel's own box (`KernelAdapter::bounds`) instead of a mesh. Same
test, same sandbox, one run:

| Rebuild | Before | After |
|---|---|---|
| Full | 36 to 46 s | 16 s |
| Last hole edited | 0.7 s | 0.2 s |
| Middle hole edited | 49 to 51 s | 13 s |
| Plate depth edited | 46 to 66 s | 19 s |

The gain is larger than the meshing time measured above; why was not looked into. What is left is
mostly the booleans.

## What this means for 14-4

- (Written before the bounds change.) Every hole changes the one body, so every later cut depends on an earlier one. Skipping
  features that do not depend on the edit cannot help here by itself.
- Under 2 s for a middle edit of this part needs much cheaper later features (for example,
  cuts applied together in one boolean) or a rebuild that shows the result before it is done.
  Removing the bounds mesh alone leaves about 28 s.
- A middle edit took longer than a full rebuild, although it builds half the features. The
  cause is not known.

## After measuring flat faces without adaptive integration (2026-12-24)

Half the remaining time was integrating face areas to a tolerance. Same test, same sandbox,
release build:

| Rebuild | Before | After |
|---|---|---|
| Full | 21 s | 10 to 13 s |
| Last hole edited | 0.4 s | 0.2 s |
| Middle hole edited | 18 s | 8 to 9 s |
| Plate depth edited | 21 s | 10 s |

(The "before" column was measured just before the change, with a later main than the tables
above.)

## Why an early edit does not reach 2 s

An edit of an early or middle feature rebuilds every later cut, because each one changes the
single body the next one starts from. For 75 to 150 cuts the booleans alone take several
seconds in OpenCASCADE (about 40 ms each with 100 and more holes in the plate), and each
result is then described and measured. Running the boolean in parallel did not help. Getting
under 2 s would need the cuts applied together in one boolean, or showing the model before
the rebuild is done; neither is built. An edit near the end of the tree is well under 2 s.

The freeze bar (ADR-0046) does not change this: a frozen feature cannot be edited. It only
keeps a parameter change from rebuilding the frozen features.
