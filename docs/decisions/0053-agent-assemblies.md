# 0053: How the agent builds assemblies

Status: decided by Claude (task 19-3), for the owner's review.

## Context

The approved plan asks for an agent that inserts and mates, treats interference as a
requirement, and runs one agent per part on its own branch. Local models do best with short
tool lists and need to be told how plane names are spelled.

## Decision

- **Mate status is a command** (`assembly.mate_status`), so the agent, the command line and MCP
  read it alike. Every agent change to mates or components also carries a short form of it.
- **Faces are listed, not guessed.** `component_faces` gives each face of a component where it
  sits in the assembly, with the element to put in `mate_add`.
- **The how-to comes with the work.** It is in the result of `assembly_create` and
  `assembly_get`, not in the system prompt, and the assembly tools are in the short list only
  when the request or the project speaks of an assembly.
- **Interference is a built-in check, not a requirement in the file.** Requirements belong to
  parts; an assembly requirement would need a new field in the assembly document. The engineer
  loop (unattended runs, benchmark) fails on new overlaps and on mates that conflict, dangle or
  are unsupported. What was already so before the request is not the agent's to repair.
- **One agent per part** is a `Provider` around the model (`collet_agent::team`), used for
  unattended requests that say "assembly": a planning message without tools, one conversation
  per part that sees only its brief, one to assemble. Parts are built one after another in the
  same transaction; each is also recorded alone on a branch `part-<name>-N`. A plan with fewer
  than two parts is one agent's work as before.

## Consequences

- Parts are not built in parallel. The window runs tools on one session; parallel agents would
  need one session each and a merge, which nothing asks for yet.
- An intended overlap (a press fit) makes an unattended run report a failed check; the agent is
  told to keep it only if asked and to say so.
