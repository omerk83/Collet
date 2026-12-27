# Thread feature and 3D print checks, by hand (2026-12-23)

Main at `c6c062e` (PRs 340 and 318), Linux under Xvfb, OpenCASCADE 8.0.1.

## Thread

| Step | Result |
|---|---|
| M10 coarse on a 30 mm shaft; OK | pass, preview takes 25 s |
| A 9.2 mm shaft with pitch 0 | refused: no ISO coarse thread fits, give the pitch |
| Thread in an 8.376 mm bore (M10) | pass |
| Length 100 mm on a 30 mm shaft; length 9 mm; Flip; Left hand | pass |
| Undo, redo; editing the hole diameter in the sketch afterwards | pass, the thread follows |
| Pitch 0.25 mm over 30 mm, Cancel | Cancel returns at once |
| Edit the thread again after that Cancel | **fail**: window frozen for minutes (#346) |
| Pitch 0.25 mm, OK | not tried |

## Check for 3D Printing

| Step | Result |
|---|---|
| Wall of exactly 0.8 mm, limit 0.8; wall of 0.79 mm | pass: the first passes, the second is flagged |
| 300 mm part on a 220 mm bed | pass: does not fit |
| T shape, 45 degree limit | pass: 300 mm² at 90°, matches the two arms |
| Bed 0, angle 200, wall `abc` | pass: each refused with the reason |
| Estimate print time with no OrcaSlicer | pass: says it is not installed |
| Several parts | the selected part is checked, but the result **does not name it** |
| Faces in the result | **internal ids** such as `f_45cueb2d/side/e_m2` |

## Tapped hole with cut thread (PR 347), on `95b7631`

| Step | Result |
|---|---|
| Edit an M8 tapped hole with Model thread; depth -3 mm, then 3 mm | pass: the negative depth is refused with the reason, 3 mm builds |
| Model thread to no, OK, undo | pass |

## Retest of #346, on `447deb2` (PR 355)

| Step | Result |
|---|---|
| 0.25 mm preview, Cancel, edit the thread again | pass: the panel opens at once |
| Measure and the menus while the preview builds | pass: all respond |
| A vertex picked for Measure, then a new Extrude panel while the kernel is busy | pass: opens at once |
| Change Hand, OK while the cancelled 0.25 mm build still runs | pass: applied, but only when that build ends; meanwhile only "Building preview" shows |
