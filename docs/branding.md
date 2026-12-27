# Branding

Chosen by the owner on 2026-12-14. The logo is the "front-C extended collet": a teal C-shaped ring
that extends backward into a slotted, tapered machining collet (a collet is the sleeve that clamps
the workpiece). Generated with an image model, picked from several drafts; it is a raster
illustration, not a vector drawing.

## Files

- `assets/branding/collet-logo.png`: the logo on the navy background, 1024 px.
- `assets/branding/collet-app-icon-512.png`: rounded-square app icon, 512 px.
- `assets/branding/collet.ico`: Windows icon, 16 to 256 px. The installer and the shortcuts use it
  (`packaging/windows/collet.iss`); the zip build copies it next to `collet.exe`.
- `assets/branding/collet-part.ico`, `collet-assembly.ico` and `collet-drawing.ico`: file type
  icons (the owner's designs: part and assembly 2026-12-14, drawing 2026-12-24). Every size, 16 to
  256 px, is the artwork in the matching `collet-*-file-512.png` scaled down; no simplified
  variants (the owner, 2026-12-25). The installer registers `.colletprt`, `.colletasm` and
  `.colletdrw` with icon and open verb, per user.
- `crates/collet-ui/assets/window-icon.png`: the window and taskbar icon (`collet_ui::run`).

Do not change the branding (logo, icons, palette, or a variant of them) without the owner's
approval (2026-12-25).

## Palette

| Name | Hex | Use |
|---|---|---|
| Deep Navy | #0B132B | dark background, icon base |
| Collet Teal | #2BB3B1 | primary brand colour |
| Spring Cyan | #76E5E3 | highlight, light facets |
| Cad Cadet | #1C3144 | panels, secondary dark |
| Engineering White | #F4F7F6 | text on dark, light background |

Wordmark: lowercase "collet", Inter SemiBold.

## Not done yet

- A clean vector (SVG) redraw with a transparent background, and a simplified mark that stays
  readable at 16 px (the full collet turns into a blur at that size).
- The icon is not embedded in `collet.exe` itself (needs a Windows resource build step and a new
  build dependency); the installer shortcuts carry it, the running window sets it at start.
