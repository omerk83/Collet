# ADR-0066: Packages come from a registry of files, and run only once allowed

Status: Decided by Claude (24-1), 2026-12-25. Where Collet's own registry lives is not decided
here: it is the owner's choice.

## Context

Scripts and plugins are to be shared (block 9, task 24-1; architecture §8 and §13): install,
update and remove a package, refuse a changed one, and warn before a third-party script first
runs.

## Decision

- **A registry is static files**: `index.json` and `packages/<name>/<version>/`. The index
  lists every file of every version with its SHA-256; `collet-cli packages index` writes it and
  refuses to change what a published version holds. A registry is read from a folder (a git
  checkout works) or an `https://` address (the raw files of a git repository work). Collet's
  `git2` is built without network transport, so nothing is cloned.
- **The location is a setting**, `package_registry` in the person's `settings.json`, or
  `--registry`. There is no built-in default.
- **A package** has `package.json` (`name`, `version`, `kind`: `scripts` or `plugin`,
  `description`, `license`, and for scripts `features`: file, id and version of each).
- **Script packages are vendored into the project** (`scripts/<name>/`), plugin packages into
  the person's `plugins/` folder. Each has a `packages.lock.json` recording every hash. A
  download that differs from the index, a published version whose content changed, and
  installed files that were edited, added or removed are all refused.
- **First run**: an installed script package runs nothing, not even its declarations, until the
  person allows it. Until then its features are listed from `package.json` and fail with the
  reason. The yes is for one name and content hash, on one computer, and is kept in
  `allowed-packages.json` in the configuration folder, never in the project: a project sent to
  someone cannot bring its own permission. There is no agent tool for allowing.
- Installing is not a document command: like writing a script file, it is not an undo step.

## A project's own script files

A project can carry `scripts/*.ts` that someone else wrote, and nothing reliable says where a
file came from. So a script file runs only if Collet has seen that very text on this computer:
Collet wrote it (the agent's `script_write` included), or the person said yes to it. The answer
is remembered once per computer, with the same question as for packages. Someone who edits
scripts in another program can allow a file's later edits too: in the window until the project
is closed, with `collet-cli --later-edits` for the file in this project at this path. A script that waits is not run: features made with a text that was
allowed before fail with the reason, others are of an unknown type until allowed. The test
corpus runner and the tests run their own scripts without asking.

## Limits

- An agent can rewrite a waiting script with `script_write`, which then counts as written here.
  It is sandboxed like any script.
- "Later edits" trusts whatever is at that path afterwards, also a newer copy of the project
  saved over it.

- Hashes prove that a package is what the index said, not who wrote it. There are no
  signatures. The recorded source travels with the project and is shown as a claim.
- Plugins are not sandboxed. Their ask-before-first-run is the one they already had; the lock
  adds that a packaged plugin that was changed is not offered.
