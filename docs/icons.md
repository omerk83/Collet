# Icons

The pictures of the feature list and the ribbon. Original artwork, drawn for Collet (SolidWorks
is the model for where icons go and what they mean, never for how they look).

## Where they are

- `crates/collet-ui/icons/<name>.svg`: one file per picture, built into the binary
  (`include_str!`).
- `crates/collet-ui/src/icons.rs`: the one place that says which picture a key gets.
  `icons::name(key)` answers the picture's name; `icons::of(key, ui)` the image to draw. A key
  is a feature type (`builtin/fillet`), a feature type with its operation
  (`builtin/extrude:cut`, made by `icons::feature_key`), or a tool name (`undo`). A key it does
  not know (a script's or a plugin's feature type) gets `generic`, never nothing.
- Drawn by `egui_extras`' SVG loader (resvg, on the CPU, once per size and theme).

## The grid and the lines

- 24 × 24 view box (`viewBox="0 0 24 24"`); keep about 1.5 units clear at the edges. Shown at
  16 points in the feature list and on small buttons, 24 on large ribbon buttons.
- Lines 1.5 wide, round caps and joins; 2 to 2.5 for the one line that matters most (the
  rounded edge of a fillet). No text in a picture.
- Simple oblique boxes for solids (front face square, depth up and to the right), so that the
  set reads as one family.

## The colours

The outline is `currentColor`; it is replaced with the theme's text colour before the picture
is loaded, so it follows light and dark. One accent colour per picture, for the thing the
feature or tool makes. The accents are mid-tones that read on both backgrounds; fills use them
at 35 to 50 % opacity.

Feature pictures follow the owner's icon sheet (2026-12-26): small solids seen from above a
corner, teal for material added, red for material removed, references in the outline colour.
On screen `#2fa86b` and `#3d8bd9` both become the theme's teal (the rollback bar stays blue).

| Accent | Colour | Used for |
|---|---|---|
| Added material | `#3d8bd9` blue | extruded boss, revolve, pattern, mirror, part, the rollback bar, save |
| Removed material | `#e0533d` red | extruded cut, revolved cut, hole, shell, delete |
| Edge treatment | `#e8a019` amber | fillet, chamfer |
| Sketch geometry | `#2fa86b` green | sketch, line, circle, arc, rectangle, dimension, relation, exit sketch |
| Reference and help | `#8a6fdf` violet | reference plane, agent |

Tools that make nothing (undo, redo, commands, rename, edit, move) are outline only.

## Adding one

1. Draw `crates/collet-ui/icons/<name>.svg` on the grid above: root element
   `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"
   fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"
   stroke-linejoin="round">`, accents with an explicit `stroke`/`fill` from the table.
2. Add `"<name>"` to the `icons!` list in `src/icons.rs`. A built-in feature type
   `builtin/<name>` finds it by name; anything else gets a line in `name`'s alias match.
3. `cargo test -p collet-ui --test icons` checks that every feature type and ribbon tool has a
   picture and that every picture loads in both themes. Look at it at 16 points in both themes
   (`cargo run -p collet-ui --example picture`, with `COLLET_UI_SETTINGS` pointing at a settings
   file such as `{"layout": "onshape", "theme": "dark"}`).
