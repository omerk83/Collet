# Dimensions in the sketch (round 3, note 4)

**Setup.** An empty part. Start the pilot. Do `scenario-1.md` steps 1 to 3 (a rectangle).

**Steps**

1. `Smart Dimension`; dimension the bottom line to `20`. *Expect:* a dimension mark with
   `20`; the line is 20 mm long (`feature_get` on the sketch shows a `distance` dimension).
2. Dimension the same line again to `25`. *Expect:* the sketch shows a conflict (red) and the
   notice or the sketch status names it.
3. Press Ctrl+Z once. *Expect:* the second dimension is gone, the first stays, no red.
4. Double-click the `20` mark, Ctrl+A, type `30`, Enter. *Expect:* the line is now 30 mm.
5. Select the mark and press Delete. *Expect:* no dimensions in `feature_get`.

**Result.** Pass if every *Expect* held; screenshots of steps 2 and 4.
