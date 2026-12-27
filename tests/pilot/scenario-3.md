# Scenario 3: agent reject, stop and per-card undo

**Setup.** A project with one part `Block` containing a 40 × 20 × 10 extruded block (so there is
existing geometry to protect). Start the pilot with the scripted model:

    collet-pilot --project <dir> --kernel mock --agent-script tests/pilot/scenario-3-agent.json

(No network and no API key; the desktop window also runs this flow with Claude or Ollama
configured in `Agent settings…`.)

**Steps**

1. `mass_properties` and `model_tree`. *Expect:* volume 8000 mm³ (40 × 20 × 10) and `Block` in
   the tree.
2. `ui_tree` with filter `Agent`. *Expect:* the `Agent` sidebar shows `Chat`, `Tests`,
   `Agent settings…`, and `Send` (header shows `Ready`).
3. Click `Describe a change to the model…`, type `Make the block 15 mm tall`, and click `Send`;
   wait with `ui_wait { frames: 5 }` until `Accept` appears. *Expect:* the preview shows the
   taller block (`Review the change` with `Accept` and `Reject`).
4. Click `Reject`, then run `mass_properties` and `model_tree`. *Expect:* the status returns to
   `Ready`, the 3D view and `model_tree` match step 1, `mass_properties` is still 8000 mm³, and
   no new undo step or version entry is added.
5. Click `Describe a change to the model…`, type `Add a temporary part`, and click `Send`; while
   the scripted second turn is paused (`delay_ms: 2000`, status `Working`), click `Stop agent`.
   *Expect:* the request stops, partial changes are rolled back, and `mass_properties` is still
   8000 mm³.
6. Click `Describe a change to the model…`, type `Rename Block and set depth to 12 mm`, and click
   `Send`; wait until `Accept` appears, then click `Undo` on the second mutating command card
   (`feature_edit`). *Expect:* that card's depth change is taken back while the earlier
   `feature_rename` card stays in the proposal. Click `Reject` (or `Accept`) to finish.

**Result.** Pass if every *Expect* held. Attach screenshots from steps 1, 3 and 4.
