# Scenario 2: agent turn, preview, accept and undo

**Setup.** An empty project (`collet-cli new <dir>`). Start the pilot with the scripted model:

    collet-pilot --project <dir> --kernel mock --agent-script tests/pilot/scenario-2-agent.json

(No network and no API key; the desktop window also runs this flow with Claude or Ollama
configured in `Agent settings…`.)

**Steps**

1. `ui_tree` with filter `Agent`. *Expect:* the `Agent` sidebar is visible with `Chat`, `Tests`,
   `Agent settings…`, and `Send` (header shows `Ready`).
2. Click `Agent settings…`. *Expect:* the `Agent settings` window opens (in `collet-pilot` it
   reports no keychain). Close it (`Close window`).
3. Click `Describe a change to the model…`, type `Make a 30 x 20 x 5 plate`, and click `Send`;
   wait with `ui_wait { frames: 5 }` until `Accept` appears in `ui_tree`. *Expect:* a `Plan` and
   command cards (`part_create`, `feature_create`) appear, and the header changes to
   `Review the change` with `Accept` and `Reject` buttons.
4. Screenshot and `ui_tree` with filter `Outline` while in `Review the change`. *Expect:* the
   proposed `Outline` and `Plate` features appear in the Features tree and the 3D view, while
   `model_tree` has not committed the turn yet.
5. Click `Accept`, then run `mass_properties` and check the `Versions` tab. *Expect:* the status
   returns to `Ready`, `mass_properties` reports volume 3000 mm³ (30 × 20 × 5), and the turn is
   recorded as one undo step and one `by Agent` entry on the `Versions` tab.
6. Press Ctrl+Z (or `Edit` → `Undo`) once, then run `model_tree`. *Expect:* the entire agent turn
   is undone in one step and the project returns to its empty state.

**Result.** Pass if every *Expect* held. Attach screenshots from steps 1, 4 and 5.
