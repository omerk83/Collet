# ADR-0017: A part is one `.colletprt` file

Status: accepted (2026-11-15, the owner's block 2 decision; built in R5-6)

## Context

A project was a folder of JSON files (ADR-0004). The owner wants a part to be one file he can send,
copy and open with a double click, with its history inside. `.colletasm` is reserved for
assemblies (phase 3).

## Decision

- A `.colletprt` is a **zip of the project tree exactly as it is on disk** (`project.json`,
  `parts/<name>/part.json`, `parts/<name>/features/<id>.<kind>.json`; ADR-0004, unchanged,
  same `format` numbers) plus an empty `history/` folder reserved for the versions of block 3
  (ADR-0008).
- **Deterministic bytes.** Entries are *stored* (no compression), in byte order of their
  names, with the zip epoch (1980-01-01) as time stamp and fixed permissions. The same model
  gives the same bytes, and unpack followed by pack is the identity (tested). No compression
  library is linked (`zip` with `default-features = false`).
- **Why a zip and not one big JSON.** Features stay one file each, so tools can read and diff
  one feature, and the merge (ADR-0008) and a future history keep working per file; the
  format of a feature file does not change, so every reader of ADR-0004 still applies; a
  folder and a package convert into each other without a migration.
- **A session works on an unpacked copy**, never inside the zip: opening unpacks into
  `<user cache>/collet/projects/<name>-<hash of the file's path>/` (`COLLET_CACHE` moves it),
  Save writes the changed files there and then packs the folder next to the original
  (temporary file, then rename; nothing is written if the bytes are the same). A clean close
  removes the copy.
- **The lock is on the working copy** (`.collet/lock`, ADR for locks unchanged): the copy has
  one folder per file path, so a second program opening the same `.colletprt` is told it is
  busy, also the command line and `collet-mcp`.
- **Crash recovery.** After every pack the copy notes the hash of the file it matches
  (`.collet/packed`). If the copy later packs to something else while the file is still the one
  noted, a save reached the copy but not the file; the next open keeps the copy, tells the user
  and leaves the document unsaved. If the file changed by other means, it wins and the copy is
  unpacked again. Unsaved edits are recovered as for folders (ADR-0042).
- Entry names are checked before anything is written (no `..`, absolute paths, drive letters
  or backslashes).
- Folders keep working. Save As writes a `.colletprt` (from a folder or from another file) or
  a folder; File > Open, Open Recent, `collet-cli` and `collet-mcp` take either.

## Consequences

- Version control of a part is file level (the whole zip) until block 3 puts history inside;
  a folder project is still the format for git (ADR-0008).
- Opening a large part unpacks it; fine for JSON of this size, to be revisited with block 3.
- Files that are not part of the model (a README in a folder) travel in the package; the
  working data `.collet/`, `.git/` and `.gitignore` do not.
