# The rollback bar (round 2, note 2)

**Setup.** A project with the Block part (40 × 20 × 10 block and a fillet), as
`collet-ui/tests/common` builds it, or any part with at least three features. Start the pilot.

**Steps**

1. Screenshot, `ui_tree` with filter `Features`. *Expect:* a blue bar below the last feature
   in the tree.
2. Drag the bar (it lies under the last row; take its position from the screenshot) up to
   between the first two features. *Expect:* the features below it are greyed in the tree and
   the 3D view shows the part as it was at that point; `model_tree` still lists all features.
3. Click `Roll to end`. *Expect:* the bar is at the bottom again; the full part is shown.
4. Select a middle feature and click `Roll back to here`. *Expect:* as step 2.

**Result.** Pass if every *Expect* held; screenshots of steps 1, 2 and 3.
