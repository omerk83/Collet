# ADR-0010: Plugins are separate processes speaking JSON-RPC

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §13](../architecture.md#13-plugins).

## Context

Future modules (FEA, CFD, topology optimisation, motion) wrap external solvers, run for a long
time, need the scientific Python stack, and must not be able to take the document down. They
register commands, panels, viewport overlays, feature types, jobs and agent tools.

## Options

- **In-process native plugins (dynamic libraries).** Fast, but Rust has no stable ABI, a crash
  kills the app, and linking GPL solvers would bind the whole application.
- **WASM component plugins** (SolidCraft's direction). Good isolation, but cannot wrap CalculiX,
  OpenFOAM, Gmsh or GPUs.
- **Out-of-process plugins** over JSON-RPC on stdio, LSP and MCP style, with a manifest.

## Decision

Out of process. A plugin is an executable plus `plugin.json`. It registers commands (which
become ribbon entries and agent tools automatically), declarative panels rendered by the host,
overlays as data (mesh plus scalar or vector fields), delegated feature types whose result
enters as an imported body, and jobs with progress, cancel and cached results. It reads the
document, exact geometry (STEP or kernel native), tessellations and the selection through the
host, and changes the model only through commands with actor `plugin:<id>`.

## Consequences

- Licence isolation: GPL solvers can be wrapped by GPL plugins without affecting the app.
- Plugins are trusted like installed programs; the app asks before first run. Scripts
  (ADR-0009) are the sandboxed mechanism. Rule: geometry from parameters is a script; computing
  about geometry or talking to another program is a plugin.
- Plugins cannot draw arbitrary UI. That limits them and keeps panels consistent and testable.
- Materials, loads and boundary conditions are project data attached by the same `Selection`
  type as features, so they survive design changes and are versioned.
- The MVP proves the path with a tiny mass-properties plugin.
