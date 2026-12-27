# 0051: Versions across files

Status: decided by Claude (task 17-0), for the owner's review. Built in task 17-1.

## Context

History lives inside each file (ADR-0021). An old version of an assembly can meet newer parts.

## Options

- **Pin every part's version** and build from the history. Edits to a part would not show in
  the assembly until re-pinned, unlike SolidWorks, and every open would read histories.
- **Always use the current part files and say what changed.**

## Decision

The second. An assembly is built from the part files as they are now, as in SolidWorks.

- On Save, each component records `seen`: a SHA-256 of the part's model files (not its
  history), and the part's newest history entry if it has one.
- On open, a component whose hash differs is marked "changed since this assembly was saved".
  It is a notice, not an error. Names keep the mates on the right faces; a mate that lost its
  face is dangling (ADR-0049).
- Restoring an old version of the assembly restores its components, mates and poses. It never
  writes a part file.
- The recorded entry makes "open the part as this assembly saw it" possible later. It is not
  part of round 17.
