# ADR-0021: Version history lives in `history/` of the `.colletprt`

Status: decided by Claude (R6-4), for the owner's review. Builds on ADR-0008 (versions through
libgit2) and ADR-0017 (one file per part). Library check: `docs/research/block-3-checks.md` §2.

## Context

ADR-0017 reserved an empty `history/` folder in the package for block 3. ADR-0008 says what a
history entry, a named version, a branch and a restore are, and that merge works on the parsed
model. This ADR fixes where the bytes go and how the pieces are cut.

## Decision

- **`history/` holds a bare git repository** (`HEAD`, `config`, `objects/`, `refs/`). The
  package is still a stored zip of the files on disk; git's loose objects are already
  compressed, so nothing is compressed twice. A folder project uses the `.git` of its own
  folder instead (ADR-0008); the project's files are not touched, the index is kept in step.
- **The repository is made when the first entry is written.** Opening, saving and closing a
  project that was never edited changes no file, so the package keeps its bytes (tested). When
  an unpacked package lacks the empty folders git needs (`objects/`, `refs/heads`,
  `refs/tags`; a zip of files does not carry them) they are made again on open.
- **One entry per committed undo step**, `Actor` as a trailer (`Actor: user`, `agent:<provider>/<model>`,
  `script`, `plugin`, `cli`). The commit tree is the project's files exactly as `save` writes
  them (not the rollback bar, not `.collet/`). The first entry of a project without history,
  `Start`, holds the state the session opened with. Undo and redo record nothing: the next step
  records the state it leaves. An agent turn is one transaction, so one entry.
- **A folded run is one entry.** `fold` replaces the newest entries by one (a squash) — the one
  exception to "history is never rewritten" — and only if none of them is a merge or has a
  named version or another branch pointing at it. Otherwise the entries stay.
- **Named versions are annotated tags** (`v1`, `v2`…); the message holds the name and a note.
  The user's name is free text; the tag name is internal.
- **Restore** records a new entry with the old tree. **Branches** are git branches; names must be
  valid git branch names (the panel turns user text into one). Switching returns the files; the
  caller puts them into the document.
- **Merge** is three-way on the files of the project at the merge base and the two heads. A file
  changed on one side is taken. A file changed on both sides is parsed and merged by JSON key;
  lists whose elements have an `id` (sketch entities, constraints) are merged by that id; lists of
  strings (feature order of a part) as sets, the order of the elements both sides kept being
  taken from the side that changed it. What both sides changed differently (a value, or a
  deletion against an edit) is a `Conflict` named by file and JSON pointer; the caller settles
  each with a `Resolution` (ours or theirs) and merges again. Nothing is recorded until no conflict
  is left. The merge entry has two parents. A branch that only moved ahead is fast-forwarded. The
  check by rebuild ADR-0008 asks for belongs to the caller that has a kernel (R6-5).
- **Entries are written off the frame**: `collet_vcs::History` runs a writer thread; the session
  hands it a clone of the committed snapshot (cheap, shared) and the thread serialises and writes.
  Reads wait for the writes before them. `Session::save` flushes first, so the package is never
  packed half-written.
- **libgit2 without network.** `git2` with `default-features = false`: no https, no ssh. Sync
  (a later block) turns them on and updates `THIRD_PARTY_LICENSES.md`.

- **Undo takes a merge back.** A merge is one undo step. Undoing it moves the branch back to
  the head it had before, so the other branch counts as not merged; redo puts it back. This is
  the second exception to "history is never rewritten". It lasts for the session, like the undo
  stack.

## Consequences

- Package bytes stay deterministic for a given history; two histories of the same edits differ
  (commit times), so the package is no longer a function of the model alone once it has edits.
- Save As takes the history along, between `history/` of a package and `.git` of a folder, in
  either direction (the owner, 2026-12-24). Only entries, branches and named versions move; a
  repository's settings, hooks and remote addresses do not, so none end up in a shared file. A
  target folder that is a git repository already keeps its own history.
- Recovered (crash) steps are not recorded one by one; the next step records the state.
- The folder layout stores only project files in its commits; other files already tracked in the
  folder's repository would show as removed in our entries. Revisit if folder projects with their
  own git use become common.
- Restoring, switching and merging change the whole document, so they go through one registry
  command, `document.replace` (R6-5): the session reads the files of the entry or branch from
  the history and hands them in as text (as `part.import_step` gets its STEP text), so the
  handler stays a function of the snapshot and its parameters and a journal replays. It is one
  undo step; rollback bars survive for parts and features that still exist. Restore records its
  new entry through the store; switch and merge record nothing more, because the store has
  already moved the branch. After a merge the session rebuilds and tells the panel how many
  features no longer build (the check by rebuild); the merge stays recorded, and restoring the
  entry before it takes it back.
- The Versions panel (R6-5) is a tab of the feature tree's column. Compare builds both versions with
  the session's kernel and matches bodies by (part, feature, slot): only in the newer is added
  (green), only in the older removed (red, drawn from the older build), the mesh differs
  changed (amber). The list of changed parts, features and parameters is a diff of the two
  loaded projects by id.
- The `VersionStore` trait is the swap point for `gix` (R6-0 recommended `git2` now).
- **The merge screen (15-3).** `preview_merge` works a merge out without recording anything. The
  panel builds mine, theirs and the merged result, draws the chosen one with the compare colours
  against mine, and lists the conflicts by name. Clean merges wait for "Accept merge" too. An
  edit made while the screen is open works it out again.
- An optional list that is left out when empty (`configurations`, ADR-0039) still merges by id
  when one side removed its last element.
