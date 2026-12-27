# Fillet: the preview follows every pick (round 8, R8-4)

**Setup.** A project with a part holding the block of `scenario-1.md` (an extruded square).
Start the pilot on it.

**Steps**

1. Click the `Features` tab, `Fillet`. *Expect:* the property panel opens; the `Pick edges`
   box is highlighted at once, and no button says `Done picking`.
2. Click `Radius`, Ctrl+A, Backspace, type `3 mm`.
3. Click one vertical edge of the block in the 3D view. *Expect:* with no other click, a
   see-through yellow rounded block appears over the model, and the edge is listed in the
   panel. The model itself is still drawn and its edges still hover.
4. Click a second vertical edge. *Expect:* the preview updates to round both.
5. Click the first edge again. *Expect:* it leaves the list and the preview rounds one edge.
6. Type `500 mm` in `Radius`. *Expect:* the panel says `The preview failed`, both picks stay
   listed, the overlay is gone and the model is still pickable.
7. Type `3 mm` again, then Escape. *Expect:* the panel closes and no `Fillet1` is in the tree.

**Result.** Pass if every *Expect* held; screenshots of steps 3, 4 and 6.
