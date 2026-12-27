# 0044: Rendering goes through a glTF file and a separate Blender add-on

Status: decided by Claude (task 16-4) within the block 6 plan the owner approved.

## Context

Blocks 6 wants renders with materials, and a reload after the part changes. Blender add-ons
must be GPL-compatible, and no GPL code may be in this repository.

## Decision

- `part.export` writes `glb` (binary glTF 2.0): one node and mesh per visible body, one
  primitive per appearance, smooth normals within a face. Metres, Y up, as glTF requires.
- Each node's `extras.collet_body` holds the body's key (feature and slot), so a reader can
  update the right object. It is never a kernel index.
- A glTF material is named after the part's material, with the colour added where an
  appearance changes it. Metals of the built-in library are written as metallic.
- The add-on lives in the private repository `collet-blender` (GPL-3.0-or-later). It only
  reads the file: no link with the application, no socket, no network.

## Consequences

- Any glTF viewer opens the export; Blender works without the add-on, except for reload.
- Reload is "export again to the same file". A "send to Blender" button can come later.
