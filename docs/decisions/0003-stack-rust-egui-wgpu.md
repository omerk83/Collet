# ADR-0003: Rust + egui + wgpu, one process

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §1](../architecture.md#1-stack).

## Context

Desktop only, native performance, Windows first. The code base will be continued mostly by AI
models with limited context, so the tool chain should catch mistakes mechanically and the UI
should be testable without a human.

## Options

- **Rust + egui + wgpu.** One language and process; viewport is a wgpu pass in the same frame;
  SolidCraft proves a full CAD UI on this stack on all three platforms; `egui_kittest` gives
  headless UI tests and image snapshots. Weaker text editing and accessibility than a browser.
- **Tauri/Electron + React with a Rust core.** Best widgets and code editor; but mesh transfer
  over IPC or a fragile native-surface-under-webview, two languages and two schema systems.
- **C++ + Qt.** Classic CAD stack; C++ everywhere is the wrong trade for an AI-maintained code
  base; Qt LGPL obligations; no schema sharing.
- **Rust + Qt (cxx-qt) or Slint.** Two UI paradigms bridged; Slint's licence complicates Apache.

## Decision

Rust (stable) for everything except the OCCT shim. egui 0.37 + eframe, docking with egui_tiles,
rendering with wgpu 30. All model logic lives in `collet-app-core` view-models; `collet-ui` and
`collet-viewport` only render and forward input.

## Consequences

- Command schemas, feature schemas, file schemas and agent tool schemas come from the same Rust
  types (serde + schemars).
- The chat panel and script editor are the weak spots of egui. Because the UI is a thin layer,
  either can be re-implemented, or the shell replaced, without touching model or agent code.
- egui releases break APIs roughly quarterly. Pin versions in the workspace and upgrade
  deliberately, one PR per upgrade.
