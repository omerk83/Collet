# Merged fixes retested in the window (main a69c546)

| Fix | Did | Saw | Result |
|-----|-----|-----|--------|
| #295 Ctrl+Shift+Z | Undo, then Ctrl+Shift+Z | Redone | pass |
| #294 Save As | Typed an existing name without the extension | Asks to replace; No keeps the file | pass |
| #281 Shell after fillet | Box, fillet two top edges 2 mm, shell the top | 1 mm wall builds, closed and valid; 2 mm (the radius) is refused, as the PR says | pass |
| #297 Sketch planes | Sketch with an offset plane present | Listed, drawn, clickable in the view | pass |
| #283 New plane | Top Plane selected, then Plane | Top Plane preselected | pass |
| #283 Chamfer styles | Equal, Two Distances, Distance Angle | Only that style's inputs | pass |
| #283 New sweep | Two sketches, then Swept Boss | Closed sketch is the profile | pass |
| #287 Linked offset | Offset an ellipse, change distance, drag the source | Distance follows; the source cannot be dragged | fail (#300) |
