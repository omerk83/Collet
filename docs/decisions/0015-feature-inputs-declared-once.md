# ADR-0015: A feature type declares its inputs once; the property panel is made from that

Status: accepted. Decided by Claude, 2026-11-14 (night session); confirmed by the owner, 2026-11-15.

## Context

A person needs a panel to create and edit a feature by hand. Architecture §5 already says a
scripted feature declares `params` once and the host derives the schema, the panel, validation
and the agent tool from it. The built-in features had no such declaration: each one reads its
definition by hand in `check`.

## Options

- **A hand-written panel per feature type** in `collet-ui`. Best-looking panels, but every new
  feature type needs interface code, scripts and plugins cannot have panels, and the panel can
  disagree with what the feature accepts.
- **A generic JSON Schema form**, as the command palette does for commands. Needs nothing from
  the feature, but a schema cannot say "this is a length expression" or "this is a list of
  edges picked in the view", so selections would be typed as JSON.
- **A small declaration on the feature type**: `FeatureKind::params()` returns a list of
  `Param { key, label, help, required, kind }` where `kind` is a length, a choice, a sketch
  profile or a selection of faces, edges or vertices.

## Decision

The declaration. `collet-rebuild` defines `Param` and `ParamKind`; extrude, fillet and chamfer
declare theirs; `collet_ui::property` builds the panel from them and knows no feature type by
name. A type with no declared inputs (the sketch) gets no panel of this kind.

While the panel is open a transaction is open on the session. Each change of an input aborts
it, opens it again and runs the one command OK would run (`feature.create` or `feature.edit`)
on the working copy; the window shows the working copy. OK commits (one undo step, labelled
"Edit Fillet1" or "New Extrude"); Cancel aborts. If nothing was run, OK makes no undo step.

## Consequences

- A new feature type gets a panel by declaring its inputs. The same list is what scripts will
  produce from `params` (T27) and what the agent's `feature_schema` tool can be made from.
- `check` and `params` are still two things in a built-in feature and can drift. The next step
  is to derive `check` and the JSON Schema from `params`; until then each feature's tests cover
  both.
- `ParamKind` is deliberately short. Angles, counts, booleans, a single face, a direction and
  per-region choice of a profile are not there yet and are added when a feature needs them.
- Every keystroke that yields a valid definition rebuilds on the interface thread. Fine for
  small parts thanks to the rebuild cache; a large part needs the rebuild off the interface
  thread (already listed as not done in T18).
