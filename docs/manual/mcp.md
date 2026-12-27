# MCP: driving Collet from an AI chat

[Manual contents](README.md)

The **Model Context Protocol** lets an outside AI chat (Claude Desktop, Claude Code or any MCP
client) read and change a Collet project with the same commands as the window. `collet-mcp`,
installed beside Collet, is the server. It opens no network port and needs no key; your chat
program starts it and talks to it over a pipe. What the chat reads about your model goes to
whatever model that chat uses.

## Before you start

`collet-mcp` takes a part file (`.colletprt`, what **File > New…** makes), an assembly file
(`.colletasm`) or a project folder. Save your part, then give its path in the settings below.

## Connect Claude Desktop

**Settings > Developer > Edit Config**, then add (use the folder where Collet is installed
and the path of your file; double the backslashes):

```json
{
  "mcpServers": {
    "collet": {
      "command": "C:\\Collet\\collet-mcp.exe",
      "args": ["--project", "C:\\Users\\you\\Documents\\Bracket.colletprt"]
    }
  }
}
```

The installer puts Collet in `%LOCALAPPDATA%\Programs\Collet` unless you chose another folder.
Restart Claude Desktop. The Collet tools appear under the tools button.

## Connect Claude Code

    claude mcp add collet -- C:\Collet\collet-mcp.exe --project C:\Users\you\Documents\Bracket.colletprt

Add `--scope user` after `add` to use it from every folder. `claude mcp list` shows whether it
connected. Other MCP clients take the same command and arguments.

Arguments: `--project <file or folder>` (required), `--create` (make an empty project if there
is none), `--allow-edits` (let the chat change the project while no window has it open),
`--kernel occt|solidcore|mock` (leave it out normally).

A chat writes only files of the kind it exports, and inside the project folder unless you
approve the call in the window. A STEP file it imports must end in `.step` or `.stp`.

## With or without the window

| | Window has the project open | No window |
|---|---|---|
| Where changes go | Into the window, at once | Nowhere (read only), or with `--allow-edits` into the file or folder |
| Saving | You save | Saved after every change |
| Undo | `Ctrl+Z` takes the chat's steps back one by one | The chat's `undo` |
| Approval | Each change waits for **Apply** / **Don't apply** | None: `--allow-edits` is your yes |

Either order of starting works. The approval question is **Tools > Options > Agent > Ask before
applying edits from outside chats**, on by default. A chat that gives up waiting does not
withdraw the question; **Apply** still makes the change.

The Agent panel shows **Connected: &lt;client&gt;** and lists the calls. **Stop** refuses further
calls until **Allow**. Calls are also refused while you are editing a sketch or a feature. If
you **Save As** while a chat is connected, the chat stays with the old file: its calls are
refused and it is told the new name. To go on with the copy, change `--project` and restart the
chat; to go on with the old file, open it again. If
you close the window while a chat is connected, its next call is refused with a notice and
later calls work on the saved project; unsaved changes in the window are not in it.

Without a window, a change is refused (`unsaved_work`) while Collet has unsaved work to
recover for the project, for example after a crash. Open the project in Collet, choose
**Recover** or **Discard**, then ask again. With a part or assembly file, the chat's `undo` may
not reach back past a time the window had the file open.

## A good first session

Ask, for example:

> Read the model tree. Make an 80 x 50 x 10 mm plate with named parameters, fillet the upright
> corners 6 mm, and tell me the volume. Check it against your own calculation.

Then in the window, look at the features, change `width` in **Parameters**, and ask the chat for
the new mass. Select faces in the view and say "shell these": the chat can read your selection.

## What the chat can do

| Group | Tools |
|---|---|
| Read | `model_tree`, `feature_get`, `feature_schema`, `equations_list`, `configuration_list`, `configuration_table`, `material_list`, `selection` |
| Model | `part_*`, `parameter_*`, `feature_*`, `sketch_*`, `body_*`, `rollback_set`, `freeze_set`, `plane_set_hidden` |
| Design data | `material_set`, `appearance_set`, `property_*`, `part_template`, `configuration_*`, `requirement_*` |
| Check | `rebuild`, `mass_properties`, `measure`, `view_picture`, `section_picture`, `step_faces`, `step_compare` |
| Output | `part_export`, `part_export_step`, `part_import_step`, `print_*` |
| History | `undo`, `redo`, `save`, `document_replace` |
| Custom features | `script_feature_write` |
| Assemblies | `assembly_*`, `component_*`, `mate_*` |
| [Drawings](drawings.md) | `drawing_*`, `sheet_*`, `view_add*`, `dimension_*`, `table_*`, `balloon_*`, `design_review` |

`rebuild` and every change report which features built and each body's volume, area and
validity, so the chat can check its own work. The server also sends a short guide: read the
tree first, use named parameters, refer to geometry by name, check the result with numbers.

## Limits

- One project per server entry; add a second entry, with another name, for another project.
- The tool list is fixed when the chat connects.
- A feature type the build does not know is accepted and shown as `unknown_type` by
  `rebuild`.
- `view_picture` and `section_picture` need a graphics adapter.

## Troubleshooting

| Symptom | Fix |
|---|---|
| Tools do not appear | Check the two paths, restart the chat program, run `claude mcp list` |
| `unsaved_work` | Open the project in Collet and recover or discard the unsaved work |
| `open_failed` | Check the path after `--project`; add `--create` for a new project |
| `busy` | Another program holds the project without serving it; close it |
| Calls refused | You are editing, or pressed **Stop** in the Agent panel |

Technical details (local endpoint, locking): [docs/mcp.md](../mcp.md).
