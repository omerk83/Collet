# 0070. A surface body is a body of its own kind

Status: proposed by Claude (28-0). Nothing is built.

## Context

The document, the kernel adapter and the window hold only solids. Surfacing needs open shells
([research](../research/sheet-metal-and-surfacing-check.md)).

## Decision

- A body has a kind, solid or surface, set by the feature that makes it. A surface body is
  one face or one connected shell.
- Surface bodies are listed apart in the tree, as SolidWorks does. Hide, delete, pick, name and
  save work as for solids.
- Operations say which kind they take. Volume, mass, mesh export and print checks refuse or
  skip surfaces with a message; they never treat a shell as a solid.
- Knit makes a solid only when no edge is free, and reports the largest gap it closed.
- Every offset, filled, trim and cut result is checked by our code, because OpenCASCADE can
  report success on a wrong one (see the research note).

## Consequences

- A new body kind touches drawings, assemblies, export and checks; task 28-1 lists each.
- The file format grows, so this waits until after 1.0.
