# OrcaSlicer integration

Status: research for Part A, 2026-11-13. Behaviour below was read from the OrcaSlicer source at
`main` on that date (`version.inc`: 2.6.0-dev) and from the OrcaSlicer wiki CLI pages. I could
not open the GitHub releases or pull-request pages in this session, so the exact latest stable
version and the state of the auto-reload pull requests (#15777, #16041) are **not verified**;
everything else is from code. Items marked "verify on Windows" must be checked by hand in Part B
because they depend on a running GUI.

## Licence

OrcaSlicer is AGPL-3.0. We integrate at the process and file level only: we write a 3MF file and
start (or message) the OrcaSlicer executable. We do not link, bundle or copy any of its code, and
we do not redistribute it. Under those conditions the AGPL places no obligation on our
application. Two rules keep it that way: never vendor OrcaSlicer source (including its 3MF
extension code or profiles), and never ship its binaries in our installer. The same holds for
PrusaSlicer (AGPL-3.0), Bambu Studio (AGPL-3.0) and Cura (LGPL-3.0).

## What OrcaSlicer offers

**Opening files.** `orca-slicer <file> [<file>...]` starts the GUI with the files loaded. A
model 3MF (plain 3MF core spec, no slicer project data) loads as geometry; a project 3MF is
handled according to the user's "import project action" setting (open as project, geometry
only, or ask).

**Single instance.** `src/slic3r/GUI/InstanceCheck.cpp`: when the preference "Allow only one
OrcaSlicer instance" (`app/single_instance`) is on and another instance is running, the new
process forwards its file arguments to the running one and exits. The running instance receives
`EVT_LOAD_MODEL_OTHER_INSTANCE` and loads the files into the current project. The transport is
`WM_COPYDATA` on Windows, D-Bus on Linux and a distributed notification on macOS. With the
preference off (the default on Windows and Linux), each launch opens a new window. On macOS,
launching through `open -a OrcaSlicer file` reuses the running app regardless.

**Reload from disk.** `Plater::priv::reload_from_disk` (and "Reload All" in the context menu):
each object volume remembers `source.input_file`, `source.object_idx` and `source.volume_idx`.
Reload re-reads that file and swaps in the volume at the same object and volume index, falling
back to a match by volume name, then by object name. Position on the plate, per-object settings,
the chosen filament and the process settings stay. STEP and 3MF sources are both supported
(`ENABLE_RELOAD_FROM_DISK_FOR_3MF` is on). It is a manual action: I found no file watcher in
`main`, so automatic reload is not available today (pull requests for it exist upstream).

**Headless slicing.** `orca-slicer --slice 0 --load-settings "machine.json;process.json"
--load-filaments "filament.json" --export-3mf out.3mf --export-slicedata dir --outputdir dir
model.3mf`. `--slice 0` slices all plates. `--info` prints model information. `--pipe <name>`
streams progress to a named pipe. `--arrange` and `--orient` exist on the transform page of the
wiki. The sliced 3MF contains the print time and filament use in its metadata
(`Metadata/slice_info.config`), which is how we can report them back.

**What the reload matching means for us:** the names and the order of objects and parts in our
3MF are an interface. If body order or names change between sends, reload attaches settings to
the wrong part or fails. Our exporter must therefore write bodies in a stable order with stable
names, keyed by persistent body identity rather than by kernel order.

## Chosen flow

### First send

1. Export the selected bodies (or the whole part) to
   `<project>/.collet/slicer/<part-name>.3mf`. One file per part, a fixed path, outside version
   control.
2. Start OrcaSlicer with that path. If it is already running and single-instance is on, the file
   is added to the running project; otherwise a new window opens.
3. Remember, per part, that it has been sent, the body list and the file's content hash.

### Re-send (the live-update path)

1. Overwrite the same file atomically (write to a temporary file in the same folder, then
   rename), keeping body order and names.
2. Do **not** launch OrcaSlicer again if we believe it already has the file. Launching again
   would add a second copy of the part. Show a toast: "Updated. In OrcaSlicer: right-click the
   part → Reload from disk." with a "Send as new" button for the case where the slicer was
   closed.
3. Optional "auto-update on rebuild" does step 1 after every successful rebuild, debounced.

This is the smoothest flow OrcaSlicer supports today: slicer settings, plate position and
per-object settings survive because the object is reloaded, not re-imported. If upstream merges
auto-reload on file change, our flow becomes fully automatic with no change on our side, because
we already overwrite in place.

