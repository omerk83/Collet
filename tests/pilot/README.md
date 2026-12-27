# Pilot scripts

Plain-language manual tests that an agent runs with `collet-pilot` ([docs/pilot.md](../../docs/pilot.md)).
Each script has **Setup**, numbered **Steps** (do, then expect) and a **Result** the agent fills in the
report. Steps name things as they are labelled on screen; sketch positions are in sketch millimetres
(`ui_sketch_point` turns them into pixels). Z is up.

| Script | Covers |
|---|---|
| [scenario-1.md](scenario-1.md) | HANDOFF scenario 1 by hand: rectangle, dimensions, extrude, volume |
| [scenario-2.md](scenario-2.md) | HANDOFF scenario 2: agent turn, plan, cards, preview, Accept and one-step undo |
| [scenario-3.md](scenario-3.md) | HANDOFF scenario 3: agent Reject, Stop and per-card Undo |
| [scenario-4.md](scenario-4.md) | HANDOFF scenario 4 by hand: scripted hex nut pocket, edit, hot-reload, syntax error |
| [scenario-5.md](scenario-5.md) | HANDOFF scenario 5: Versions panel, naming, branches, compare, merge, restore |
| [scenario-6.md](scenario-6.md) | HANDOFF scenario 6: Send to Slicer (3MF / STEP) and manual reload |
| [scenario-7.md](scenario-7.md) | HANDOFF scenario 7: mesh export (STL binary, STL ASCII, 3MF) and mesh checks |
| [scenario-8.md](scenario-8.md) | HANDOFF scenario 8: STEP export/import and kernel round trip |
| [rollback-bar.md](rollback-bar.md) | Round 2 note 2: the rollback bar is visible and draggable |
| [live-preview.md](live-preview.md) | Round 2 note 3: Extrude shows a preview before OK |
| [sketch-dimensions.md](sketch-dimensions.md) | Round 3 note 4: Smart Dimension edit, conflict, undo |
