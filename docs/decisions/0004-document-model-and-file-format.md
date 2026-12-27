# ADR-0004: Data as the source of truth; one JSON file per feature; random stable ids

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §3](../architecture.md#3-document-model-and-native-file-format).

## Context

The native format must be text, readable and git-diffable, store intent rather than geometry,
and be shared by hand edits, the agent and scripts. Zoo makes a program (KCL) the source of
truth; SolidCraft uses one JSON document per design with sequential feature ids.

## Options

- **A program as the source of truth** (KCL, FeatureScript, Python). Every GUI edit becomes a
  rewrite of arbitrary user code; models write a new language badly; references become
  hand-managed variables.
- **One JSON or TOML document per part.** Simple, but every change touches the same file, so
  branches conflict in git and diffs are noisy.
- **A folder per part, one JSON file per feature**, an ordered id list in `part.json`.
- **A database file (SQLite).** Not diffable.

## Decision

The document is data: a project folder with `project.json`, `parts/<name>/part.json` and one
file per feature. The mutation language is commands (ADR-0005). Code appears only inside scripted
feature definitions (ADR-0009). Ids are short random strings minted once (`f_7kq2m9xa`), never
reused, never compared for order. Canonical JSON writer: fixed key order, LF, shortest
round-trip numbers; load then save is byte-identical. Every file carries an integer `format` and
is migrated forward by single-step migrations. Unknown feature types are preserved verbatim.
Derived geometry lives in `.collet/cache/`, git-ignored.

## Consequences

- Plain `git merge` already works at feature granularity; our merge (ADR-0008) does better.
- Two branches can add features without id collisions.
- No comments in JSON; features have a `note` field.
- The same JSON is the file, the command parameter and the agent tool input: one schema to
  learn, validate and migrate.
- Invariants: byte-identical round trip; unknown features never dropped; no kernel indices or
  pick coordinates stored as selections.
