Collet 0.2.0 is an early release of an open-source parametric CAD program with a built-in AI
agent. Keep copies of work that matters.

## Download

- **`collet-setup-0.2.0.exe`**: installs for the current user, no administrator rights.
- **`collet-windows-0.2.0.zip`**: unpack anywhere and run `collet.exe`.
- `SHA256SUMS.txt`: checksums of both.

Requirements: Windows 10 or 11 (64-bit), a graphics driver with DirectX 12 or Vulkan. The files
are not signed yet, so Windows SmartScreen warns on first run: **More info**, then
**Run anyway**. The manual is in the `docs` folder of the installation and the zip.

## New since 0.1.0

- **Assemblies (early):** File > New Assembly, insert parts and assemblies, mate them with a
  preview (also to the assembly's planes and origin), drag components and stop them at
  collision. Component patterns and mirror, exploded view, interference and clearance checks,
  mass properties, bill of materials, editing a part in context with references to its
  neighbours, Pack and Go, STEP export with the assembly tree and mesh export. Move a
  `.colletasm` together with the part files it links to.
- **Features:** sweep, loft and helix options, thread, rib, holes with fit, countersinks and
  teardrop, pattern of bodies and of holes, combine, move and delete bodies, insert part, split
  by a sketch, move face and delete face.
- **Sketch:** splines, ellipses, text, intersection curve, centerpoint and arc slots, polygon
  with inscribed circle.
- **Design data:** equations manager, configurations and design tables, materials and
  appearances, custom properties, part templates.
- **Daily use:** document tabs, auto-save and crash recovery, one Options window, freeze bar,
  merge screen, Measure between edges and faces.
- **Printing and export:** checks for 3D printing, mass and print-time estimates, glTF export
  for Blender.
- **Agent:** unattended runs (off unless you allow them), design concepts from an idea or a
  picture, a shorter tool list for local models, asking before edits from outside chats, and
  `collet-mcp` on `.colletprt` and `.colletasm` files. The agent can also build assemblies: insert
  parts, mate them by face and check for interference.
- **Reporting:** Help > Report a problem sends the report in one click, with no GitHub account
  or browser. Everything goes privately to the developer. You can also have a public issue opened
  with only the title and text shown in the window, plus the screenshot only if you tick that
  nothing in it is private. File paths are removed from the public copy. Offline reports are kept
  and sent later from Help > Waiting reports.

## Updating

Run the new setup program over the old one. Projects and settings stay. The file format number
is unchanged from 0.1.0.

## Known limits

- Only Windows has a package.
- No automatic updates.
- Claude API features have not been tried with a paid account.
- The agent's assembly work has not been tried with a real model.
- If you ask the agent for an assembly from a part window, the assembly it makes cannot be seen
  or opened from there.
- No assembly drawings.
- A mirrored component is the same part; an opposite-hand part has to be made as its own part.
- Blends where faces meet at a corner or are neither flat nor cylindrical can fail.
- A coil or thread with very many turns is slow to build.
- Move Face offsets and translates; it does not rotate.
- On very large parts, an edit near the start of the tree takes about 10 s to rebuild.
- OrcaSlicer is not included. Install it to slice or estimate print time.
