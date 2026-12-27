# Configurations and design tables, by hand (2026-12-23)

Main at `ad26561` (PRs 299 and 321), Linux under Xvfb, OpenCASCADE 8.0.1. The file chooser
for Import was replaced by a script that returns a path; Export used the real one.

| Step | Result |
|---|---|
| Add, activate, rename; names `Default` or a duplicate | pass, the two bad names are refused with the reason |
| Depth override in the table; volume on switching | pass (24586.998 mm³ at 20 mm, twice Default) |
| Suppress by `$STATE`; delete the active configuration and undo | pass |
| Export CSV and xlsx; import xlsx; semicolon CSV with a byte mark | pass |
| Import with an unknown column or a name twice | refused with the reason |
| `$VALUE@` parameter override, depth set to the parameter, parameter renamed | pass, cell and heading follow |
| Delete a parameter only a configuration uses | refused with the reason |
| `$MATERIAL` per configuration, Mass Properties | pass (59.746 g); unknown material refused with the form to use |
| Kill with unsaved configurations, Recover | pass, the configurations come back |
| Cell value `abc` or `-5 mm` | **accepted without a mark**; the error shows only on activating |
| Save with a configuration active, reopen (also after Recover) | **opens in Default** |

A note, not filed: Equations says a parameter used only by a configuration is "not used".

## Later, on `7aac788`

| Issue or feature | Step | Result |
|---|---|---|
| #330 | Type `abc` and `-5 mm` into a depth cell | pass: both refused with the reason |
| #331 | Save with `Config1` active, reopen | pass |
| All / This (PR 337) | Extrude depth for this configuration; OK unchanged; then all configurations | pass: override stored, unchanged OK writes nothing, All clears the override |
| All / This (PR 337) | Sketch dimension for this configuration, then switch to Default | pass: Default keeps its width |
