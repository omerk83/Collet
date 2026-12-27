# Getting started

[Manual contents](README.md)

## Install

Collet is built and tested mainly on **Windows**. From the release page you get either:

- **Installer** (`collet-setup-<version>.exe`): installs for your user only, needs no
  administrator rights and opens `.colletprt` files. It is not signed yet, so Windows
  SmartScreen warns on the first run: **More info**, then **Run anyway**.
- **Zip**: unpack it anywhere and run `collet.exe`.

The 3D view needs a graphics driver with DirectX 12 or Vulkan. If Windows reports that
`VCRUNTIME140.dll` or `MSVCP140.dll` is missing, install the Microsoft Visual C++
Redistributable (x64) from <https://aka.ms/vs/17/release/vc_redist.x64.exe>.

macOS has not been tried.

### New versions

To update, run the newer installer: it installs over the old one and keeps your settings and
projects. Collet asks once whether it may look for new versions when it starts. If you say yes,
it asks GitHub for the latest version number, sends nothing about you, and shows a bar with
**Open download page**, **Later** and **Skip this version**. It never downloads or installs by
itself. **Tools > Options > General > New versions** turns this on or off.

### Linux

Releases hold Windows files only. On Linux, build from source (see
[building.md](../building.md)). The Linux packaging script has not been tried on a desktop.

## Parts and projects

A project holds one or more parts. It can be saved in two forms:

| Form | What it is | Use it when |
|---|---|---|
| `.colletprt` file | One file (a zip of readable JSON files) | Normal work |
| Project folder | The same files in a folder with `project.json` | You use [MCP](mcp.md), write [scripted features](custom-features.md) by hand, or want the files in your own git repository |

- **File > New…** (`Ctrl+N`) makes a new `.colletprt` part.
- **File > Open…** (`Ctrl+O`) opens a `.colletprt` or a `project.json`; **Open Folder…** opens
  a folder.
- **File > Open Recent** lists the last 8 projects. Collet starts with nothing open and shows
  the same list.
- **Save** (`Ctrl+S`), **Save As…**, **Save As Folder…**, **Close** (`Ctrl+W`). Save As takes
  the version history, named versions, branches and scripts with it.
- **Insert > New part** adds a part to the project.

### Several documents

New and Open add a document and leave the others open. A row of tabs appears under the ribbon
(click to switch, × or middle click to close). `Ctrl+Tab` and `Ctrl+Shift+Tab` go to the next
and previous one; the **Window** menu also has **Close All**. A drawing's tab says "(drawing)" and an
assembly's "(assembly)". A part is named after its file. Each document keeps its own view,
selection, undo history and agent conversation.

## The window

- **Menu bar** and **ribbon**. The ribbon has **Features**, **Sketch**, **Sheet Metal**, **Weldments** and **Evaluate** tabs,
  as SolidWorks. When the window is narrow the buttons show pictures only; rest the pointer on
  one for its name.
- **Left dock**: the **Features** tree and the **Versions** history. While you edit a feature,
  its property panel takes this place.
- **Middle**: the 3D view with the view cube.
- **Right dock**: **Details** (volume, area, face count and so on of the selection),
  **Parameters**, and the **Agent** panel. **View > Panels** and **View > Agent panel** show
  and hide them.
- **Status bar**: the file, the geometry kernel, the build result, the sketch state and a short
  measurement of the selection.

Z is up. Units are millimetres unless you choose others (see "Document units" below).

## Looking and selecting

The mouse follows SolidWorks. Onshape and Blender conventions are settings
(**Tools > Options > View and mouse**).

| Action | SolidWorks (default) | Onshape | Blender |
|---|---|---|---|
| Rotate | Middle drag | Right drag | Middle drag |
| Pan | `Ctrl`+middle drag | Middle drag, or `Ctrl`+right drag | `Shift`+middle drag |
| Zoom | Wheel, or `Shift`+middle drag | Wheel | Wheel, or `Ctrl`+middle drag |

With SolidWorks conventions, turning the wheel towards you magnifies; **Reverse wheel zoom**
flips it.

