# 0067: Editable sheet formats and a person's drawing presets

Status: decided by Claude on the owner's request of 2026-12-25, for the owner's review.

## Context

The owner: the general tolerances should be the user's presets, and if Collet has no way to make
sheet formats it should get one. ADR-0061 already holds a sheet format in each sheet.

## Decision

- **General tolerances belong to the drawing** (`tolerances` in `drawing.json`, set by
  `drawing.set`); `$TOL1`-`$TOL3` and `$TOLANGLE` print them. Left out means the built-in ones.
- **Presets belong to the person**, in `drawing.json` of their configuration folder:
  tolerances, projection, paper and the saved format of new drawings. A drawing takes a copy
  when it is made. The session fills them into `drawing.create` (unless a `template` is
  given), so the window, the agent and outside chats agree; the journal holds the filled
  parameters, so replay needs no presets. The command line has none.
- **A saved sheet format** is a `.colletfmt` file (JSON: version, paper, orientation, lines
  and texts) in `sheet-formats/` of the same folder.
- **Edit Sheet Format** is a mode of the sheet, as in SolidWorks. Each change is one
  `sheet.set_format` command, so there is no separate draft and undo works.
  `sheet.set_format` takes `paper` and `orientation`, so that choosing a format is one step.

## Consequences

- Formats are not shared through a project. A drawing still opens the same elsewhere, since
  its sheets hold their own format.
- A picture (PNG or JPEG, at most 1 MiB, 4096 pixels a side, 10 a format) is kept in the
  format as base64, so a drawing or `.colletfmt` file needs no other file. Every edit of the
  format carries it through the journal; the size limit keeps that bearable.
- PDF (and so print) embeds each picture once. DXF can only link to image files beside it, so
  it leaves pictures out and the export says so.
