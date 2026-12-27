# Driving Collet from an AI chat (MCP)

`collet-mcp` lets an AI chat that speaks the Model Context Protocol (Claude Desktop, Claude
Code, or any other MCP client) read and change a Collet project. The chat gets the same
commands the window uses: create parts and parameters, add sketches, extrudes, fillets and
chamfers, edit and delete them, rebuild, undo and redo, and measure the result.

The chat starts `collet-mcp` itself and talks to it over its standard input and output. There
is no network port, no account and no key: the program only reads and writes the one project
project it was given (a `.colletprt` file, a `.colletasm` file or a project folder), or hands
the calls to the Collet window that has that project open.

## Set it up on Windows

The test build (the zip from the `Package` workflow) contains `collet-mcp.exe` next to
`collet.exe`. The examples below assume the zip was unpacked to `C:\Collet` and the part is
`C:\Users\you\Documents\Bracket.colletprt`, as **File > New** makes it. Add `--create` to the
server's arguments below to make an empty project when there is none.

### Claude Desktop

Open Settings, Developer, Edit Config. That opens
`%APPDATA%\Claude\claude_desktop_config.json`. Add Collet under `mcpServers` (backslashes are
doubled inside JSON):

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

Restart Claude Desktop. The Collet tools appear under the tools button of a new chat. Ask for
something like "make a 40 by 20 mm plate, 5 mm thick, with a 2 mm fillet on the vertical
edges, and tell me its volume".

### Claude Code

From a command prompt:

    claude mcp add collet -- C:\Collet\collet-mcp.exe --project C:\Users\you\Documents\Bracket.colletprt

Add `--scope user` after `add` to have it in every folder, not only the current one. `claude
mcp list` shows whether it connected.

### macOS and Linux

The same, with the paths of a build from source (`cargo build --release -p collet-mcp`, then
`target/release/collet-mcp`; see [building.md](building.md) for the OpenCASCADE kernel).

## With the project open in the window

If Collet has the project open, the chat drives the window: every call runs in the window,
the feature tree and the 3D view change at once, and each change is one step of the
window's undo history (Ctrl+Z takes the chat's steps back one by one; the history labels
them with the client, such as `Create feature [mcp/claude-ai]`). The window does not save
after a chat's change: you save, as after your own changes.

A call that would change the project waits for you: a dialog shows the chat's name, the
tool and its arguments, with **Apply** and **Don't apply**. Reading the model does not ask. To
let changes through without asking, turn off **Tools > Options > Agent > Ask before applying edits from outside
chats**. A chat that gives up waiting does not take the question back: **Apply** still makes
the change. The dialog shows all of the arguments, and says so when the call writes a file outside
the project folder.

Without a window open on the project there is nobody to ask, so `collet-mcp` only reads: a call
that would change the project or write a file is refused (`read_only`). To let a chat work on
the saved project with no window, add `--allow-edits` to the server's arguments. Then nothing
asks you first.

A chat writes only files of the kind it exports (`.step`, `.stl`, `.pdf` and so on), and inside
the project folder unless you approved the call in the window.

The Agent panel shows `Connected: <client name>` while a chat is connected and lists its
calls (tool, arguments, `ok` or the error), newest last. **Stop** refuses every further call
until you press **Allow**. A call is also refused while you are editing a feature in the
property panel or editing a sketch; the chat is told why and nothing changes.

After **Save As**, a connected chat is still set to the old file. The window stays open for it
there and refuses its calls, naming the new file, so that nothing is written without asking
(the Agent panel shows the chat as `still on <old file>`).

Start the window and the chat in either order. `collet-mcp` decides for every call where it
runs: in the window if one serves the project, otherwise on the saved project itself. If you close the
window while the chat is connected, the chat's next call is not run and it is told that the
window closed (changes you did not save there are not saved); the calls after it work on the
saved project again. There, a change is refused (`unsaved_work`) while a session that stopped
before saving has left work to recover, so that the chat never writes over it: open the
project in Collet and recover or discard it.

How it works, for the curious:

- The window serves on a local endpoint only the same user can reach: a Unix socket (mode
  600, in `$XDG_RUNTIME_DIR/collet/` or a `collet-<user>` directory of mode 700 in the
  temporary directory) on Linux and macOS, a named pipe `\\.\pipe\collet-<hash>` that
  refuses remote clients on Windows. The name is a hash of the user name and the project
  folder's or file's full path. No TCP port is opened.
- One JSON object per line each way: `hello` (the client's name), `list` (the tools and the
  guide for the model) and `call` (a tool and its arguments), each with one reply.
- One writer per project: the window holds the operating system's lock on
  `<project>/.collet/lock` while it has the project open (for a `.colletprt` or `.colletasm`
  file, the lock of its unpacked copy in the cache folder), and `collet-mcp` takes the same
  lock for each call it runs without a window. The system releases the lock when a program
  ends, also when it crashes, so it never goes stale. A window does not open a project
  while a call holds it, and a call is refused (`busy`) while another program holds it
  without serving it. Some network file systems do not honour these locks.

## Arguments

    collet-mcp --project <folder or file> [--kernel occt|solidcore|mock] [--create] [--allow-edits]

- `--project`: a `.colletprt` or `.colletasm` file, or a project folder (the one with
  `project.json`).
- `--kernel`: which kernel builds the geometry. The default is OpenCASCADE in a build that has
  it. `mock` is the test kernel (straight prisms only).
