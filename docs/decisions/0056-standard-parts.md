# ADR-0056: Standard parts are scripts built into the application, linked as part files

Status: decided by Claude (19-2), 2026-12-24.

## Context

The plan asks for ISO metric screws, nuts, washers, pins and bearings, and for smart
fasteners that fill a bolt pattern in one step. the owner's rule for assemblies is that each part
stays its own file.

## Decision

- The parts are scripts in `crates/collet-script/library/`, registered in the application as
  feature types `script/std/<id>@1`. Size and length are ordinary inputs, so a placed part can be
  changed in its own tab.
- `component.insert_standard` writes `standard-parts/<designation>.colletprt` beside the
  assembly, once per size, and links it with `component.insert`. Pack and Go takes it along.
- Threads are cosmetic: shanks and nut bores have the nominal diameter.
- Bearings are drawn shielded, as one body.
- `component.fasten` is run by the session. It reads the built parts to find holes, then runs
  `component.insert` and `mate.add` in one transaction. Parts are placed where the mates
  already hold, so nothing is solved.
- The mates name faces, as any mate does. Which holes are filled is decided once, from the
  geometry, when the command runs.

## Consequences

- A change to a table or a script changes the parts already made: raise the script's version
  if a face name or a size's meaning changes.
- A part file keeps only the feature's inputs, so it needs a Collet that has the library.
- The screw length is typed; it is not worked out from the stack.
