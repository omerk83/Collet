# ADR-0012: Model 3MF at a fixed path, a slicer adapter, process-level integration only

Status: accepted by the owner, 2026-11-13. Evidence: [research/orcaslicer.md](../research/orcaslicer.md).

## Context

One click from CAD to OrcaSlicer, and a re-send that keeps slicer settings. OrcaSlicer is
AGPL-3.0. Its "Reload from disk" matches objects by source file, object and volume index, then by
name. It has no file watcher on `main` today.

## Options

- **Project 3MF** with OrcaSlicer's private settings files: undocumented, version-specific, and
  it would overwrite the user's slicer settings.
- **STL or STEP per body**: loses names, colours and part grouping.
- **Model 3MF** (core specification plus Materials extension), one file per part at a fixed
  path, overwritten atomically on re-send.
- **Linking or scripting OrcaSlicer internals**: ruled out by licence and by the brief.

## Decision

Write a plain model 3MF to `<project>/.collet/slicer/<part>.3mf`, in millimetres, with bodies in a
stable order and with stable names keyed by persistent body identity; separate objects or one
object with parts, as the user chooses. First send launches OrcaSlicer with the file (a running
single-instance OrcaSlicer receives it). Re-send overwrites the file atomically and shows
"Reload from disk" guidance; it does not launch again. A `SlicerAdapter` trait covers detection,
launch, capabilities and, later, headless slicing. No OrcaSlicer code or binaries are vendored
or shipped.

## Consequences

- The AGPL places no obligation on the app.
- Re-send needs one manual action in OrcaSlicer until upstream merges auto-reload; our flow then
  becomes automatic without changes.
- Body order and names in the 3MF are an interface and are tested as such.
- Several behaviours must be verified by hand on Windows in Part B (listed in the research doc).
- Paint-on supports and seams are per triangle and will be lost when the mesh changes; the UI
  says so.

## Amendment (round 8, R8-9): STEP is the default file

The owner asked for exact geometry in the slicer (test note 17). `print.send_to_slicer` now writes
`<project>/.collet/slicer/<part>.step` by default (the visible bodies, the same STEP as
`part.export_step`) and `.3mf` when its `format` is `3mf`; Tools > "File sent to the slicer"
sets the choice for the window. The 3MF path is unchanged (names and order are still tested).

Before writing either file, every visible body is checked with the kernel; an invalid body is
named (body, feature, what the kernel found) and nothing is written. The window shows that in
the problem dialog.

**Not verified here:** that OrcaSlicer opens a `.step` given as its argument, and what
"Reload from disk" does with a STEP object (no names, one object per solid, the slicer's
own meshing). This needs the installed OrcaSlicer on the owner's PC; until then the 3MF setting is
the known-good route and the reviewer should try both.
