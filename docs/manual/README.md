# Collet user manual

Collet is a parametric CAD program for people who know SolidWorks. You model with sketches and
features in a tree, and every change (yours, the built-in agent's, an outside chat's, a script's
or a plugin's) goes through the same commands, so it stays editable and can be undone.

This manual describes Collet 1.0.0, as of 27 December 2026. Where something is limited or has not been
tried on real hardware, the text says so.

![Collet main window](images/main-window.png)

New to Collet? Start with the [tutorials](../tutorials/README.md).

## Chapters

1. [Getting started](getting-started.md): install, projects, the window, mouse and keys
2. [Sketching](sketching.md)
3. [Features](features.md): every feature, the tree, bodies, reference geometry
4. [Design data](design-data.md): parameters, equations, materials, configurations, requirements,
   versions, auto-save
5. [Measure, export and print](measure-export-print.md)
6. [The agent: working with an LLM](agent.md)
7. [Custom features: scripts and plugins](custom-features.md)
8. [MCP: driving Collet from an AI chat](mcp.md)
9. [Limits, problems and reporting](limits-and-help.md)
10. [Assemblies](assemblies.md)
11. [Drawings](drawings.md)

## Ten minutes to a first part

1. **File > New…** and choose where to save the `.colletprt` file.
2. In the Features tree, click **Top Plane**, open the **Sketch** tab and click **Sketch**.
3. Choose **Center Rectangle**, click the origin, then a corner.
4. **Smart Dimension**: click a horizontal side, click again where the dimension should go,
   then type `80 mm`. Do the same on a vertical side with `50 mm`. Click **Exit Sketch**.
5. With the sketch selected, on the **Features** tab click **Extruded Boss/Base**, set
   **Depth** to `10 mm`, then OK (the green tick).
6. Click **Fillet**, click the four upright edges, set the radius to `6 mm`, OK.
7. On the **Features** tab click **Hole** and set the size on the **Type** tab. Open the
   **Positions** tab and click the top face: it opens a sketch with the **Point** tool.
8. Click where the four holes should go, then **Exit**. The Hole panel comes back; click OK.
9. **File > Save** (`Ctrl+S`).

Or skip the clicking and ask the [agent](agent.md): *"Make an 80 x 50 x 10 mm plate with a
6 mm fillet on the upright corners and four M5 counterbored holes 10 mm in from the edges."*
