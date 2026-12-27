# Unattended agent runs, by hand (2026-12-23/24)

Main at `78ee7f3` (PRs 354 and 357), Linux under Xvfb, OpenCASCADE 8.0.1. The model was a fake
Ollama server on localhost that replays scripted tool calls; no real model and no Claude API.

| Case | Result |
|---|---|
| Before turning it on | pass: only Send, no Run unattended |
| A normal run | pass: result on a new branch, main unchanged; merge, undo and redo work |
| A requirement that can't be met | pass: one retry, then "Still failing" with the number |
| Model server gone, nonsense, half an answer, HTTP 500 | pass: reported, model unchanged (messages are cut off; hover shows them) |
| Step budget of 3 with a model that never stops | pass: stops and says the budget is spent |
| Stop agent mid-run | pass: what it had is on a branch |
| Editing or undo during a run | **fail**: refused with "a transaction is open" or "accept or reject it first", and there is nothing to accept |
| Closing the window during a run | **fail**: closes at once without asking, and the run's work is gone |

Not explained: twice a New Extrude (Cut) panel opened by itself around a request typed right
after a run ended. It did not repeat in six further tries.
