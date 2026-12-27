# 0059: PDF with pdf-writer, DXF with dxf, text in Liberation Sans

Status: decided by Claude (task 20-0), for the owner's review. Added to the build by task 21-3
(`collet-export`).

## Decision

Versions and licences checked on crates.io on 2026-12-24.

| Need | Choice | Licence | Notes |
|---|---|---|---|
| PDF | `pdf-writer` 0.16.0 | MIT OR Apache-2.0 | Small and low level; vectors and text are all a drawing needs. Rust 1.88. |
| Font subsetting | `subsetter` 0.2.6 | MIT OR Apache-2.0 | Embeds only the glyphs used. |
| DXF | `dxf` 0.6.2 | MIT | Reads and writes, so tests can read back. |
| Font | Liberation Sans, already shipped for sketch text | SIL OFL 1.1 | Metric-compatible with Arial; may be embedded in PDFs. |

`krilla` 0.8.2 (MIT OR Apache-2.0) does more, but needs Rust 1.92 where the workspace declares
1.90, and brings shaping and image code a drawing does not use. A single-stroke drafting font
can come later; `osifont` is GPL (with a font exception) and is left out.

## Writing the files (task 21-3)

- What is on a sheet is a list of lines, arcs, fills and texts in millimetres
  (`collet-drawing::Item`), which the window can draw too.
- `⌀ ↧ ⌴ ⌵` are not in Liberation Sans and are drawn as strokes. DXF keeps `⌀` as text
  (`%%c`).
- PDF: a page per sheet at the paper's size, with `PrintScaling` set to none so that a print
  dialog starts at actual size. The same drawing gives the same bytes.
- DXF: R2000, millimetres, a file per sheet, a layer per line type. The `dxf` crate cannot
  set line weights, so layers carry only the line type.
