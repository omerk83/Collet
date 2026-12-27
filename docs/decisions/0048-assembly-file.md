# 0048: The assembly file and its links to parts

Status: decided by Claude (task 17-0), for the owner's review. Built in task 17-1.

## Context

the owner's decision: each part stays its own `.colletprt`; the `.colletasm` links to it by relative
path, and Pack and Go bundles them. ADR-0017 reserved the extension.

## Decision

**Container.** A `.colletasm` is the same package as a `.colletprt`: a deterministic stored zip
of a project tree with `history/`. A folder project works too. The assembly is a document of
kind `assembly` in `project.json`, so no format number changes, and a build that does not know
assemblies keeps the entry as it is.

```
assemblies/<name>/assembly.json           id, name, order of components and mates
assemblies/<name>/components/<id>.json    one file per component
assemblies/<name>/mates/<id>.json         one file per mate
```

One file per component and mate merges as features do (ADR-0021). Every file has `format`.
Ids are random: `cmp_` for components, `m_` for mates.

**Component.**

```json
{
  "format": 1,
  "id": "cmp_7kq2m9xa",
  "name": "bracket<1>",
  "source": {"file": "parts/bracket.colletprt", "document": "d_p03hz1vd"},
  "configuration": "cfg_7kq2m9xa",
  "fixed": false,
  "suppressed": false,
  "hidden": false,
  "pose": {"position": [0.0, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]},
  "seen": {"content": "<sha-256>", "entry": "<history entry>"}
}
```

- `source.file` is relative to the folder of the `.colletasm`, with `/`, and may use `..`. It
  is left out for a document in the assembly's own project. `source.document` names which
  document of that file: a `.colletprt` can hold several parts, and a sub-assembly is an
  assembly document (ADR-0050).
- `rotation` is a unit quaternion `w, x, y, z`, written back as read. It is only replaced when
  the body really moved.
- `seen` is described in ADR-0051.
- Unknown keys are kept.

**Mate.**

```json
{
  "format": 1,
  "id": "m_7kq2m9xa",
  "name": "Concentric1",
  "kind": "concentric",
  "a": {"component": ["cmp_a"], "face": "f_x/side/e_a1"},
  "b": {"component": ["cmp_b"], "datum": "XY"},
  "alignment": "aligned",
  "value": "10 mm",
  "suppressed": false
}
```

`value` is an expression with a unit, as in features. A `lock` mate also stores `offset`, the
pose of `b` in the frame of `a` when it was made. The two elements are described in ADR-0049.

**Missing files.** A component whose file or document is not there is kept, shown as missing,
and its mates are suspended. Nothing is searched for by name. The user repairs it with Replace.

**Commands stay pure** (no file reads): the session reads part files, solves, and passes what a
command needs in its parameters (as `part.import_step` gets its STEP text). A command that
changes what is solved takes the new `poses` with it, so it is one undo step and a journal
replays without the part files.

**Locks and saving.** Opening an assembly reads part files and does not write or lock them.
Editing a part opens it in its own tab as usual.

## Consequences

- Moving an assembly together with its folder keeps the links.
- The same part twice is two components with their own ids, poses and configurations.