- `--create`: make an empty project there if there is none.
- `--allow-edits`: let the chat change the project while no window has it open. Without it
  such calls are refused.

Messages go to standard error; standard output carries nothing but protocol messages.

## What the chat can do

The tools are made from the command registry, so every new command becomes a tool without
further work. Names use `_` where commands use `.`:

| Tool | What it does |
|---|---|
| `model_tree` | Parameters, parts and their features with ids and states. The chat is told to read it first |
| `part_create`, `part_rename` | Parts |
| `parameter_set`, `parameter_delete`, `parameter_rename`, `equations_list` | Named parameters (expressions with units) and every equation that uses them |
| `feature_create`, `feature_edit`, `feature_get`, `feature_delete`, `feature_rename`, `feature_reorder`, `feature_suppress` | Features of any type |
| `sketch_add`, `sketch_remove`, `sketch_set_dimension` | Entities, constraints and dimensions of a sketch |
| `builtin/sketch3d` | A 3D sketch: lines and arcs in space; `sketch_add`, `sketch_move`, `sketch_remove` and `sketch_set_dimension` edit it (ADR-0072) |
| `sketch_move`, `sketch_set_construction` | Move entities (one undo step), mark construction geometry |
| `sketch_add_reference`, `sketch_convert_entities` | The model in a sketch: a reference to one edge or vertex (a selection) that dimensions and relations may name, and Convert Entities, which makes geometry tied to it by an `on_edge` relation (ADR-0025) |
| `sketch_add_external_reference`, `sketch_update_external_references`, `sketch_set_external_reference` | A neighbour in an assembly in a sketch: captured, updated, locked or broken; a sketch on a neighbour's face takes `plane: {"external": …}` (ADR-0052) |
| `sketch_trim`, `sketch_extend`, `sketch_offset`, `sketch_mirror`, `sketch_fillet`, `sketch_slot`, `sketch_center_slot`, `sketch_arc_slot`, `sketch_polygon` | Sketch tools; each keeps the sketch solvable and says in `notes` what it removed |
| `material_set`, `material_list`, `appearance_set` | What a part or body is made of (mass follows it), and the colour of a part, a feature's faces or one face (ADR-0040) |
| `property_set`, `property_delete`, `part_template` | Custom properties, and a part's settings to start a new part from (`part_create` with `template`) |
| `drawing_create`, `drawing_rename`, `drawing_delete`, `drawing_set`, `drawing_get`, `drawing_template`, `drawing_property_set`, `drawing_property_delete`, `drawing_link` | Drawings of a part or assembly and their settings (ADR-0061); views come later |
| `sheet_add`, `sheet_set`, `sheet_delete`, `sheet_move`, `sheet_set_format`, `sheet_set_field` | Sheets, paper size and scale, border and title block |
| `drawing_title_block` | What each title block says, with model properties filled in; changes nothing |
| `rollback_set` | The rollback bar |
| `freeze_set` | The freeze bar |
| `project_set_units` | Sets the document's units (`length` and optionally `angle`); nothing changes size; refused for a part with a custom feature |
| `document_replace` | Replaces the whole project by the files of a version; the Versions panel uses it for restore, switch branch and merge, one undo step. Take versions from the history, not by hand |
| `feature_schema` | The inputs of a feature type (sketch, extrude, fillet, chamfer) |
| `rebuild` | Status of every feature, volume, area and validity of every body |
| `part_export` | Writes the visible bodies of a part to `.stl` (binary or ASCII) or `.3mf` (one named object per body); an effect, so no undo step and the project is unchanged |
| `drawing_export` | Writes a drawing to PDF (a page for each sheet) or DXF (a file for each sheet) at full size; an effect, so no undo step and the project is unchanged |
| `mass_properties` | Volume, area and centre of mass per body and per part; mass with a density |
| `view_picture` | A picture of the model from a standard view or a direction (an image in the result); needs a graphics adapter, software ones count |
| `section_picture` | The model cut by a plane (`axis`+`offset`, or `point`+`normal`); the cut side is taken away and not capped |
| `selection` | What the person has selected in the window's 3D view, as names; empty without a window |
| `measure` | `distance`, `angle`, `area`, `volume` and `thickness` (the wall between two faces) by face and edge names, on the display mesh |
| `step_faces`, `step_compare` | Rebuilding an imported STEP file as features: the exact surfaces of a part's faces, and the volume error and both differences between the import and the rebuild (read-only) |
| `undo`, `redo`, `save` | History and saving |

Every change is one undo step. Without a window it is saved at once, so the files on disk
are always what the chat last did; with the window open, you save. The answer to every
change ends with the rebuild status of every feature (built,
or the error message), so the chat sees at once whether its change worked. A refused change is
reported to the chat as an error and changes nothing. The undo history labels each step with
the client it came from, such as `Create feature [mcp/claude-ai]`.

The server also sends the chat a short guide: read the tree first, make named parameters for
dimensions, refer to geometry by the names in tool results, check the rebuild after every
change, and check the result with numbers before reporting.

## What does not work yet

- With a part or assembly file, the chat's `undo` history can start afresh after a window has
  had the file open.
- The tool list a chat sees is fixed when it connects. If the window opens or closes later,
  the tools are the same but their descriptions still say whether changes are saved at once
  as they did at the start.
- A feature type the build does not know is accepted and shown as `unknown_type` in the rebuild
  status; the chat is told to check that every feature is `built`.
- One project per server. To work on another project, add a second entry with another name.
