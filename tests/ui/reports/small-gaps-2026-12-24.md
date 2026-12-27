# Retest of fixes and the small gaps, 2026-12-24

Mouse and keyboard under Xvfb, OpenCASCADE, main at 5e674c7.

| Item | Result |
|---|---|
| #410 body pattern skip dots (PR 413) | Pass: dots sit on the copies, clicking one skips that copy |
| #409 hole pointing out of the part (PR 414) | Pass: preview and rebuild refuse it, "reverse the direction" |
| Teardrop "Print up" (PR 403) | Pass: +z and +x turn the roof; along the hole axis it stays round with a warning |
| Save As keeps history (PR 411) | Pass: branch and named version are in the copy's Versions tab |
| Start empty with recent files (PR 415) | Pass: Ctrl+S, W, Z, Y, P and Delete do nothing; a deleted entry says "holds no project" and leaves the list |
| Outside-chat edits ask first (PR 406) | Apply, Don't apply, undo step, refusal while editing, setting off: pass. Shortcuts act behind the question: fail |
| Options window (PR 407) | Pass: theme, layout, report target, navigation, wheel, sketch selection, preview, export detail, slicer file, outside edits and shortcuts are kept after a restart |
| Shell and Draft beside a split face (PR 412) | Pass: volumes 4240.000 and 7586.597 mm³ match the closed forms |
| Move Face (PR 405) | Pass: a hole pushed off the block and a slide along its own axis are refused with a clear reason |

Edge cases to repeat from the UI:

- Move Face, Translate a hole so it just touches an outer face (refused as a kernel limit).
- Outside chat: press Delete, Ctrl+Z, Ctrl+W while the question is open.
- Keyboard page: bind Ctrl, Shift and Alt chords and function keys, restart, check they are kept.
- File menu with a long status message: the "Units" label must stay readable.

Notes, not filed: the question is also shown for a call that will then fail parameter
validation.
