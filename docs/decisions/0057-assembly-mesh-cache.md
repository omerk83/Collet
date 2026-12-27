# 0057: Assembly parts are drawn from a mesh cache

Status: decided by Claude (task 19-5), for the owner's review.

## Context

Opening an assembly built every part before anything showed, and every check built them again.

## Decision

- **Cache what is seen.** A part's display bodies (mesh, and the name and shape of every face,
  edge and vertex) are kept in the `display` folder of the cache folder, one file per part and
  configuration. Drawing, picking and mating read them, so opening builds no geometry.
- **The key is everything that decides them:** the digest of the part and the parts it inserts,
  the configuration, the kernel and its version, and the program file itself. A new build of
  Collet therefore builds each part once again, so names never come from older code.
- **Not cached:** parts with scripted features (their scripts are not in the key) and parts with
  a failed feature.
- **Geometry on demand.** A check, or a mate on a reference feature, builds the part. The session
  keeps what it built, and so does the thread that runs checks for the next check.
- **Size:** 1 GiB, the entries used longest ago go first. A damaged entry is built again. The
  folder can be deleted at any time.
- A tag in the 3D view now holds 4096 bodies (it held 1024, which 500 two-body parts overflow).

## Consequences

- With every part cached, 500 components open in about 0.1 s before drawing (release build,
  10 different blocks, no mates).
- The first opening on a machine, or after an update, still builds each different part once, on
  the window thread.
- **In the window**, drawing again redoes only the bodies that moved: a copy that stands where
  it did keeps its placed mesh, its display geometry and its graphics buffers. At 500 components
  a drag step costs about 10 ms of processor time (it was about 230 ms).
