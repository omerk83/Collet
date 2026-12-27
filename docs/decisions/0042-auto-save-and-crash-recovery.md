# ADR-0042: Auto-save and crash recovery

Status: accepted, 2026-12-23. Issue #106.

## Context

A crash or kill lost everything since the last Save. The command journal held every step, but
nothing replayed it, and a replay can only start at a save mark: an undo that reached behind the
last save could not be replayed, so `Session::undo` saved the project at once, over the user's
file, without being asked.

## Decision

- After every change, a session with unsaved work writes the whole document to
  `.collet/recovery/<session>.json` (atomically), with the digest of the saved document it
  started from. A save, a clean close and "Don't Save" remove it. In a `.colletprt`, the working
  copy holds it.
- Opening a project whose copy starts from the document on disk offers Recover or Discard.
  Recover loads that document into the new session, unsaved. Nothing writes the project's files
  except Save. Recovery is opening another copy of the document, not an edit, so it is not a
  command and there is no undo back; closing with "Don't Save" returns to the saved file.
- A copy that starts from another document, or cannot be read, is reported once, renamed to
  `.kept` and never deleted.
- Undo, redo and fold no longer save.

## Alternatives

Replaying the journal (PR 114). It needs no extra file, but it re-runs every command at
recovery, so it depends on the same scripts, kernel and command versions being there, and it
keeps the save-on-undo rule. The journal stays as a record of the session.

## Consequences

Each change writes the document's JSON once more (the bus already serialises it for its
digest). Work not yet committed is not covered: an open property panel or an agent turn still
running.
