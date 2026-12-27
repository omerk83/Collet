# Merge screen (PR 286) by hand, main a69c546

| Case | Saw | Result |
|------|-----|--------|
| Same depth changed on both branches | Conflict named by part and feature; Mine, Theirs and Merged result switch; the choice updates the result; Accept applies it | pass |
| Change on one branch only | Waits for Accept merge | pass |
| Parameter added while the screen is open | Both parameters kept after Accept | pass |
| Undo the merge, merge again | "b1 has nothing new" | fail (#304) |
