# ADR-0064: tables and balloons on drawings

Status: accepted (2026-12-25, task 22-2)

A parts list, a hole table and a balloon are records of a drawing
(`drawings/<name>/tables/`, `balloons/`), like dimensions (ADR-0062). None stores what it
says.

- A parts list names a view of an assembly and is that assembly's `assembly.bom`, so its
  rows and quantities follow the model. The columns are SolidWorks' default: item, part
  number, description, quantity.
- A balloon holds a `ViewAnchor`. The anchor's chain of components says which line of the
  parts list it numbers, so there is no stored number to go stale. The list is that of a
  parts list of the same assembly on the same sheet, else any on the drawing, else a
  top-level list. A balloon whose edge or component is gone shows `?`; it never moves.
- A hole table names a view and lists the round holes that the view looks along and shows an
  edge of: those of hole features with their settings, and cut or imported ones from their
  faces (diameter, depth or THRU, a counterbore step). A table with none says so.
  They are located from an anchor (else the lower left of the view), tagged
  A1, A2 (one letter for each kind of hole, smallest first). The tags are drawn on the view.
- `balloon.suggest` reads which items have no balloon and `balloon.add_all` adds them, so
  that auto balloon is one undo step and no command handler projects a view.

Not done: exploded views on a sheet, a parts list that is edited by hand or has other columns,
balloons split in two, and countersinks or threads of holes not made by the hole feature.
