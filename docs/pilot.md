# The test pilot

`collet-pilot` hosts the real window headless (egui_kittest, wgpu renderer; a software adapter
is enough) and serves it to an agent over MCP on stdio. An agent can click through Collet as
a person does, run the plain-language scripts in [tests/pilot/](../tests/pilot/README.md) and
write a report, so the manual test passes do not need the owner.

## Run it

    cargo build -p collet-cli -p collet-pilot
    # Linux without a GPU: a software Vulkan adapter, e.g. SwiftShader (PLANNER, "Build, test, run")
    export VK_ICD_FILENAMES=<path to vk_swiftshader_icd.json>
    target/debug/collet-cli new /tmp/pilot-proj          # then add the part the script needs
    target/debug/collet-pilot --project /tmp/pilot-proj --kernel mock --shots /tmp/pilot-shots
    # Optional: drive the Agent panel with canned turns (no network, no API key):
    target/debug/collet-pilot --project /tmp/pilot-proj --kernel mock --agent-script tests/pilot/scenario-2-agent.json

Add it to a Claude Code session with
`claude mcp add pilot -- target/debug/collet-pilot --project <dir> --kernel mock --shots <dir>`.
`--kernel occt` needs `OCCT_ROOT` (building.md); the mock kernel is enough for interface tests,
and measures boxes and prisms exactly. The window is 1280 × 800. Standard output carries only
protocol messages.

### Scripted agent (`--agent-script`)

`--agent-script <file.json>` attaches a scripted provider to the pilot window's Agent panel so
scenarios 2 and 3 run without a live model, network access or OS keychain reads. The JSON file
holds `{"turns": [[step, ...], ...]}` (or `[step, ...]` for a single turn); each step has
optional `text`, `calls` (`[{"id": "t1", "name": "...", "arguments": {...}}]`), and `delay_ms`.
String arguments of the form `"$<call_id>.<field>"` (e.g. `"$t1.id"` or `"$m1.parts.0.id"`) are
substituted from earlier tool results in the same turn.

## Tools

| Tool | What it does |
|---|---|
| `ui_tree {filter?, all?}` | Accessibility nodes: role, label, value, rect `[x0,y0,x1,y1]`, enabled |
| `ui_click {label \| x,y, role?, index?, button?, modifiers?}` | Click by label (centre of the element) or pixel |
| `ui_drag {from, to, modifiers?}` | Press, move in 12 steps, release; each end is `{label \| x,y}` |
| `ui_type {text}` | Text into the focused field (click it first) |
| `ui_key {key, modifiers?}` | `Enter`, `Escape`, `Delete`, `A`, ... with `ctrl`/`command`/`shift`/`alt` |
| `ui_hover`, `ui_wait {frames}` | Move the pointer; run frames |
| `ui_sketch_point {x, y}` | Pixel position of a point of the open sketch (sketch mm) |
| `ui_screenshot {name?}` | PNG to the `--shots` folder, numbered; returns the path |
| `model_tree`, `mass_properties`, ... | The read-only tools of the tool layer, on the open project |

Every result carries `notice`, the window's message line. Mutating model tools are **not**
offered: the model changes only through the window, as for a person. A label found more than
once (the 3D view) is chosen with `index` or by position.

## Run a script and write the report

1. Prepare the project folder as the script's **Setup** says; start the pilot on it.
2. For each step: do it with the tools, check the **Expect** with `ui_tree`, `model_tree`,
   `mass_properties` or a screenshot (read the PNG), and record pass or fail with one line
   of what was seen. Do not skip a step after a failure; mark dependent steps `blocked`.
3. Write the report to `/mnt/project-files/collet/pilot/<date>-<script>.md` and the pictures
   next to it:

       # <script> on <commit sha>, <date>
       Result: PASS | FAIL (n of m steps)
       | # | Step | Result | Seen |
       |---|------|--------|------|
       | 1 | ...  | pass   | ...  |
       Screenshots: 002-dimensioned.png, ...

4. A failing step is a bug: say what you did, what you expected and what happened; do not fix
   it in the same run.

## Sample report (scenario 1, mock kernel, by this crate's author)

Result: PASS (7 of 7). Steps 2-5 as in the script; the dimension fields take Ctrl+A then the
text then Enter. `mass_properties`: volume 3150.0 (30 × 15 × 7). The run's screenshots are in the
pull request.

## Limits

No real pointer capture or window manager: native dialogs (File > Open's folder dialog) cannot
be driven; use the `--project` argument. Rendering is the software adapter's, so pixels differ
from a GPU; judge layout, not colour. One window at a time.
