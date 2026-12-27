# ADR-0009: TypeScript on QuickJS for scripted features

Status: accepted by the owner, 2026-11-13. Detail: [architecture.md §8](../architecture.md#8-scripting-custom-features-and-tools).

## Context

Users and the agent write new feature types that behave like built-ins. Criteria from the brief:
how well models write the language, sandboxing (shared scripts must not reach files or network),
determinism (a rebuild always gives the same result), speed, debugging.

## Options

| Option | Verdict |
|---|---|
| Custom DSL (FeatureScript, KCL style) | Models do not know it; we would have to build editor, debugger and docs |
| Python | Models write it best, but CPython cannot be sandboxed in-process and is hard to make deterministic |
| Lua / Luau | Sandboxes well; models write it less reliably; weak typed declarations |
| Rhai | Small ecosystem, models write it poorly, slow |
| WASM components | Best isolation, but needs a compile toolchain, so no edit-and-run in the app |
| **TypeScript on an embedded JS engine** | Models write it very well and type definitions steer them; the engine has no I/O unless we add it |

## Decision

TypeScript, type-stripped in-process with `oxc`, run on QuickJS-ng through `rquickjs`, behind a
`ScriptEngine` trait. A script calls `defineFeature({ params, build })`. `params` is the single
declaration that yields the definition schema, the property panel, validation and the agent
tool. `build` sees one module, `collet`, bound to the same `ModelingApi` trait the built-in features
are written against. No file, network, process, timer or host `eval` access. `Date`,
`Math.random` and locale APIs are removed; transcendental math is routed to `libm`. Memory cap
and a step budget (a count, not wall time). One fresh context per evaluation.

## Consequences

- No type checking at run time; users get it from any editor with the shipped `collet.d.ts`.
- QuickJS is C and has had memory-safety bugs. The sandbox is strong, not proven. Because the
  script boundary is handles and plain data, third-party scripts can later run in QuickJS
  compiled to WebAssembly under wasmtime without changing any script (roadmap phase 3).
- Python is available for plugins (ADR-0010), not for features.
- Tests: a hostile-script suite, run-twice determinism, limits, error line mapping.
