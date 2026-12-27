# ADR-0008: Git through libgit2, hidden behind a version model; feature-level merge

Status: accepted by the owner, 2026-11-13, with history granularity decided as below. Detail: [architecture.md §9](../architecture.md#9-versioning-and-storage).

## Context

The brief asks for Onshape-style versions, branches, merge, compare and restore, with agent
changes attributed, no git knowledge needed, plain git still usable, sync to GitHub or GitLab,
and sensible handling of large binaries.

## Options

| Option | For | Against |
|---|---|---|
| Git via libgit2 (`git2` 0.21) | Complete: commit, branch, merge, fetch, push, credentials | C dependency (GPL-2.0 with a linking exception, compatible with any project licence) |
| Git via gitoxide (`gix` 0.90) | Pure Rust | Write and network side (push) still incomplete |
| Jujutsu `jj-lib` 0.47 | Operation log, first-class conflicts | API explicitly unstable |
| Custom content-addressed store | Full control | Reinvents git; loses hosting and tools |
| Pijul, Fossil | Interesting models | No ecosystem |

## Decision

- A project folder is a git repository driven by the app through `git2`, behind a
  `VersionStore` trait.
- User model: working state (auto-saved, not a commit); history entries (commits: one per
  committed manual edit, Onshape-style; one per agent turn; one per named version); named versions (annotated tags, with
  a thumbnail); branches; restore (a new commit with the old tree, never a rewrite); compare.
- Commits carry an `Actor` trailer (`user`, `agent:<provider>/<model>`, `plugin:<id>`).
- Merge is done on the parsed model, three-way, by id at feature, parameter and sketch-entity
  level, then checked by a rebuild. Same field changed differently is a conflict the user
  resolves per feature.
- Large binaries are content-addressed blobs referenced by Git LFS pointer files.

## Consequences

- Every committed manual edit (one undo step) is a history entry, as in Onshape; an agent turn
  is one entry. The owner chose this over batching manual edits. Commits are written in the
  background and the history panel groups consecutive manual entries so the list stays readable.
- The MVP shells out to `git-lfs` for blob transfer when a remote is used.
- One diff implementation serves compare, merge preview, agent preview and the agent's
  `version_compare` tool.
- The UI never shows git vocabulary; errors from libgit2 are translated.
