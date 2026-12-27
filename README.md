<p align="center"><img src="assets/branding/collet-logo.png" alt="Collet logo" width="240"></p>

# Collet

An open-source, desktop parametric CAD application in which an AI agent is a first-class user.
Manual work feels like SolidWorks; an agent sidebar plans, changes the model through the same
commands as the window, checks its own work, and every agent turn can be previewed, accepted,
rejected or undone as one step.

**Status: 1.0, young.** Keep copies of work that matters. Windows is the tested platform; other
names such as SolidWorks belong to their owners.

## What it does

- Assemblies with mates, drawings, sheet metal and weldments.
- Sketches with constraints, dimensions and equations; a feature tree with rollback and freeze.
- Extrude, revolve, sweep, loft, fillet, chamfer, shell, hole, thread, rib, patterns, bodies,
  move and delete face.
- Configurations, design tables, materials, version history with branches and merge.
- STEP in and out, STL, 3MF and glTF export, 3D-print checks and hand-off to OrcaSlicer.
- An agent panel (Claude, or a local model through Ollama), an MCP server for outside AI chats,
  TypeScript feature scripts and plugins.

## Get it

Windows builds are on the [Releases page](https://github.com/omerk83/Collet/releases): a setup
program and a zip. They are not signed yet, so Windows warns about an unknown publisher.
Requirements: Windows 10 or 11 (64-bit) and a graphics driver with DirectX 12 or Vulkan.

## Documentation

- [User manual](docs/manual/README.md)
- [Driving Collet from an AI chat (MCP)](docs/mcp.md)
- [Local models](docs/local-models.md)
- [Writing your own tools](docs/writing-tools.md)
- [Changes between releases](CHANGELOG.md)

## Build from source

See [docs/building.md](docs/building.md). Without OpenCASCADE the workspace builds with a test
kernel only.

    cargo run -p collet-app -- <project folder>

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to report a problem and how to change the code.

## For contributors

[docs/architecture.md](docs/architecture.md), [decision records](docs/decisions/README.md),
[docs/HANDOFF.md](docs/HANDOFF.md) and [docs/releasing.md](docs/releasing.md).

## Licence

Apache-2.0 ([LICENSE](LICENSE), [ADR-0013](docs/decisions/0013-project-licence.md)).
Third-party licences: [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
