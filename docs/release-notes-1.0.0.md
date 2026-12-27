Collet 1.0 is the first public release of an open-source parametric CAD program in which an AI
agent can do what you can do, with the same commands. Keep copies of work that matters.

## Download

- **`collet-setup-1.0.0.exe`**: installs for the current user, no administrator rights.
- **`collet-windows-1.0.0.zip`**: unpack anywhere and run `collet.exe`.
- `SHA256SUMS.txt`: checksums of both.

Requirements: Windows 10 or 11 (64-bit), a graphics driver with DirectX 12 or Vulkan. The files
are not signed yet, so Windows SmartScreen warns on first run: **More info**, then
**Run anyway**. The manual is in the `docs` folder of the installation and the zip.

## What it does

Parts with sketches, features and equations; assemblies with mates; drawings; sheet metal and
weldments; STEP in and out, STL, 3MF and glTF; 3D-print checks; an agent panel (Claude, or a
local model through Ollama) and an MCP server for outside AI chats. The manual describes each.

## New since 0.2.0

- **Drawings** (ASME, third angle): standard, section, detail, broken-out, cropped and exploded
  views, dimensions that follow the part, hole tables, parts lists and balloons, datums,
  geometric tolerances, finishes, welds, revision tables, your own sheet formats and tolerance
  presets, PDF and DXF export, printing.
- **Sheet metal:** base, edge and miter flanges, hems, jogs, sketched bends, corner relief,
  closed corners, converting a solid with bends, flat patterns with bend lines to DXF and on
  drawings.
- **Weldments:** 3D sketches, structural members, trim and extend, end caps, gussets, cut lists
  and weld beads.
- **A new look** throughout: ribbon tabs, icons, feature tree, feature and sketch panels, side
  panes, dialogs and the drawing window.
- **Fixes:** fillet radius on drafted walls, Measure reads radius and diameter, a
  counterbore can be sunk deeper, teardrop holes point the right way, a drawing of an unsaved
  part says so, mirroring bodies, linear and circular patterns have their own names, more hole
  standards.
- **Units:** millimetre or inch documents, changed at any time without changing a size.
- **Keyboard use** of most of the window.
- **Packages:** share scripts and plugins (Tools > Packages). Collet asks before it runs a
  script it has not seen on this computer.
- **Updates:** Collet asks once whether it may look for new versions. It installs nothing.
- **Security:** fixes from two rounds of outside-style attacks on the agent, the MCP server,
  scripts, files and the report relay. A file may link another only by a relative path, and an
  outside chat or the agent needs your approval to link a file outside the project folder.

## Updating

Run the new setup program over the old one. Projects and settings stay, and projects saved by
0.2.0 open unchanged. A project with its own scripts asks for your permission once before their
features rebuild.

## Known limits

- Only Windows has a package.
- No automatic installing of updates, and no signature yet.
- The agent has had little use with real models, and the Claude API has not been tried with a
  paid account. It has not made a drawing with a model.
- Drawings: no DWG, no explode lines, no picker when a file holds several parts. A crowded view
  needs dragging. Check fit limits against a handbook before relying on them.
- Sheet metal: Edge Flange takes one edge at a time; sharp-cornered solids are not converted; a
  very wide corner relief can leave a part that cannot be flattened.
- Weldments: no curved members, no own profiles, no cope to a round tube.
- **Smart Dimension** on a drawing can pick an edge hidden behind another face. Check what a new
  dimension holds on to before you rely on its value.
- After Save As the tab and title keep the old name. A wrong mate shows as a red mate instead of
  being refused.
- Blends where faces meet at a corner or are neither flat nor cylindrical can fail.
- A coil or thread with very many turns is slow to build.
- On very large parts, an edit near the start of the tree takes about 10 s to rebuild.
- OrcaSlicer is not included.
