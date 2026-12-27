# 0038: Text in sketches

Status: Decided by Claude (task 12-1).

## Decision

- **Entity**: `{"text": {"at": [x, y], "string": "PART 7", "height": 5}}`, with optional
  `angle` (degrees), `bold` and `align` (`left`, `center`, `right`). `\n` starts a line.
  `height` is that of a capital letter, as lettering is specified on a drawing.
- **Solver**: only the anchor `at` is solved (two degrees of freedom); `e_id` is that point,
  as for a point entity. The other values are changed with `sketch.move`.
- **Font**: Liberation Sans 2.1.5 (SIL OFL 1.1), regular and bold, built into the program.
  One built-in font keeps command handlers pure and a part the same on every computer;
  system fonts would not.
- **Outlines**: `collet_sketch::text::outlines` gives closed contours of lines and cubic
  Béziers (TrueType's quadratics converted exactly), read with `skrifa`. No kerning.
- A character the font lacks is refused.
- Profiles take text: each side of a letter is a curve of the drawing, so letters inside an
  outline are cut out of it and counters stay as islands. A side is named by the text's id with
  the letter's place in the string, its loop and the side (`e_abct3c0s5`), so a face of the
  solid has its own name. Changing the string before a letter renames the faces after it, and
  references to them are lost, not moved. Rib, thin walls and mirror still refuse text.

## Not done

Choice of other fonts, italic, width factor and letter spacing, text along a curve, dissolving
text into lines and curves, mirroring or offsetting text.
