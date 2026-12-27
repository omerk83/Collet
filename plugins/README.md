# Plugins

A plugin is a program in its own process (ADR-0010). Collet starts it, sends it one command,
and stops it. It cannot take the document or the window down: a crash, a hang or nonsense on
its output is reported in Tools > Plugins and nothing else happens.

## Where plugins are found

A folder with a `plugin.json` inside one of: the project's `plugins/` folder, `plugins/` in the
settings folder, `plugins/` next to the application. The first run of each plugin asks;
changing its `plugin.json` asks again.

The sample, `mass-properties/`, is built by `cargo build -p collet-plugin-host` (the program
`collet-plugin-mass-properties`). Copy its folder into a project's `plugins/` and keep the
program next to the application (the Windows zip does both).

## `plugin.json`

    {
      "id": "mass-properties",            lower-case letters, digits, - and _
      "name": "Mass properties", "version": "0.1.0", "description": "...",
      "executable": "collet-plugin-mass-properties",   path, or a name looked up next to the
      "args": [],                                      plugin, next to the app, then on PATH
      "commands": [{"id": "mass.compute", "label": "Compute mass", "description": "...",
                    "params": { JSON Schema: an object with "properties" }}]
    }

The window makes a form from `properties` (`number`, `integer`, `boolean`, text; `default`
fills the box).

## Protocol

JSON-RPC 2.0, one JSON message per line on standard input and output. Standard error is free
for the plugin's own log (the last 8 KB are shown if it crashes).

Host to plugin:

- `initialize {protocol, host}` → any object. Answer within 10 s.
- `command/run {command, params}` → the result (any JSON). 60 s limit; the person can cancel.
- `shutdown` (notification): clean up and exit. The process is killed after 0.3 s anyway.

Plugin to host, while a command runs:

- `model/read {}` → `{units, tree, parts: [{part, bodies: [{feature, slot, volume, area,
  centre_of_mass}]}]}`; lengths are mm. `tree` is the `model.tree` query.
- `commands/propose {label, commands: [{command, params}]}` → `{accepted}`. The host does not
  run these at once: when the call ends they run through the command bus as **one undo
  step by the actor `plugin`**, all or none, like any other change. A plugin never writes to
  the document itself.

`collet_plugin_host::sdk::serve` is this protocol for Rust plugins; the sample is 60 lines.
Not yet (later rounds): plugin commands on the ribbon and as agent tools, panels, overlays,
jobs with progress.
