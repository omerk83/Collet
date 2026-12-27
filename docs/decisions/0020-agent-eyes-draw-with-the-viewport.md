# ADR-0020: The agent's eyes draw with the viewport renderer, and are read-only tools

Status: decided by Claude (R6-6), for the owner's review.

## Context

R6-6 gives the agent pictures of the model, a section cut, the person's selection and
measurements, in the built-in agent, over MCP and in the test pilot. Pictures must look like what
the person sees, work without a window (the headless MCP server) and in tests on a software
adapter (SwiftShader).

## Options

- **`collet-agent` depends on `collet-viewport`** and draws off screen with a device of its own.
  One new edge in the layer table (agent to viewport and kernel-api); both crates already sit on
  `collet-app-core`, so there is no cycle.
- **The window draws, the agent asks.** Needs the window; the headless server and the tests
  would have no eyes, and the MCP path through the window's endpoint would need an image
  channel besides.
- **A CPU rasteriser in the agent.** A second renderer that drifts from the first.

## Decision

The first. `collet-agent` opens one wgpu device on first use (hardware, else a software adapter),
owns a `Renderer` behind a mutex and draws the meshes of `Session::display()` into a PNG. With no
adapter at all the tool returns a `no_graphics` error and nothing else suffers. The layer table
gets `collet-agent -> collet-viewport, collet-kernel-api`.

The four tools (`view_picture`, `section_picture`, `selection`, `measure`) are read-only: no
command, no undo step. A result may carry images (`ToolResult::images`); the run loop puts them
after the text in the `tool_result` block, the live endpoint carries them as base64, MCP as image
content.

`selection` is UI state, so the window tells the layer before it runs a tool
(`ToolLayer::set_selection`); without a window the answer is an empty list.

`measure` works on the display mesh, not on a kernel call: a new kernel operation would put C++ in
the critical path of a read-only tool for an error below the tessellation tolerance. References
are persistent names (as in feature inputs), never indices.

A section cuts the mesh against the plane and does not cap it. The inside of the far walls shows
dark; a cap needs loop building and triangulation with holes, and is left for when a picture
needs it.

## Consequences

- `collet-mcp` and the pilot get the pictures through `collet-agent`, with no new edge.
- The pilot returns only the JSON of a picture tool, not the image (it has `ui_screenshot`).
- Measurements are as exact as the tessellation (`TessTol::default()`); the result says so.
