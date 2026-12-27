# Custom features: scripts and plugins

[Manual contents](README.md)

When no built-in feature does the job, write your own. A **scripted feature** is one
TypeScript file that adds a new feature type: it sits in the tree like Extrude, has a panel made
from its inputs, rebuilds when anything above it changes, and can be edited, suppressed,
reordered and undone. A script uses the same modelling API as the built-in features and can
use nothing else (no files, network, clock or randomness), so it gives the same result every
time.

![A scripted feature's panel](images/script-tool.png)

## Before you start

Scripts live in the project's `scripts/` folder. To edit them yourself, keep the part as a
**project folder** (**File > Save As Folder…**). A `.colletprt` file carries its scripts
inside it, where they are awkward to reach.

## Three ways to make one

1. **Ask the built-in agent.** "Write a feature that cuts a hexagonal nut pocket, then put it
   on this face." It writes `scripts/<id>.ts`, fixes its errors, and places the feature for you
   to review. The file itself stays even if you reject the change.
2. **Ask any chat.** Attach [writing-tools.md](../writing-tools.md) to a chat (Claude or
   another model that writes TypeScript) and say what the tool should make. That one file is
   all it needs. Save the answer as `scripts/<id>.ts`.
3. **Write it yourself** in VS Code or any editor, using the example below.

## A complete example

Save this as `scripts/hex-nut-pocket.ts`:

```ts
import { defineFeature, length, angle, select } from "collet";

export default defineFeature({
  id: "hex-nut-pocket",
  name: "Hex nut pocket",
  description: "A hexagonal pocket that holds a nut, cut into a planar face",
  params: {
    face: select.face({ label: "Face" }),
    acrossFlats: length({ default: "13 mm", min: "2 mm", label: "Nut width across flats" }),
    clearance: length({ default: "0.4 mm", min: "0 mm", label: "Clearance (added to the width)" }),
    depth: length({ default: "6.5 mm", min: "0.5 mm", label: "Pocket depth" }),
    rotation: angle({ default: "0 deg", label: "Turn of the hexagon" }),
  },
  build(ctx, p) {
    const [face] = p.face;
    const sk = ctx.sketch(ctx.planeOf(face));
    sk.polygon({
      sides: 6,
      acrossFlats: p.acrossFlats.mm + p.clearance.mm,
      rotation: p.rotation.rad,
    });
    ctx.extrude(sk, { depth: p.depth, direction: "reverse", op: "cut" });
  },
});
```

Within half a second or so of saving, **Hex nut pocket** appears on the **Features** ribbon and
in **Insert > Custom**. Click it, pick a face, set the values, OK. Saving the file again
rebuilds every feature that uses it. Right-click such a feature and choose **Open script in
editor** to get back to the source.

## The rules in short

- One `defineFeature` per file, as the default export. The `id` is lower-case words joined by
  dashes, is the file name, and must not change once a project uses it. Set `version` when
  you change a script's inputs.
- Inputs: `length()`, `angle()`, `enumOf([...])`, `select.face()`, `select.edge()`. Give each
  dimension a default, limits and a label. The panel is generated from them.
- `p.x.mm` is a number in millimetres; face and edge inputs are **lists**
  (`const [face] = p.face`).
- The context can sketch (`line`, `circle`, `rect`, `polygon`, `polyline`), `extrude`
  (`op`: new, join, cut, intersect), `revolve`, `boolean`, `fillet`, `chamfer`, `draft`, and `warn`.
  `throw new Error("…")` fails just this feature with your message.
- `build` is synchronous. No `async`, no imports but `"collet"`.
- Refer to geometry through picked inputs or named sketch ids, never by index.

The full API, a second example and the common mistakes are in
[writing-tools.md](../writing-tools.md).

## Test a tool against a number

Pick a case you can compute by hand (a block with a counterbore: block volume minus two
cylinders), place the feature, and compare **Mass Properties** with your number. Change a
parameter and compare again.

## Share a tool

Copy the `.ts` file into another project's `scripts/` folder. Nothing else is needed. A script
from someone else cannot read your files or reach the network, but read it before you trust
its geometry.

## Current limits

- No `revolve` in the script API yet.
- The `group` setting is ignored; all script buttons go on the Features tab.
- An open property panel does not refresh when its script changes.
- A script that fails to load when the project opens leaves its features as unknown types; the
  status bar shows the error.

## Scripts are asked about first

A script file runs only after Collet has seen it on your computer: the agent wrote it in Collet,
or you allowed it. When a project has a script Collet has not seen, such as one you wrote in
another program or one in a project you were sent, the window asks. Choose **Allow, and my edits
while open** for your own scripts so that saving them does not ask again until you close the
project. From the command line, `--later-edits` allows a file's later edits for good, so use it
only for a folder nobody else can write to:

    collet-cli scripts list --project my-project
    collet-cli scripts allow hex-nut.ts --yes --later-edits --project my-project

## Packages from a registry

A registry is a folder, or an `https://` address, holding shared scripts and plugins. Set it as
`package_registry` in `settings.json` in your Collet configuration folder, or give `--registry`.
Collet does not come with one.

In the window, **Tools > Packages…** sets the registry, installs and removes packages, and asks
before a package's scripts run for the first time. The same from the command line:

    collet-cli packages available
    collet-cli packages install pins --project my-project
    collet-cli packages allow pins --project my-project --yes
    collet-cli packages update pins --project my-project
    collet-cli packages remove pins --project my-project

- A script package goes into the project's `scripts/` folder. **Nothing in it runs until you
  allow it** on your computer; until then its features show why they do not build. An update is
  asked about again.
- If an installed file is edited, added or removed, the package stops running. Install it again.
- Removing a package that features use asks first. Those features fail, naming the package,
  until it is installed again.
- Add `--plugin` instead of `--project` to install a plugin package for yourself.
- To publish, lay out `packages/<name>/<version>/` with a `package.json` in each, and run
  `collet-cli packages index <folder>`.

## Plugins

A plugin is a separate program (any language) that Collet starts to run one command. It is for
analysis and tools that need more than the script sandbox allows. A plugin reads the model and
*proposes* commands; they run as one undo step. A crash or hang cannot take the window down.

- Put a folder with a `plugin.json` in the project's `plugins/` folder, in `plugins/` next to
  Collet's settings, or next to the application.
- **Tools > Plugins…** lists them with a form for each command. Collet asks before the first
  run of each, and again if its `plugin.json` changes.
- **A plugin runs with your account's rights.** Only run ones you trust.
- The sample **Mass properties** plugin and the protocol are described in
  `plugins/README.md` in the source repository.

Plugin commands are not yet on the ribbon or available to the agent.
