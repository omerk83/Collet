# Design data

[Manual contents](README.md)

## Parameters and units

The **Parameters** panel holds named expressions at **Project** level and per part. Type a name
and an expression (`3 mm`, `1.5 in`, `45 deg`, `wall * 2`) and click **Add**. Length units are
`mm`, `cm`, `m`, `in`; angle units `deg`, `rad`. Use the names in any feature field or sketch
dimension.

## Equations

In a dimension field, start with `=` to drive it from another value:

- same sketch: `=D1-10` (or `D2 = D1-10`)
- another sketch in the part: `=D1@Sketch1`
- a parameter: `=wall * 2`

Matching names appear as you type. A driven dimension shows **Σ** on screen. Deleting a
dimension that an equation uses asks **Delete and keep the values?** first.

**Tools > Equations…** lists every variable and equation with its value and what uses it;
anything broken is at the top. Change values in place. Renaming a variable rewrites every
expression that uses it. Deleting a parameter that is in use asks first: keep its value as a number
wherever it was used, or don't delete.

![The equations manager](images/equations.png)

## Materials, appearances and properties

- **Material:** the **Material** row at the top of a part's tree; a body can have its own.
  For a material not in the list, enter a name and density in **Tools > Evaluate > Mass
  Properties**. Without a material, mass assumes PLA. Values are typical ones for mass, not
  design allowables.
- **Appearance:** colour the part (Material row), a body or feature (tree menu) or a face (view
  menu). The narrower choice wins.
- **Properties:** **File > Properties**. A value starting with `=` is an expression over the
  part's parameters.
- **Templates:** in the same window, save the part's settings (parameters, material, colour,
  properties, planes shown) under a name and start new parts from it.

## Configurations and design tables

A configuration is a named variant of a part: other dimension values, suppressed features,
material, colour or property values. The part as modelled is **Default**.

- **Add configuration** under **Configurations** at the top of the tree. Double-click a name to
  activate it; right-click to rename, copy or delete.
- In a feature panel or dimension box, the **Configurations** drop-down chooses **All
  configurations** (default) or **This configuration**. Sketch geometry itself (dragging,
  adding, removing) always applies to all. Relations cannot differ between configurations.
- **Design table** (**Insert > Design Table…**): one row per configuration, one column per
  value that differs. Headers are SolidWorks style: `D1@Sketch1`, `$STATE@Extrude1` (`S` or
  `U`), `depth@Extrude1`, `$PRP@Number`, `$MATERIAL`, `$COLOR`, `$VALUE@wall@equations`. An
  empty cell follows Default.
- **Export** writes `.xlsx` or CSV; **Import** reads it back as one undo step (new row names
  add configurations; Default is not changed). A value that would break a feature is refused
  with the reason. The Excel file dialogs have not been tried on Windows.

## Requirements

**Tools > Evaluate > Requirements…** puts limits on a part that are checked at every rebuild,
green when met and red when not: mass, volume (at most or at least), number of bodies,
overhang area, thinnest wall, width on the bed, height, print time and filament. Print time and
filament need a [print estimate](measure-export-print.md#check-for-3d-printing) first.

For [sheet metal](features.md#sheet-metal) there are three more, measured on the flat pattern:

- **Bend radius at least:** the smallest inside radius.
- **Flange length at least:** the shortest leg next to a bend, measured to the outside virtual
  sharp, as **Flange length** is. A leg between two bends counts to both sharps. A notch at the
  end of a bend does not count.
- **Bend relief at least:** how near a sharp inside corner of the blank may come to a bend. A
  flange narrower than the face it bends from, or two flanges meeting with no relief, has the
  corner on the bend and fails whatever the limit. A round relief has no sharp corner.

They fail on a part that is not sheet metal or cannot be laid flat.

Requirements are also what the [agent](agent.md) designs against.

## Versions and history

Every committed edit is recorded on the **Versions** tab, with who made it (**by Agent** for
the agent and outside chats).

![The Versions panel](images/versions.png)

- **Name** an entry to keep it findable.
- **Restore** brings the project back to any entry, as one undo step; history is never
  rewritten.
- **Compare** one entry, then **Compare with this** on another: a 3D overlay and a list of
  added, changed and removed features.
- **Branch:** type a name and **Make branch**; switch with the **Branch** drop-down. Other
  branches are listed below and can be deleted (what is only on them is lost).
- **Merge into current** opens the merge screen. Nothing changes until **Accept merge**.
  **Mine**, **Theirs** and **Merged result** switch the view. Where both sides changed one
  value, choose **Keep mine** or **Take theirs**.

## Saving, auto-save and recovery

Collet copies unsaved work aside after every step without touching your file. If it stops
unexpectedly, the next open shows **Document Recovery** with **Recover** or **Discard**. A
recovered project is unsaved until you save it. A feature panel still open, or an agent turn
still running, is not covered. A red bar stays while auto-save cannot write.