- **Standard views:** `Ctrl+1` to `Ctrl+7` (Front, Back, Left, Right, Top, Bottom,
  Isometric), `Ctrl+8` **Normal to**, `Space` view selector, `F` zoom to fit, or click the view
  cube. **View > Perspective** switches the projection.
- **Section view:** **View > Section View**, pick a plane, an offset and a side.
- **Hide/Show:** planes, origins and sketches, under **View**.
- **Select** faces, edges and vertices by clicking; `Ctrl`+click adds or removes. While a
  panel box is collecting picks, a plain click adds or removes.
- **Selection filter:** the **Select** menu, or `F5` for the filter toolbar.

## Undo, commands and settings

- **Undo** `Ctrl+Z`, **Redo** `Ctrl+Y` or `Ctrl+Shift+Z`.
- **Commands…** (`Ctrl+Shift+P`): search for any command by name and run it.
- **Tools > Options…**: every setting, with a search box. A choice shows at once; **OK** keeps
  it, and **Cancel** or Escape puts back what was there.

![Options window](images/options.png)

| Page | Settings |
|---|---|
| General | Theme (follow the system, light, dark), toolbar layout (**SolidWorks (tabs)** or **Onshape (one row)**), where bug reports go |
| View and mouse | Mouse conventions, wheel direction |
| Sketch and features | Sketch selection (**SolidWorks**: Ctrl adds; **Onshape**: click adds), preview detail |
| Files and export | Export detail, file sent to the slicer |
| Keyboard | Shortcuts (also **Tools > Customize > Keyboard…**) |
| Agent | Model, key, web search, unattended runs, asking before outside edits |
| Plugins | Plugins of the open project |

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+W` | New / Open / Save / Close |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous document |
| `Ctrl+C` / `Ctrl+V` | Copy / paste a sketch |
| `Ctrl+Z` / `Ctrl+Y`, `Ctrl+Shift+Z` | Undo / Redo |
| `Ctrl+Shift+P` | Commands… |
| `Enter` | Repeat the last command |
| `F2` / `Delete` / `Escape` | Rename / Delete / Cancel |
| `Ctrl+B` / `Ctrl+Q` | Rebuild / Rebuild all |
| `Ctrl+Shift+R` | Report a problem |
| `L` | Line (in a sketch) |
| `Ctrl+E` | Exit the sketch and extrude |
| `Alt+H`, `V`, `C`, `L`, `P`, `R`, `E`, `T`, `O`, `M`, `Y`, `X` | Add relation: horizontal, vertical, coincident, collinear, parallel, perpendicular, equal, tangent, concentric, midpoint, symmetric, fix |

You can also work without a mouse:

| Keys | Action |
|---|---|
| `F6` / `Shift+F6` | Next / previous pane |
| `Tab` to a tree row | Selects it |
| `Shift+F10` | The right-click menu of the selected row |
| `Enter` or `Space` | Press the focused button |
| `Escape` | Close a menu or dialog |
| `Ctrl` and `+` / `Ctrl` and `-` | Larger / smaller text |

`Enter` repeats a tool however you started it.

All of them can be changed. A key already in use in the same place is refused.

## Document units

**Units** at the right of the status bar sets the open document's units: MMGS (millimetre), IPS
(inch), CGS (centimetre) or MKS (metre). A plain number typed in a field is read in them.
**Tools > Options > Units** chooses what new parts, assemblies and drawings start in.

Changing units never changes the size of anything: a number already typed is rewritten to say
its old unit (`40` becomes `40 mm`). Parameters stay as typed, and a field that uses a plain
one says the unit (`width * 1 mm`), so a new value of that parameter is still in the old unit.
A part with a custom (script or plugin) feature keeps its units.

What the window shows follows the document's units: sketch dimensions, the measure tool,
parameter values, Details, Mass Properties (inch and foot documents give mass in pounds, metre
documents in kilograms), requirements, the print check's results and the assembly checks. The
printer's own settings stay in millimetres: bed size, line width, layer height and the
thinnest wall you ask the print check for.
