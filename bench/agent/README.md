# Agent benchmark

Seventy tasks (four are design specs that also record requirements, three are sheet metal parts, one is a welded frame from load points, ten rebuild a STEP file and one also asks for a drawing) with exact answers. Each `*.json` file is one task:

| Key | What |
|---|---|
| `prompt` | What the model is asked. It names the parameters to make, so the score does not depend on a guess of names. |
| `expect` | The answer in closed form: `volume` (mm³), `surfaces` (face count per class) and `bodies`. |
| `parameters` | The named parameters a person would edit, with the number the prompt gave. |
| `edit` | One edit to try on a named parameter, and the volume the closed form gives after it. |
| `uses` | Only on direct-edit tasks: feature types the model must have made; a missing one costs 300. |
| `drawing` | Only on drawing tasks: `sizes`, the fewest sizes the part has to show. The part then counts 40 % and the drawing 60 % (100 for views, 400 for each size dimensioned exactly once, 100 for a complete check). |
| `step` | Only in `step-*.json`: a STEP file next to the task, imported as the part `Reference` before the model starts. |
| `replay` | A reference solution as tool calls. `"as": "x"` keeps a result; later arguments use `$x.id` or `${x.id}/cap-end`, as in the CLI scripts. |

The replays are written by hand in the form of the agent's own tool calls, not recorded from a
model. They are the control of the benchmark: they must score full marks on every kernel that has
the operations, and they run through the same loop as a live model.

## Score (1000 points per task)

| Points | Check |
|---|---|
| 300 | Volume within 0.01 % of the closed form. |
| 100 | Face classes exactly as expected. |
| 100 | Every feature built, one valid body per expected body. |
| 200 | The named parameters exist and carry the numbers of the prompt. |
| 300 | After the `edit`, the volume is what the closed form says. |

The last two are the editability half. The agent only has tools that make features, so there is no
loose geometry to find; what separates a good model from a poor one is whether the numbers are
parameters that drive the sketch and the feature, or typed in where a person cannot change them.

## Assembly tasks

`asm-*` tasks (the ones with an `assembly` entry) ask for parts put together with mates, and are
scored on the assembly: 300 for its mass within 0.01 %, 200 for no overlap between components,
150 for the expected number of components with mates that all hold, 100 for parts that build
clean, 100 for the named parameters, and 150 for the mass (and still no overlap) after the edit.
The overlap and clean points need the expected number of components.
A live run is sent back to work while something overlaps or a mate does not hold, as an
unattended run in the window is.

## STEP rebuild tasks

`step-*.step` are exported from the models of the ten tasks of the same name, so the closed form
is the same. The model reads the sizes with `step_faces`, builds a second part and checks it with
`step_compare`. The import does not count towards the volume, the faces or the parameters, and the
300 volume points also need both differences to be under 0.1 % of the import.

## Running

```
cargo run -p collet-cli -- bench                       # the replays (free; needs OpenCASCADE)
cargo run -p collet-cli -- bench --only plate          # tasks whose id contains "plate"
cargo run -p collet-cli -- bench --record              # store the replay score in score.json
cargo run -p collet-cli -- bench --live [--model <id>] [--host <url>]   # a local model in Ollama
cargo run -p collet-cli -- bench --live --provider claude [--model <id>] # uses the key in the keychain and costs money
```

A local model is sent a short tool list (`--tools full` for all of it). A local model is told not to reason before it answers, unless `--think on`. `--time-limit <seconds>` bounds
each task: what exists by then is scored. One request to a local model is given up after
10 minutes. `--report <file>` writes the report to a file as the run goes, so that a run that
is stopped keeps what it measured. `--only cube` runs `cube` alone, not also `chamfered-cube`.

A live run prints to standard error a line for every message of the model (with the size sent and
the token counts) and every tool call (with the error of a failed one), and each task's score. The
report at the end lists the failed calls.

`cargo test -p collet-cli --test bench` scores the replays and refuses a score below
`score.json`. `cargo xtask ratchets` refuses a `score.json` lower than the one before. A new task
starts at its own score; a task is never made easier to raise the number.
