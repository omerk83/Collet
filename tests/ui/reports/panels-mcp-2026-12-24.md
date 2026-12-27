# Feature panels, MCP on project files, manual, 2026-12-24

Mouse and keyboard under Xvfb, OpenCASCADE, main at 0e2581b (MCP cases at 6655412).

## MCP on .colletprt and .colletasm

| Case | Result |
|---|---|
| No window: edit, undo, `--create` | Pass, written to the file |
| Window open with unsaved changes | Pass: the call runs in the window and asks first |
| Save As under a new name during the session | Refused once with "window ... has closed", then edits the old file without asking (issue filed) |
| Two clients at once | Pass: one writes, the other gets `busy`; no lost writes |
| Crashed session waiting for recovery | Pass: edits, undo and save refused (`unsaved_work`), reading works |
| `.colletasm`: create, `assembly_create`, bad component id | Pass |

## Feature panels

Every Insert menu panel was opened (light and dark). Extrude, Fillet and Pattern were edited
again after OK and kept their values and picks. Wrong depths (-5, 0, abc, 1/0, 5 deg) and
instance counts (0, 1, 2.5, 100000) are refused with a reason; 1e9 mm warns. At 800x600 the
panels are cut off on the right (known) and scroll vertically; the Agent panel overlaps (issue
filed). Error wording (issue filed). `docs/manual/features.md` matched the panels.

## Manual: sketching, design data, measure and export

Followed in the window at 0e2581b. Text, offset ellipse, Convert Entities, Show Relations, copy
and paste of a sketch between parts, requirements, an equation with Σ, Restore and undo, and a
STEP export and import round trip (7497.345 mm³ both) behaved as written. No manual changes.
Configurations, design tables, merge and recovery were not followed again; earlier reports
cover them. One issue filed: the version name box does not take focus.