How we know whether OrcaSlicer still has the file: we can only know whether a process we started
is still running (keep the child handle; on Windows also check by executable path). When unsure,
ask rather than guess.

### 3MF content

- Units: `unit="millimeter"` on the model element.
- **Model 3MF, not project 3MF.** We write only the 3MF core specification plus the Materials
  extension for colours. We do not write OrcaSlicer's or Bambu's private project files
  (`Metadata/model_settings.config`, `project_settings.config`): they are undocumented, change
  between versions, and would overwrite the user's slicer settings instead of preserving them.
- Bodies: user's choice between "separate objects" (one `<object>` and one build `<item>` per
  body) and "one object with parts" (one object with a `<components>` list, which OrcaSlicer
  shows as one object with several parts, the right form for multi-material prints). Default:
  separate objects for independent bodies.
- Names: `name` attribute on each object, from the body name.
- Colour or material: `<basematerials>` with `displaycolor` per body when set.
- Orientation: our Z-up maps to the bed normal as is. "Sensible default orientation" for the MVP
  means: keep model orientation, translate so the lowest point is at Z = 0. A "print face"
  choice (pick the face that lies on the bed) is stored per part and applied as a transform in
  the 3MF, never by changing the model. Automatic orientation is a later printability feature.
- Mesh: one closed, consistently oriented shell per body from the kernel tessellation at the
  user's tolerance, vertices welded per body. Export refuses a body that is not watertight and
  says which.

### Finding the executable

Search order, first hit wins; a manual override in settings beats all of them:

| Platform | Candidates |
|---|---|
| Windows | `%ProgramFiles%\OrcaSlicer\orca-slicer.exe`; the uninstall registry key's install location; the Microsoft Store and winget locations; `orca-slicer.exe` on `PATH` |
| macOS | `/Applications/OrcaSlicer.app`, `~/Applications/OrcaSlicer.app` (launch with `open -a <app> <file>` so the running instance is reused) |
| Linux | `orca-slicer` on `PATH`; Flatpak (`flatpak info` for the OrcaSlicer app id, launched with `flatpak run --file-forwarding`); an AppImage path the user points us to |

Exact Store, winget and Flatpak identifiers must be confirmed on real installs in Part B
("verify on Windows"). Flatpak needs the output folder to be reachable from the sandbox, which
`--file-forwarding` handles for the file we pass.

## Slicer adapter

A small trait so PrusaSlicer, Bambu Studio and Cura can be added later:

```rust
pub trait SlicerAdapter {
    fn id(&self) -> &'static str;                       // "orcaslicer"
    fn detect(&self) -> Vec<SlicerInstall>;             // found installs, with versions
    fn capabilities(&self) -> SlicerCaps;               // reload_from_disk, single_instance, headless_slice, parts_in_object
    fn open(&self, install: &SlicerInstall, files: &[PathBuf]) -> Result<SlicerSession>;
    fn is_running(&self, session: &SlicerSession) -> bool;
    fn reload_hint(&self) -> Option<&'static str>;      // text shown after an in-place update
    fn slice_headless(&self, install: &SlicerInstall, job: &SliceJob) -> Result<SliceReport>; // later
}
```

PrusaSlicer and Bambu Studio share OrcaSlicer's ancestry, so their adapters differ mainly in
executable names, paths and CLI spelling. The exporter (3MF writer) is shared and lives outside
the adapters.

Commands: `print.send_to_slicer {bodies?, mode: objects|parts, slicer?}`,
`print.update_slicer_file`, `print.slicers` (list detected), all available to the ribbon and the
agent through the same command bus. Later: `print.slice_estimate` (headless), returning time and
filament for the agent and a panel.

## Open points for Part B

- Verify on Windows: the single-instance forward adds the 3MF as a new object without a dialog;
  "Reload from disk" on a model-3MF object keeps supports/seam painting or drops it (painting is
  stored per triangle, so it is expected to be lost when the mesh changes; say so in the UI).
- Confirm that OrcaSlicer sets `source.input_file` for objects loaded from a plain model 3MF with
  several objects, and how `object_idx` maps when "one object with parts" is used.
- Decide whether to offer STEP instead of 3MF as the transfer format for users who prefer
  OrcaSlicer's own tessellation. 3MF stays the default because it carries names, colours and
  parts.
