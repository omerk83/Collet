# 0039: A configuration is a named set of overrides in `part.json`

Status: decided by Claude (task 14-0), for the owner's review. Built in task 15-1.

## Context

A part needs variants in the SolidWorks sense: other dimension and parameter values, other
suppressed features, another material, colour or property value, edited in a design table. The
choice has to survive merge (ADR-0008), keep file round trip identity, and fit the rebuild
without the engine knowing about variants. Assemblies will later name a part and a
configuration.

## Options

- **Overrides in `part.json`**, one entry per configuration. The base part stays as it is today.
- **One file per configuration.** Our merge already works per key inside `part.json`, so a new
  folder to load, save and merge buys nothing.
- **A copy of the features per configuration.** No single place to edit what the variants share.
- **A design table as the source** (a CSV or spreadsheet file). Names instead of ids, and a
  second path into the document.

## Decision

`part.json` gets an optional `configurations` list. The part as its files describe it is the
**Default** configuration and has no entry. Each entry:

```json
{
  "id": "cfg_7kq2m9xa",
  "name": "Long",
  "parameters": {"<parameter id>": "120 mm"},
  "features": {
    "<feature id>": {
      "suppressed": true,
      "values": {"depth": "12 mm"},
      "dimensions": {"<dimension constraint id>": "25 mm"}
    }
  },
  "material": {"name": "Al 6061-T6", "density": 2.7},
  "color": "#c0c0c0",
  "feature_colors": {},
  "face_colors": {},
  "bodies": {"<feature id>/<slot>": {"material": {"name": "PLA", "density": 1.24}}},
  "properties": {"<property id>": "BR-002"}
}
```

- Every key except `id` and `name` is optional. A missing key follows Default; removing an
  override returns to Default. Unknown keys are kept.
- Overrides are by id, so renaming a parameter, feature or property does not break them. A
  project parameter may be overridden; the override applies to this part only.
- `values` replaces a top level field of the feature's definition, `dimensions` replaces a
  sketch dimension's value expression. The feature's schema checks the result.
- The appearance, material and property keys are those of ADR-0040, with the same meaning.
- An override of something that no longer exists is ignored, kept in the file, and reported.

**Active configuration** is working state, held beside the rollback bar (`Snapshot`), not part
data: switching it changes no file. Save records it in `.collet-meta/state.json`, so that a
project reopens in the configuration it was saved in; recovery copies hold it too. **Rebuild** first applies the overrides to get an ordinary
`Part`, then builds that; the engine does not change. The cache is keyed by feature content and
evaluated inputs, so configurations share every feature they have in common.

**Commands** that edit a value take an optional `configuration` id; without it they edit
Default. So the panel can offer "this configuration" or "all configurations". The design table is
a grid over these overrides (a row per configuration, a column per overridden key). CSV and
spreadsheet import runs the same commands; no table file is stored.

## As built (15-1a)

- Dimension values are set with `feature.edit` (`configuration` and `dimensions`), not with a
  sketch command. `feature.suppress` without `suppressed` returns to Default.
- An overridden project parameter is shadowed inside the part. Project parameters computed from
  it keep their Default values.
- The rebuild, reports, mass properties, exports and the view use the active configuration.
  `model.tree` shows the part as its files describe it (Default); so does `feature.get`
  without `configuration`.

## As built (15-1b)

- `parameter.set` and `parameter.delete` take `configuration` (with `part`). A change to a
  parameter is refused if it would break an expression in Default or in any configuration, and
  renames rewrite the configurations' expressions too.
- The design table is `configuration.table`, `configuration.set_cell` and
  `configuration.import_csv`. Excel files are converted to and from CSV text at the edge
  (`collet_app_core::table_file`; calamine and rust_xlsxwriter).
- The table has part-level material and colour, not those of bodies, features or faces.

- `feature.edit` takes `scope`: `all` changes the part and drops what configurations said
  about the changed values; `this` with no `configuration` changes Default and writes the old
  values into the configurations that had none. In an override, a field set to `null` is left
  out of the definition (shown as `(none)` in the design table).

## Consequences

- Without configurations nothing is written: format stays 1.
- Two people editing different configurations, or different keys of one, merge cleanly.
- The cache drops results unused for 16 rebuilds (`cache.rs`), so a table of many
  configurations that differ early in the tree may rebuild from there. 15-1 measures this.
- A sketch relation cannot differ between configurations, only dimension values.
