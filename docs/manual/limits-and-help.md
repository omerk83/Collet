# Limits, problems and reporting

[Manual contents](README.md)

## Not there yet

- **[Assemblies](assemblies.md)** and [drawings](drawings.md) are young.
- Surfacing, simulation and CAM do not exist. [Sheet metal](features.md#sheet-metal) is new.
- STEP is the only CAD exchange format. SolidWorks files are not read.
- macOS is untried. There is no code signing; updates are announced, not installed.

## Modelling limits

- Fillets and chamfers that OpenCASCADE refuses are built by Collet's own blends in many
  cases, but not where blends meet at a corner, on faces that are neither flat nor a cylinder
  square to the edge, or with a variable radius.
- Face Fillet: two flat faces, or a flat face and a cylinder square to it.
- Sweep: not twist and guide together, and a guide does not turn the profile. Loft: no end
  tangency.
- Rib: no draft; a parallel rib takes one straight line.
- Move Face: no rotation. A move that would lose or bury a face is refused.
- A modelled thread on a tapped hole is right-hand, ISO coarse or UNC only.
- Ellipses and splines are not accepted in sweep paths, thin walls, ribs or offset sweeps.
- Sketch text: one font, no italic or letter spacing, not along a curve, cannot be mirrored,
  offset or broken into lines.

## Speed

A rebuild redoes everything after the feature you edited. On a 300-feature part an edit near
the start takes about 10 s and one near the end is much faster. A
[freeze bar](features.md#the-feature-tree) helps when you change parameters. A helix or thread
with very many turns is slow; the window stays usable and shows *Rebuilding*.

## Not yet verified

- The agent with Claude: photo and drawing input, STEP rebuild as features, web search and the
  newer agent modes have been tested with scripted stand-ins or local models, not on the live
  Claude API.
- A local model connected from a second computer, OrcaSlicer time estimates on Windows, the
  Excel dialogs on Windows, Blender on Windows.

## If Collet closes or does not start

On Windows there is no console window. A failure is shown in a message box and written to
`%APPDATA%\Collet\crash.log`. Attach that file to your report.

## Report a problem

**Help > Report a problem…** (`Ctrl+Shift+R`, or **Report this** in a problem dialog) takes a
screenshot and opens an editor on it. Draw with **Arrow**, **Box**, **Pen** or numbered
**Pin**; pick **Bug**, **Idea** or **Kernel limit**; write a title and what happened.

**Send report** is one click, with no GitHub account and no browser.

- **Private report and a public issue** (default): everything goes to the developer privately,
  and a public issue is opened with only what the box above the button shows: your title and
  text, the Collet version, system and kernel, without your account, home folder or computer
  name. The picture and the pin notes are added only if you tick **Nothing in the picture is
  private** (off every time). The last error message stays private, and any file path in your text
  (as **Report this** can fill in) shows as `(path)` in the public copy. Project files and the zip are never public.
- **Private (developer only):** nothing public is made.
- **Include the project files** (on by default) takes only Collet's own kinds of file (`.json`, `.ts`, STEP, Collet files), never `.collet/`, `.git/` or a file whose name says it holds a secret.
- Closing or reopening either of the two issues does the same to the other, and so do the
  labels `bug`, `idea`, `kernel-limit`, `fixed`, `duplicate` and `wontfix`. Comments are never
  copied.
- **Save zip only** keeps a copy and sends nothing.
- **Save for later** works without a connection, and a send that cannot reach the server does
  the same. **Help > Waiting reports…** sends them when you choose, with the choices you made.
  Nothing is sent by itself, and sending again after an interruption does not file it twice.

When the geometry kernel cannot build a feature, right-click it and choose **Report kernel
limit…** to get the report already filled in.
