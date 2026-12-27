# ADR-0022: A pick belongs to one body

Status: decided by Claude (R8-3), for the owner's review. The number is the next free one at the
time of writing; the reviewer renumbers if round 7 took it.

## Context

the owner's round 6 note 5: a cut split a block in two, and a fillet picked on one half damaged
the other. After a split both halves carry the same face names (they come from the same
features), so an edge name resolved on every body of the part, and `select` in
`collet-rebuild` returned the edge of each half. Two more things were wrong underneath:

- which half keeps the old body's key (`BodyKey`, ADR-0018) was whichever the kernel listed
  first (`continue_body`), which is kernel enumeration order and breaks the rule against it;
- a name can be unambiguous when picked and ambiguous later, so the pick has to say where it
  was made.

## Options

- **A selection may carry the body it was picked on.** Small, additive, readable in the
  file, and uses the key the Solid Bodies folder already has.
- **Make names unique across bodies** (a body component inside every name). It changes every
  name text, every file and the corpus (N5, N3), for a case only splits cause.
- **Pick by position or nearest** (the hint). Forbidden: no nearest-geometry fallback.

## Decision

1. A reference (`face`, `edge`, `vertex`) may have `"body": {"feature": "f_x", "slot": 0}`,
   the `BodyKey` of the body it was picked on. A query has no `body`; the references inside
   it do. `select` evaluates a tagged reference only on that body; on every other body it is
   `Lost`, and the merge across bodies keeps the outcome of the body that has it. A tagged
   reference whose body no longer exists is `Lost` and shows as such. There is no fallback to
   another body.
2. A reference without `body` means what it meant before (the entity on every body that has
   the name), so every existing file reads and writes byte-identically and no format bump is
   needed (ADR-0004).
3. The window and the agent's pick tools write `body` when the part has more than one body at
   that point of the history (`DisplayBody` entities carry it in their reference). A part
   with one body writes nothing new. When looking a stored selection up in the view, one
   without `body` still matches the entity on any body.
4. When an operation leaves several pieces of one body, the piece with the largest volume
   continues the old body's key; the others become new bodies of the feature, ordered by
   volume (largest first), then by centre of volume x, y, z. Both are measured in the part's
   coordinates to 0.0001 mm (volume 0.0001 mm³); they do not depend on the order the kernel
   lists things. Pieces equal in all of them are the same shape in the same place. If a kernel
   cannot report mass properties, a split fails with a message instead of guessing.

## Consequences

- Corpus case `split-body` (recorded on OpenCASCADE, also under `--renumber`): a block cut in
  two by a slot, a fillet on one half only; the other half's volume is unchanged. Without the
  tag the same fillet changes both halves.
- A split can move which half keeps the key compared with files made before this ADR
  (formerly kernel order). Their bodies then swap keys, so looks (colour, name, hidden) set
  on a half may land on the other. This is the price of removing kernel order; it is stated
  in the pull request.
- A body whose key changes because the cut moves (a dimension edit that makes the other half
  larger) hands its key to the other piece, and picks tagged with the old key follow the key,
  not the shape. This is visible (the pick moves or is lost), never silent geometry damage.
