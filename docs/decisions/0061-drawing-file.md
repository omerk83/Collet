# 0061: The drawing file, sheet formats and title blocks

Status: decided by Claude (task 20-1), for the owner's review.

## Context

Block 8: a drawing is its own `.colletdrw` file that links the part or assembly by relative
path, as `.colletasm` does (ADR-0048). Dimensions hold names (ADR-0058).

## Decision

**Container.** The same package as `.colletprt`; a document of kind `drawing` in
`project.json`, so no format number changes and an older build keeps the entry as it is.

```
drawings/<name>/drawing.json        projection, model, properties, order of sheets and views
drawings/<name>/sheets/<id>.json    paper, scale, sheet format, projection angle if its own
drawings/<name>/views/<id>.json     source, position, scale, how it is derived, edge styles
```

- **Projection angle** is a sheet's, as in SolidWorks; a sheet without its own follows the
  drawing's.
- **Sheet format** (border and title block) is lines and texts in millimetres, copied into
  each sheet, so a drawing does not change when the built-in formats do. Built in: ASME A to E
  and ISO A4 to A0, both ways up. A *template* is what `drawing.template` returns: projection,
  paper, scale, sheet format and the drawing's properties.
- **Title block texts** name their sources as SolidWorks does: `$PRPSHEET:"name"` (property of
  the model the sheet shows), `$PRP:"name"` (of the drawing), and `$MATERIAL`, `$MASS`,
  `$NAME`, `$SCALE`, `$SIZE`, `$SHEET`, `$SHEETS`, `$PROJECTION`. They are filled when read and
  never stored, so a changed property shows at once. Property names are matched exactly, else
  ignoring case, spaces and punctuation.
- **The model** of a sheet is that of its chosen view, else its first view, else the
  drawing's `model`, so a drawing has a title block before it has views.
- **Views** hold their own source, position (centre of the outline on the sheet, so a view
  does not wander when the model changes), scale, `view` (named, projected or auxiliary; a kind
  from a newer version is kept as written) and edge styles. Commands for them come with 20-2.
- Commands are pure; reading the model's file is the session's work, as with components. Save
  As rewrites the relative links.

## Consequences

- Each sheet and view is one file, so two branches that edit different sheets merge.
- As with component links, undoing past a Save As to another folder also brings the old
  relative links back.
- The weight of an assembly is not filled into a title block yet.
- `$MASS` builds the part, so the window (20-3) must read title blocks off its own thread.
