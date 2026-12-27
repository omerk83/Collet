# Scenario 4: scripted hex nut pocket by hand

**Setup.** A project with one part `Block` containing a 40 × 40 × 20 extruded block centred on
the origin (`[-20, -20]` to `[20, 20]`, depth `20 mm`), and `scripts/examples/hex-nut-pocket.ts`
copied to `<dir>/scripts/hex-nut-pocket.ts`. Start `collet-pilot --project <dir> --kernel occt`
(or `--kernel solidcore`; the mock kernel does not support boolean cuts).

**Steps**

1. `ui_tree` with filter `Hex nut pocket`, and `mass_properties`. *Expect:* `Hex nut pocket` is a
   button on the `Features` ribbon; volume is 32000 mm³ (40 × 40 × 20).
2. Click the top face of the block in the 3D view (click near the centre of the block in the
   `3D view` image, or orient with `View` → `Top` first), then click `Hex nut pocket`. *Expect:*
   the property panel opens with `Across flats` (`5.5 mm`), `Depth` (`2.4 mm`), `Preview`, `OK`,
   and `Cancel`.
3. Take a screenshot, then click `OK`. *Expect:* a `Hex-nut-pocket1` feature appears in the
   Features tree with status `built`; `mass_properties` reports volume ≈ 31937.127 mm³
   (`32000 - (sqrt(3)/2) * 5.5^2 * 2.4`), within 1e-4 relative.
4. Right-click the `Hex-nut-pocket1` row in the Features tree. *Expect:* the context menu includes
   `Edit feature` and `Open script in editor`.
5. Click `Edit feature`; click `Across flats`, Ctrl+A, type `8 mm`; click `Depth`, Ctrl+A, type
   `4 mm`; click `OK`. *Expect:* the feature rebuilds with status `built`; `mass_properties`
   reports volume ≈ 31778.297 mm³ (`32000 - (sqrt(3)/2) * 8^2 * 4`), within 1e-4 relative.
6. Outside the window, edit `<dir>/scripts/hex-nut-pocket.ts` to replace `depth: p.depth,` with
   `depth: p.depth.mm * 2,` and save; wait ~1 second (`ui_wait` 60 frames). *Expect:* the window
   reloads the script automatically and `mass_properties` reports volume ≈ 31556.595 mm³
   (`32000 - (sqrt(3)/2) * 8^2 * 8`), within 1e-4 relative.
7. Outside the window, introduce a syntax error in `<dir>/scripts/hex-nut-pocket.ts` (for example
   remove the closing `)` in `sketch.polyline(corners);`) and save; wait ~1 second (`ui_wait` 60
   frames); screenshot. *Expect:* the notice starts with `scripts/hex-nut-pocket.ts:` with a line
   number, the window stays responsive, and `mass_properties` falls back to 32000 mm³ (the block
   without the pocket).
8. Restore the original `hex-nut-pocket.ts` and wait ~1 second (`ui_wait` 60 frames). *Expect:*
   the feature returns to status `built` and `mass_properties` returns to ≈ 31778.297 mm³.

**Result.** Pass if every *Expect* held. Attach screenshots from steps 3, 5 and 7.
