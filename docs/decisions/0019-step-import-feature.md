# ADR-0019: STEP import is a feature that keeps the file, and names faces from geometry

Status: decided by Claude (R6-2), for the owner's review

## Context

A STEP file has no face names (R6-0 checked this on OpenCASCADE 8.0.1: faces are written as
`ADVANCED_FACE('', ...)`, no names, no colours). The kernel lists faces in an order that is
stable on one machine but is an enumeration order, which rule N1 forbids as a reference. Yet
a fillet on an imported edge has to survive a rebuild, a reload and a changed kernel. The
project must also stay self-contained: a feature that stores a path to the file on one
machine breaks when the project is copied or sent.

## Decision

**The file is kept in the part.** `parts/<dir>/imports/<sha256>.step`, next to `features/`.
The name is the SHA-256 of the file's text, so the same file twice is one file and a changed
file is a new name. STEP is text (ISO 10303-21), so the project format stays text; bytes that
are not UTF-8 (a degree sign in a legacy code page) are replaced rather than refusing the
file. A `.colletprt` packs the folder as it is (ADR-0017), so the file is inside the package.
`Part::imports` holds them in memory (shared `Arc<str>`, so undo is cheap). A file that no
`builtin/import` feature names any more is not written on save: deleting the feature takes
its file along. Limit: 64 MB per file.

**One feature, `builtin/import`.** Definition: `{"file": "<sha256>", "bodies": ["<fingerprint>", ...]}`.
It declares no inputs a person edits (ADR-0015 has nothing to show), so the property panel is
empty and the file is chosen when it is imported. Each solid of the file becomes one body of
the part.

**Commands.** `part.import_step` (a mutation: `content` is the text, or `path` is read by the
session before the command runs, so the command is still a function of the document and a
journal replays without the file) and `part.export_step` (an effect: `path`, written by the
session from the working copy, visible bodies, up to the rollback bar).

**Faces are named from their geometry** (`feature/imported/#k`), in the part's frame:

1. *Class key*: the surface class and its parameters. Plane: outward normal and offset.
   Cylinder: axis direction (sign normalised), the axis point nearest the origin, radius.
   Cone, sphere, torus likewise. Anything else: its area. Lengths are quantised to a millionth
   of the part's size, rounded down to a power of ten, so a small edit that does not change
   the size's decade does not move any name; directions to a millionth.
2. *Tie-break*: faces that share a class key (two halves of a cylinder) get a second key, the
   face's own point, quantised the same way.
3. *Still tied*: the faces keep one shared name, are marked unverified (N6), and the import
   feature carries a warning. A reference to that name selects all of them. Nothing is guessed.

`k` is a 32-bit FNV-1a digest of the key text, a stable function of the geometry and nothing
else. Re-importing the same file gives the same names; importing an edited file keeps the
names of the faces the edit did not change (corpus case `step-import`: a taller block keeps
five of its six face names, and a chamfer that names the bottom face stays resolved).
Faces with a unique name are *verified*: the geometry names them exactly.

**Body order.** The kernel's body order is an enumeration order too. When the application
imports from a path it asks the kernel once for each solid's *fingerprint* (a digest of the
sorted face keys of the body, independent of face order and of the feature's id) and records
them in `bodies`, in file order. A rebuild makes the bodies in that order, whatever order a
kernel lists them in. Bodies the record does not list (the file in the part was replaced) follow
sorted by fingerprint with a warning; without a record all bodies are sorted by fingerprint.

## Consequences

- Imported geometry works with fillet, chamfer and every later feature, the same API a script
  gets (`ModelingApi::import_step`).
- A project with an import is bigger by the file; STEP is 15 KB for a block, hundreds of KB
  for an assembly. Git stores it once per distinct content.
- A *moved* face has a new name: a reference to it is lost, as for any feature edit that
  removes the thing it named, and the user repairs it in the usual way.
- Faces of a body that differ only by a tiny amount across the quantisation boundary can be
  told apart by their second key; the case is far below the file's own tolerance, so it is
  accepted.
- The format of the project files does not change (`format` stays 1): `imports/` is a new
  folder and `builtin/import` a new feature type; older readers keep unknown files, so a
  project that uses them still loads in this version and ignores them in an older one only
  when the feature is unknown (it is kept as it is).
