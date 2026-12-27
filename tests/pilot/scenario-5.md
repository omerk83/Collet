# Scenario 5: versions, branches, compare, merge and restore

**Setup.** A project with one part `Block` containing a 40 × 20 × 10 extruded block and a fillet
named `Round corner`. Start `collet-pilot --project <dir> --kernel mock`.

**Steps**

1. Click the `Versions` tab on the left dock, then `ui_tree`. *Expect:* the `Branch` combo box,
   `New branch name` input, `Make branch` button, and history entries with `Name`, `Compare`, and
   `Restore` buttons are visible.
2. Rename `Round corner` twice (switch to `Features`, right-click `Round corner` → `Rename`, type
   `Corner A`, Enter; repeat to `Corner B`), then switch back to `Versions`. *Expect:* the new
   entries appear at the top of the list (consecutive plain edits by you group under `<n> edits
   by you`).
3. Click the top `Name` button, click `Version name`, type `Before branch`, and click `Save name`.
   *Expect:* the notice says `Named the version "Before branch"` and `Before branch` appears on
   the entry.
4. Click `New branch name`, type `thicker plate`, and click `Make branch`. *Expect:* the notice
   says `On the new branch thicker-plate` and `Branch` shows `thicker-plate`.
5. On `thicker-plate`, switch to `Features`, edit `Block` (`Edit feature` → `Depth` → `14 mm` →
   `OK`), then switch back to `Versions`. *Expect:* `mass_properties` reports volume 11200 mm³
   (40 × 20 × 14).
6. Open the `Branch` combo box and select `main`. *Expect:* the notice says `Switched to main`
   and `mass_properties` returns to 8000 mm³ (40 × 20 × 10); `thicker-plate` appears with a
   `Merge into current` button.
7. Click `Merge into current` next to `thicker-plate`. *Expect:* the notice says
   `Merged thicker-plate` and `mass_properties` is 11200 mm³.
8. Test a conflicting merge: make a second branch `alt`, edit `Block` depth to `12 mm`, switch
   back to `main`, edit `Block` depth to `16 mm`, then click `Merge into current` next to `alt`.
   *Expect:* the panel shows `Merging alt: both sides changed` with `Keep mine:` / `Take theirs:`
   radio buttons, `Finish merge`, and `Cancel merge`. Pick `Take theirs:` and click `Finish merge`;
   `mass_properties` becomes 9600 mm³ (40 × 20 × 12).
9. Click `Compare` on the newest entry, then `Compare with this` on an older entry; screenshot.
   *Expect:* the heading says `Comparing ...`, body counts (`body added` / `body changed` /
   `body removed`) and the change list appear, and the 3D view shows the comparison overlay.
   Click `Close comparison` to leave comparison mode.
10. Click `Restore` on the `Before branch` entry, then press Ctrl+Z. *Expect:* `Restore` brings
    the model back to 8000 mm³ in one undo step, and Ctrl+Z restores the pre-restore state.

**Result.** Pass if every *Expect* held. Attach screenshots from steps 8 and 9.
