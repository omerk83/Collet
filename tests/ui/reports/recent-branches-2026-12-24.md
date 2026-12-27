# Open Recent, local model settings, deleting branches (2026-12-24)

Sandbox (Xvfb), release build with OpenCASCADE 8.0.1, fake Ollama server. Main at 976382c, face
names at c66ac80.

| Check | Result |
|---|---|
| Open Recent: opens in a tab, moves the entry to the top | Pass |
| A recent project that was moved or deleted | Pass: "holds no project", entry removed |
| Exit with an unsaved tab | Pass: asks |
| Local model: "Let the model think first" and "Send a short tool list" off | Pass: `think: false`, 69 tools (68 kB) |
| Both on | Pass: 16 tools (14 kB); "export it to stl" adds the two export tools |
| Concept questions: Attach stays visible (#372) | Pass |
| Delete a branch: asks, Keep cancels, the current branch has no Delete | Pass |
| Delete `main` while on another branch, save, reopen | Pass |
| Compare concepts after one concept branch is deleted | **Still offers it**; Use says "history has no branch" (concept-deleted-branch.png) |
| Name a version on a branch, switch away, delete the branch | **The named version cannot be reached**: the list shows only the current branch. The git tag stays (named-version-gone.png) |
| Imported STEP faces are named "block face 3267" (#379) | Pass |

Small things, not filed: two recent projects with the same folder name look the same until
hovered, and so do their tabs and the "Save the changes to mf" question.

## Retest of #387 and #388 (main at 80791ab)

| Check | Result |
|---|---|
| A named version from a deleted branch is under "Other named versions" | Pass |
| Restore it | Pass |
| Compare it with a version on the current branch | Draws, but the title reads `Comparing "" with "Start"` (compare-blank-name.png) |
| Compare concepts after deleting one concept branch | Pass: two cards |
| After deleting all concept branches | Pass: the button goes away |
