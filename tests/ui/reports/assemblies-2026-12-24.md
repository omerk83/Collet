# Assemblies, by hand (2026-12-24)

Real mouse and keyboard on Linux under Xvfb, OpenCASCADE 8.0.1, from the first assembly window
(PR 451) to main `732fce6` (PR 508). Nothing was run on Windows. Most test assemblies were set up
with `collet-cli`; the feature under test was then used in the window. Agent tests used a scripted
stand-in for a local model; no real model ran. Positions and volumes were checked against saved
poses or closed forms where a number is given.

## Results

| Area (PR) | Build | Tried | Result |
|---|---|---|---|
| Assembly window (451), re-solve (466) | `15991e3`, `c973f52` | insert, mates, edit a part and return | first run: mates not re-solved after a part edit; fixed by 466, retest passes |
| Round 18: preview, datum mates, patterns, mirror, interference, mass, BOM, exports | to `ddc816e` | edge cases by hand, sub-assembly BOM in three list types and CSV | #477, #478, #479 filed, retests pass |
| Stop at Collision (480, 485) | `cd31f5a` | slow and one-jump drags, 0.5 mm wall, sliding, turn-only arm, starting overlapped | #481 filed, retest stops 0.002 mm short |
| Edit in Context (482) | `017e954` | pick circle and corner; move, resize, delete, hide the neighbour; undo; reopen | pass |
| External references (492, 507) | `07cd8f3`, `d4ffb8d` | Lock, Unlock, Break, suppressed neighbour, face under a datum plane | pass |
| Agent builds assemblies (488, 495) | `8c70e56`, `732fce6` | chat build, Accept, undo, unattended run, broken mate, empty assembly | #493 filed, retest passes |
| Hinge and slot mates (489, 503) | `07cd8f3`, `f3f4026` | limits 0 to 45, flip, suppress, delete, undo, reopen; slot Free, Centred, percent | #498, #499, #500 filed, retests pass |
| Gear, screw, rack and pinion, path, tangent, width (496) | `f3f4026` | gear over two turns and Reverse, zero and negative ratio, 179 degree rack travel | pass |
| Cam, symmetric | `732fce6` | eccentric cam with roller turned 90 degrees; two rollers about the Right Plane | pass |
| Distance with Limit | `732fce6` | 2 to 10 mm, drag both ways; minimum above maximum | limits hold; #514 |
| Standard parts, Smart Fasteners (497, 508) | `a2e5e92`, `732fce6` | all seven parts, reopen, Pack and Go, washers and nut, blind hole, boss, rotated hole, Flip side, counterbore, countersink | #501, #502, #504, #506 filed, retests pass; #513 |
| Layout sketch (507) | `d4ffb8d` | draw, save, reference a circle, move it, part follows, button reuses the layout | pass; #509 |
| Large assemblies (491) | `d4ffb8d` | 24 plates with 144 holes each: first open 5.1 s, cached 1.2 s; colours, picks, mate, interference, edit a part, configurations | pass; #510 |

The 300-block assembly also opened from the cache in about 0.5 s, but its blocks are too small
to tell cold from cached.

## Open when written

- #471: a bad value or wrong face types can be accepted as a red mate.
- #510: no window control for a component's configuration (tested through `component.configure`).
- #513: a countersink's inner rim puts the screw head inside the part below (fix in PR 515).
- #514: a limit mate with minimum above maximum is added broken.
- #509 is closed; its fix has not been retested by hand.

Not filed: cancelling a new sketch with nothing drawn still asks "Discard changes?".

## Not covered

- Windows, and a real GPU.
- A real local model.
- A Limit on an Angle mate.
- Drawing and dragging speed with hundreds of components, and many mates in one group.
- Stop at Collision with an exact-fit pin and no mate.
