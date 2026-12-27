# glTF export and retests, by hand (2026-12-24)

Main at `48601ee`, Linux under Xvfb, OpenCASCADE 8.0.1.

| Case | Result |
|---|---|
| glTF: part with two bodies, material and a body colour | pass: one object per body, in metres, Y up, colour and material kept |
| glTF: configuration with its own material, export over the old file | pass |
| glTF: one body hidden | pass: not exported |
| glTF: folder that does not exist | pass: "Export failed" with the reason |
| glTF: project with two parts | exports the selected part only, like STL and 3MF |
| #351: print check | pass: says which part it checked and names faces in words |
| OK after cancelling a 0.25 mm thread preview (PR 359) | pass: applied in about 6 s |

Seen again, cause unknown: once, between two exports, a New Extrude (Cut) panel was open
although nothing had asked for it. Running the same clicks three more times did not repeat it.
