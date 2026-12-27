# 0063: How section, broken-out, detail and break views are made

Status: decided by Claude (task 21-2), for the owner's review.

## Decision

- **The cut is a feature added after the part's own**, in the copy of the part a view is built
  from, never in the document. Its id is the view's, so the faces and edges it leaves have
  names that hold from one rebuild to the next, and a dimension can attach to them. It uses
  `ModelingApi` only; no kernel change.
- A cutting line, a detail circle and an outline are points of the parent view in model
  millimetres from where the model origin lands, so they stay put when the model changes. They
  are not attached to geometry: moving a hole does not move a section line drawn through it.
- Detail, crop and break are flat work on the drawn lines (`collet-drawing/src/region.rs`).
- Section lining is drawn 3 mm apart on the sheet, at 45 degrees, 135 on every other body, in a
  pattern that follows the material's name (general, steel, copper alloys, plastics, aluminium;
  `collet-drawing/src/hatch.rs`). A name it does not know is lined as general.
- As ASME Y14.3 has it, a section leaves whole the standard fasteners the cutting plane runs
  along (parts made by a standard-part feature, ball bearings excepted; their axis is their own
  Z). Cut across, they are sectioned. The components listed in the view's `uncut`, such as
  shafts, are left whole wherever the plane meets them. Shafts are not guessed.
- A rib with the two sides of one wall's thickness either side of the cutting plane, parallel to
  it, is not lined in that copy of the part: the
  faces to line come from a second cut of the part with that rib suppressed, and the lines where
  the lining stops are drawn.

- A cutting line of three points that turns by less than a right angle is an aligned section:
  the model is cut twice, each leg keeping its own side of the corner, and the second piece is
  turned about the corner into line with the first before projecting. No kernel change: the turn
  is the body's placement. Edges of the two split faces at the corner are not drawn, so a step
  between the two legs' sections there is not shown either. A dimension on a
  face both pieces have is read from whichever shows it first.

## Not yet

- Offset sections with more than one step, aligned sections of more than two legs, and sections
  of a section.
- A rib that a later feature depends on: suppressing it takes that feature with it, so the
  lining can lose what the feature added.
- A lone rib feature only; webs and spokes modelled as extrudes are lined.
- A view projected from a section or broken-out view shows the model uncut.
- Cutting lines are thin and continuous, not the thick chain line of ASME Y14.2.
