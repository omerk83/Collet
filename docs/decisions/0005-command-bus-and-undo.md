# ADR-0005: One command bus; snapshot undo; one agent turn is one transaction

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §4](../architecture.md#4-command-bus-and-undo).

## Context

The UI, the agent, scripts, plugins, the CLI and MCP clients must change the model through one
path, and everything must be undoable, with an agent turn as one undo step and a preview that
can be accepted or rejected.

## Options

- **Inverse commands** (each command knows how to undo itself). Classic, but every command is a
  chance to get the inverse subtly wrong, and agent batches multiply that.
- **Event sourcing** (the journal is the document). Elegant, but load time grows and the file
  format becomes a log.
- **Immutable document snapshots with structural sharing**; undo swaps the root pointer.

## Decision

- A registry of commands, each with id, parameter schema, result schema, description, handler
  and UI metadata. Ribbon, palette, shortcuts, agent tools, MCP tools, CLI and plugin API are
  generated from it.
- Handlers are pure: `(snapshot, params) -> (new snapshot, result) | error`. They never open
  dialogs or read UI state.
- The document is an immutable value (`Arc` per part and feature). A transaction groups commands
  on a working copy; commit pushes one undo entry; abort drops it. Undo restores the previous
  root.
- One agent turn is one transaction. "Ask" mode keeps it open and shows the working copy as a
  preview; Accept commits, Reject aborts.
- Committed transactions are appended to a local journal for crash recovery, separate from
  versions.

## Consequences

- Undo is exact by construction. Invariant **U1**: apply then undo is byte-identical. **U2**:
  replaying a journal reproduces the document.
- Memory holds one root per undo step, but unchanged features are shared, so the cost is small.
- Effects outside the document (export, send to slicer, create version) are journaled but not
  undoable, and the UI says so.
- Only one transaction can be open, so manual edits during a pending agent preview require
  Accept or Reject first.
