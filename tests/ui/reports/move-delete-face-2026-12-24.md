# Move Face and Delete Face, by mouse and keyboard (2026-12-24)

Build: main at 2db95ec (PR 375), release with OpenCASCADE 8.0.1, Xvfb. Part: a 40 x 20 x 10 block
with a 4 mm radius through hole, and the same plus a boss, exported to STEP and imported.

| Check | Result |
|---|---|
| Ribbon button and Insert > Features menu | Pass |
| Offset top face: preview, drag arrow, flip button, typed value | Pass |
| OK, undo | Pass |
| Distance 0, `abc`, `1e9 mm` | Refused with a message |
| Negative distance -3 | Builds (same as flip) |
| Push the top face to or past the bottom (10 and 15 mm) | Refused, body unchanged |
| Offset the hole face: 2 mm narrows, flip widens (volumes match closed form) | Pass |
| Widen the hole to the walls (6 mm) and past them (20 mm) | Refused, body unchanged |
| Translate hole ΔX 20, edit the feature again | Pass, values kept |
| Translate ΔX 26 (hole reaches the wall) | Refused, "Report kernel limit" offered |
| Translate ΔX 60 (hole leaves the block) | **The hole is silently deleted** (moveface-hole-gone.png) |
| Translate ΔZ 5 (along the hole axis), alone or with ΔX 20 | **Confusing error**: "the kernel did not say where one of the resulting faces came from" (moveface-along-axis.png) |
| Delete Face on the hole, then OK | Pass (8000 mm3) |
| Delete Face on a block side face | Refused with a message |
| Delete the cut feature that Move Face refers to, undo | Both face features show an error, undo restores |
| Imported STEP: delete the boss (two faces), move the hole, save, rebuild | Pass, references exact |
| Imported STEP: face names in the panel and Details | **"block face (number 4182110558)"** (face-numbers.png) |

Small things, not filed:

- The tree names are "Moveface1" and "Deleteface1", not "Move Face1" and "Delete Face1".
- Error texts start with the internal names "MoveFaces failed" and "DeleteFaces failed".
- File > Import STEP in a project with no part (made with `collet-cli new`) says
  "There is no part to import into."
